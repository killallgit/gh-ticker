"""Offline lifecycle proofs using only harmless Python subprocesses, never GUI."""
from contextlib import contextmanager
import importlib.util
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import Mock, patch

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("gui_guard", ROOT / "scripts/gui_guard.py")
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)


class GuiGuardTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.lock = self.root / "gui.lock"

    @contextmanager
    def session(self):
        with patch.object(guard, "ticker_processes", return_value=[]):
            with guard.gui_session(lock_path=self.lock, apps_query=lambda: []):
                yield

    def test_lock_permissions_persistent_inode_and_release_on_interrupt(self):
        for failure in (RuntimeError, KeyboardInterrupt):
            with self.assertRaises(failure):
                with self.session():
                    self.assertEqual(self.lock.stat().st_mode & 0o777, 0o600)
                    inode = self.lock.stat().st_ino
                    with self.assertRaisesRegex(ValueError, "Another GUI check"):
                        with self.session():
                            self.fail("overlap allowed")
                    raise failure()
            self.assertEqual(self.lock.stat().st_ino, inode)
            with self.session():
                self.assertEqual(self.lock.stat().st_ino, inode)

    def test_unconfirmed_cleanup_releases_guard_but_next_preflight_blocks_live_app(self):
        with self.assertRaises(guard.GuiCleanupError):
            with self.session():
                raise guard.GuiCleanupError("cleanup unconfirmed")
        # The persistent lock is not a claim that the app was stopped.
        with patch.object(guard, "ticker_processes", return_value=[77]), \
                patch.object(guard.os, "kill") as kill, patch.object(guard.os, "killpg") as killpg:
            with self.assertRaisesRegex(ValueError, "quit them manually"):
                with guard.gui_session(lock_path=self.lock, apps_query=lambda: []):
                    self.fail("live app allowed after failed cleanup")
            kill.assert_not_called()
            killpg.assert_not_called()

    def test_symlink_and_hardlink_refused_without_modifying_target(self):
        target = self.root / "sentinel"
        target.write_text("untouched")
        target.chmod(0o644)
        self.lock.symlink_to(target)
        with self.assertRaises(OSError):
            with self.session():
                self.fail("symlink accepted")
        self.lock.unlink()
        os.link(target, self.lock)
        with self.assertRaisesRegex(ValueError, "Unsafe GUI lock"):
            with self.session():
                self.fail("hardlink accepted")
        self.assertEqual(target.read_text(), "untouched")
        self.assertEqual(target.stat().st_mode & 0o777, 0o644)

    def test_cross_process_exclusion_and_cloexec(self):
        # The child only imports the helper and attempts a lock; no native calls.
        code = """
import importlib.util, sys
s = importlib.util.spec_from_file_location('guard', sys.argv[1])
g = importlib.util.module_from_spec(s); s.loader.exec_module(g)
g.ticker_processes = lambda: []
try:
    with g.gui_session(lock_path=sys.argv[2], apps_query=lambda: []):
        print('acquired')
except ValueError as e:
    print(str(e)); sys.exit(3)
"""
        command = [sys.executable, "-c", code, str(ROOT / "scripts/gui_guard.py"), str(self.lock)]
        opened = []
        original_open = os.open

        def track_open(*args):
            fd = original_open(*args)
            opened.append(fd)
            return fd

        with patch.object(guard.os, "open", side_effect=track_open), self.session():
            self.assertEqual(len(opened), 1)
            self.assertFalse(os.get_inheritable(opened[0]))
            blocked = subprocess.run(command, capture_output=True, text=True, timeout=5,
                                     close_fds=False)
            self.assertEqual(blocked.returncode, 3, blocked.stderr)
            self.assertIn("Another GUI check", blocked.stdout)
        acquired = subprocess.run(command, capture_output=True, text=True, timeout=5)
        self.assertEqual(acquired.returncode, 0, acquired.stderr)
        self.assertEqual(acquired.stdout.strip(), "acquired")

    def test_process_names_only_exact_names_and_bundle_identity(self):
        output = "10 /tmp/GH Ticker.app/Contents/MacOS/gh-ticker-bin\n11 gh-ticker\n12 visual_check\n13 not-visual_check\n14 python\n"
        with patch.object(guard.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, output)) as run:
            self.assertEqual(guard.ticker_processes(), [10, 11, 12])
        self.assertEqual(run.call_args.args[0], ["/bin/ps", "-A", "-o", "pid=", "-o", "comm="])
        for pids, apps in (([10], []), ([], [{"pid": 20, "path": "/some/bundled.app"}])):
            with patch.object(guard.sys, "platform", "darwin"), \
                    patch.object(guard, "ticker_processes", return_value=pids), \
                    patch.object(guard.os, "kill") as kill, patch.object(guard.os, "killpg") as killpg:
                with self.assertRaisesRegex(ValueError, "quit them manually"):
                    with guard.gui_session(lock_path=self.lock, apps_query=lambda: apps):
                        self.fail("pre-existing app allowed")
                kill.assert_not_called()
                killpg.assert_not_called()

    def test_failed_scan_fails_closed(self):
        with patch.object(guard, "ticker_processes", side_effect=OSError("ps unavailable")):
            with self.assertRaises(OSError):
                with guard.gui_session(lock_path=self.lock):
                    self.fail("scan failure ignored")

    def test_imports_pin_repo_helper_from_arbitrary_cwd(self):
        code = """
import importlib.util, sys
for path in sys.argv[1:]:
    s = importlib.util.spec_from_file_location('test_harness', path)
    m = importlib.util.module_from_spec(s); s.loader.exec_module(m)
    assert m.guard.BUNDLE_ID == 'dev.killallgit.gh-ticker'
"""
        (self.root / "gui_guard.py").write_text("raise RuntimeError('wrong helper')")
        result = subprocess.run([sys.executable, "-c", code,
                                 str(ROOT / "scripts/e2e_check.py"),
                                 str(ROOT / "scripts/native_bundle_check.py")],
                                cwd=self.root, capture_output=True, text=True, timeout=5)
        self.assertEqual(result.returncode, 0, result.stderr)


class OwnedProcessTests(unittest.TestCase):
    def test_live_group_scan_reads_only_identity_and_state_ignores_zombies(self):
        output = "12 10 S\n13 10 Z\n14 99 R\n15 10 Z+\n"
        with patch.object(guard.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, output)) as run:
            self.assertEqual(guard.live_group_members(10), [12])
        self.assertEqual(run.call_args.args[0],
                         ["/bin/ps", "-A", "-o", "pid=", "-o", "pgid=", "-o", "stat="])

    def test_unresponsive_group_and_interrupted_or_failed_scan_fail_cleanup(self):
        for failure in (None, KeyboardInterrupt(), OSError("ps failed")):
            with self.subTest(failure=failure), \
                    patch.object(guard.os, "killpg") as killpg, \
                    patch.object(guard, "live_group_members", return_value=[12346], side_effect=failure), \
                    patch.object(guard.time, "monotonic", side_effect=range(20)):
                process = Mock(pid=12345)
                process.poll.return_value = 0
                with self.assertRaisesRegex(guard.GuiCleanupError, "fresh operator approval"):
                    guard.stop_process_group(process, grace=0.1)
                process.wait.assert_not_called()
                if failure is None:
                    self.assertEqual([call.args for call in killpg.call_args_list],
                                     [(12345, signal.SIGTERM), (12345, signal.SIGKILL)])

    def test_exited_leader_with_term_resistant_descendant_is_dead_before_return(self):
        child = ("import signal,time; signal.signal(signal.SIGTERM,signal.SIG_IGN); "
                 "print('ready',flush=True); time.sleep(60)")
        parent = ("import subprocess,sys; "
                  "p=subprocess.Popen([sys.executable,'-u','-c',sys.argv[1]],stdout=subprocess.PIPE,text=True); "
                  "assert p.stdout.readline().strip()=='ready'; print(p.pid,flush=True)")
        process = subprocess.Popen([sys.executable, "-c", parent, child],
                                   start_new_session=True, stdout=subprocess.PIPE, text=True)
        try:
            descendant = int(process.stdout.readline())
            self.assertEqual(process.wait(timeout=5), 0)
            self.assertIn(descendant, guard.live_group_members(process.pid))
            guard.stop_process_group(process, grace=0.15)
            self.assertEqual(guard.live_group_members(process.pid), [])
            self.assertEqual(process.returncode, 0)
        finally:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.wait(timeout=5)
            process.stdout.close()

    def test_term_then_bounded_kill_and_reap_for_uncooperative_child(self):
        code = "import signal,time; signal.signal(signal.SIGTERM, signal.SIG_IGN); print('ready', flush=True); time.sleep(60)"
        child = subprocess.Popen([sys.executable, "-u", "-c", code], start_new_session=True,
                                 stdout=subprocess.PIPE, text=True)
        try:
            self.assertEqual(child.stdout.readline().strip(), "ready")
            guard.stop_process_group(child, grace=0.15)
            self.assertEqual(child.returncode, -signal.SIGKILL)
        finally:
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGKILL)
                child.wait(timeout=5)
            child.stdout.close()

    def test_successful_parent_can_leave_descendant_and_cleanup_stops_it(self):
        with tempfile.TemporaryDirectory() as directory:
            marker = Path(directory) / "terminated"
            # The grandchild acknowledges TERM, proving it was alive after the
            # successful leader exit and was reached by group cleanup.
            grandchild = ("import signal,time,pathlib,sys; "
                          "signal.signal(signal.SIGTERM, lambda *_: (pathlib.Path(sys.argv[1]).write_text('term'), sys.exit(0))); "
                          "print('ready',flush=True); time.sleep(60)")
            parent = ("import subprocess,sys; p=subprocess.Popen([sys.executable,'-u','-c',sys.argv[1],sys.argv[2]],stdout=subprocess.PIPE,text=True); "
                      "assert p.stdout.readline().strip()=='ready'; print(p.pid,flush=True)")
            process = subprocess.Popen([sys.executable, "-c", parent, grandchild, str(marker)],
                                       start_new_session=True, stdout=subprocess.PIPE, text=True)
            # An unrelated group is never a cleanup target.
            other = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"],
                                     start_new_session=True)
            try:
                descendant = int(process.stdout.readline())
                self.assertEqual(process.wait(timeout=5), 0)
                os.kill(descendant, 0)
                guard.stop_process_group(process, grace=0.2)
                self.assertEqual(marker.read_text(), "term")
                self.assertEqual(process.returncode, 0)
                self.assertIsNone(other.poll())
            finally:
                guard.stop_process_group(process, grace=0.1)
                guard.stop_process_group(other, grace=0.1)
                process.stdout.close()


if __name__ == "__main__":
    unittest.main()

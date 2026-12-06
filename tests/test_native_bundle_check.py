"""Pure fixture/subprocess-mock tests: never launch native GUI or query AppKit."""

from contextlib import closing, redirect_stderr, redirect_stdout
import importlib.util
import io
import json
from pathlib import Path
import plistlib
import signal
import sqlite3
import subprocess
import tempfile
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("native_bundle_check", ROOT / "scripts/native_bundle_check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


class NativeBundleCheckTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.bundle = self.root / "GH Ticker.app"
        mkdtemp = tempfile.mkdtemp
        for mock in (
            patch.object(check.guard.tempfile, "mkdtemp", side_effect=lambda **kw: mkdtemp(dir=self.root, **kw)),
            patch.object(check.guard, "stop_process_group"),
        ):
            mock.start()
            self.addCleanup(mock.stop)
        # No native queries, real process scanning or shared global lock in tests.
        for target, name, value in ((check.guard, "LOCK_PATH", self.root / "gui.lock"),
                                    (check.guard.sys, "platform", "darwin")):
            mock = patch.object(target, name, value)
            mock.start()
            self.addCleanup(mock.stop)
        mock = patch.object(check.guard, "ticker_processes", return_value=[])
        mock.start()
        self.addCleanup(mock.stop)

    def row(self, pid, path=None):
        return {"pid": pid, "path": str(path or self.bundle)}

    def test_exact_new_identity_only(self):
        rows = [self.row(10), self.row(11, "/Applications/GH Ticker.app"), self.row(12)]
        self.assertEqual(check.owned_pid(rows, {10}, self.bundle), 12)
        self.assertIsNone(check.owned_pid(rows[:2], {10}, self.bundle))
        # Baseline PIDs stay excluded even if their bundle URL changes.
        self.assertIsNone(check.owned_pid([self.row(11)], {11}, self.bundle))
        self.assertIsNone(check.owned_pid([self.row(12, str(self.bundle) + "/")], set(), self.bundle))

    def test_ambiguity_never_selects_a_pid(self):
        with self.assertRaisesRegex(ValueError, "Ambiguous"):
            check.owned_pid([self.row(12), self.row(13)], {10}, self.bundle)

    def test_explicit_open_environment_and_mock_only(self):
        home = self.root / "home with spaces"
        fakebin = self.root / "fake bin;not-shell"
        argv = check.open_argv(self.bundle, home, fakebin)
        self.assertEqual(argv, ["/usr/bin/open", "-n", "-W", "--env", f"HOME={home}",
                               "--env", f"PATH={fakebin}:/usr/bin:/bin:/usr/sbin:/sbin",
                               str(self.bundle), "--args", "--mock"])
        self.assertNotIn("-a", argv)
        self.assertNotIn("-b", argv)

    def test_guard_and_help_never_invoke_subprocesses(self):
        for argv, status in (([], 2), (["--help"], 0)):
            with self.subTest(argv=argv), patch.object(check.subprocess, "run") as run, \
                 patch.object(check.subprocess, "Popen") as popen, \
                 patch.object(check, "smoke") as smoke, redirect_stderr(io.StringIO()), redirect_stdout(io.StringIO()):
                with self.assertRaises(SystemExit) as error:
                    check.main(argv)
                self.assertEqual(error.exception.code, status)
                run.assert_not_called()
                popen.assert_not_called()
                smoke.assert_not_called()

    def test_non_macos_refuses_even_with_consent(self):
        with patch.object(check.platform, "system", return_value="Linux"), \
             patch.object(check.subprocess, "run") as run, \
             patch.object(check.subprocess, "Popen") as popen, redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit):
                check.main(["--allow-gui"])
            run.assert_not_called()
            popen.assert_not_called()

    def test_query_is_direct_appkit_not_appleevents(self):
        with patch.object(check.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, json.dumps([self.row(12)]))) as run:
            self.assertEqual(check.running_apps(), [self.row(12)])
        self.assertEqual(run.call_args.args[0][:3], ["/usr/bin/osascript", "-l", "JavaScript"])
        self.assertIn("ObjC.import('AppKit')", check.QUERY)
        self.assertIn("runningApplicationsWithBundleIdentifier", check.QUERY)
        self.assertNotIn("System Events", check.QUERY)
        self.assertNotIn("Application(", check.QUERY)

    def test_bundle_metadata_and_production_path_source_check(self):
        import runpy
        bundler = runpy.run_path(str(ROOT / "scripts/bundle_macos.py"))
        contents = self.bundle / "Contents"
        (contents / "MacOS").mkdir(parents=True)
        with (contents / "Info.plist").open("wb") as stream:
            plistlib.dump({"CFBundleIdentifier": check.BUNDLE_ID, "CFBundleExecutable": "gh-ticker"}, stream)
        launcher = contents / "MacOS/gh-ticker"
        launcher.write_text(bundler["LAUNCHER"])
        # Metadata layout is target_directory/bundle/GH Ticker.app.
        target = self.root / "target"
        (target / "bundle").mkdir(parents=True)
        self.bundle.rename(target / "bundle/GH Ticker.app")
        bundle = target / "bundle/GH Ticker.app"
        result = subprocess.CompletedProcess([], 0, json.dumps({"target_directory": str(target)}))
        with patch.object(check.subprocess, "run", return_value=result) as run:
            self.assertEqual(check.existing_bundle(ROOT), bundle.resolve())
            self.assertEqual(run.call_count, 1)
            self.assertNotIn("build", run.call_args.args[0])
            (bundle / "Contents/MacOS/gh-ticker").write_text('#!/bin/sh\nPATH=/usr/bin\n')
            with self.assertRaisesRegex(ValueError, "preserve inherited PATH"):
                check.existing_bundle(ROOT)

    def test_fakes_log_and_fail_closed_without_delegating(self):
        home, fakebin = check.make_fixtures(self.root)
        self.assertEqual(list(home.iterdir()), [])  # no settings override: default sound off
        self.assertEqual(home.stat().st_mode & 0o777, 0o700)
        for name in ("gh", "afplay"):
            result = subprocess.run([str(fakebin / name), "$(touch should-not-exist)"],
                                    cwd=self.root, env={"PATH": ""}, capture_output=True)
            self.assertEqual(result.returncode, 97)
            self.assertEqual((self.root / f"{name}.calls").read_text(), "called\n")
        self.assertFalse((self.root / "should-not-exist").exists())
        with self.assertRaisesRegex(ValueError, "Mock invoked"):
            check.check_no_calls(self.root)

    def archive(self, home, filename="mock-events.sqlite3", origin="mock"):
        path = home / "Library/Application Support/dev.killallgit.gh-ticker" / filename
        path.parent.mkdir(parents=True, exist_ok=True)
        with closing(sqlite3.connect(path)) as db:
            db.execute("CREATE TABLE event_receipts (origin TEXT, event_json TEXT)")
            db.execute("INSERT INTO event_receipts VALUES (?, '{}')", (origin,))
            db.commit()
        return path

    def test_archive_reads_only_temp_mock_receipts(self):
        home, _ = check.make_fixtures(self.root)
        self.assertEqual(check.archive_count(home), 0)
        path = self.archive(home)
        before = path.read_bytes()
        self.assertEqual(check.archive_count(home), 1)
        self.assertEqual(path.read_bytes(), before)
        self.archive(home, "events.sqlite3", "live")
        with self.assertRaisesRegex(ValueError, "Live archive"):
            check.archive_count(home)

    def test_live_receipts_and_missing_privacy_table_rejected(self):
        home, _ = check.make_fixtures(self.root)
        path = self.archive(home, origin="live")
        with self.assertRaisesRegex(ValueError, "Live receipts"):
            check.archive_count(home)
        with closing(sqlite3.connect(path)) as db:
            db.execute("DROP TABLE event_receipts")
            db.commit()
        with self.assertRaises(sqlite3.OperationalError):
            check.archive_count(home)

    def test_archive_symlink_cannot_escape_home(self):
        home, _ = check.make_fixtures(self.root)
        outside = self.root / "outside.sqlite3"
        outside.write_bytes(b"private sentinel")
        (home / "mock-events.sqlite3").symlink_to(outside)
        with self.assertRaisesRegex(ValueError, "escaped"):
            check.archive_count(home)
        self.assertEqual(outside.read_bytes(), b"private sentinel")

    def test_termination_never_signals_preexisting_wrong_path_or_ambiguous(self):
        for rows, baseline in (([self.row(12)], {12}),
                               ([self.row(12, "/other.app")], set()),
                               ([self.row(12), self.row(13)], set())):
            with self.subTest(rows=rows), patch.object(check, "running_apps", return_value=rows), \
                 patch.object(check.os, "kill") as kill:
                try:
                    check.stop_owned(12, baseline, self.bundle)
                except ValueError:
                    pass
                kill.assert_not_called()

    def test_term_owned_then_exit(self):
        with patch.object(check, "running_apps", side_effect=[[self.row(12)], []]), \
             patch.object(check.os, "kill") as kill:
            check.stop_owned(12, set(), self.bundle)
            kill.assert_called_once_with(12, signal.SIGTERM)

    def test_pid_reuse_blocks_kill_fallback(self):
        with patch.object(check, "running_apps", side_effect=[[self.row(12)], [self.row(12, "/other.app")]]), \
             patch.object(check.time, "monotonic", side_effect=[0, 6]), \
             patch.object(check.os, "kill") as kill:
            check.stop_owned(12, set(), self.bundle)
            kill.assert_called_once_with(12, signal.SIGTERM)

    def test_kill_fallback_rechecks_same_owned_identity(self):
        with patch.object(check, "running_apps", side_effect=[[self.row(12)], [self.row(12)], []]), \
             patch.object(check.time, "monotonic", side_effect=[0, 6, 7, 8]), \
             patch.object(check.os, "kill") as kill:
            check.stop_owned(12, set(), self.bundle)
            self.assertEqual([call.args for call in kill.call_args_list],
                             [(12, signal.SIGTERM), (12, signal.SIGKILL)])

    def test_existing_app_preflight_refuses_without_launch_or_signals(self):
        for pids, apps in (([77], []), ([], [self.row(88)])):
            with self.subTest(pids=pids, apps=apps), \
                    patch.object(check.guard, "ticker_processes", return_value=pids), \
                    patch.object(check, "running_apps", return_value=apps), \
                    patch.object(check.subprocess, "Popen") as popen, \
                    patch.object(check.os, "kill") as kill, \
                    patch.object(check, "stop_owned") as stop:
                with self.assertRaisesRegex(ValueError, "quit them manually"):
                    check.smoke(self.bundle)
                popen.assert_not_called()
                kill.assert_not_called()
                stop.assert_not_called()

    def test_overlapping_session_refuses_before_open(self):
        with patch.object(check, "running_apps", return_value=[]), \
                patch.object(check.subprocess, "Popen") as popen, \
                patch.object(check.os, "kill") as kill:
            with check.guard.gui_session(apps_query=check.running_apps):
                with self.assertRaisesRegex(ValueError, "Another GUI check"):
                    check.smoke(self.bundle)
            popen.assert_not_called()
            kill.assert_not_called()

    def test_failed_open_creation_never_claims_any_pid(self):
        with patch.object(check, "running_apps", return_value=[]) as query, \
             patch.object(check.subprocess, "Popen", side_effect=OSError("cannot open")), \
             patch.object(check, "stop_owned") as stop:
            with self.assertRaises(OSError):
                check.smoke(self.bundle)
            self.assertEqual(query.call_count, 1)
            stop.assert_not_called()

    def test_failure_cleans_only_unambiguous_new_pid_and_own_launcher(self):
        with patch.object(check, "running_apps", side_effect=[[], [self.row(12)], [self.row(12)], []]), \
             patch.object(check.subprocess, "Popen") as popen, \
             patch.object(check, "archive_count", side_effect=ValueError("fixture failure")), \
             patch.object(check, "stop_owned") as stop:
            popen.return_value.poll.return_value = None
            with self.assertRaisesRegex(ValueError, "fixture failure"):
                check.smoke(self.bundle)
            stop.assert_called_once_with(12, set(), self.bundle)
            check.guard.stop_process_group.assert_called_once_with(popen.return_value, grace=5.0)

    def test_native_normal_error_timeout_and_interrupt_cleanup_modes(self):
        for mode in ("normal", "error", "timeout", "interrupt"):
            with self.subTest(mode=mode):
                check.guard.stop_process_group.reset_mock(side_effect=True)
                roots = []

                def launcher_stopped(*args, **kwargs):
                    roots.extend(self.root.glob("gh-ticker-native-*"))
                    self.assertTrue((roots[-1] / "home").is_dir())

                check.guard.stop_process_group.side_effect = launcher_stopped
                outcome = {"normal": 1, "error": ValueError("fixture error"),
                           "timeout": 0, "interrupt": KeyboardInterrupt()}[mode]
                # Timeout completes the first iteration, then expires the startup deadline.
                clock = [0, 1, 31, 32] if mode == "timeout" else range(20)
                output = io.StringIO()
                with patch.object(check, "running_apps", side_effect=[[self.row(12)], [self.row(12)], []]), \
                        patch.object(check.subprocess, "Popen") as popen, \
                        patch.object(check, "archive_count", side_effect=[outcome]), \
                        patch.object(check, "stop_owned") as stop, \
                        patch.object(check.time, "monotonic", side_effect=clock), \
                        patch.object(check.time, "sleep"), redirect_stdout(output):
                    popen.return_value.poll.return_value = None
                    if mode == "normal":
                        check._smoke(self.bundle, set())
                    else:
                        expected = KeyboardInterrupt if mode == "interrupt" else ValueError
                        with self.assertRaises(expected):
                            check._smoke(self.bundle, set())
                    stop.assert_called_once_with(12, set(), self.bundle)
                self.assertEqual("PASS" in output.getvalue(), mode == "normal")
                self.assertFalse(roots[-1].exists())

    def test_main_reports_cleanup_failure_without_success(self):
        output, errors = io.StringIO(), io.StringIO()
        with patch.object(check.platform, "system", return_value="Darwin"), \
                patch.object(check, "existing_bundle", return_value=self.bundle), \
                patch.object(check, "smoke", side_effect=check.guard.GuiCleanupError("cleanup unconfirmed; preserved HOME")), \
                redirect_stdout(output), redirect_stderr(errors):
            self.assertEqual(check.main(["--allow-gui"]), 1)
        self.assertNotIn("PASS", output.getvalue())
        self.assertIn("cleanup unconfirmed; preserved HOME", errors.getvalue())

    def test_interrupt_before_registration_reconciles_after_launcher_stop(self):
        events = []
        roots = []
        responses = iter([[], KeyboardInterrupt(), [], [self.row(12)], [self.row(12)], [], []])

        def query():
            response = next(responses)
            if isinstance(response, BaseException):
                raise response
            if response and len(events) == 0:
                self.fail("late PID queried before launcher stopped")
            return response

        def stopped(*args, **kwargs):
            roots.extend(self.root.glob("gh-ticker-native-*"))
            self.assertTrue((roots[0] / "home").is_dir())
            events.append("launcher stopped")

        def kill(pid, sig):
            self.assertTrue((roots[0] / "home").is_dir())
            self.assertEqual((pid, sig), (12, signal.SIGTERM))
            events.append("app terminated")

        check.guard.stop_process_group.side_effect = stopped
        with patch.object(check, "running_apps", side_effect=query), \
                patch.object(check.subprocess, "Popen"), \
                patch.object(check.os, "kill", side_effect=kill), \
                patch.object(check.time, "sleep"):
            with self.assertRaises(KeyboardInterrupt):
                check.smoke(self.bundle)
        self.assertEqual(events, ["launcher stopped", "app terminated"])
        self.assertFalse(roots[0].exists())

    def test_unconfirmed_launch_preserves_home_and_reports_no_success(self):
        for failure in ("absent", "ambiguous", "query", "interrupt", "launcher"):
            with self.subTest(failure=failure):
                check.guard.stop_process_group.reset_mock(side_effect=True)
                cleanup = {
                    "absent": [self.row(10), self.row(99, "/unrelated.app")],
                    "ambiguous": [self.row(12), self.row(13)],
                    "query": OSError("identity query failed"),
                    "interrupt": KeyboardInterrupt(),
                    "launcher": [],
                }[failure]
                calls = 0

                def query():
                    nonlocal calls
                    calls += 1
                    if calls == 1:
                        raise KeyboardInterrupt()
                    if isinstance(cleanup, BaseException):
                        raise cleanup
                    return cleanup

                if failure == "launcher":
                    check.guard.stop_process_group.side_effect = KeyboardInterrupt()
                clock = iter(range(100))
                output = io.StringIO()
                with patch.object(check, "running_apps", side_effect=query), \
                        patch.object(check.subprocess, "Popen"), \
                        patch.object(check.os, "kill") as kill, \
                        patch.object(check.time, "monotonic", side_effect=lambda: next(clock)), \
                        patch.object(check.time, "sleep"), redirect_stdout(output):
                    with self.assertRaisesRegex(check.guard.GuiCleanupError, "Preserved workspace.*fresh operator approval"):
                        check._smoke(self.bundle, {10})
                    kill.assert_not_called()
                self.assertNotIn("PASS", output.getvalue())
                self.assertTrue(list(self.root.glob("gh-ticker-native-*/home")))

    def test_indeterminate_popen_interrupt_preserves_workspace(self):
        with patch.object(check.subprocess, "Popen", side_effect=KeyboardInterrupt()), \
                patch.object(check, "running_apps", return_value=[]), \
                patch.object(check.time, "monotonic", side_effect=range(20)), \
                patch.object(check.time, "sleep"):
            with self.assertRaisesRegex(check.guard.GuiCleanupError, "future launch cannot be ruled out"):
                check._smoke(self.bundle, set())
        self.assertTrue(list(self.root.glob("gh-ticker-native-*/home")))

    def test_ambiguous_startup_never_kills_user_app(self):
        rows = [self.row(12), self.row(13)]
        with patch.object(check, "running_apps", side_effect=[[], rows, rows]), \
             patch.object(check.subprocess, "Popen") as popen, \
             patch.object(check, "stop_owned") as stop:
            with self.assertRaisesRegex(check.guard.GuiCleanupError, "Ambiguous.*Preserved workspace"):
                check.smoke(self.bundle)
            stop.assert_not_called()
            check.guard.stop_process_group.assert_called_once_with(popen.return_value, grace=5.0)
            self.assertEqual(len(list(self.root.glob("gh-ticker-native-*/home"))), 1)


if __name__ == "__main__":
    unittest.main()

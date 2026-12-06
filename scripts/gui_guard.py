"""Shared opt-in harness exclusion and owned-process cleanup (stdlib only).

This is not an application singleton. The persistent lock inode must not be
unlinked: waiters and later checks must always lock the same file.
"""

from contextlib import contextmanager
import fcntl
import json
import os
from pathlib import Path
import signal
import shutil
import tempfile
import stat
import subprocess
import sys
import time

BUNDLE_ID = "dev.killallgit.gh-ticker"
LOCK_PATH = Path(f"/tmp/gh-ticker-gui-check-{os.getuid()}.lock")
QUERY = r"""
ObjC.import('AppKit');
const apps = $.NSRunningApplication.runningApplicationsWithBundleIdentifier('%s');
const rows = [];
for (let i = 0; i < apps.count; i++) {
    const app = apps.objectAtIndex(i);
    rows.push({pid: Number(app.processIdentifier), path: ObjC.unwrap(app.bundleURL.path)});
}
JSON.stringify(rows);
""" % BUNDLE_ID


def running_apps():
    result = subprocess.run(
        ["/usr/bin/osascript", "-l", "JavaScript", "-e", QUERY],
        check=True, capture_output=True, text=True, timeout=5,
    )
    rows = json.loads(result.stdout)
    if not isinstance(rows, list) or any(
        not isinstance(row, dict) or type(row.get("pid")) is not int
        or row["pid"] <= 1 or not isinstance(row.get("path"), str)
        for row in rows
    ):
        raise ValueError("Invalid running-application identity response; inspect osascript output")
    return rows


def ticker_processes():
    """Read PID and executable name only, never arguments or environments."""
    result = subprocess.run(
        ["/bin/ps", "-A", "-o", "pid=", "-o", "comm="],
        check=True, capture_output=True, text=True, timeout=5,
    )
    matches = []
    for line in result.stdout.splitlines():
        fields = line.strip().split(None, 1)
        if len(fields) != 2 or not fields[0].isdigit():
            raise ValueError("Cannot parse process identities; inspect ps PID/comm output before retrying")
        if Path(fields[1]).name in {"gh-ticker", "gh-ticker-bin", "visual_check"}:
            matches.append(int(fields[0]))
    return matches


@contextmanager
def gui_session(*, lock_path=None, apps_query=None):
    """Refuse overlap/pre-existing apps before launching; hold through cleanup."""
    path = LOCK_PATH if lock_path is None else Path(lock_path)
    fd = os.open(path, os.O_CREAT | os.O_RDWR | os.O_NOFOLLOW | os.O_CLOEXEC, 0o600)
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_nlink != 1:
            raise ValueError(f"Unsafe GUI lock at {path}; inspect its ownership/type before retrying")
        os.fchmod(fd, 0o600)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError as error:
            raise ValueError("Another GUI check is active; wait for it to finish and retry (no app was launched)") from error
        pids = set(ticker_processes())
        apps = (apps_query or running_apps)() if sys.platform == "darwin" else []
        pids.update(row["pid"] for row in apps)
        if pids:
            raise ValueError(f"Existing ticker/test app PIDs {sorted(pids)}; quit them manually and retry (nothing was signalled)")
        yield apps
    finally:
        os.close(fd)


class GuiCleanupError(ValueError):
    """Cleanup is unconfirmed: resources must remain available for inspection."""


RETRY_INSTRUCTION = (
    "Cleanup unconfirmed; keep GUI paused. Inspect owned PIDs and preserved paths manually; "
    "obtain fresh operator approval before any retry (the guard is released, not a cleanup proof)."
)


@contextmanager
def workspace(prefix):
    """Do not remove resources beneath an app whose cleanup is unconfirmed."""
    directory = tempfile.mkdtemp(prefix=prefix)
    try:
        yield directory
    except GuiCleanupError as error:
        raise GuiCleanupError(f"{error} Preserved workspace: {directory}. {RETRY_INSTRUCTION}") from error
    # Ordinary body failures still need removal, but never GuiCleanupError.
    except BaseException:
        try:
            shutil.rmtree(directory)
        except (Exception, KeyboardInterrupt) as error:
            raise GuiCleanupError(f"Workspace removal failed: {directory}. {RETRY_INSTRUCTION}") from error
        raise
    else:
        try:
            shutil.rmtree(directory)
        except (Exception, KeyboardInterrupt) as error:
            raise GuiCleanupError(f"Workspace removal failed: {directory}. {RETRY_INSTRUCTION}") from error


def live_group_members(pgid):
    """Read only PID/PGID/state. Zombies cannot use the bundle or HOME."""
    result = subprocess.run(
        ["/bin/ps", "-A", "-o", "pid=", "-o", "pgid=", "-o", "stat="],
        check=True, capture_output=True, text=True, timeout=5,
    )
    live = []
    for line in result.stdout.splitlines():
        fields = line.split()
        if len(fields) != 3 or not all(value.isdigit() for value in fields[:2]):
            raise ValueError("Cannot parse PID/PGID/state; inspect process identities manually")
        pid, group = map(int, fields[:2])
        if group == pgid and not fields[2].startswith("Z"):
            live.append(pid)
    return live


def stop_process_group(process, grace=2.0):
    """Stop only this caller's start_new_session Popen PGID; prove no live members."""
    try:
        _stop_process_group(process, grace)
    except (Exception, KeyboardInterrupt) as error:
        raise GuiCleanupError(f"Owned process group {process.pid} cleanup failed: {error}. {RETRY_INSTRUCTION}") from error


def _stop_process_group(process, grace):
    """Only for a Popen created with start_new_session=True by this caller.

    Always signal the owned group, even after its leader exits successfully:
    descendants can outlive it. Never discover signal targets by process name.
    """
    if process.pid <= 1 or process.pid == os.getpgrp():
        raise ValueError("Unsafe owned process group; inspect harness session creation before retrying")

    def send(sig):
        try:
            os.killpg(process.pid, sig)
            return True
        except ProcessLookupError:
            return False

    process.poll()  # Darwin may reject signalling an unreaped dead leader
    send(signal.SIGTERM)
    for phase in (signal.SIGTERM, signal.SIGKILL):
        if phase == signal.SIGKILL:
            send(phase)
        deadline = time.monotonic() + grace
        while True:
            process.poll()  # reap our leader, but never confuse it with the group
            members = live_group_members(process.pid)
            if not members:
                process.wait(timeout=grace)
                return
            if time.monotonic() >= deadline:
                break
            time.sleep(0.05)
    raise ValueError(f"Live owned group members after KILL: {members}; inspect these PIDs manually")

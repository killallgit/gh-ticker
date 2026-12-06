#!/usr/bin/env python3
"""Opt-in LaunchServices --mock smoke; never builds, installs, or uses AppleEvents."""

import argparse
from contextlib import closing
import json
import importlib.util
import os
from pathlib import Path
import platform
import plistlib
import shlex
import signal
import sqlite3
import subprocess
import sys
import time


# Resolve only our repository sibling, including importlib-spec test loads.
_guard_spec = importlib.util.spec_from_file_location(
    "_native_gui_guard", Path(__file__).resolve().with_name("gui_guard.py"))
guard = importlib.util.module_from_spec(_guard_spec)
_guard_spec.loader.exec_module(guard)
BUNDLE_ID = guard.BUNDLE_ID
QUERY = guard.QUERY
running_apps = guard.running_apps
SYSTEM_PATH = "/usr/bin:/bin:/usr/sbin:/sbin"


def owned_pid(rows, baseline, bundle):
    """Only one NEW PID with the exact bundle URL path can be ours."""
    matches = [row["pid"] for row in rows
               if row["pid"] not in baseline and row["path"] == str(bundle)]
    if len(matches) > 1:
        raise ValueError("Ambiguous new bundle PIDs; close test instances manually and retry")
    return matches[0] if matches else None


def open_argv(bundle, home, fakebin):
    return ["/usr/bin/open", "-n", "-W", "--env", f"HOME={home}",
            "--env", f"PATH={fakebin}:{SYSTEM_PATH}", str(bundle), "--args", "--mock"]


def existing_bundle(root):
    result = subprocess.run(
        ["cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"],
        cwd=root, check=True, capture_output=True, text=True, timeout=30,
    )
    bundle = (Path(json.loads(result.stdout)["target_directory"]) / "bundle" / "GH Ticker.app").resolve()
    if not bundle.is_dir():
        raise ValueError("Bundle missing; run the existing bundle build task separately, then retry")
    with (bundle / "Contents/Info.plist").open("rb") as stream:
        info = plistlib.load(stream)
    if info.get("CFBundleIdentifier") != BUNDLE_ID or info.get("CFBundleExecutable") != "gh-ticker":
        raise ValueError("Unexpected bundle identity; rebuild using the existing bundle task")
    # Source-check the production launcher; do not execute a replacement launcher.
    launcher = (bundle / "Contents/MacOS/gh-ticker").read_text()
    expected = (root / "scripts/bundle_macos.py").read_text()
    if (f"LAUNCHER = '''{launcher}'''" not in expected
            or 'PATH="${PATH:-/usr/bin:/bin:/usr/sbin:/sbin}:/opt/homebrew/bin:/usr/local/bin"' not in launcher
            or 'exec "${0%/*}/gh-ticker-bin" "$@"' not in launcher):
        raise ValueError("Launcher must preserve inherited PATH and append Homebrew; rebuild the bundle")
    return bundle


def make_fixtures(root):
    home, fakebin = root / "home", root / "fakebin"
    home.mkdir(mode=0o700)
    fakebin.mkdir(mode=0o700)
    # Never delegate to real gh/afplay, even for unexpected arguments.
    for name in ("gh", "afplay"):
        log = root / f"{name}.calls"
        shim = fakebin / name
        shim.write_text(f"#!/bin/sh\nprintf 'called\\n' >> {shlex.quote(str(log))}\nexit 97\n")
        shim.chmod(0o700)
    return home, fakebin


def check_no_calls(root):
    if any((root / f"{name}.calls").exists() for name in ("gh", "afplay")):
        raise ValueError("Mock invoked gh or audio; inspect mock/default-sound behavior before retrying")


def archive_count(home):
    """Read only the isolated mock archive; never inspect the user's profile."""
    paths = list(home.rglob("mock-events.sqlite3"))
    if len(paths) > 1:
        raise ValueError("Multiple mock archives; inspect isolated profile selection before retrying")
    if list(home.rglob("events.sqlite3")):
        raise ValueError("Live archive created in mock mode; fix mock profile selection before retrying")
    if not paths:
        return 0
    path = paths[0]
    if not path.resolve().is_relative_to(home.resolve()) or path.is_symlink():
        raise ValueError("Mock archive escaped temporary HOME; fix profile isolation before retrying")
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True, timeout=0.25)) as db:
        count, live = db.execute(
            "SELECT COUNT(*), COALESCE(SUM(origin = 'live'), 0) FROM event_receipts"
        ).fetchone()
    if live:
        raise ValueError("Live receipts found; fix mock isolation before retrying")
    return count


def stop_owned(pid, baseline, bundle):
    """Re-query exact identity before EVERY signal, including the kill fallback."""
    try:
        _stop_owned(pid, baseline, bundle)
    except (Exception, KeyboardInterrupt) as error:
        raise guard.GuiCleanupError(f"Owned app PID {pid} cleanup failed: {error}. {guard.RETRY_INSTRUCTION}") from error


def _stop_owned(pid, baseline, bundle):
    for sig in (signal.SIGTERM, signal.SIGKILL):
        if owned_pid(running_apps(), baseline, bundle) != pid:
            return
        try:
            os.kill(pid, sig)
        except ProcessLookupError:
            return
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            if owned_pid(running_apps(), baseline, bundle) != pid:
                return
            time.sleep(0.1)
    raise ValueError("Owned test app did not exit; inspect its PID manually before retrying")


def cleanup_launch(launcher, pid, baseline, bundle, registration_grace=5.0):
    """Stop open first, then reconcile LS identity, including late registration.

    No identity observed is NOT evidence that an accepted/indeterminate LS
    request cannot launch later. At the deadline retain resources and fail.
    """
    try:
        if launcher is not None:
            guard.stop_process_group(launcher, grace=5.0)
        deadline = time.monotonic() + registration_grace
        observed = pid is not None
        while True:
            found = owned_pid(running_apps(), baseline, bundle)
            if found is not None:
                stop_owned(found, baseline, bundle)
                observed = True
                # Require a fresh identity query after termination, not just
                # the return of the launcher or the signalling routine.
                if owned_pid(running_apps(), baseline, bundle) is not None:
                    raise ValueError("New exact-bundle app still registered after cleanup")
                if launcher is None:
                    raise ValueError("Interrupted process creation left launcher identity unknown; inspect manually")
                return
            if observed:
                return  # an observed owned app has disappeared after open stopped
            if time.monotonic() >= deadline:
                raise ValueError("LaunchServices launch accepted/indeterminate but no owned identity observed; future launch cannot be ruled out")
            time.sleep(0.1)
    except (Exception, KeyboardInterrupt) as error:
        raise guard.GuiCleanupError(f"LaunchServices cleanup unconfirmed: {error}. {guard.RETRY_INSTRUCTION}") from error


def smoke(bundle):
    with guard.gui_session(apps_query=running_apps) as apps:
        _smoke(bundle, {row["pid"] for row in apps})


def _smoke(bundle, baseline):
    with guard.workspace(prefix="gh-ticker-native-") as directory:
        root = Path(directory)
        home, fakebin = make_fixtures(root)
        launcher = None
        pid = None
        launch_attempted = False
        try:
            launch_attempted = True
            try:
                launcher = subprocess.Popen(open_argv(bundle, home, fakebin),
                                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                            start_new_session=True)
            except OSError:
                launch_attempted = False  # Popen reports a definitive exec failure
                raise
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                found = owned_pid(running_apps(), baseline, bundle)
                if pid is not None and found != pid:
                    raise ValueError("Owned app disappeared or changed; inspect bundle startup before retrying")
                pid = found
                check_no_calls(root)
                if pid is not None and archive_count(home) > 0:
                    break
                if launcher.poll() is not None:
                    raise ValueError("open/app exited before proof; rebuild the bundle and inspect startup")
                time.sleep(0.2)
            else:
                raise ValueError("Timed out awaiting identity and mock receipts; rebuild and inspect startup")
        finally:
            if launch_attempted:
                cleanup_launch(launcher, pid, baseline, bundle)
        check_no_calls(root)
    print("PASS LaunchServices --mock: exact bundle identity, isolated HOME archive receipts, no live calls, zero audio (default off)")


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__,
        epilog="Build separately first. Example: python3 scripts/native_bundle_check.py --allow-gui",
    )
    parser.add_argument("--allow-gui", action="store_true", help="allow launching the existing macOS bundle in a disposable HOME")
    args = parser.parse_args(argv)
    if not args.allow_gui:
        parser.error("GUI launch disabled; read this script, then pass --allow-gui to opt in")
    if platform.system() != "Darwin":
        parser.error("macOS only; run on macOS with the existing bundle built")
    try:
        smoke(existing_bundle(Path(__file__).resolve().parents[1]))
    except (OSError, ValueError, sqlite3.Error, subprocess.SubprocessError) as error:
        print(f"FAIL: {error}. Check the existing bundle and isolated smoke setup before retrying.", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Opt-in macOS GUI/restart check using only public, temporary fixtures."""

import argparse
from collections import Counter
from datetime import datetime, timezone
import json
import math
import os
from pathlib import Path
import shlex
import signal
import sqlite3
import struct
import subprocess
import sys
import tempfile
import time
import wave


# The same file supplies both PATH shims, so no external Python packages are needed.
def helper(kind):
    root = Path(os.environ["GH_TICKER_E2E_ROOT"])
    if kind == "afplay":
        with (root / "audio.jsonl").open("a") as log:
            log.write(json.dumps({"timestamp": time.time(),
                                  "args": sys.argv[2:]}) + "\n")
        if os.environ["GH_TICKER_E2E_AUDIO"] == "1":
            os.execv("/usr/bin/afplay", ["/usr/bin/afplay", *sys.argv[2:]])
        return 0

    args = sys.argv[2:]
    endpoint = args[-1] if args else ""
    path = endpoint.split("?", 1)[0]
    conditional = any(arg.lower().startswith("if-none-match:") for arg in args)
    status = 200
    if path == "/user":
        body = {"id": 101, "login": "sample-alex"}
    elif path == "/user/repos":
        body = [{"id": 201, "full_name": "sample-org/widget-api"},
                {"id": 202, "full_name": "sample-org/legally-blocked-demo"}]
    elif path == "/repos/sample-org/widget-api/events":
        status = 304 if conditional else 200
        body = None if conditional else json.loads((root / "events.json").read_text())
    elif path == "/repos/sample-org/legally-blocked-demo/events":
        status, body = 451, {"message": "Public E2E legal restriction fixture"}
    else:
        status, body = 500, {"message": "Unexpected fixture endpoint"}
    budget = os.environ.get("GH_TICKER_UI_BUDGET")
    headers = "X-RateLimit-Remaining: 4999\r\n"
    if budget:
        require(path == "/user", "Budget fixture must not dispatch beyond account check")
        headers = "X-RateLimit-Remaining: 0\r\n"
        if budget == "known":
            headers += f"X-RateLimit-Reset: {int(time.time()) + 300}\r\n"
        else:
            status, body = 429, {"message": "Budget reset timing unknown"}
    with (root / "requests.jsonl").open("a") as log:
        log.write(json.dumps({"timestamp": time.time(), "monotonic": time.monotonic(),
                              "endpoint": endpoint, "status": status,
                              "conditional": conditional}) + "\n")
    print(f"HTTP/2 {status}\r\nETag: e2e-events\r\nX-Poll-Interval: 1\r\n"
          f"{headers}\r\n", end="")
    if body is not None:
        print(json.dumps(body))
    return 1 if status >= 400 else 0


def records(path):
    return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def check_requests(requests):
    paths = Counter(row["endpoint"].split("?", 1)[0] for row in requests)
    normal = [row for row in requests
              if row["endpoint"].split("?", 1)[0] == "/repos/sample-org/widget-api/events"]
    blocked = [row for row in requests
               if row["endpoint"].split("?", 1)[0] == "/repos/sample-org/legally-blocked-demo/events"]
    require(paths["/user"] == 2, f"Expected two account requests: {paths}")
    require(paths["/user/repos"] == 2, f"Expected two repository discoveries: {paths}")
    require(len(blocked) == 2 and all(row["status"] == 451 for row in blocked),
            f"Expected initial + manual 451 only: {blocked}")
    require(sum(row["status"] == 200 and not row["conditional"] for row in normal) == 1,
            f"Expected one unconditional event 200: {normal}")
    require(sum(row["status"] == 304 and row["conditional"] for row in normal) >= 1,
            f"Missing conditional 304: {normal}")
    require(all(row["status"] in (200, 304) for row in normal), "Unexpected event status")
    require(set(paths) == {"/user", "/user/repos", "/repos/sample-org/widget-api/events",
                           "/repos/sample-org/legally-blocked-demo/events"},
            f"Unexpected requests: {paths}")
    gaps = [right["monotonic"] - left["monotonic"]
            for left, right in zip(requests, requests[1:])]
    require(gaps and min(gaps) >= 0.95, f"Dispatch gap below 0.95s: {gaps}")
    require(len(requests) <= 10, f"Too many requests: {len(requests)}")
    return f"requests={len(requests)}, 200=1, 304={sum(r['status'] == 304 for r in normal)}, 451=2, min-gap={min(gaps):.2f}s"


def run_gui(repo, env, number):
    log = Path(f"/tmp/gh-ticker-e2e-run{number}.log")
    command = ["cargo", "run", "--locked", "--offline", "--example", "visual_check",
               "--", "--allow-gui"]
    # Kill the whole group on timeout, not just cargo while its GUI child stays open.
    with log.open("w") as output:
        process = subprocess.Popen(command, cwd=repo, env=env, stdout=output,
                                   stderr=subprocess.STDOUT, start_new_session=True)
        try:
            result = process.wait(timeout=120)
        except BaseException:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.wait()
            raise
    text = log.read_text(errors="replace")
    require(result == 0, f"Run {number} exited {result}; see {log}\n{text[-6000:]}")
    if env.get("GH_TICKER_UI_BUDGET"):
        scenario = env["GH_TICKER_UI_BUDGET"]
        for suffix in ("", "-later", "-bar"):
            require(f"Captured budget-{scenario}{suffix}:" in text,
                    f"Missing budget capture; see {log}")
    elif number < 3:
        require(text.count("Captured ") == 20,
                f"Run {number}: expected 20 captures; see {log}")
        for capture in ("debug", "settings-after-debug-close", "debug-conditional-and-451"):
            require(f"Captured {capture}:" in text, f"Missing {capture}; see {log}")
    else:
        require("Captured geometry:" in text, f"Missing short geometry capture; see {log}")
    return log


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--allow-gui", action="store_true", help="Allow native windows and screenshots")
    parser.add_argument("--allow-audio", action="store_true", help="Play the quiet generated WAV (otherwise mocked)")
    args = parser.parse_args()
    if not args.allow_gui:
        parser.error("GUI checks require explicit --allow-gui approval")
    if sys.platform != "darwin":
        parser.error("This harness requires macOS")
    repo = Path(__file__).resolve().parent.parent
    summaries = []
    with tempfile.TemporaryDirectory(prefix="gh-ticker-e2e-") as directory:
        root = Path(directory).resolve()
        bin_dir = root / "bin"
        bin_dir.mkdir()
        for name in ("gh", "afplay"):
            shim = bin_dir / name
            shim.write_text(f"#!/bin/sh\nexec {shlex.quote(sys.executable)} "
                            f"{shlex.quote(str(Path(__file__).resolve()))} --fixture-{name} \"$@\"\n")
            shim.chmod(0o700)
        now = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        events = []
        for fixture, event_id in (("push", "e2e-push"), ("pull-request", "e2e-pr-synchronize")):
            event = json.loads((repo / f"fixtures/sources/github/events/{fixture}.json").read_text())
            event.update(id=event_id, created_at=now, public=True)
            event["actor"].update(id=101, login="sample-alex")
            event["repo"].update(id=201, name="sample-org/widget-api")
            if fixture == "pull-request":
                event["payload"]["action"] = "synchronize"
                event["payload"]["pull_request"]["title"] = "Public E2E test"
            events.append(event)
        (root / "events.json").write_text(json.dumps(events))
        sound = root / "quiet.wav"
        with wave.open(str(sound), "wb") as output:
            output.setparams((1, 2, 44100, 0, "NONE", "not compressed"))
            output.writeframes(b"".join(struct.pack("<h", round(128 * math.sin(2 * math.pi * 440 * i / 44100)))
                                        for i in range(4410)))
        env = os.environ.copy()
        env.pop("GH_TICKER_UI_SHORT", None)
        env.pop("GH_TICKER_UI_BUDGET", None)
        env.update(PATH=str(bin_dir) + os.pathsep + env.get("PATH", ""),
                   GH_TICKER_UI_LIVE_FIXTURES="1", GH_TICKER_UI_ARCHIVE=str(root / "events.sqlite3"),
                   GH_TICKER_UI_SOUND=str(sound), GH_TICKER_E2E_ROOT=str(root),
                   GH_TICKER_E2E_AUDIO="1" if args.allow_audio else "0")
        request_log = root / "requests.jsonl"
        audio_log = root / "audio.jsonl"
        for number in (1, 2):
            before = len(records(request_log))
            run_gui(repo, env, number)
            summaries.append(f"run {number}: {check_requests(records(request_log)[before:])}")
            audio = records(audio_log)
            require(len(audio) == 1 and audio[0]["args"] == [str(sound)],
                    f"Expected one sound invocation across restart, got {audio}")
        database = root / "events.sqlite3"
        with sqlite3.connect(database.as_uri() + "?mode=ro", uri=True) as connection:
            rows = connection.execute("SELECT event_json FROM event_receipts").fetchall()
        ids = {json.loads(row[0])["id"] for row in rows}
        require(len(rows) == 4 and ids == {"e2e-push", "e2e-pr-synchronize"},
                f"Expected four raw receipts / two unique IDs: {len(rows)}, {ids}")
        env.pop("GH_TICKER_UI_SOUND")
        env["GH_TICKER_UI_SHORT"] = "1"
        run_gui(repo, env, 3)
        require(len(records(audio_log)) == 1, "Short run unexpectedly played sound")
        env.pop("GH_TICKER_UI_SHORT")
        for number, scenario in ((4, "known"), (5, "unknown")):
            env["GH_TICKER_UI_BUDGET"] = scenario
            before = len(records(request_log))
            run_gui(repo, env, number)
            requests = records(request_log)[before:]
            require(len(requests) == 1 and requests[0]["endpoint"] == "/user",
                    f"Budget wait dispatched extra requests: {requests}")
            summaries.append(f"budget {scenario}: one request, expanded + collapsed captures")
    print("PASS: " + "; ".join(summaries))
    print("Archive: 4 receipts / 2 unique IDs; sound: 1 across restart; short ticker: <400px.")
    print("Logs: /tmp/gh-ticker-e2e-run{1,2,3,4,5}.log; public captures: /tmp/gh-ticker-visual")
    print("Temporary fixtures, request/audio logs, WAV and database removed.")


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] in ("--fixture-gh", "--fixture-afplay"):
        sys.exit(helper(sys.argv[1].removeprefix("--fixture-")))
    try:
        main()
    except (AssertionError, OSError, subprocess.TimeoutExpired) as error:
        print(f"FAIL: {error}\nGUI output: /tmp/gh-ticker-e2e-run{{1,2,3,4,5}}.log", file=sys.stderr)
        sys.exit(1)

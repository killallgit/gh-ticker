#!/usr/bin/env python3
"""Opt-in macOS GUI/restart check using only public, temporary fixtures."""

import argparse
from collections import Counter
from contextlib import closing, contextmanager
from datetime import datetime, timedelta, timezone
import json
import importlib.util
import math
import os
import plistlib
import re
import shutil
from pathlib import Path
import shlex
import sqlite3
import struct
import subprocess
import sys
import time
import wave
from urllib.parse import parse_qs, urlsplit


# Pin the sibling helper: CLI cwd and importlib-based tests need not put
# scripts/ on sys.path, and an unrelated installed gui_guard must never win.
_guard_spec = importlib.util.spec_from_file_location(
    "_e2e_gui_guard", Path(__file__).resolve().with_name("gui_guard.py"))
guard = importlib.util.module_from_spec(_guard_spec)
_guard_spec.loader.exec_module(guard)

RESOURCE_FAMILIES = ("branches", "pulls", "issues", "issues/comments",
                     "pulls/comments", "actions/runs", "releases")


def resource_endpoint(repository, family):
    extra = ("&state=all&sort=updated&direction=desc" if family in ("pulls", "issues")
             else "&sort=updated&direction=desc" if family.endswith("/comments") else "")
    return f"/repositories/{repository}/{family}?per_page=100&page=1{extra}"


def fixture_response(root, args, mode):
    """State is the dispatch log, deliberately shared across normal restarts only."""
    endpoint = args[-1] if args else ""
    url = urlsplit(endpoint)
    path = url.path
    incoming = next((arg.split(":", 1)[1].strip() for arg in args
                     if arg.lower().startswith("if-none-match:")), None)
    etag = f'"e2e-{mode}-{path}-page1-v1"'
    if path == "/user":
        return 200, {"id": 101, "login": "sample-alex"}, etag
    if path == "/user/repos":
        other = "other" if mode == "burst" else "legally-blocked-demo"
        return 200, [{"id": 201, "full_name": "sample-org/widget-api"},
                     {"id": 202, "full_name": f"sample-org/{other}"}], etag
    resource = re.fullmatch(r"/repositories/(201|202)/(.+)", path)
    if resource and resource[2] in RESOURCE_FAMILIES:
        repository, family = int(resource[1]), resource[2]
        expected = resource_endpoint(repository, family)
        if parse_qs(url.query) != parse_qs(urlsplit(expected).query):
            return 500, {"message": "Unexpected resource query; use the native page-one endpoint"}, etag
        if repository == 202 and mode != "burst":
            return 451, {"message": "Public E2E legal restriction fixture"}, etag
        body = {"total_count": 0, "workflow_runs": []} if family == "actions/runs" else []
        if family == "branches":
            previous = sum(row.get("mode") == mode
                           and row["endpoint"].split("?", 1)[0] == path
                           for row in records(root / "requests.jsonl"))
            version = 1 if previous == 0 else 2
            etag = f'"e2e-{mode}-{path}-page1-v{version}"'
            indices = range(repository - 201, 6, 2) if mode == "burst" else [0]
            body = [{"name": f"fixture-{index}", "commit": {"sha": ("a" if version == 1 else "b") * 40}}
                    for index in indices]
        return (304, None, etag) if incoming == etag else (200, body, etag)
    if path == "/repos/sample-org/legally-blocked-demo/events":
        return 451, {"message": "Public E2E legal restriction fixture"}, etag
    filename = {"/repos/sample-org/widget-api/events": "events.json"}
    if mode == "burst":
        filename["/repos/sample-org/other/events"] = "events-other.json"
    if path in filename and parse_qs(url.query) == {"per_page": ["100"], "page": ["1"]}:
        return ((304, None, etag) if incoming == etag else
                (200, json.loads((root / filename[path]).read_text()), etag))
    return 500, {"message": "Unexpected fixture endpoint; use numeric native resource routes"}, etag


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
    mode = "burst" if os.environ.get("GH_TICKER_UI_BURST") else "normal"
    status, body, etag = fixture_response(root, args, mode)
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
                              "conditional": conditional, "etag": etag, "mode": mode}) + "\n")
    print(f"HTTP/2 {status}\r\nETag: {etag}\r\nX-Poll-Interval: 1\r\n"
          f"{headers}\r\n", end="")
    if body is not None:
        print(json.dumps(body))
    return 1 if status >= 400 else 0


def records(path):
    return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def check_pacing(requests, rebaseline_blocked=False):
    gaps = [right["monotonic"] - left["monotonic"]
            for left, right in zip(requests, requests[1:])]
    require(gaps and min(gaps) >= 1.0, f"Dispatch gap below 1s: {gaps}")
    previous = {}
    for row in requests:
        path = row["endpoint"].split("?", 1)[0]
        if not path.startswith("/repositories/"):
            continue
        if path in previous:
            prior = previous[path]
            # Only an explicit Refresh may retry a suspended repository early.
            refreshed = rebaseline_blocked and row["status"] == prior["status"] == 451 and any(
                item["endpoint"] == "/user" and prior["monotonic"] < item["monotonic"] < row["monotonic"]
                for item in requests)
            require(refreshed or row["monotonic"] - prior["monotonic"] >= 15.0,
                    f"Resource cycle below 15s: {prior}, {row}")
        previous[path] = row
    return min(gaps)


def check_requests(requests):
    paths = Counter(row["endpoint"].split("?", 1)[0] for row in requests)
    require(paths["/user"] == 2, f"Expected two account requests: {paths}")
    require(paths["/user/repos"] == 2, f"Expected two repository discoveries: {paths}")
    allowed = {"/user", "/user/repos", "/repos/sample-org/widget-api/events",
               "/repos/sample-org/legally-blocked-demo/events"}
    allowed.update(f"/repositories/{repo}/{family}" for repo in (201, 202) for family in RESOURCE_FAMILIES)
    require(set(paths) <= allowed and all(row["status"] in (200, 304, 451) for row in requests),
            f"Unexpected route/status: {requests}")
    for row in requests:
        if row["endpoint"].startswith("/repositories/"):
            match = re.fullmatch(r"/repositories/(201|202)/(.+)", row["endpoint"].split("?", 1)[0])
            require(row["endpoint"] == resource_endpoint(int(match[1]), match[2]),
                    f"Wrong native numeric-ID query: {row}")
    blocked = [row for row in requests if row["endpoint"].startswith("/repositories/202/")
               or row["endpoint"].startswith("/repos/sample-org/legally-blocked-demo/events")]
    require(len(blocked) == 2 and all(row["status"] == 451 for row in blocked),
            f"Expected initial + manual 451 only: {blocked}")
    accounts = [row for row in requests if row["endpoint"] == "/user"]
    catalogs = [row for row in requests if row["endpoint"].startswith("/user/repos?")]
    require(len(catalogs) == 2 and catalogs[0]["monotonic"] < blocked[0]["monotonic"]
            < accounts[1]["monotonic"] < catalogs[1]["monotonic"] < blocked[1]["monotonic"],
            "Blocked repository must stay suspended until the single debounced Refresh")
    for family in RESOURCE_FAMILIES:
        stream = [row for row in requests if row["endpoint"] == resource_endpoint(201, family)]
        require(stream and stream[0]["status"] == 200 and not stream[0]["conditional"],
                f"Missing quiet first snapshot for {family}: {stream}")
        require(all(row["status"] in (200, 304) and row["conditional"] for row in stream[1:]),
                f"Unexpected rebaseline/status for {family}: {stream}")
        if family == "branches":
            require(any(row["status"] == 304 for row in stream[1:]), f"Missing branch conditional 304: {stream}")
            changed = stream[0]["etag"].endswith('v1"')
            expected = [200, 200] if changed else [200]
            require([row["status"] for row in stream] == expected + [304] * (len(stream) - len(expected)),
                    f"Branch must change once globally, then stay at v2 across restart: {stream}")
        else:
            require(all(row["status"] == 304 for row in stream[1:]),
                    f"Unchanged empty resource must use its own page ETag: {stream}")
    events = [row for row in requests if row["endpoint"].startswith("/repos/sample-org/widget-api/events")]
    require(len(events) == 1 and events[0]["status"] == 200 and not events[0]["conditional"],
            f"Expected one raw-only Events supplement, not a primary poll: {events}")
    gap = check_pacing(requests, rebaseline_blocked=True)
    return f"requests={len(requests)}, seven native baselines, branch 304, 451=2, min-gap={gap:.2f}s"


def check_burst_captures(text, log):
    rows = re.findall(r"burst-[\w-]+: Ticker actual: (\d+)×(\d+); target: (\d+)×(\d+);.*presented: (\d+)", text)
    rows = [tuple(map(int, row)) for row in rows]
    counts = [row[4] for row in rows]
    require(len(counts) == 5 and 1 <= counts[0] <= 2 and counts[-1] == 6
            and counts[:4] == list(range(counts[0], counts[0] + 4)),
            f"Expected successive single-row reveals, got {counts}; see {log}")
    heights = [row[1] for row in rows]
    require(heights[2] > heights[0] and heights[-1] > heights[0],
            f"Window must grow during reveals, not wait for the entire batch: {heights}; see {log}")
    width, height, target_width, target_height, _ = rows[-1]
    require(abs(width - target_width) <= 1 and abs(height - target_height) <= 1,
            f"Settled burst must fit its measured target: {rows[-1]}; see {log}")


NAVIGATION_CAPTURES = {
    "navigation-activity": None,
    **{f"navigation-{category}{suffix}": "Filters"
       for category in ("repositories", "types", "people") for suffix in ("", "-restored")},
    **{f"navigation-settings{suffix}": "Settings" for suffix in
       ("", "-match", "-no-match", "-push-all", "-push-types", "-push-all-restored",
        "-clear", "-resized", "-collapsed", "-expanded")},
    "navigation-filters-resized": "Filters",
    "navigation-filters-actions-open": "Filters",
    "navigation-filters-actions-closed": "Filters",
    "navigation-activity-restored": None,
}


def check_navigation_captures(text, log):
    rows = re.findall(r'Inline (navigation-[\w-]+): page=(None|Some\("\w+"\)); '
                      r'ticker=(Id\([^\n;]+\)); capture=(Id\([^\n;]+\)); controls=(\w+)', text)
    require(Counter(row[0] for row in rows) == Counter(NAVIGATION_CAPTURES.keys()),
            f"Missing or duplicate navigation page observations; see {log}")
    ticker = rows[0][2]
    for name, page, native_id, capture_id, controls in rows:
        expected = NAVIGATION_CAPTURES[name]
        require(page == ("None" if expected is None else f'Some("{expected}")'),
                f"Wrong contextual page for {name}: {page}; see {log}")
        require(native_id == capture_id == ticker and controls == "None",
                f"Inline pages must share the ticker ID, with no Controls ID: {name}; see {log}")
    captures = re.findall(r"Captured (navigation-[\w-]+):", text)
    require(Counter(captures) == Counter(NAVIGATION_CAPTURES.keys()),
            f"Missing or duplicate navigation screenshots; see {log}")


def check_actions_minimum_capture(text, log):
    require(re.findall(r"Captured ([\w-]+):", text) == ["actions-minimum"],
            f"Missing or duplicate minimum Actions capture; see {log}")
    native = re.findall(r"Native capture actions-minimum: actual=([\d.]+)×([\d.]+); "
                        r"screenshot=([\d.]+)×([\d.]+); scale=([\d.]+)", text)
    require(len(native) == 1 and tuple(map(float, native[0][:4])) == (640, 400, 640, 400),
            f"Minimum Actions capture must prove a 640×400 native client and screenshot; see {log}")
    scale = float(native[0][4])
    pixels = re.findall(r"Captured actions-minimum: (\d+) × (\d+)", text)
    require(scale > 0 and len(pixels) == 1
            and tuple(map(int, pixels[0])) == (640 * scale, 400 * scale),
            f"Minimum Actions image must match the native capture scale; see {log}")
    # Geometry is not proof of menu visibility: inspect the actual image for clipping.


def failure_excerpt(text):
    """Keep the first Rust panic visible even when its backtrace fills the tail."""
    panic = re.search(r"^thread [^\n]*panicked at", text, re.MULTILINE)
    if panic is None:
        return text[-6000:]
    # Stop before the backtrace, retaining the assertion's expected/actual lines.
    excerpt = text[panic.start():].split("stack backtrace:", 1)[0][:6000]
    return f"First panic:\n{excerpt}\nLog tail:\n{text[-6000:]}"


BUNDLE_ID = "dev.killallgit.gh-ticker"


def build_fixture_bundle(binary, root):
    """Only populate a fresh temporary directory, never an installed app."""
    bundle = root / "fixture.app"
    macos = bundle / "Contents" / "MacOS"
    macos.mkdir(parents=True)
    executable = macos / "visual_check"
    try:
        os.link(binary, executable)
    except OSError:
        # Cargo's shared target directory may be on another filesystem.
        shutil.copy2(binary, executable)
    with (bundle / "Contents" / "Info.plist").open("wb") as output:
        plistlib.dump({
            "CFBundleIdentifier": BUNDLE_ID,
            "CFBundlePackageType": "APPL",
            "CFBundleExecutable": "visual_check",
            "CFBundleName": "GH Ticker",
            "CFBundleInfoDictionaryVersion": "6.0",
            # Production omits LSUIElement, whose default is false.
            "LSUIElement": False,
            "NSHighResolutionCapable": True,
        }, output)
    return executable


@contextmanager
def gui_command(repo, env, output):
    """Keep the ephemeral bundle alive until its directly owned process exits."""
    metadata = subprocess.run(
        ["cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"],
        cwd=repo, env=env, check=True, stdout=subprocess.PIPE,
        stderr=output, text=True,
    )
    target = Path(json.loads(metadata.stdout)["target_directory"])
    subprocess.run(["cargo", "build", "--locked", "--offline", "--example", "visual_check"],
                   cwd=repo, env=env, check=True, stdout=output, stderr=subprocess.STDOUT)
    if sys.platform != "darwin":
        yield ([str(target / "debug" / "examples" / "visual_check"), "--allow-gui"], env)
        return
    with guard.workspace(prefix="gh-ticker-e2e-app-") as directory:
        executable = build_fixture_bundle(target / "debug" / "examples" / "visual_check",
                                          Path(directory))
        yield ([str(executable), "--allow-gui"],
               dict(env, GH_TICKER_UI_EXPECT_BUNDLE_ID=BUNDLE_ID))


def run_gui(repo, env, number):
    log = Path(f"/tmp/gh-ticker-e2e-run{number}.log")
    # Hold exclusion through cleanup, before the temporary bundle is removed.
    with guard.gui_session(), log.open("w") as output:
        try:
            with gui_command(repo, env, output) as (command, fixture_env):
                try:
                    process = subprocess.Popen(command, cwd=repo, env=fixture_env, stdout=output,
                                               stderr=subprocess.STDOUT, start_new_session=True)
                except KeyboardInterrupt as error:
                    raise guard.GuiCleanupError(
                        f"Process creation interrupted; owned PID unknown. {guard.RETRY_INSTRUCTION}") from error
                try:
                    result = process.wait(timeout=120)
                finally:
                    try:
                        guard.stop_process_group(process)
                    except (Exception, KeyboardInterrupt) as error:
                        raise guard.GuiCleanupError(
                            f"Owned GUI cleanup failed: {error}. {guard.RETRY_INSTRUCTION}") from error
        except subprocess.CalledProcessError as error:
            result = error.returncode
    text = log.read_text(errors="replace")
    require(result == 0, f"Run {number} exited {result}; see {log}\n{failure_excerpt(text)}")
    if env.get("GH_TICKER_UI_BURST"):
        check_burst_captures(text, log)
    elif env.get("GH_TICKER_UI_NAVIGATION_CHECK"):
        check_navigation_captures(text, log)
    elif env.get("GH_TICKER_UI_ACTIONS_CHECK"):
        check_actions_minimum_capture(text, log)
    elif env.get("GH_TICKER_UI_SETTINGS_CHECK"):
        suffix = "-minimum" if env["GH_TICKER_UI_SETTINGS_CHECK"] == "minimum" else ""
        names = ("settings-minimum" if suffix else "settings-default",
                 f"settings-types{suffix}", f"settings-bottom{suffix}")
        require(Counter(re.findall(r"Captured ([\w-]+):", text)) == Counter(names),
                f"Missing default/minimum Settings captures; see {log}")
    elif env.get("GH_TICKER_UI_BUDGET"):
        scenario = env["GH_TICKER_UI_BUDGET"]
        for suffix in ("", "-later", "-bar"):
            require(f"Captured budget-{scenario}{suffix}:" in text,
                    f"Missing budget capture; see {log}")
    elif number < 3:
        require(text.count("Captured ") == 21,
                f"Run {number}: expected 21 captures; see {log}")
        quiet = 1 if env.get("GH_TICKER_UI_RESTART") else 0
        require(re.search(rf"baseline-quiet: Ticker actual: [^\n]*presented: {quiet}$", text, re.MULTILINE),
                f"First snapshot must not present historical Events; see {log}")
        require(re.search(r"^ticker: Ticker actual: [^\n]*presented: 1$", text, re.MULTILINE),
                f"Only the native branch observation may appear, never the two Events; see {log}")
        for capture in ("debug", "settings-after-debug-close", "debug-conditional-and-451"):
            require(f"Captured {capture}:" in text, f"Missing {capture}; see {log}")
    else:
        require("Captured geometry:" in text, f"Missing short geometry capture; see {log}")
    return log


def run_burst(repo, env, root, events):
    # Real old Events remain raw evidence; the six displayed rows come only from refs.
    for repository, name, filename in ((201, "widget-api", "events.json"), (202, "other", "events-other.json")):
        older = json.loads(json.dumps(events))
        for event in older:
            event["created_at"] = (datetime.now(timezone.utc) - timedelta(days=1)).strftime("%Y-%m-%dT%H:%M:%SZ")
            event["repo"].update(id=repository, name=f"sample-org/{name}")
        (root / filename).write_text(json.dumps(older))
    env = dict(env, GH_TICKER_UI_BURST="1", GH_TICKER_UI_ARCHIVE=str(root / "burst.sqlite3"))
    env.pop("GH_TICKER_UI_SOUND", None)
    before = len(records(root / "requests.jsonl"))
    audio_before = len(records(root / "audio.jsonl"))
    snapshot_start = snapshot_boundary(root / "burst.sqlite3")
    log = run_gui(repo, env, 6)
    snapshot_end = snapshot_boundary(root / "burst.sqlite3")
    requests = records(root / "requests.jsonl")[before:]
    check_pacing(requests)
    allowed = {"/user", "/user/repos?per_page=100&page=1&sort=full_name&affiliation=owner,collaborator,organization_member"}
    allowed.update(resource_endpoint(repository, family) for repository in (201, 202) for family in RESOURCE_FAMILIES)
    allowed.update(f"/repos/sample-org/{name}/events?per_page=100&page=1" for name in ("widget-api", "other"))
    require(all(row["mode"] == "burst" and row["endpoint"] in allowed and row["status"] in (200, 304)
                for row in requests), f"Unexpected burst request: {requests}")
    require(sum(row["endpoint"] == "/user" for row in requests) == 1
            and sum(row["endpoint"].startswith("/user/repos?") for row in requests) == 1,
            "Burst must discover once")
    for repository in (201, 202):
        for family in RESOURCE_FAMILIES:
            stream = [row for row in requests if row["endpoint"] == resource_endpoint(repository, family)]
            require(stream and stream[0]["status"] == 200 and not stream[0]["conditional"],
                    f"Missing burst baseline {repository}/{family}")
            if family == "branches":
                require(len(stream) >= 2 and stream[1]["status"] == 200 and stream[1]["conditional"],
                        f"Missing burst branch change {repository}")
    require(sum("/events?" in row["endpoint"] for row in requests) <= 1,
            "Events supplement must not compete with native scans inside 900s")
    require(len(records(root / "audio.jsonl")) == audio_before, "Burst render check must not play sound")
    with closing(sqlite3.connect((root / "burst.sqlite3").as_uri() + "?mode=ro", uri=True)) as connection:
        observations = [json.loads(row[0]) for row in connection.execute(
            "SELECT observation_json FROM resource_observation_history")]
        require(len(observations) == 6 and Counter(row["scope"]["repository_id"] for row in observations) == {201: 3, 202: 3}
                and all(row["kind"] == "Branches" and row["change"] == "Changed" for row in observations),
                f"Expected six native ref changes: {observations}")
        for repository in (201, 202):
            bodies = [json.loads(row[0]) for row in connection.execute(
                "SELECT body FROM resource_receipts WHERE repository_id=? AND kind=? AND status=200 ORDER BY observed_at",
                (str(repository), json.dumps("Branches")))]
            require(len(bodies) == 2 and all(len(body) == 3 for body in bodies)
                    and {ref["commit"]["sha"] for body in bodies for ref in body} == {"a" * 40, "b" * 40},
                    f"Missing durable baseline/change evidence for {repository}: {bodies}")
        check_quiet_snapshots(connection, snapshot_start, snapshot_end, repositories=(201, 202))
    return f"burst: gradual reveals, six durable resource observations, no audio ({log})"


def snapshot_boundary(database):
    """Capture before launch and after exit; a fresh fixture archive starts at 0."""
    if not database.exists():
        return 0
    with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as connection:
        return connection.execute(
            "SELECT COALESCE(MAX(ROWID), 0) FROM resource_committed_snapshots").fetchone()[0]


def check_quiet_snapshots(connection, start, end, repositories=(201,)):
    """Validate one run's (start, end] commits, never aggregate restart counts."""
    bounds = f"ROWID ({start}, {end}]"
    require(0 <= start <= end, f"Invalid snapshot bounds {bounds}; recapture run boundaries")
    rows = connection.execute(
        "SELECT ROWID, repository_id, kind, baseline, observations_json "
        "FROM resource_committed_snapshots WHERE ROWID > ? AND ROWID <= ? ORDER BY ROWID",
        (start, end)).fetchall()
    kinds = {"Branches", "PullRequests", "Issues", "IssueComments", "ReviewComments", "WorkflowRuns", "Releases"}
    expected = {(repository, kind) for repository in repositories for kind in kinds}
    seen = set()
    for rowid, repository, kind, baseline, observations in rows:
        stream = (int(repository), json.loads(kind))
        context = f"stream {stream[0]}/{stream[1]} at ROWID {rowid} in {bounds}"
        require(stream in expected, f"Unexpected {context}; inspect fixture stream scope")
        # snapshot_json is an opaque fingerprint; NULL metadata proves nothing.
        require(baseline in (0, 1),
                f"Missing explicit baseline 0/1 for {context}; rerun with a fresh fixture archive")
        if stream not in seen:
            require(baseline == 1,
                    f"First native snapshot is not baseline=1 for {context}; inspect startup/restart rebaseline")
        if baseline == 1:
            require(json.loads(observations) == [],
                    f"Nonempty quiet baseline for {context}; inspect baseline observation IDs")
        seen.add(stream)
    missing = sorted(expected - seen)
    require(not missing,
            f"Missing native snapshot streams {missing} in {bounds}; inspect run completion and boundaries")


def check_normal_archive(root, requests, restart, sound, snapshot_start, snapshot_end):
    with closing(sqlite3.connect((root / "events.sqlite3").as_uri() + "?mode=ro", uri=True)) as connection:
        observations = [json.loads(row[0]) for row in connection.execute(
            "SELECT observation_json FROM resource_observation_history")]
        require(len(observations) == 1 and observations[0]["kind"] == "Branches"
                and observations[0]["change"] == "Changed",
                f"Expected exactly one durable branch observation across restart: {observations}")
        check_quiet_snapshots(connection, snapshot_start, snapshot_end)
        raw = connection.execute("SELECT origin, event_json FROM event_receipts").fetchall()
        require(len(raw) == (4 if restart else 2)
                and {json.loads(row[1])["id"] for row in raw} == {"e2e-push", "e2e-pr-synchronize"}
                and all(row[0] == "supplementary-live" for row in raw),
                f"Events must remain raw-only receipts, including the fresh event: {raw}")
    audio = records(root / "audio.jsonl")
    require(len(audio) == 1 and audio[0]["args"] == [str(sound)],
            f"Expected only one automatic native-change sound across restart: {audio}")
    if not restart:
        changed = [row for row in requests if row["endpoint"] == resource_endpoint(201, "branches")
                   and row["status"] == 200 and row["conditional"]]
        require(len(changed) == 1 and audio[0]["timestamp"] >= changed[0]["timestamp"],
                "No baseline/history/Events sound may precede the fresh branch change")


def run_inline_checks(repo, env, root):
    # Pure mock data: no scheduler timing, receipt reuse or user preference stores.
    env = env.copy()
    for key in ("GH_TICKER_UI_LIVE_FIXTURES", "GH_TICKER_UI_ARCHIVE", "GH_TICKER_UI_SOUND"):
        env.pop(key, None)
    before = (len(records(root / "requests.jsonl")), len(records(root / "audio.jsonl")))
    run_gui(repo, dict(env, GH_TICKER_UI_NAVIGATION_CHECK="1"), 7)
    for number, size in ((8, "default"), (9, "minimum")):
        run_gui(repo, dict(env, GH_TICKER_UI_SETTINGS_CHECK=size), number)
    run_gui(repo, dict(env, GH_TICKER_UI_ACTIONS_CHECK="1",
                       GH_TICKER_UI_SETTINGS_CHECK="minimum"), 10)
    require(before == (len(records(root / "requests.jsonl")), len(records(root / "audio.jsonl"))),
            "Inline mock scenarios must not dispatch requests or play audio")
    return "inline navigation + default/minimum Settings + minimum Actions captures"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--allow-gui", action="store_true", help="Allow native windows and screenshots")
    parser.add_argument("--allow-audio", action="store_true", help="Play the quiet generated WAV (otherwise mocked)")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--burst-only", action="store_true", help="Verify paced arrivals across two repository batches")
    modes.add_argument("--navigation-only", action="store_true", help="Verify inline context search, sizing and default/minimum Settings")
    args = parser.parse_args()
    if not args.allow_gui:
        parser.error("GUI checks require explicit --allow-gui approval")
    if sys.platform != "darwin":
        parser.error("This harness requires macOS")
    repo = Path(__file__).resolve().parent.parent
    summaries = []
    with guard.workspace(prefix="gh-ticker-e2e-") as directory:
        root = Path(directory).resolve()
        bin_dir = root / "bin"
        bin_dir.mkdir()
        for name in ("gh", "afplay"):
            shim = bin_dir / name
            shim.write_text(f"#!/bin/sh\nexec {shlex.quote(sys.executable)} "
                            f"{shlex.quote(str(Path(__file__).resolve()))} --fixture-{name} \"$@\"\n")
            shim.chmod(0o700)
        now = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        yesterday = (datetime.now(timezone.utc) - timedelta(days=1)).strftime("%Y-%m-%dT%H:%M:%SZ")
        events = []
        for fixture, event_id in (("push", "e2e-push"), ("pull-request", "e2e-pr-synchronize")):
            event = json.loads((repo / f"fixtures/sources/github/events/{fixture}.json").read_text())
            event.update(id=event_id, created_at=now if fixture == "push" else yesterday, public=True)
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
        for key in ("GH_TICKER_UI_SHORT", "GH_TICKER_UI_BUDGET",
                    "GH_TICKER_UI_SETTINGS_CHECK", "GH_TICKER_UI_SUBSCRIPTIONS_CHECK",
                    "GH_TICKER_UI_BURST", "GH_TICKER_UI_NAVIGATION_CHECK",
                    "GH_TICKER_UI_ACTIONS_CHECK", "GH_TICKER_UI_RESTART"):
            env.pop(key, None)
        env.update(PATH=str(bin_dir) + os.pathsep + env.get("PATH", ""),
                   GH_TICKER_UI_LIVE_FIXTURES="1", GH_TICKER_UI_ARCHIVE=str(root / "events.sqlite3"),
                   GH_TICKER_UI_SOUND=str(sound), GH_TICKER_E2E_ROOT=str(root),
                   GH_TICKER_E2E_AUDIO="1" if args.allow_audio else "0")
        request_log = root / "requests.jsonl"
        audio_log = root / "audio.jsonl"
        if args.burst_only:
            print("PASS: " + run_burst(repo, env, root, events))
            return
        if args.navigation_only:
            print("PASS: " + run_inline_checks(repo, env, root))
            return
        for number in (1, 2):
            if number == 2:
                env["GH_TICKER_UI_RESTART"] = "1"
            before = len(records(request_log))
            snapshot_start = snapshot_boundary(root / "events.sqlite3")
            run_gui(repo, env, number)
            snapshot_end = snapshot_boundary(root / "events.sqlite3")
            requests = records(request_log)[before:]
            summaries.append(f"run {number}: {check_requests(requests)}")
            check_normal_archive(root, requests, number == 2, sound, snapshot_start, snapshot_end)
        env.pop("GH_TICKER_UI_RESTART", None)
        database = root / "events.sqlite3"
        with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as connection:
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
        env.pop("GH_TICKER_UI_BUDGET")
        summaries.append(run_burst(repo, env, root, events))
        summaries.append(run_inline_checks(repo, env, root))
    print("PASS: " + "; ".join(summaries))
    print("Archive: 4 raw Events / 2 IDs, 1 native observation across restart; sound: 1; short ticker: <400px.")
    print("Logs: /tmp/gh-ticker-e2e-run{1,2,3,4,5,6,7,8,9,10}.log; public captures: /tmp/gh-ticker-visual")
    print("Temporary fixtures, request/audio logs, WAV and database removed.")


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] in ("--fixture-gh", "--fixture-afplay"):
        sys.exit(helper(sys.argv[1].removeprefix("--fixture-")))
    try:
        main()
    except (AssertionError, ValueError, OSError, subprocess.SubprocessError) as error:
        print(f"FAIL: {error}\nInspect the guard/fixture failure above and any existing log before retrying with explicit GUI approval.\nGUI output: /tmp/gh-ticker-e2e-run{{1,2,3,4,5,6,7,8,9,10}}.log", file=sys.stderr)
        sys.exit(1)

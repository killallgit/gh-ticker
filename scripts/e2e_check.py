#!/usr/bin/env python3
"""Opt-in macOS GUI/restart check using only public, temporary fixtures."""

import argparse
from collections import Counter
from contextlib import closing, contextmanager, nullcontext
from datetime import datetime, timedelta, timezone
import json
from http.server import BaseHTTPRequestHandler, HTTPServer
import threading
import importlib.util
import math
import os
import plistlib
import re
import shutil
from pathlib import Path
import shlex
import socket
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
                           and (row["endpoint"].split("?", 1)[0] == path
                                or any(member["repository"] == repository and not member.get("error")
                                       for member in row.get("aliases", [])))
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


# Only audio uses a PATH interceptor; HTTP never invokes a credential-bearing CLI.
def helper(kind):
    root = Path(os.environ["GH_TICKER_E2E_ROOT"])
    if kind == "afplay":
        with (root / "audio.jsonl").open("a") as log:
            log.write(json.dumps({"timestamp": time.time(),
                                  "args": sys.argv[2:]}) + "\n")
        if os.environ["GH_TICKER_E2E_AUDIO"] == "1":
            os.execv("/usr/bin/afplay", ["/usr/bin/afplay", *sys.argv[2:]])
        return 0

    raise ValueError("Only afplay interception is supported")


def graphql_response(root, payload, mode):
    query = payload.get("query", "")
    require(isinstance(query, str) and query.startswith("query BranchInventories {"),
            "Expected BranchInventories query")
    members = re.findall(r'(r\d+):\s*repository\(owner:\s*("(?:[^"\\]|\\.)*"),\s*name:\s*("(?:[^"\\]|\\.)*")\)', query)
    require(1 <= len(members) <= 8 and query.count("repository(") == len(members)
            and len({member[0] for member in members}) == len(members), "Invalid alias batch")
    expected = "query BranchInventories { rateLimit { cost remaining resetAt } "
    for alias, owner, name in members:
        expected += (f'{alias}: repository(owner: {owner}, name: {name}) '
                     '{ databaseId refs(refPrefix: "refs/heads/", first: 100, '
                     'orderBy: {field: ALPHABETICAL, direction: ASC}) '
                     '{ nodes { name target { oid } } pageInfo { hasNextPage } } } ')
    expected += "}"
    require(" ".join(query.split()) == " ".join(expected.split()), "Incomplete inventory query")
    # A remote-future reset would stretch adaptive primary pacing by days and
    # prevent the fixture's ordinary 15-second branch revisit/change.
    data = {"rateLimit": {"cost": 1, "remaining": 4999,
                          "resetAt": (datetime.now(timezone.utc) + timedelta(hours=1)).strftime("%Y-%m-%dT%H:%M:%SZ")}}
    aliases, errors = [], []
    seen = set()
    for alias, owner, name in members:
        owner, name = json.loads(owner), json.loads(name)
        repository = {"widget-api": 201, "other" if mode == "burst" else "legally-blocked-demo": 202}.get(name)
        require(owner == "sample-org" and repository and repository not in seen, "Unexpected repository identity")
        seen.add(repository)
        blocked = repository == 202 and mode != "burst"
        member = {"alias": alias, "repository": repository, "error": blocked}
        if blocked:
            data[alias] = None
            errors.append({"message": "Public E2E legal restriction fixture", "path": [alias]})
        else:
            _, refs, _ = fixture_response(root, [resource_endpoint(repository, "branches")], mode)
            member["refs"] = refs
            data[alias] = {"databaseId": repository,
                           "refs": {"nodes": [{"name": ref["name"], "target": {"oid": ref["commit"]["sha"]}} for ref in refs],
                                    "pageInfo": {"hasNextPage": False}}}
        aliases.append(member)
    body = {"data": data}
    if errors:
        body["errors"] = errors
    return body, aliases


@contextmanager
def fixture_http(root, env):
    """Own a bounded loopback-only server and freeze scenario flags per launch."""
    mode = "burst" if env.get("GH_TICKER_UI_BURST") else "normal"
    budget = env.get("GH_TICKER_UI_BUDGET")

    class Server(HTTPServer):
        def __init__(self, *args):
            self.active_lock = threading.Lock()
            self.active = None
            self.stopping = False
            super().__init__(*args)

        def interrupt(self):
            with self.active_lock:
                self.stopping = True
                if self.active is not None:
                    self.disconnect(self.active, socket.SHUT_RDWR)

        @staticmethod
        def disconnect(connection, how):
            try:
                connection.shutdown(how)
            except OSError:
                pass

        def process_request(self, request, address):
            # A socket timeout bounds inactivity only. This timer also bounds
            # slow-drip headers/body, starting before the handler reads either.
            self.expired = threading.Event()

            def expire():
                self.expired.set()
                self.disconnect(request, socket.SHUT_RD)

            timer = threading.Timer(2, expire)
            timer.name = "fixture-http-deadline"
            with self.active_lock:
                if self.stopping:
                    self.close_request(request)
                    return
                self.active = request
            timer.start()
            try:
                super().process_request(request, address)
            finally:
                timer.cancel()
                timer.join()
                with self.active_lock:
                    self.active = None

        def handle_error(self, request, address):
            pass  # Disconnects must not print arbitrary request data/tracebacks.

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass  # Never log headers, credentials, or arbitrary request text.

        def setup(self):
            super().setup()
            self.connection.settimeout(2)

        def do_GET(self):
            self.dispatch()

        def do_POST(self):
            self.dispatch()

        def dispatch(self):
            status, body, etag, aliases = 400, {"message": "Invalid fixture request"}, None, []
            headers = {"X-Poll-Interval": "1", "X-RateLimit-Remaining": "4999"}
            try:
                require(not self.server.expired.is_set(), "Fixture request deadline exceeded")
                if self.headers.get("Authorization") != "Bearer fixture_token":
                    status = 401
                elif budget and self.path != "/user":
                    status = 500
                elif self.command == "GET":
                    args = [f"If-None-Match: {self.headers['If-None-Match']}"] if self.headers.get("If-None-Match") else []
                    status, body, etag = fixture_response(root, [*args, self.path], mode)
                elif self.path == "/graphql":
                    require(not self.headers.get("Transfer-Encoding"), "Chunked body unsupported")
                    length = int(self.headers.get("Content-Length", "0"))
                    require(0 < length <= 65536, "Invalid body size")
                    raw = self.rfile.read(length)
                    require(len(raw) == length, "Incomplete body")
                    body, aliases = graphql_response(root, json.loads(raw), mode)
                    status = 200
                if budget and self.path == "/user" and status == 200:
                    headers["X-RateLimit-Remaining"] = "0"
                    if budget == "known":
                        headers["X-RateLimit-Reset"] = str(int(time.time()) + 300)
                    else:
                        status, body = 429, {"message": "Budget reset timing unknown"}
            except (AssertionError, ValueError, TypeError, AttributeError, OSError):
                status, body, aliases = 400, {"message": "Invalid fixture request"}, []
            raw = b"" if body is None else json.dumps(body).encode()
            row = {"timestamp": time.time(), "monotonic": time.monotonic(),
                   "method": self.command, "endpoint": self.path, "status": status,
                   "conditional": bool(self.headers.get("If-None-Match")), "etag": etag,
                   "mode": mode, "aliases": aliases, "body_hex": raw.hex()}
            with (root / "requests.jsonl").open("a") as log:
                log.write(json.dumps(row) + "\n")
            self.send_response(status)
            for key, value in headers.items():
                self.send_header(key, value)
            if etag:
                self.send_header("ETag", etag)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

    server = Server(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.05},
                              name="fixture-http")
    thread.start()
    try:
        yield dict(env, GH_TICKER_UI_HTTP_ADDR=f"127.0.0.1:{server.server_port}")
    finally:
        server.interrupt()
        server.shutdown()
        server.server_close()
        thread.join()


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
        paths = ([f"/repositories/{member['repository']}/branches" for member in row.get("aliases", [])]
                 if row["endpoint"] == "/graphql" else [row["endpoint"].split("?", 1)[0]])
        for path in paths:
            if not path.startswith("/repositories/"):
                continue
            prior = previous.get(path)
            # Alias failure followed by REST fallback is one logical sample.
            if prior and prior["endpoint"] == "/graphql" and row["endpoint"] != "/graphql" and any(
                    member["repository"] == int(path.split("/")[2]) and member.get("error")
                    for member in prior.get("aliases", [])):
                previous[path] = row
                continue
            if prior:
                refreshed = rebaseline_blocked and any(
                    item["endpoint"] == "/user" and prior["monotonic"] < item["monotonic"] < row["monotonic"]
                    for item in requests) and (row["status"] == 451 or any(
                        member.get("error") and member["repository"] == int(path.split("/")[2])
                        for member in row.get("aliases", [])))
                require(refreshed or row["monotonic"] - prior["monotonic"] >= 15.0,
                        f"Resource cycle below 15s: {prior}, {row}")
            previous[path] = row
    return min(gaps)


def branch_samples(requests, repository):
    samples = []
    for row in requests:
        if row["endpoint"] != "/graphql":
            continue
        require(row.get("method") == "POST" and row["status"] == 200 and not row["conditional"],
                f"Invalid physical GraphQL request: {row}")
        aliases = row.get("aliases", [])
        require(1 <= len(aliases) <= 8 and len({m["alias"] for m in aliases}) == len(aliases)
                and len({m["repository"] for m in aliases}) == len(aliases), "Invalid physical aliases")
        body = json.loads(bytes.fromhex(row["body_hex"]))
        require(set(body.get("data", {})) == {"rateLimit", *(member["alias"] for member in aliases)},
                "Physical member evidence is incomplete")
        for member in aliases:
            require(member["repository"] in (201, 202)
                    and bool(member.get("error")) == (row["mode"] == "normal" and member["repository"] == 202),
                    "Unexpected member identity/error policy")
            actual = body["data"].get(member["alias"])
            if member.get("error"):
                require(actual is None and any(error.get("path") == [member["alias"]]
                        for error in body.get("errors", [])), "Missing alias error evidence")
            else:
                refs = member["refs"]
                require(isinstance(actual, dict) and actual["databaseId"] == member["repository"]
                        and actual["refs"]["pageInfo"]["hasNextPage"] is False
                        and actual["refs"]["nodes"] == [{"name": ref["name"], "target": {"oid": ref["commit"]["sha"]}} for ref in refs],
                        "Alias evidence/identity mismatch")
                if member["repository"] == repository:
                    samples.append((row, refs))
    return samples


def check_branch_samples(requests, repository, burst=False):
    samples = branch_samples(requests, repository)
    require(len(samples) >= (2 if burst else 3), f"Missing baseline/change/unchanged GraphQL samples for {repository}")
    names = [f"fixture-{index}" for index in (range(repository - 201, 6, 2) if burst else [0])]
    versions = []
    for _, refs in samples:
        require([ref["name"] for ref in refs] == names, "Wrong branch identities")
        shas = {ref["commit"]["sha"] for ref in refs}
        require(shas in ({"a" * 40}, {"b" * 40}), "Wrong ref versions")
        versions.append(next(iter(shas)))
    expected = (["a" * 40] if versions[0] == "a" * 40 else []) + ["b" * 40] * (len(versions) - int(versions[0] == "a" * 40))
    require(versions == expected, f"Branch must change once globally then stay at b: {versions}")
    return samples


def check_requests(requests):
    paths = Counter(row["endpoint"].split("?", 1)[0] for row in requests)
    require(paths["/user"] == 2, f"Expected two account requests: {paths}")
    require(paths["/user/repos"] == 2, f"Expected two repository discoveries: {paths}")
    allowed = {"/graphql", "/user", "/user/repos", "/repos/sample-org/widget-api/events",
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
    check_branch_samples(requests, 201)
    require(sum(member["repository"] == 202 and member.get("error", False)
                for row in requests for member in row.get("aliases", [])) == 2,
            "Blocked alias must stay suspended until Refresh")
    require(not any(row["endpoint"] == resource_endpoint(201, "branches") for row in requests),
            "Healthy branches must stay GraphQL")
    for row in blocked:
        require(any(item["endpoint"] == "/graphql" and item["monotonic"] < row["monotonic"]
                    and any(member["repository"] == 202 and member.get("error") for member in item["aliases"])
                    and not any(other["endpoint"] == "/user" and item["monotonic"] < other["monotonic"] < row["monotonic"] for other in requests)
                    for item in requests), "Missing GraphQL alias failure before REST fallback")
    for family in RESOURCE_FAMILIES[1:]:
        stream = [row for row in requests if row["endpoint"] == resource_endpoint(201, family)]
        require(stream and stream[0]["status"] == 200 and not stream[0]["conditional"],
                f"Missing quiet first snapshot for {family}: {stream}")
        require(all(row["status"] in (200, 304) and row["conditional"] for row in stream[1:]),
                f"Unexpected rebaseline/status for {family}: {stream}")
        require(len(stream) >= 2 and all(row["status"] == 304 for row in stream[1:]),
                f"Unchanged empty resource must use its own page ETag: {stream}")
    events = [row for row in requests if row["endpoint"].startswith("/repos/sample-org/widget-api/events")]
    require(len(events) == 1 and events[0]["status"] == 200 and not events[0]["conditional"],
            f"Expected one raw-only Events supplement, not a primary poll: {events}")
    gap = check_pacing(requests, rebaseline_blocked=True)
    return f"requests={len(requests)}, seven native baselines, GraphQL unchanged 200, REST 304, 451=2, min-gap={gap:.2f}s"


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
    with guard.gui_session(), log.open("w") as output, \
            (fixture_http(Path(env["GH_TICKER_E2E_ROOT"]), env)
             if env.get("GH_TICKER_UI_LIVE_FIXTURES") == "1" else nullcontext()) as http_env:
        env = http_env if http_env is not None else env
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
    allowed = {"/graphql", "/user", "/user/repos?per_page=100&page=1&sort=full_name&affiliation=owner,collaborator,organization_member"}
    allowed.update(resource_endpoint(repository, family) for repository in (201, 202) for family in RESOURCE_FAMILIES)
    allowed.update(f"/repos/sample-org/{name}/events?per_page=100&page=1" for name in ("widget-api", "other"))
    require(all(row["mode"] == "burst" and row["endpoint"] in allowed and row["status"] in (200, 304)
                for row in requests), f"Unexpected burst request: {requests}")
    require(sum(row["endpoint"] == "/user" for row in requests) == 1
            and sum(row["endpoint"].startswith("/user/repos?") for row in requests) == 1,
            "Burst must discover once")
    for repository in (201, 202):
        check_branch_samples(requests, repository, burst=True)
        require(not any(row["endpoint"] == resource_endpoint(repository, "branches") for row in requests),
                "Burst branches must stay GraphQL")
        for family in RESOURCE_FAMILIES[1:]:
            stream = [row for row in requests if row["endpoint"] == resource_endpoint(repository, family)]
            require(stream and stream[0]["status"] == 200 and not stream[0]["conditional"],
                    f"Missing burst baseline {repository}/{family}")
            require(all(row["status"] == 304 and row["conditional"] for row in stream[1:]),
                    f"Unchanged burst REST stream must use 304: {stream}")
    require(sum("/events?" in row["endpoint"] for row in requests) <= 1,
            "Events supplement must not compete with native scans inside 900s")
    require(len(records(root / "audio.jsonl")) == audio_before, "Burst render check must not play sound")
    with closing(sqlite3.connect((root / "burst.sqlite3").as_uri() + "?mode=ro", uri=True)) as connection:
        observations = [json.loads(row[0]) for row in connection.execute(
            "SELECT observation_json FROM resource_observation_history")]
        require(len(observations) == 6 and Counter(row["scope"]["repository_id"] for row in observations) == {201: 3, 202: 3}
                and all(row["kind"] == "Branches" and row["change"] == "Changed" for row in observations)
                and Counter((row["scope"]["repository_id"], row.get("key")) for row in observations)
                == Counter((201 + index % 2, f"fixture-{index}") for index in range(6)),
                f"Expected six native ref changes: {observations}")
        physical = records(root / "requests.jsonl")
        changes = check_branch_observations(connection, physical, "burst", (201, 202))
        check_graphql_archive(connection, physical, mode="burst", repositories=(201, 202))
        check_quiet_snapshots(connection, snapshot_start, snapshot_end, repositories=(201, 202),
                              expected_changes=changes)
    return f"burst: gradual reveals, six durable resource observations, no audio ({log})"


def check_graphql_archive(connection, requests, mode, repositories):
    physical = [row for row in requests if row["mode"] == mode and row["endpoint"] == "/graphql"]
    archived = connection.execute("SELECT status, body FROM github_graphql_receipts").fetchall()
    expected = Counter((row["status"], bytes.fromhex(row["body_hex"])) for row in physical)
    require(expected and Counter((status, bytes(body)) for status, body in archived) == expected,
            "Physical GraphQL receipts must match archive BLOBs byte-for-byte exactly once")
    fabricated = connection.execute("SELECT repository_id FROM resource_receipts WHERE kind=? AND status=200",
                                     (json.dumps("Branches"),)).fetchall()
    require(not fabricated, f"Fabricated REST branch envelopes: {fabricated}")
    for repository in repositories:
        samples = branch_samples(physical, repository)
        require(samples, f"Missing physical samples for {repository}")
        final = samples[-1][1]
        require(all(ref["commit"]["sha"] == "b" * 40 for ref in final), "Missing final b inventory")
        states = [json.loads(row[0]) for row in connection.execute(
            "SELECT record_json FROM resource_state WHERE repository_id=? AND kind=?",
            (str(repository), json.dumps("Branches")))]
        require(Counter((row["key"], row["raw"]["commit"]["sha"]) for row in states)
                == Counter((ref["name"], ref["commit"]["sha"]) for ref in final),
                f"Wrong durable branch state for {repository}: {states}")


def check_branch_observations(connection, requests, mode, repositories):
    """Prove native change payloads and IDs independently of final stream state."""
    expected = Counter()
    for repository in repositories:
        samples = branch_samples([row for row in requests if row["mode"] == mode], repository)
        changed = [after for (_, before), (_, after) in zip(samples, samples[1:]) if before != after]
        require(len(changed) == 1, f"Expected one changed HTTP inventory for {repository}")
        expected.update((repository, ref["name"], ref["name"], ref["commit"]["sha"])
                        for ref in changed[0])
    actual, changes = Counter(), {}
    for rowid, text in connection.execute("SELECT id, observation_json FROM resource_observation_history"):
        observation = json.loads(text)
        require(observation.get("id") == f"resource:{rowid}", "Wrong durable observation ID")
        require(observation.get("kind") == "Branches" and observation.get("change") == "Changed",
                "Expected native branch change observation")
        raw = observation.get("raw")
        require(isinstance(raw, dict) and isinstance(raw.get("commit"), dict),
                "Missing native branch observation payload")
        repository = observation.get("scope", {}).get("repository_id")
        actual[(repository, observation.get("key"), raw.get("name"), raw["commit"].get("sha"))] += 1
        changes.setdefault((repository, "Branches"), []).append(observation["id"])
    require(actual == expected, "Native branch observation payloads must match changed HTTP aliases")
    return changes


def snapshot_boundary(database):
    """Capture before launch and after exit; a fresh fixture archive starts at 0."""
    if not database.exists():
        return 0
    with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as connection:
        return connection.execute(
            "SELECT COALESCE(MAX(ROWID), 0) FROM resource_committed_snapshots").fetchone()[0]


def check_quiet_snapshots(connection, start, end, repositories=(201,), expected_changes=None):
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
    committed_changes = Counter()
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
        ids = json.loads(observations)
        if baseline == 1:
            require(ids == [],
                    f"Nonempty quiet baseline for {context}; inspect baseline observation IDs")
        elif expected_changes is not None:
            require(isinstance(ids, list) and all(isinstance(value, str) for value in ids),
                    f"Invalid change observation IDs for {context}")
            if ids:
                require(Counter(ids) == Counter(expected_changes.get(stream, [])),
                        f"Wrong change observation IDs for {context}")
                committed_changes.update(ids)
        seen.add(stream)
    missing = sorted(expected - seen)
    require(not missing,
            f"Missing native snapshot streams {missing} in {bounds}; inspect run completion and boundaries")
    if expected_changes is not None:
        require(committed_changes == Counter(value for ids in expected_changes.values() for value in ids),
                f"Missing or duplicate native change commits in {bounds}")


def check_normal_archive(root, requests, restart, sound, snapshot_start, snapshot_end):
    with closing(sqlite3.connect((root / "events.sqlite3").as_uri() + "?mode=ro", uri=True)) as connection:
        observations = [json.loads(row[0]) for row in connection.execute(
            "SELECT observation_json FROM resource_observation_history")]
        require(len(observations) == 1 and observations[0]["kind"] == "Branches"
                and observations[0]["change"] == "Changed"
                and observations[0].get("scope", {}).get("repository_id") == 201
                and observations[0].get("key") == "fixture-0",
                f"Expected exactly one durable branch observation across restart: {observations}")
        physical = records(root / "requests.jsonl")
        changes = check_branch_observations(connection, physical, "normal", (201,))
        check_quiet_snapshots(connection, snapshot_start, snapshot_end,
                              expected_changes={} if restart else changes)
        check_graphql_archive(connection, physical, mode="normal", repositories=(201,))
        raw = connection.execute("SELECT origin, event_json FROM event_receipts").fetchall()
        require(len(raw) == (4 if restart else 2)
                and {json.loads(row[1])["id"] for row in raw} == {"e2e-push", "e2e-pr-synchronize"}
                and all(row[0] == "supplementary-live" for row in raw),
                f"Events must remain raw-only receipts, including the fresh event: {raw}")
    audio = records(root / "audio.jsonl")
    require(len(audio) == 1 and audio[0]["args"] == [str(sound)],
            f"Expected only one automatic native-change sound across restart: {audio}")
    if not restart:
        samples = branch_samples(requests, 201)
        changed = [row for (prior, before), (row, after) in zip(samples, samples[1:]) if before != after]
        require(len(changed) == 1 and audio[0]["timestamp"] >= changed[0]["timestamp"],
                "No baseline/history/Events sound may precede the fresh branch change")


def run_inline_checks(repo, env, root):
    # Pure mock data: no scheduler timing, receipt reuse or user preference stores.
    env = env.copy()
    for key in ("GH_TICKER_UI_LIVE_FIXTURES", "GH_TICKER_UI_HTTP_ADDR", "GH_TICKER_UI_ARCHIVE", "GH_TICKER_UI_SOUND"):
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
        for name in ("afplay",):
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
                    "GH_TICKER_UI_ACTIONS_CHECK", "GH_TICKER_UI_RESTART", "GH_TICKER_UI_HTTP_ADDR"):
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
    if len(sys.argv) > 1 and sys.argv[1] == "--fixture-afplay":
        sys.exit(helper(sys.argv[1].removeprefix("--fixture-")))
    try:
        main()
    except (AssertionError, ValueError, OSError, subprocess.SubprocessError) as error:
        print(f"FAIL: {error}\nInspect the guard/fixture failure above and any existing log before retrying with explicit GUI approval.\nGUI output: /tmp/gh-ticker-e2e-run{{1,2,3,4,5,6,7,8,9,10}}.log", file=sys.stderr)
        sys.exit(1)

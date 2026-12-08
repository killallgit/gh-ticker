"""Real, public-fixture loopback protocol checks; no GUI or outbound traffic."""
from contextlib import contextmanager
import copy
import http.client
import json
from pathlib import Path
import socket
import tempfile
import threading
import time
import unittest
from unittest.mock import patch

import test_e2e_check as fixtures
from test_e2e_check import e2e, graphql_row, normal_requests


def query(repositories=("widget-api",), aliases=None):
    aliases = aliases or [f"r{i}" for i in range(len(repositories))]
    return {"query": "query BranchInventories { rateLimit { cost remaining resetAt } " + " ".join(
        f'{alias}: repository(owner: "sample-org", name: "{name}") {{ databaseId refs(refPrefix: "refs/heads/", first: 100, orderBy: {{field: ALPHABETICAL, direction: ASC}}) {{ nodes {{ name target {{ oid }} }} pageInfo {{ hasNextPage }} }} }}'
        for alias, name in zip(aliases, repositories)) + " }"}


class FixtureHttpTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        (self.root / "events.json").write_text('[{"id":"public-fixture"}]')

    @contextmanager
    def server(self, **flags):
        with e2e.fixture_http(self.root, flags) as env:
            host, port = env["GH_TICKER_UI_HTTP_ADDR"].split(":")
            self.assertEqual(host, "127.0.0.1")
            connection = http.client.HTTPConnection(host, int(port), timeout=3)
            try:
                yield connection, env
            finally:
                connection.close()

    def request(self, connection, method="POST", path="/graphql", payload=None, token="fixture_token", headers=None):
        connection.request(method, path, body=json.dumps(payload or query()),
                           headers={"Authorization": f"Bearer {token}", **(headers or {})})
        response = connection.getresponse()
        raw = response.read()
        return response.status, json.loads(raw) if raw else None, dict(response.getheaders()), raw

    def test_normal_partial_error_physical_bytes_and_restart_counters(self):
        for index in range(3):
            with self.server() as (connection, _):
                status, body, _, raw = self.request(connection, payload=query(
                    ("legally-blocked-demo", "widget-api"), ("r7", "r2")))
                self.assertEqual(status, 200)
                self.assertIsNone(body["data"]["r7"])
                self.assertEqual(body["errors"][0]["path"], ["r7"])
                node = body["data"]["r2"]["refs"]["nodes"][0]
                self.assertEqual(node, {"name": "fixture-0", "target": {"oid": ("a" if index == 0 else "b") * 40}})
                self.assertEqual(body["data"]["r2"]["databaseId"], 201)
                self.assertFalse(body["data"]["r2"]["refs"]["pageInfo"]["hasNextPage"])
                rows = e2e.records(self.root / "requests.jsonl")
                self.assertEqual(len(rows), index + 1)
                self.assertEqual(bytes.fromhex(rows[-1]["body_hex"]), raw)
                self.assertEqual(rows[-1]["method"], "POST")
                self.assertEqual([member["alias"] for member in rows[-1]["aliases"]], ["r7", "r2"])
        self.assertNotIn("fixture_token", (self.root / "requests.jsonl").read_text())

    def test_graphql_primary_reset_allows_ordinary_revisits(self):
        # A year-2099 reset silently makes Rust's adaptive pacing wait days.
        from datetime import datetime, timezone
        with self.server() as (connection, _):
            _, body, _, _ = self.request(connection)
            rate = body["data"]["rateLimit"]
            seconds = (datetime.fromisoformat(rate["resetAt"].replace("Z", "+00:00"))
                       - datetime.now(timezone.utc)).total_seconds()
            self.assertTrue(3590 <= seconds <= 3601, seconds)
            self.assertEqual((rate["cost"], rate["remaining"]), (1, 4999))

    def test_burst_counters_are_per_member_per_mode_and_flags_frozen(self):
        flags = {"GH_TICKER_UI_BURST": "1"}
        with e2e.fixture_http(self.root, flags) as env:
            flags.clear()
            host, port = env["GH_TICKER_UI_HTTP_ADDR"].split(":")
            connection = http.client.HTTPConnection(host, int(port), timeout=3)
            self.addCleanup(connection.close)
            for names, versions in ((("other",), ("a",)), (("widget-api", "other"), ("a", "b"))):
                status, body, _, _ = self.request(connection, payload=query(names))
                self.assertEqual(status, 200)
                for index, version in enumerate(versions):
                    nodes = body["data"][f"r{index}"]["refs"]["nodes"]
                    self.assertEqual(len(nodes), 3)
                    self.assertEqual({node["target"]["oid"] for node in nodes}, {version * 40})
        with self.server() as (connection, _):
            _, body, _, _ = self.request(connection)
            self.assertEqual(body["data"]["r0"]["refs"]["nodes"][0]["target"]["oid"], "a" * 40)

    def test_rest_etag_events_and_budget(self):
        with self.server() as (connection, _):
            endpoint = e2e.resource_endpoint(201, "issues")
            status, body, headers, _ = self.request(connection, "GET", endpoint)
            self.assertEqual((status, body), (200, []))
            status, body, _, raw = self.request(connection, "GET", endpoint, headers={"If-None-Match": headers["ETag"]})
            self.assertEqual((status, body, raw), (304, None, b""))
            status, _, _, _ = self.request(connection, "GET", e2e.resource_endpoint(202, "branches"))
            self.assertEqual(status, 451)
            status, body, _, _ = self.request(connection, "GET", "/repos/sample-org/widget-api/events?per_page=100&page=1")
            self.assertEqual((status, body), (200, [{"id": "public-fixture"}]))
        for mode, expected in (("known", 200), ("unknown", 429)):
            with self.server(GH_TICKER_UI_BUDGET=mode) as (connection, _):
                status, _, headers, _ = self.request(connection, "GET", "/user")
                self.assertEqual(status, expected)
                self.assertEqual(headers["X-RateLimit-Remaining"], "0")
                self.assertEqual("X-RateLimit-Reset" in headers, mode == "known")
                self.assertEqual(self.request(connection, "GET", "/user/repos")[0], 500)

    def test_bad_token_query_method_and_body_bound_fail_without_sensitive_logs(self):
        with self.server() as (connection, _):
            self.assertEqual(self.request(connection, token="never-log-me")[0], 401)
            for payload in ({"query": "mutation Bad {}"}, query(("unknown",)),
                            query(("widget-api", "other"), ("r0", "r0")),
                            query(("widget-api",) * 9), {"query": "x" * 65536},
                            {"query": 'query BranchInventories { r0: repository(owner: "sample-org", name: "widget-api") {} }'},
                            {"query": query()["query"].replace("first: 100", "first: 1")}):
                self.assertEqual(self.request(connection, payload=payload)[0], 400)
            self.assertEqual(self.request(connection, path="/other")[0], 400)
        self.assertNotIn("never-log-me", (self.root / "requests.jsonl").read_text())

    def test_incomplete_body_read_is_bounded(self):
        with e2e.fixture_http(self.root, {}) as env:
            port = int(env["GH_TICKER_UI_HTTP_ADDR"].split(":")[1])
            with socket.create_connection(("127.0.0.1", port), timeout=4) as connection:
                connection.sendall(b"POST /graphql HTTP/1.0\r\nAuthorization: Bearer fixture_token\r\nContent-Length: 10\r\n\r\n{")
                response = connection.recv(4096)
                self.assertIn(b"400", response.split(b"\r\n", 1)[0])
        self.assertEqual(e2e.records(self.root / "requests.jsonl")[-1]["status"], 400)

    @contextmanager
    def slow_drip(self, env, headers=False):
        port = int(env["GH_TICKER_UI_HTTP_ADDR"].split(":")[1])
        with socket.create_connection(("127.0.0.1", port), timeout=4) as connection:
            request = (b"GET /user HTTP/1.0\r\nAuthorization: Bearer fixture_token\r\nX-Public: "
                       if headers else
                       b"POST /graphql HTTP/1.0\r\nAuthorization: Bearer fixture_token\r\nContent-Length: 65536\r\n\r\n{")
            connection.sendall(request)
            stop = threading.Event()

            def drip():
                # Bound the test itself even if server cleanup regresses.
                until = time.monotonic() + 4
                while not stop.wait(0.05) and time.monotonic() < until:
                    try:
                        connection.sendall(b" ")
                    except OSError:
                        break

            sender = threading.Thread(target=drip, name="test-slow-drip")
            sender.start()
            try:
                yield connection
            finally:
                stop.set()
                sender.join()

    def test_slow_drip_headers_and_body_have_absolute_protocol_deadline(self):
        before = set(threading.enumerate())
        for headers in (False, True):
            with self.subTest(headers=headers), self.server() as (_, env):
                with self.slow_drip(env, headers) as connection:
                    started = time.monotonic()
                    response = connection.recv(4096)
                    self.assertLess(time.monotonic() - started, 3)
                    self.assertIn(b"400", response.split(b"\r\n", 1)[0])
                # A timed-out client must not block the next ordinary request.
                host, port = env["GH_TICKER_UI_HTTP_ADDR"].split(":")
                healthy = http.client.HTTPConnection(host, int(port), timeout=3)
                try:
                    self.assertEqual(self.request(healthy, "GET", "/user")[0], 200)
                finally:
                    healthy.close()
        self.assertEqual(set(threading.enumerate()), before)
        self.assertNotIn("fixture_token", (self.root / "requests.jsonl").read_text())

    def test_shutdown_interrupts_active_slow_drip_and_joins_owned_threads(self):
        before = set(threading.enumerate())
        for headers in (False, True):
            with self.subTest(headers=headers):
                server = e2e.fixture_http(self.root, {})
                env = server.__enter__()
                try:
                    # Establish a real log before shutdown can abort a handler
                    # before dispatch (an active deadline alone is not enough).
                    host, port = env["GH_TICKER_UI_HTTP_ADDR"].split(":")
                    healthy = http.client.HTTPConnection(host, int(port), timeout=3)
                    try:
                        self.assertEqual(self.request(healthy, "GET", "/user")[0], 200)
                    finally:
                        healthy.close()
                    # Do not mistake the healthy request's timer for the drip's.
                    until = time.monotonic() + 1
                    while any(t.name == "fixture-http-deadline" for t in threading.enumerate()):
                        self.assertLess(time.monotonic(), until)
                        time.sleep(0.01)
                    with self.slow_drip(env, headers):
                        # Wait until the handler and its deadline timer are active.
                        until = time.monotonic() + 1
                        while not any(t.name == "fixture-http-deadline" for t in threading.enumerate()):
                            self.assertLess(time.monotonic(), until)
                            time.sleep(0.01)
                        started = time.monotonic()
                        server.__exit__(None, None, None)
                        self.assertLess(time.monotonic() - started, 1)
                        self.assertFalse(any(t.name.startswith("fixture-http") for t in threading.enumerate()))
                finally:
                    server.__exit__(None, None, None)
                host, port = env["GH_TICKER_UI_HTTP_ADDR"].split(":")
                with socket.socket() as connection:
                    self.assertNotEqual(connection.connect_ex((host, int(port))), 0)
        self.assertEqual(set(threading.enumerate()), before)
        self.assertNotIn("fixture_token", (self.root / "requests.jsonl").read_text())

    def test_run_gui_injects_context_address_without_real_socket_in_mocked_launch(self):
        from contextlib import nullcontext
        from unittest.mock import Mock
        env = {"GH_TICKER_E2E_ROOT": str(self.root), "GH_TICKER_UI_LIVE_FIXTURES": "1",
               "GH_TICKER_UI_SETTINGS_CHECK": "minimum"}
        injected = dict(env, GH_TICKER_UI_HTTP_ADDR="127.0.0.1:12345")
        process = Mock()
        process.wait.return_value = 0

        def launch(command, **kwargs):
            self.assertEqual(kwargs["env"], injected)
            kwargs["stdout"].write("Captured settings-minimum:\nCaptured settings-types-minimum:\nCaptured settings-bottom-minimum:\n")
            return process

        original_path = Path
        def log_path(value):
            return self.root / "run.log" if str(value).startswith("/tmp/gh-ticker-e2e-run") else original_path(value)

        with patch.object(e2e.guard, "gui_session", return_value=nullcontext()), \
                patch.object(e2e, "fixture_http", return_value=nullcontext(injected)) as server, \
                patch.object(e2e, "gui_command", return_value=nullcontext((["fixture"], injected))), \
                patch.object(e2e.subprocess, "Popen", side_effect=launch), \
                patch.object(e2e.guard, "stop_process_group") as stop, \
                patch.object(e2e, "Path", side_effect=log_path):
            e2e.run_gui(self.root, env, 8)
            server.assert_called_once_with(self.root, env)
            stop.assert_called_once_with(process)
        self.assertNotIn("GH_TICKER_UI_HTTP_ADDR", env)

    def test_owned_thread_and_listener_close_even_on_exception(self):
        before = set(threading.enumerate())
        with self.assertRaisesRegex(RuntimeError, "fixture failure"):
            with e2e.fixture_http(self.root, {}) as env:
                port = int(env["GH_TICKER_UI_HTTP_ADDR"].split(":")[1])
                raise RuntimeError("fixture failure")
        self.assertEqual(set(threading.enumerate()), before)
        with socket.socket() as connection:
            self.assertNotEqual(connection.connect_ex(("127.0.0.1", port)), 0)


class PhysicalValidatorTests(unittest.TestCase):
    def test_batched_members_count_once_for_dispatch_but_each_for_cycles(self):
        rows = [graphql_row(at, (201, 202), mode="burst", version=version)
                for at, version in ((0, "a"), (15, "b"), (30, "b"))]
        self.assertEqual(e2e.check_pacing(rows), 15)
        for repository in (201, 202):
            e2e.check_branch_samples(rows, repository, burst=True)
        rows[-1]["monotonic"] = 29.9
        with self.assertRaisesRegex(AssertionError, "Resource cycle"):
            e2e.check_pacing(rows)

    def test_alias_errors_identity_duplicates_missing_members_and_unchanged_200(self):
        for mutate in (
                lambda rows: rows[2].update(aliases=[]),
                lambda rows: rows[2]["aliases"].append(rows[2]["aliases"][0]),
                lambda rows: rows[2]["aliases"][0].update(repository=202),
                lambda rows: rows[2].update(status=304),
                lambda rows: rows[2].update(conditional=True),
                lambda rows: rows[2].update(body_hex=json.dumps({"data": {}}).encode().hex())):
            rows = copy.deepcopy(normal_requests())
            mutate(rows)
            with self.assertRaises((AssertionError, KeyError)):
                e2e.check_requests(rows)

    def test_receipt_bytes_duplicates_fabrication_and_member_state(self):
        fixture = fixtures.FrozenAppStorageSchemaTests()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        connection = fixture.database("archive.sqlite3", (201,))
        fixture.physical_evidence(connection, normal_requests())
        rows = e2e.records(fixture.root / "requests.jsonl")
        e2e.check_graphql_archive(connection, rows, "normal", (201,))
        for statement in (
                "UPDATE github_graphql_receipts SET body=CAST(body || ' ' AS BLOB) WHERE request_key='0'",
                "INSERT INTO github_graphql_receipts SELECT 'duplicate',status,body,receipt_json FROM github_graphql_receipts LIMIT 1",
                "DELETE FROM resource_state",
                "INSERT INTO resource_receipts VALUES ('github.com','101','201','\"Branches\"','fake','/repositories/201/branches',200,NULL,'now','{}',X'5b5d','{}')"):
            connection.execute("SAVEPOINT mutation")
            connection.execute(statement)
            with self.assertRaises(AssertionError):
                e2e.check_graphql_archive(connection, rows, "normal", (201,))
            connection.execute("ROLLBACK TO mutation")
            connection.execute("RELEASE mutation")


if __name__ == "__main__":
    unittest.main()

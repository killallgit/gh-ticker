"""Fixture packaging and log-validator tests: no windows, network, or user state."""
import importlib.util
import io
import json
import os
from pathlib import Path
import plistlib
import sqlite3
import subprocess
import tempfile
import unittest
from unittest.mock import Mock, patch

spec = importlib.util.spec_from_file_location(
    "e2e_check", Path(__file__).resolve().parents[1] / "scripts" / "e2e_check.py"
)
e2e = importlib.util.module_from_spec(spec)
spec.loader.exec_module(e2e)


def capture_log(counts=(1, 2, 3, 4, 6), heights=(257, 300, 352, 405, 509), target=509):
    return "\n".join(
        f"burst-{index}: Ticker actual: 420×{height}; target: 420×{target if index == 4 else height}; saved height: None; presented: {count}"
        for index, (count, height) in enumerate(zip(counts, heights))
    )


class FixtureBundleTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.target = self.root / "shared-cargo-target"
        self.binary = self.target / "debug" / "examples" / "visual_check"
        self.binary.parent.mkdir(parents=True)
        self.binary.write_bytes(b"fixture executable")
        self.binary.chmod(0o755)
        self.env = {"PATH": "/fixture/bin:/existing/bin", "GH_TICKER_UI_ARCHIVE": "/fixture/db",
                    "GH_TICKER_UI_SOUND": "/fixture/sound", "GH_TICKER_E2E_ROOT": "/fixture",
                    "GH_TICKER_UI_SETTINGS_CHECK": "minimum"}

    def test_bundle_plist_and_hard_link_identity(self):
        executable = e2e.build_fixture_bundle(self.binary, self.root)
        self.assertTrue(os.path.samefile(executable, self.binary))
        self.assertEqual(executable.name, "visual_check")
        with (executable.parents[1] / "Info.plist").open("rb") as stream:
            plist = plistlib.load(stream)
        self.assertEqual(plist["CFBundleIdentifier"], "dev.killallgit.gh-ticker")
        self.assertEqual(plist["CFBundleExecutable"], executable.name)
        self.assertEqual(plist["CFBundlePackageType"], "APPL")
        self.assertIs(plist["LSUIElement"], False)
        self.assertIs(plist["NSHighResolutionCapable"], True)

    def test_cross_filesystem_copy_preserves_executable(self):
        with patch.object(e2e.os, "link", side_effect=OSError("cross-device link")):
            executable = e2e.build_fixture_bundle(self.binary, self.root)
        self.assertFalse(os.path.samefile(executable, self.binary))
        self.assertEqual(executable.read_bytes(), self.binary.read_bytes())
        self.assertEqual(executable.stat().st_mode, self.binary.stat().st_mode)

    def cargo(self, command, **kwargs):
        self.assertEqual(kwargs["env"], self.env)
        self.assertEqual(kwargs["cwd"], self.root)
        return subprocess.CompletedProcess(command, 0, json.dumps({"target_directory": str(self.target)}))

    def test_shared_target_direct_command_env_and_cleanup_on_error(self):
        original = self.env.copy()
        with patch.object(e2e.sys, "platform", "darwin"), \
                patch.object(e2e.subprocess, "run", side_effect=self.cargo) as cargo:
            with self.assertRaisesRegex(RuntimeError, "fixture failure"):
                with e2e.gui_command(self.root, self.env, io.StringIO()) as (command, env):
                    executable = Path(command[0])
                    bundle = executable.parents[2]
                    self.assertTrue(os.path.samefile(executable, self.binary))
                    self.assertEqual(command[1:], ["--allow-gui"])
                    self.assertEqual(env, dict(original, GH_TICKER_UI_EXPECT_BUNDLE_ID=e2e.BUNDLE_ID))
                    raise RuntimeError("fixture failure")
            self.assertFalse(bundle.exists())
            self.assertTrue(self.binary.exists())
            self.assertEqual(cargo.call_args_list[1].args[0],
                             ["cargo", "build", "--locked", "--offline", "--example", "visual_check"])
        self.assertEqual(self.env, original)

    def test_actions_minimum_branch_flags_reach_bundle_unchanged(self):
        self.env["GH_TICKER_UI_ACTIONS_CHECK"] = "1"
        with patch.object(e2e.sys, "platform", "darwin"), \
                patch.object(e2e.subprocess, "run", side_effect=self.cargo):
            with e2e.gui_command(self.root, self.env, io.StringIO()) as (_, env):
                self.assertEqual(env, dict(self.env, GH_TICKER_UI_EXPECT_BUNDLE_ID=e2e.BUNDLE_ID))
                self.assertEqual(env["GH_TICKER_UI_SETTINGS_CHECK"], "minimum")
                self.assertEqual(env["GH_TICKER_UI_ACTIONS_CHECK"], "1")

    def test_nonmac_also_owns_direct_executable_not_cargo_run(self):
        with patch.object(e2e.sys, "platform", "linux"), \
                patch.object(e2e.subprocess, "run", side_effect=self.cargo) as cargo:
            with e2e.gui_command(self.root, self.env, io.StringIO()) as (command, env):
                self.assertEqual(command, [str(self.binary), "--allow-gui"])
                self.assertIs(env, self.env)
            self.assertEqual(cargo.call_count, 2)

    def test_preflight_blocks_build_launch_and_signals_for_existing_or_concurrent_apps(self):
        with patch.object(e2e.guard, "LOCK_PATH", self.root / "gui.lock"), \
                patch.object(e2e.guard, "running_apps", return_value=[]), \
                patch.object(e2e.guard, "ticker_processes", return_value=[123]), \
                patch.object(e2e, "gui_command") as command, \
                patch.object(e2e.subprocess, "Popen") as popen, \
                patch.object(e2e.os, "killpg") as killpg:
            with self.assertRaisesRegex(ValueError, "quit them manually"):
                e2e.run_gui(self.root, self.env, 3)
            with patch.object(e2e.guard, "ticker_processes", return_value=[]):
                with e2e.guard.gui_session():
                    with self.assertRaisesRegex(ValueError, "Another GUI check"):
                        e2e.run_gui(self.root, self.env, 3)
            command.assert_not_called()
            popen.assert_not_called()
            killpg.assert_not_called()

    def test_cleanup_failure_or_secondary_interrupt_preserves_bundle_and_outer_workspace(self):
        mkdtemp = tempfile.mkdtemp
        for failure in (e2e.guard.GuiCleanupError("live descendants"),
                        OSError("cannot query group"), KeyboardInterrupt()):
            with self.subTest(failure=failure):
                commands = []
                process = Mock(pid=12345)
                process.wait.side_effect = KeyboardInterrupt()

                def popen(command, **kwargs):
                    commands.append(command)
                    self.assertTrue(kwargs["start_new_session"])
                    return process

                def log_path(value):
                    return self.root / "run.log" if str(value).startswith("/tmp/gh-ticker-e2e-run") else Path(value)

                with patch.object(e2e.sys, "platform", "darwin"), \
                        patch.object(e2e.subprocess, "run", side_effect=self.cargo), \
                        patch.object(e2e.subprocess, "Popen", side_effect=popen), \
                        patch.object(e2e.guard, "gui_session"), \
                        patch.object(e2e.guard, "stop_process_group", side_effect=failure), \
                        patch.object(e2e.guard.tempfile, "mkdtemp", side_effect=lambda **kw: mkdtemp(dir=self.root, **kw)), \
                        patch.object(e2e, "Path", side_effect=log_path):
                    with self.assertRaisesRegex(e2e.guard.GuiCleanupError, "Preserved workspace.*fresh operator approval"):
                        with e2e.guard.workspace(prefix="outer-fixture-") as directory:
                            outer = Path(directory)
                            (outer / "home").mkdir()
                            e2e.run_gui(self.root, self.env, 3)
                self.assertTrue(Path(commands[0][0]).is_file())
                self.assertTrue((outer / "home").is_dir())
                self.assertTrue(self.binary.is_file())

    def test_run_gui_owns_direct_process_and_cleans_bundle_after_timeout_or_exit(self):
        for outcome in (0, 1, "timeout", "interrupt", "error", "validator"):
            with self.subTest(outcome=outcome):
                process = Mock(pid=12345)
                failure = {"timeout": subprocess.TimeoutExpired("fixture", 120),
                           "interrupt": KeyboardInterrupt(), "error": RuntimeError("wait failure")}
                process.wait.side_effect = [0 if outcome == "validator" else failure.get(outcome, outcome)]
                commands = []

                def popen(command, **kwargs):
                    commands.append(command)
                    self.assertTrue(Path(command[0]).is_file())
                    self.assertEqual(kwargs["env"], dict(self.env, GH_TICKER_UI_EXPECT_BUNDLE_ID=e2e.BUNDLE_ID))
                    self.assertTrue(kwargs["start_new_session"])
                    kwargs["stdout"].write("Captured settings-minimum:\nCaptured settings-types-minimum:\nCaptured settings-bottom-minimum:\n" if outcome == 0 else
                                             "thread 'main' panicked at fixture.rs:1:1:\nidentity failure\n")
                    return process

                def log_path(value):
                    return self.root / "run.log" if str(value).startswith("/tmp/gh-ticker-e2e-run") else Path(value)

                with patch.object(e2e.sys, "platform", "darwin"), \
                        patch.object(e2e.subprocess, "run", side_effect=self.cargo), \
                        patch.object(e2e.subprocess, "Popen", side_effect=popen), \
                        patch.object(e2e.guard, "gui_session"), \
                        patch.object(e2e.guard, "stop_process_group") as stop, \
                        patch.object(e2e, "Path", side_effect=log_path):
                    def cleanup(owned):
                        self.assertIs(owned, process)
                        self.assertTrue(Path(commands[0][0]).is_file())
                    stop.side_effect = cleanup
                    if outcome in failure:
                        with self.assertRaises(type(failure[outcome])):
                            e2e.run_gui(self.root, self.env, 3)
                    elif outcome in (1, "validator"):
                        with self.assertRaisesRegex(AssertionError, "First panic:" if outcome == 1 else "Settings captures"):
                            e2e.run_gui(self.root, self.env, 3)
                    else:
                        e2e.run_gui(self.root, self.env, 3)
                    stop.assert_called_once_with(process)
                self.assertFalse(Path(commands[0][0]).parents[2].exists())
                self.assertTrue(self.binary.exists())


class FailureExcerptTests(unittest.TestCase):
    def test_retains_first_assertion_before_long_backtrace(self):
        panic = ("thread 'main' panicked at examples/visual_check.rs:441:21:\n"
                 "assertion `left == right` failed: native proof\n"
                 "  left: (1340.0, 878.0)\n  right: (760.0, 460.0)\n")
        text = "startup\n" + panic + "stack backtrace:\n" + "frame\n" * 2000
        excerpt = e2e.failure_excerpt(text)
        self.assertIn(panic, excerpt)
        self.assertIn("Log tail:", excerpt)
        self.assertTrue(excerpt.endswith(text[-6000:]))

    def test_uses_first_not_secondary_panic(self):
        text = ("thread 'main' panicked at first.rs:1:1:\nfirst assertion\n"
                "stack backtrace:\n" + "frame\n" * 2000
                + "thread 'main' panicked at second.rs:2:2:\nsecondary panic\n")
        self.assertTrue(e2e.failure_excerpt(text).startswith(
            "First panic:\nthread 'main' panicked at first.rs:1:1:\nfirst assertion"))

    def test_nonpanic_failure_keeps_tail(self):
        text = "compiler output\n" * 2000
        self.assertEqual(e2e.failure_excerpt(text), text[-6000:])


class BurstCaptureTests(unittest.TestCase):
    def test_accepts_successive_reveals_and_settled_growth(self):
        e2e.check_burst_captures(capture_log(), "fixture")

    def test_rejects_instant_batch_after_first_row(self):
        with self.assertRaises(AssertionError):
            e2e.check_burst_captures(capture_log(counts=(1, 6, 6, 6, 6)), "fixture")

    def test_rejects_fit_starvation_until_batch_finishes(self):
        with self.assertRaises(AssertionError):
            e2e.check_burst_captures(capture_log(heights=(257, 257, 257, 257, 509)), "fixture")

    def test_rejects_clipped_settled_window(self):
        with self.assertRaises(AssertionError):
            e2e.check_burst_captures(capture_log(target=560), "fixture")


def actions_minimum_log(scale=2):
    return ("Native capture actions-minimum: actual=640×400; screenshot=640×400; "
            f"scale={scale}\nCaptured actions-minimum: {640 * scale} × {400 * scale}\n")


class ActionsMinimumTests(unittest.TestCase):
    def test_accepts_native_minimum_at_both_scales(self):
        for scale in (1, 2):
            e2e.check_actions_minimum_capture(actions_minimum_log(scale), "fixture")

    def test_rejects_missing_duplicate_or_wrong_geometry(self):
        text = actions_minimum_log()
        for invalid in ("", text + text, text.replace("actual=640", "actual=840"),
                        text.replace("screenshot=640", "screenshot=840"),
                        text.replace("1280 × 800", "1280 × 801"),
                        text.replace("scale=2", "scale=0"),
                        text + "Captured navigation-activity: 640 × 400\n"):
            with self.subTest(log=invalid), self.assertRaises(AssertionError):
                e2e.check_actions_minimum_capture(invalid, "fixture")

    def test_inline_checks_append_run_ten_and_keep_fixtures_off(self):
        env = {key: "fixture" for key in
               ("GH_TICKER_UI_LIVE_FIXTURES", "GH_TICKER_UI_HTTP_ADDR", "GH_TICKER_UI_ARCHIVE", "GH_TICKER_UI_SOUND")}
        original = env.copy()
        with patch.object(e2e, "run_gui") as run, patch.object(e2e, "records", return_value=[]):
            e2e.run_inline_checks(Path("repo"), env, Path("fixture"))
        self.assertEqual([call.args[2] for call in run.call_args_list], [7, 8, 9, 10])
        self.assertEqual(run.call_args_list[-1].args[1],
                         {"GH_TICKER_UI_ACTIONS_CHECK": "1", "GH_TICKER_UI_SETTINGS_CHECK": "minimum"})
        self.assertEqual(env, original)

    def test_inline_checks_still_reject_requests_or_audio(self):
        for after in ([{}], []):
            with patch.object(e2e, "run_gui"), \
                    patch.object(e2e, "records", side_effect=[[], [], after, [{}]]):
                with self.assertRaisesRegex(AssertionError, "must not dispatch requests or play audio"):
                    e2e.run_inline_checks(Path("repo"), {}, Path("fixture"))


def navigation_log():
    lines = []
    for name, page in e2e.NAVIGATION_CAPTURES.items():
        page = "None" if page is None else f'Some("{page}")'
        lines.extend((f"Inline {name}: page={page}; ticker=Id(1); capture=Id(1); controls=None",
                      f"Captured {name}: 840 × 640"))
    return "\n".join(lines)


class NavigationCaptureTests(unittest.TestCase):
    def test_accepts_all_inline_pages_in_one_native_window(self):
        e2e.check_navigation_captures(navigation_log(), "fixture")

    def test_rejects_separate_configuration_capture_window(self):
        for old, new in (("capture=Id(1)", "capture=Id(2)"),
                         ("ticker=Id(1); capture=Id(1)", "ticker=Id(2); capture=Id(2)"),
                         ("controls=None", "controls=Some")):
            with self.subTest(contract=new), self.assertRaises(AssertionError):
                e2e.check_navigation_captures(navigation_log().replace(old, new, 1), "fixture")

    def test_rejects_wrong_contextual_page(self):
        with self.assertRaises(AssertionError):
            e2e.check_navigation_captures(navigation_log().replace('Some("Filters")', 'Some("Settings")', 1), "fixture")

    def test_actions_and_dynamic_search_capture_pages(self):
        expected = {
            "navigation-filters-actions-open": "Filters",
            "navigation-filters-actions-closed": "Filters",
            "navigation-settings-push-all": "Settings",
            "navigation-settings-push-types": "Settings",
            "navigation-settings-push-all-restored": "Settings",
        }
        for name, page in expected.items():
            with self.subTest(capture=name):
                self.assertEqual(e2e.NAVIGATION_CAPTURES[name], page)

    def test_rejects_missing_or_duplicate_screenshots_and_page_observations(self):
        text = navigation_log()
        for name in e2e.NAVIGATION_CAPTURES:
            for prefix in ("Inline", "Captured"):
                line = next(line for line in text.splitlines() if line.startswith(f"{prefix} {name}:"))
                for invalid in (text.replace(line, ""), text + "\n" + line):
                    with self.subTest(capture=name, observation=prefix), self.assertRaises(AssertionError):
                        e2e.check_navigation_captures(invalid, "fixture")


class NativeFixtureProtocolTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.events = [{"id": "now"}, {"id": "yesterday"}]
        for filename in ("events.json", "events-other.json"):
            (self.root / filename).write_text(json.dumps(self.events))

    def dispatch(self, endpoint, etag=None, mode="normal"):
        args = [f"If-None-Match: {etag}"] if etag else []
        status, body, response_etag = e2e.fixture_response(self.root, [*args, endpoint], mode)
        row = {"endpoint": endpoint, "status": status, "etag": response_etag, "mode": mode}
        with (self.root / "requests.jsonl").open("a") as log:
            log.write(json.dumps(row) + "\n")
        return row, body

    def test_normal_branch_changes_globally_then_restart_baselines_b(self):
        endpoint = e2e.resource_endpoint(201, "branches")
        first, a = self.dispatch(endpoint)
        second, b = self.dispatch(endpoint, first["etag"])
        third, empty = self.dispatch(endpoint, second["etag"])
        restart, baseline = self.dispatch(endpoint)
        unchanged, empty_again = self.dispatch(endpoint, restart["etag"])
        self.assertEqual([row["status"] for row in (first, second, third, restart, unchanged)],
                         [200, 200, 304, 200, 304])
        self.assertEqual(a[0]["commit"]["sha"], "a" * 40)
        self.assertEqual(b[0]["commit"]["sha"], "b" * 40)
        self.assertEqual(baseline, b)
        self.assertIsNone(empty)
        self.assertIsNone(empty_again)
        self.assertNotEqual(first["etag"], second["etag"])
        self.assertEqual(second["etag"], restart["etag"])

    def test_all_other_streams_are_empty_with_distinct_page_etags(self):
        etags = set()
        for family in e2e.RESOURCE_FAMILIES[1:]:
            with self.subTest(family=family):
                endpoint = e2e.resource_endpoint(201, family)
                row, body = self.dispatch(endpoint)
                expected = {"total_count": 0, "workflow_runs": []} if family == "actions/runs" else []
                self.assertEqual(body, expected)
                etags.add(row["etag"])
                conditional, body = self.dispatch(endpoint, row["etag"])
                self.assertEqual(conditional["status"], 304)
                self.assertIsNone(body)
                wrong, body = self.dispatch(endpoint, '"wrong-stream"')
                self.assertEqual(wrong["status"], 200)
                self.assertEqual(body, expected)
        self.assertEqual(len(etags), 6)

    def test_every_blocked_resource_and_events_returns_451(self):
        endpoints = [e2e.resource_endpoint(202, family) for family in e2e.RESOURCE_FAMILIES]
        endpoints.append("/repos/sample-org/legally-blocked-demo/events?per_page=100&page=1")
        for endpoint in endpoints:
            with self.subTest(endpoint=endpoint):
                for etag in (None, '"anything"'):
                    row, _ = self.dispatch(endpoint, etag)
                    self.assertEqual(row["status"], 451)

    def test_burst_has_three_alternating_refs_per_repo_and_separate_counters(self):
        normal, _ = self.dispatch(e2e.resource_endpoint(201, "branches"))
        for repository, names in ((201, ["fixture-0", "fixture-2", "fixture-4"]),
                                  (202, ["fixture-1", "fixture-3", "fixture-5"])):
            endpoint = e2e.resource_endpoint(repository, "branches")
            first, body = self.dispatch(endpoint, mode="burst")
            self.assertEqual([ref["name"] for ref in body], names)
            self.assertEqual({ref["commit"]["sha"] for ref in body}, {"a" * 40})
            second, body = self.dispatch(endpoint, first["etag"], mode="burst")
            self.assertEqual(second["status"], 200)
            self.assertEqual({ref["commit"]["sha"] for ref in body}, {"b" * 40})
            third, _ = self.dispatch(endpoint, second["etag"], mode="burst")
            self.assertEqual(third["status"], 304)
        normal_second, body = self.dispatch(e2e.resource_endpoint(201, "branches"), normal["etag"])
        self.assertEqual(normal_second["status"], 200)
        self.assertEqual(body[0]["commit"]["sha"], "b" * 40)
        self.assertEqual({row["mode"] for row in e2e.records(self.root / "requests.jsonl")}, {"normal", "burst"})

    def test_legacy_events_are_unchanged_raw_fixture_not_synthetic_activity(self):
        endpoint = "/repos/sample-org/widget-api/events?per_page=100&page=1"
        row, body = self.dispatch(endpoint)
        self.assertEqual(body, self.events)
        row, body = self.dispatch(endpoint, row["etag"])
        self.assertEqual(row["status"], 304)
        self.assertIsNone(body)

    def test_wrong_routes_or_queries_fail_honestly(self):
        for endpoint in ("/repos/sample-org/widget-api/branches?per_page=100&page=1",
                         "/repositories/999/branches?per_page=100&page=1",
                         "/repositories/201/branches?per_page=100&page=2",
                         "/repositories/201/pulls?per_page=100&page=1",
                         "/repositories/201/not-a-resource?per_page=100&page=1"):
            with self.subTest(endpoint=endpoint):
                row, _ = self.dispatch(endpoint)
                self.assertEqual(row["status"], 500)

def graphql_row(at, repositories=(201,), version="a", mode="normal"):
    aliases, data, errors = [], {"rateLimit": {"cost": 1, "remaining": 4999, "resetAt": "2099-01-01T00:00:00Z"}}, []
    for index, repository in enumerate(repositories):
        alias = f"r{index}"
        error = mode == "normal" and repository == 202
        member = {"alias": alias, "repository": repository, "error": error}
        if error:
            data[alias] = None
            errors.append({"message": "blocked", "path": [alias]})
        else:
            indices = range(repository - 201, 6, 2) if mode == "burst" else [0]
            refs = [{"name": f"fixture-{n}", "commit": {"sha": version * 40}} for n in indices]
            member["refs"] = refs
            data[alias] = {"databaseId": repository, "refs": {"nodes": [{"name": ref["name"], "target": {"oid": ref["commit"]["sha"]}} for ref in refs], "pageInfo": {"hasNextPage": False}}}
        aliases.append(member)
    body = {"data": data}
    if errors:
        body["errors"] = errors
    return {"endpoint": "/graphql", "method": "POST", "status": 200, "conditional": False,
            "mode": mode, "aliases": aliases, "body_hex": json.dumps(body).encode().hex(),
            "monotonic": at, "timestamp": at}


def normal_requests(restart=False):
    rows = []

    def add(endpoint, at, status=200, conditional=False, etag='"page-v1"'):
        rows.append({"endpoint": endpoint, "monotonic": at, "timestamp": at,
                     "status": status, "conditional": conditional, "etag": etag, "mode": "normal"})

    add("/user", 0)
    catalog = "/user/repos?per_page=100&page=1&sort=full_name&affiliation=owner,collaborator,organization_member"
    add(catalog, 1)
    for cycle in range(3):
        for index, family in enumerate(e2e.RESOURCE_FAMILIES):
            if family == "branches":
                rows.append(graphql_row(2 + cycle * 15, (201, 202) if cycle == 0 else (201,),
                                        version="b" if restart or cycle else "a"))
                continue
            status = 200 if cycle == 0 else 304
            add(e2e.resource_endpoint(201, family), 2 + index + cycle * 15, status, cycle > 0)
    add(e2e.resource_endpoint(202, "branches"), 9, 451)
    add("/repos/sample-org/widget-api/events?per_page=100&page=1", 10)
    add("/user", 45)
    add(catalog, 46)
    rows.append(graphql_row(47, (201, 202), version="b"))
    add(e2e.resource_endpoint(202, "branches"), 48, 451)
    return sorted(rows, key=lambda row: row["monotonic"])


class NativeRequestValidatorTests(unittest.TestCase):
    def test_accepts_all_streams_and_restart_without_fixed_request_budget(self):
        for restart in (False, True):
            e2e.check_requests(normal_requests(restart))
        self.assertGreater(len(normal_requests()), 10)

    def test_rejects_pacing_missing_streams_bad_id_route_status_and_extra_discovery(self):
        originals = normal_requests()
        cases = []
        for field, value in (("endpoint", "/repos/sample-org/widget-api/branches"),
                             ("status", 500), ("monotonic", 1.5)):
            rows = [row.copy() for row in originals]
            rows[2][field] = value
            cases.append(rows)
        cases.append([row for row in originals if "/releases?" not in row["endpoint"]])
        cases.append(originals + [dict(originals[0], monotonic=60)])
        cases.append([dict(row, status=200) if row["status"] == 304 else row for row in originals])
        cases.append([dict(row, conditional=False) if row["status"] == 304 else row for row in originals])
        cases.append([row for row in originals if row["endpoint"] != "/graphql"])
        for rows in cases:
            with self.subTest(rows=rows), self.assertRaises(AssertionError):
                e2e.check_requests(rows)

    def test_rejects_fast_resource_repoll_even_with_valid_global_gap(self):
        rows = [{"endpoint": e2e.resource_endpoint(201, "branches"), "monotonic": at, "status": 200}
                for at in (1, 15.9)]
        with self.assertRaisesRegex(AssertionError, "Resource cycle"):
            e2e.check_pacing(rows)

    def test_rejects_451_retry_before_explicit_refresh(self):
        rows = normal_requests()
        second = next(row for row in rows if row["status"] == 451 and row["monotonic"] == 48)
        second["monotonic"] = 11
        rows.sort(key=lambda row: row["monotonic"])
        with self.assertRaisesRegex(AssertionError, "suspended"):
            e2e.check_requests(rows)

    def test_only_explicit_refresh_allows_early_suspended_retry(self):
        endpoint = e2e.resource_endpoint(202, "branches")
        rows = [{"endpoint": endpoint, "monotonic": 1, "status": 451},
                {"endpoint": "/user", "monotonic": 2, "status": 200},
                {"endpoint": endpoint, "monotonic": 3, "status": 451}]
        e2e.check_pacing(rows, rebaseline_blocked=True)
        for invalid in (rows, [rows[0], rows[2]]):
            with self.assertRaises(AssertionError):
                e2e.check_pacing(invalid)


class QuietSnapshotTests(unittest.TestCase):
    KINDS = ("Branches", "PullRequests", "Issues", "IssueComments",
             "ReviewComments", "WorkflowRuns", "Releases")

    def database(self):
        connection = sqlite3.connect(":memory:")
        self.addCleanup(connection.close)
        connection.execute("CREATE TABLE resource_committed_snapshots(repository_id TEXT, kind TEXT, baseline INTEGER, snapshot_json TEXT, observations_json TEXT)")
        return connection

    def add(self, connection, kind="Branches", baseline=1, ids=None, repository=201):
        connection.execute("INSERT INTO resource_committed_snapshots VALUES (?, ?, ?, ?, ?)",
                           (str(repository), json.dumps(kind), baseline,
                            "v1-sha256:" + "a" * 64, json.dumps([] if ids is None else ids)))
        return connection.execute("SELECT MAX(ROWID) FROM resource_committed_snapshots").fetchone()[0]

    def run_rows(self, connection, repositories=(201,)):
        for repository in repositories:
            for kind in self.KINDS:
                end = self.add(connection, kind, repository=repository)
        return end

    def test_fresh_partial_and_full_quiet_refresh_are_accepted(self):
        for extra in (0, 3, 7, 14):
            with self.subTest(extra=extra):
                connection = self.database()
                end = self.run_rows(connection)
                for index in range(extra):
                    end = self.add(connection, self.KINDS[index % 7])
                e2e.check_quiet_snapshots(connection, 0, end)

    def test_each_run_is_independent_with_refreshes_and_real_observation(self):
        connection = self.database()
        self.run_rows(connection, (201, 202))
        self.add(connection, baseline=0, ids=["actual-resource-id"])
        start = self.run_rows(connection, (201, 202))
        e2e.check_quiet_snapshots(connection, 0, start, repositories=(201, 202))
        end = self.run_rows(connection, (201, 202))
        e2e.check_quiet_snapshots(connection, start, end, repositories=(201, 202))

    def test_refreshed_first_run_cannot_mask_entirely_missing_restart(self):
        connection = self.database()
        self.run_rows(connection)
        start = self.run_rows(connection)
        with self.assertRaisesRegex(AssertionError, r"Missing native snapshot streams .*Branches.*ROWID \(14, 14\]"):
            e2e.check_quiet_snapshots(connection, start, start)

    def test_first_startup_or_restart_nonbaseline_cannot_be_masked_by_later_refresh(self):
        for restart in (False, True):
            with self.subTest(restart=restart):
                connection = self.database()
                start = self.run_rows(connection) if restart else 0
                self.add(connection, baseline=0)
                end = self.run_rows(connection)
                with self.assertRaisesRegex(AssertionError,
                                            rf"First native snapshot.*201/Branches.*ROWID \({start}, {end}\]"):
                    e2e.check_quiet_snapshots(connection, start, end)

    def test_nonempty_initial_or_additional_baseline_is_rejected(self):
        for additional in (False, True):
            with self.subTest(additional=additional):
                connection = self.database()
                if additional:
                    self.run_rows(connection)
                self.add(connection, ids=["actual-resource-id"])
                end = self.run_rows(connection)
                with self.assertRaisesRegex(AssertionError, r"Nonempty quiet baseline.*201/Branches.*ROWID"):
                    e2e.check_quiet_snapshots(connection, 0, end)

    def test_missing_kind_in_restart_not_masked_by_previous_refresh(self):
        connection = self.database()
        self.run_rows(connection)
        start = self.run_rows(connection)
        for kind in self.KINDS[:-1]:
            end = self.add(connection, kind)
        with self.assertRaisesRegex(AssertionError, r"Missing native snapshot streams.*201, 'Releases'.*ROWID \(14, 20\]"):
            e2e.check_quiet_snapshots(connection, start, end)

    def test_missing_or_invalid_metadata_in_any_run_row_is_rejected(self):
        for metadata in (None, 2, -1):
            for additional in (False, True):
                with self.subTest(metadata=metadata, additional=additional):
                    connection = self.database()
                    start = self.run_rows(connection)
                    if additional:
                        self.run_rows(connection)
                    self.add(connection, baseline=metadata)
                    end = self.run_rows(connection)
                    with self.assertRaisesRegex(AssertionError, r"explicit baseline 0/1.*201/Branches.*ROWID"):
                        e2e.check_quiet_snapshots(connection, start, end)

    def test_end_boundary_excludes_later_bad_rows_but_not_missing_streams(self):
        connection = self.database()
        end = self.run_rows(connection)
        self.add(connection, baseline=None)
        e2e.check_quiet_snapshots(connection, 0, end)
        with self.assertRaisesRegex(AssertionError, r"Missing.*Releases.*ROWID \(0, 6\]"):
            e2e.check_quiet_snapshots(connection, 0, end - 1)

    def test_unexpected_stream_names_actual_scope_and_bounds(self):
        connection = self.database()
        end = self.add(connection, repository=999)
        with self.assertRaisesRegex(AssertionError, r"Unexpected stream 999/Branches.*ROWID \(0, 1\]"):
            e2e.check_quiet_snapshots(connection, 0, end)

    def test_normal_main_captures_boundaries_before_and_after_each_run(self):
        calls = []
        boundaries = iter((0, 10, 10, 17))

        def boundary(database):
            value = next(boundaries)
            calls.append(("boundary", value))
            self.assertEqual(database.name, "events.sqlite3")
            return value

        def run(repo, env, number):
            calls.append(("run", number))
            if number == 3:
                raise RuntimeError("stop before unrelated scenarios")

        with patch.object(e2e.sys, "argv", ["e2e_check.py", "--allow-gui"]), \
                patch.object(e2e.sys, "platform", "darwin"), \
                patch.object(e2e, "snapshot_boundary", side_effect=boundary), \
                patch.object(e2e, "run_gui", side_effect=run), \
                patch.object(e2e, "check_requests", return_value="fixture"), \
                patch.object(e2e, "check_normal_archive") as archive, \
                patch.object(e2e.sqlite3, "connect") as connect:
            # The post-restart raw/dedupe query stays intact and is supplied its
            # exact expected fixture receipts, without starting any native app.
            connect.return_value.execute.return_value.fetchall.return_value = [
                (json.dumps({"id": event_id}),) for _ in range(2)
                for event_id in ("e2e-push", "e2e-pr-synchronize")]
            with self.assertRaisesRegex(RuntimeError, "stop before unrelated"):
                e2e.main()
        self.assertEqual(calls, [("boundary", 0), ("run", 1), ("boundary", 10),
                                 ("boundary", 10), ("run", 2), ("boundary", 17), ("run", 3)])
        self.assertEqual([call.args[4:] for call in archive.call_args_list], [(0, 10), (10, 17)])
        self.assertEqual([call.args[2] for call in archive.call_args_list], [False, True])

    def test_boundary_reader_fresh_and_existing_archive(self):
        with tempfile.TemporaryDirectory() as directory:
            database = Path(directory) / "fixture.sqlite3"
            self.assertEqual(e2e.snapshot_boundary(database), 0)
            self.assertFalse(database.exists())
            with sqlite3.connect(database) as connection:
                self.addCleanup(connection.close)
                connection.execute("CREATE TABLE resource_committed_snapshots (value TEXT)")
                self.assertEqual(e2e.snapshot_boundary(database), 0)
                connection.execute("INSERT INTO resource_committed_snapshots VALUES ('snapshot')")
                connection.commit()
                self.assertEqual(e2e.snapshot_boundary(database), 1)


# Freeze the actual EventArchive tables used by this harness (not an invented
# resource_metadata table). The kind column stores JSON strings, including quotes.
FROZEN_APP_STORAGE_SCHEMA = """
CREATE TABLE event_receipts (
 id INTEGER PRIMARY KEY, received_at_unix_ms INTEGER NOT NULL,
 source TEXT NOT NULL, origin TEXT NOT NULL, event_json TEXT NOT NULL);
CREATE TABLE resource_receipts (
 host TEXT NOT NULL, account_id TEXT NOT NULL, repository_id TEXT NOT NULL,
 kind TEXT NOT NULL, request_key TEXT NOT NULL, endpoint TEXT NOT NULL,
 status INTEGER NOT NULL, etag TEXT, observed_at TEXT NOT NULL,
 scope_json TEXT NOT NULL, body BLOB NOT NULL, receipt_json TEXT NOT NULL,
 PRIMARY KEY(host, account_id, repository_id, kind, request_key));
CREATE TABLE github_graphql_receipts (
 request_key TEXT PRIMARY KEY, status INTEGER NOT NULL,
 body BLOB NOT NULL, receipt_json TEXT NOT NULL);
CREATE TABLE resource_state (
 host TEXT NOT NULL, account_id TEXT NOT NULL, repository_id TEXT NOT NULL,
 kind TEXT NOT NULL, resource_key TEXT NOT NULL, version TEXT NOT NULL,
 record_json TEXT NOT NULL,
 PRIMARY KEY(host, account_id, repository_id, kind, resource_key));
CREATE TABLE resource_committed_snapshots (
 host TEXT NOT NULL, account_id TEXT NOT NULL, repository_id TEXT NOT NULL,
 kind TEXT NOT NULL, token TEXT NOT NULL, snapshot_json TEXT NOT NULL,
 observations_json TEXT NOT NULL, baseline INTEGER,
 PRIMARY KEY(host, account_id, repository_id, kind, token));
CREATE TABLE resource_observation_history (
 id INTEGER PRIMARY KEY AUTOINCREMENT, account_id TEXT NOT NULL,
 observed_at TEXT NOT NULL, observation_json TEXT NOT NULL);
"""


class FrozenAppStorageSchemaTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def database(self, name, repositories):
        connection = sqlite3.connect(self.root / name)
        self.addCleanup(connection.close)
        connection.executescript(FROZEN_APP_STORAGE_SCHEMA)
        for repository in repositories:
            for kind in ("Branches", "PullRequests", "Issues", "IssueComments",
                         "ReviewComments", "WorkflowRuns", "Releases"):
                connection.execute("INSERT INTO resource_committed_snapshots VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                                   ("github.com", "101", str(repository), json.dumps(kind), "baseline",
                                    "v1-sha256:" + "a" * 64, "[]", 1))
        return connection

    def observation(self, connection, repository=201, key="fixture-0"):
        observation = {"scope": {"repository_id": repository}, "key": key,
                       "kind": "Branches", "change": "Changed",
                       "raw": {"name": key, "commit": {"sha": "b" * 40},
                               "_graphql": {"public": "metadata"}}}
        rowid = connection.execute(
            "INSERT INTO resource_observation_history VALUES (NULL, '101', 'now', '{}')").lastrowid
        observation["id"] = f"resource:{rowid}"
        connection.execute("UPDATE resource_observation_history SET observation_json=? WHERE id=?",
                           (json.dumps(observation), rowid))
        return observation

    def change_commit(self, connection, observations):
        repository = observations[0]["scope"]["repository_id"]
        connection.execute("INSERT INTO resource_committed_snapshots VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                           ("github.com", "101", str(repository), json.dumps("Branches"), "changed",
                            "v1-sha256:" + "b" * 64,
                            json.dumps([row["id"] for row in observations]), 0))

    def physical_evidence(self, connection, requests):
        with (self.root / "requests.jsonl").open("a") as log:
            for row in requests:
                log.write(json.dumps(row) + "\n")
                if row["endpoint"] != "/graphql":
                    continue
                connection.execute("INSERT INTO github_graphql_receipts VALUES (?, ?, ?, '{}')",
                                   (str(connection.execute("SELECT COUNT(*) FROM github_graphql_receipts").fetchone()[0]), row["status"], bytes.fromhex(row["body_hex"])))
                for member in row["aliases"]:
                    if member["error"]:
                        continue
                    for ref in member["refs"]:
                        record = {"key": ref["name"], "raw": ref}
                        connection.execute("INSERT OR REPLACE INTO resource_state VALUES ('github.com', '101', ?, ?, ?, ?, ?)",
                                           (str(member["repository"]), json.dumps("Branches"), ref["name"], ref["commit"]["sha"], json.dumps(record)))
        connection.commit()

    def test_normal_archive_proves_raw_only_events_and_one_observation_across_restart(self):
        connection = self.database("events.sqlite3", (201,))
        observation = self.observation(connection)
        self.change_commit(connection, [observation])
        for event_id in ("e2e-push", "e2e-pr-synchronize"):
            connection.execute("INSERT INTO event_receipts VALUES (NULL, 1, 'github', 'supplementary-live', ?)",
                               (json.dumps({"id": event_id}),))
        connection.commit()
        sound = self.root / "quiet.wav"
        (self.root / "audio.jsonl").write_text(json.dumps({"timestamp": 18, "args": [str(sound)]}) + "\n")
        self.physical_evidence(connection, normal_requests())
        e2e.check_normal_archive(self.root, normal_requests(), False, sound, 0, 8)
        connection.execute("INSERT INTO event_receipts SELECT NULL, received_at_unix_ms, source, origin, event_json FROM event_receipts")
        connection.execute("INSERT INTO resource_committed_snapshots SELECT host, account_id, repository_id, kind, 'restart', snapshot_json, observations_json, baseline FROM resource_committed_snapshots WHERE baseline=1")
        connection.commit()
        self.physical_evidence(connection, normal_requests(True))
        e2e.check_normal_archive(self.root, normal_requests(True), True, sound, 8, 15)
        connection.execute("INSERT INTO resource_observation_history VALUES (NULL, '101', 'later', ?)",
                           (json.dumps(observation),))
        connection.commit()
        with self.assertRaisesRegex(AssertionError, "exactly one"):
            e2e.check_normal_archive(self.root, normal_requests(True), True, sound, 8, 15)

    def test_native_change_payloads_and_commit_ids_match_physical_aliases(self):
        for burst in (False, True):
            with self.subTest(burst=burst):
                repositories = (201, 202) if burst else (201,)
                mode = "burst" if burst else "normal"
                connection = self.database(f"proof-{mode}.sqlite3", repositories)
                requests = ([graphql_row(at, repositories, version=version, mode=mode)
                             for at, version in ((0, "a"), (15, "b"), (30, "b"))]
                            if burst else normal_requests())
                for repository in repositories:
                    keys = [f"fixture-{i}" for i in range(repository - 201, 6, 2)] if burst else ["fixture-0"]
                    self.change_commit(connection, [self.observation(connection, repository, key) for key in keys])
                self.physical_evidence(connection, requests)
                def check():
                    end = connection.execute("SELECT MAX(ROWID) FROM resource_committed_snapshots").fetchone()[0]
                    changes = e2e.check_branch_observations(connection, requests, mode, repositories)
                    e2e.check_quiet_snapshots(connection, 0, end, repositories, expected_changes=changes)
                    e2e.check_graphql_archive(connection, requests, mode, repositories)

                check()
                original = json.loads(connection.execute(
                    "SELECT observation_json FROM resource_observation_history WHERE id=1").fetchone()[0])
                for field, value in (("raw", None), ("raw", {}),
                                     ("raw", {"name": original["key"], "commit": {"sha": "a" * 40}}),
                                     ("raw", {"name": "wrong-native-name", "commit": {"sha": "b" * 40}}),
                                     ("raw", {"name": original["key"], "commit": {}}),
                                     ("id", "resource:999"), ("id", None)):
                    with self.subTest(field=field, value=value):
                        connection.execute("SAVEPOINT mutation")
                        observation = dict(original, **{field: value})
                        connection.execute("UPDATE resource_observation_history SET observation_json=? WHERE id=1",
                                           (json.dumps(observation),))
                        with self.assertRaises(AssertionError):
                            check()
                        connection.execute("ROLLBACK TO mutation")
                        connection.execute("RELEASE mutation")
                ids = json.loads(connection.execute(
                    "SELECT observations_json FROM resource_committed_snapshots WHERE token='changed' LIMIT 1").fetchone()[0])
                mutations = [("DELETE FROM resource_committed_snapshots WHERE token='changed'", ())]
                for value in ([], ids + ids, ["resource:999"], ids[:-1], "resource:1"):
                    mutations.append(("UPDATE resource_committed_snapshots SET observations_json=? WHERE token='changed' AND repository_id='201'", (json.dumps(value),)))
                mutations.extend([
                    ("UPDATE resource_committed_snapshots SET kind='\"Issues\"' WHERE token='changed'", ()),
                    ("INSERT INTO resource_committed_snapshots SELECT host, account_id, repository_id, kind, 'duplicate', snapshot_json, observations_json, baseline FROM resource_committed_snapshots WHERE token='changed'", ())])
                for statement, args in mutations:
                    with self.subTest(statement=statement, args=args):
                        connection.execute("SAVEPOINT mutation")
                        connection.execute(statement, args)
                        with self.assertRaises(AssertionError):
                            check()
                        connection.execute("ROLLBACK TO mutation")
                        connection.execute("RELEASE mutation")
                # Manual Refresh can add any number of quiet baselines after
                # the real change, without losing its independently linked IDs.
                connection.execute("INSERT INTO resource_committed_snapshots SELECT host, account_id, repository_id, kind, 'refresh', snapshot_json, observations_json, baseline FROM resource_committed_snapshots WHERE baseline=1")
                check()

    def test_baseline_audio_is_rejected_even_if_final_total_is_one(self):
        connection = self.database("events.sqlite3", (201,))
        self.change_commit(connection, [self.observation(connection)])
        for event_id in ("e2e-push", "e2e-pr-synchronize"):
            connection.execute("INSERT INTO event_receipts VALUES (NULL, 1, 'github', 'supplementary-live', ?)",
                               (json.dumps({"id": event_id}),))
        connection.commit()
        sound = self.root / "quiet.wav"
        (self.root / "audio.jsonl").write_text(json.dumps({"timestamp": 5, "args": [str(sound)]}) + "\n")
        self.physical_evidence(connection, normal_requests())
        with self.assertRaisesRegex(AssertionError, "No baseline/history/Events sound"):
            e2e.check_normal_archive(self.root, normal_requests(), False, sound, 0, 8)

    def test_burst_checks_native_observations_and_json_encoded_kind_receipts(self):
        connection = self.database("burst.sqlite3", (201, 202))
        requests = []
        requests.append({"endpoint": "/user", "monotonic": 0, "status": 200, "mode": "burst"})
        requests.append({"endpoint": "/user/repos?per_page=100&page=1&sort=full_name&affiliation=owner,collaborator,organization_member",
                         "monotonic": 1, "status": 200, "mode": "burst"})
        for index, repository in enumerate((201, 202)):
            for offset, family in enumerate(e2e.RESOURCE_FAMILIES[1:]):
                requests.append({"endpoint": e2e.resource_endpoint(repository, family),
                                 "monotonic": 2 + index * 7 + offset, "status": 200,
                                 "conditional": False, "mode": "burst"})
            observations = [self.observation(connection, repository, f"fixture-{index + ref * 2}")
                            for ref in range(3)]
            self.change_commit(connection, observations)
        requests.extend(graphql_row(at, (201, 202), version=version, mode="burst")
                        for at, version in ((15, "a"), (30, "b"), (45, "b")))
        connection.commit()
        requests.sort(key=lambda row: row["monotonic"])
        snapshots = connection.execute("SELECT * FROM resource_committed_snapshots").fetchall()
        connection.execute("DELETE FROM resource_committed_snapshots")
        connection.commit()

        def native_stub(*_):
            connection.executemany("INSERT INTO resource_committed_snapshots VALUES (?, ?, ?, ?, ?, ?, ?, ?)", snapshots)
            connection.commit()
            self.physical_evidence(connection, requests)
            return "fixture-log"

        with patch.object(e2e, "run_gui", side_effect=native_stub):
            result = e2e.run_burst(Path("repo"), {}, self.root, [{"repo": {}}])
        self.assertIn("six durable resource observations", result)
        # There need not be six legacy event_receipts (indeed there are none here).
        self.assertEqual(connection.execute("SELECT COUNT(*) FROM event_receipts").fetchone()[0], 0)


if __name__ == "__main__":
    unittest.main()

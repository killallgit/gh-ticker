from contextlib import redirect_stderr, redirect_stdout
import importlib.util
import io
import json
import os
from pathlib import Path
import plistlib
import stat
import subprocess
import tempfile
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "bundle_macos.py"
spec = importlib.util.spec_from_file_location("bundle_macos", SCRIPT)
bundle_macos = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bundle_macos)


@unittest.skipUnless(os.name == "posix", "macOS bundles require POSIX executable modes")
class BundleTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.binary = self.root / "dummy"
        self.binary.write_text("#!/bin/sh\nexit 0\n")
        self.binary.chmod(0o751)
        self.output = self.root / "bundle" / "GH Ticker.app"

    def build(self):
        bundle_macos.build_bundle(self.binary, self.output, "1.2.3")
        return self.output / "Contents"

    def test_metadata_and_layout(self):
        contents = self.build()
        with (contents / "Info.plist").open("rb") as stream:
            info = plistlib.load(stream)
        self.assertEqual(info["CFBundleIdentifier"], "dev.killallgit.gh-ticker")
        self.assertEqual(info["CFBundlePackageType"], "APPL")
        self.assertEqual(info["CFBundleName"], "GH Ticker")
        self.assertEqual(info["CFBundleDisplayName"], "GH Ticker")
        self.assertEqual(info["CFBundleExecutable"], "gh-ticker")
        self.assertEqual(info["CFBundleVersion"], "1.2.3")
        self.assertEqual(info["CFBundleShortVersionString"], "1.2.3")
        native = contents / "MacOS" / "gh-ticker-bin"
        self.assertEqual(native.read_bytes(), self.binary.read_bytes())
        self.assertEqual(stat.S_IMODE(native.stat().st_mode), 0o751)
        launcher = contents / "MacOS" / "gh-ticker"
        self.assertTrue(os.access(launcher, os.X_OK))
        self.assertEqual(
            {p.relative_to(self.output).as_posix() for p in self.output.rglob("*") if p.is_file()},
            {"Contents/Info.plist", "Contents/MacOS/gh-ticker", "Contents/MacOS/gh-ticker-bin"},
        )

    def test_launcher_forwards_arguments_and_extends_inherited_path(self):
        contents = self.build()
        # Replace only the neighboring dummy binary, never launch the native app.
        native = contents / "MacOS" / "gh-ticker-bin"
        native.write_text('#!/bin/sh\nprintf "%s\\n" "$PATH" "$#" "$@"\nexit 23\n')
        launcher = contents / "MacOS" / "gh-ticker"
        original_environment = dict(os.environ)
        for inherited in ("/custom tools/bin:/usr/bin", ""):
            with self.subTest(path=inherited):
                result = subprocess.run(
                    [str(launcher), "two words", "", "*", "$(not-a-command)"],
                    env={"PATH": inherited}, capture_output=True, text=True,
                    cwd=self.root,
                )
                expected_path = (inherited or "/usr/bin:/bin:/usr/sbin:/sbin") + ":/opt/homebrew/bin:/usr/local/bin"
                self.assertEqual(result.returncode, 23)
                self.assertEqual(result.stderr, "")
                self.assertEqual(result.stdout.splitlines(), [expected_path, "4", "two words", "", "*", "$(not-a-command)"])
        self.assertEqual(dict(os.environ), original_environment)

    def test_rerun_updates_owned_files_without_deleting_other_files(self):
        contents = self.build()
        sentinel = contents / "keep.txt"
        sentinel.write_text("untouched")
        self.binary.write_text("#!/bin/sh\nexit 7\n")
        bundle_macos.build_bundle(self.binary, self.output, "2.0.0")
        self.assertEqual(sentinel.read_text(), "untouched")
        self.assertEqual((contents / "MacOS" / "gh-ticker-bin").read_bytes(), self.binary.read_bytes())
        with (contents / "Info.plist").open("rb") as stream:
            self.assertEqual(plistlib.load(stream)["CFBundleVersion"], "2.0.0")

    def test_refuses_symlink_destination_without_touching_target(self):
        contents = self.build()
        outside = self.root / "outside"
        outside.write_text("untouched")
        plist = contents / "Info.plist"
        plist.unlink()
        plist.symlink_to(outside)
        with self.assertRaises(ValueError):
            self.build()
        self.assertEqual(outside.read_text(), "untouched")

    def test_refuses_symlink_bundle_directory(self):
        outside = self.root / "outside"
        outside.mkdir()
        self.output.parent.mkdir()
        self.output.symlink_to(outside, target_is_directory=True)
        with self.assertRaises(ValueError):
            self.build()
        self.assertEqual(list(outside.iterdir()), [])

    def run_main_with_artifacts(self, target, messages):
        metadata = {
            "packages": [{"id": "ticker-package", "name": "gh-ticker", "version": "3.2.1"}],
            "target_directory": str(target),
        }
        stdout, stderr = io.StringIO(), io.StringIO()
        with patch.object(bundle_macos.platform, "system", return_value="Darwin"), \
             patch.object(bundle_macos.subprocess, "run") as run, \
             redirect_stdout(stdout), redirect_stderr(stderr):
            run.side_effect = [
                subprocess.CompletedProcess([], 0, json.dumps(metadata)),
                subprocess.CompletedProcess([], 0, "\n".join(json.dumps(message) for message in messages)),
            ]
            bundle_macos.main()
        return run, stdout.getvalue(), stderr.getvalue()

    def artifact(self, executable, **overrides):
        return {
            "reason": "compiler-artifact",
            "package_id": "ticker-package",
            "target": {"name": "gh-ticker", "kind": ["bin"]},
            "executable": str(executable) if executable else None,
            **overrides,
        }

    def test_main_uses_configured_target_artifact_even_with_stale_host_binary(self):
        target = self.root / "custom target"
        stale = target / "release" / "gh-ticker"
        stale.parent.mkdir(parents=True)
        stale.write_text("stale host binary")
        stale.chmod(0o755)
        executable = target / "aarch64-apple-darwin" / "release" / "gh-ticker"
        executable.parent.mkdir(parents=True)
        executable.write_bytes(self.binary.read_bytes())
        executable.chmod(0o751)
        messages = [
            {"reason": "compiler-message", "message": {"rendered": "warning: example\n"}},
            self.artifact(executable),
            self.artifact(stale, package_id="another-package"),
            self.artifact(stale, target={"name": "other-bin", "kind": ["bin"]}),
            self.artifact(stale, target={"name": "gh-ticker", "kind": ["lib"]}),
            self.artifact(None),
            {"reason": "build-finished", "success": True},
        ]
        run, stdout, stderr = self.run_main_with_artifacts(target, messages)
        output = target / "bundle" / "GH Ticker.app"
        self.assertEqual((output / "Contents/MacOS/gh-ticker-bin").read_bytes(), executable.read_bytes())
        self.assertEqual(stdout, f"{output}\n")
        self.assertEqual(stderr, "warning: example\n")
        with (output / "Contents/Info.plist").open("rb") as stream:
            self.assertEqual(plistlib.load(stream)["CFBundleVersion"], "3.2.1")
        self.assertEqual(run.call_args_list[0].args[0], ["cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"])
        self.assertEqual(run.call_args_list[1].args[0], ["cargo", "build", "--locked", "--offline", "--release", "--bin", "gh-ticker", "--message-format=json-render-diagnostics"])
        for call in run.call_args_list:
            self.assertTrue(call.kwargs["check"])
            self.assertEqual(call.kwargs["cwd"], SCRIPT.parents[1])
        self.assertEqual(run.call_args_list[1].kwargs["stdout"], subprocess.PIPE)
        self.assertNotIn("stderr", run.call_args_list[1].kwargs)

    def test_main_rejects_missing_executable_artifact_without_using_stale_binary(self):
        target = self.root / "target"
        stale = target / "release" / "gh-ticker"
        stale.parent.mkdir(parents=True)
        stale.write_bytes(self.binary.read_bytes())
        stale.chmod(0o755)
        with self.assertRaisesRegex(SystemExit, "Cargo did not report a gh-ticker binary executable"):
            self.run_main_with_artifacts(target, [self.artifact(None)])
        self.assertFalse((target / "bundle").exists())

    def test_main_rejects_non_macos_before_running_cargo(self):
        with patch.object(bundle_macos.platform, "system", return_value="Linux"), \
             patch.object(bundle_macos.subprocess, "run") as run:
            with self.assertRaises(SystemExit):
                bundle_macos.main()
        run.assert_not_called()


if __name__ == "__main__":
    unittest.main()

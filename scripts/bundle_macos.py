"""Build an unsigned local macOS app bundle, without installing or launching it."""

import json
from pathlib import Path
import platform
import plistlib
import shutil
import subprocess
import sys


LAUNCHER = '''#!/bin/sh
PATH="${PATH:-/usr/bin:/bin:/usr/sbin:/sbin}:/opt/homebrew/bin:/usr/local/bin"
export PATH
exec "${0%/*}/gh-ticker-bin" "$@"
'''


def build_bundle(binary, output, version):
    """Copy an executable into a bundle; overwrite only the three owned files."""
    binary = Path(binary)
    output = Path(output)
    contents = output / "Contents"
    macos = contents / "MacOS"
    plist = contents / "Info.plist"
    launcher = macos / "gh-ticker"
    native = macos / "gh-ticker-bin"

    # Never follow destination symlinks or recursively delete a caller's directory.
    for path in (output, contents, macos, plist, launcher, native):
        if path.is_symlink():
            raise ValueError(f"Refusing symlink destination: {path}")
    if not binary.is_file():
        raise ValueError(f"Not an executable file: {binary}")
    if not binary.stat().st_mode & 0o111:
        raise ValueError(f"Missing executable mode: {binary}")

    macos.mkdir(parents=True, exist_ok=True)
    shutil.copy2(binary, native)
    launcher.write_text(LAUNCHER, encoding="utf-8")
    launcher.chmod(0o755)
    with plist.open("wb") as stream:
        plistlib.dump({
            "CFBundleIdentifier": "dev.killallgit.gh-ticker",
            "CFBundlePackageType": "APPL",
            "CFBundleName": "GH Ticker",
            "CFBundleDisplayName": "GH Ticker",
            "CFBundleExecutable": "gh-ticker",
            "CFBundleVersion": version,
            "CFBundleShortVersionString": version,
            "CFBundleInfoDictionaryVersion": "6.0",
        }, stream)


def main():
    if platform.system() != "Darwin":
        raise SystemExit("macOS app packaging requires Darwin")
    root = Path(__file__).resolve().parents[1]
    result = subprocess.run(
        ["cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version", "1"],
        cwd=root, check=True, capture_output=True, text=True,
    )
    metadata = json.loads(result.stdout)
    package = next(package for package in metadata["packages"] if package["name"] == "gh-ticker")
    target = Path(metadata["target_directory"])
    result = subprocess.run(
        ["cargo", "build", "--locked", "--offline", "--release", "--bin", "gh-ticker",
         "--message-format=json-render-diagnostics"],
        cwd=root, check=True, stdout=subprocess.PIPE, text=True,
    )
    binary = None
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-message":
            rendered = message.get("message", {}).get("rendered")
            if rendered:
                print(rendered, end="", file=sys.stderr)
        elif (
            message.get("reason") == "compiler-artifact"
            and message.get("package_id") == package["id"]
            and message.get("target", {}).get("name") == "gh-ticker"
            and "bin" in message.get("target", {}).get("kind", [])
            and message.get("executable")
        ):
            binary = Path(message["executable"])
    if binary is None:
        raise SystemExit("Cargo did not report a gh-ticker binary executable")
    output = target / "bundle" / "GH Ticker.app"
    build_bundle(binary, output, package["version"])
    print(output)


if __name__ == "__main__":
    main()

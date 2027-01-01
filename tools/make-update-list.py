"""Write `latest.json`, the list installed apps read to find a new version, from the signed packages of a release.

    python3 tools/make-update-list.py DIR --repo OWNER/REPO --tag vX.Y.Z --notes notes.md

DIR holds what will be in the Release: the packages and, for each one that an app installs by itself, its `.sig` (from `tauri signer
sign --app-version X.Y.Z`). `latest.json` is written there. Exits 1, and writes nothing, when a file is missing or not expected, or when a
signature is not of the key the app knows, of that file and of that version: installed apps would refuse the package. Needs `minisign`.

Linux has one key for each kind of package and no `linux-x86_64`, which an install of another kind would fall back to and then get a file it
cannot install. macOS and Windows have the key of the versions up to 0.4 and the one with the kind of package, which those versions try first.
Each entry has the `size` in bytes, which the app shows before the download.
"""

import argparse
import base64
import datetime
import json
import re
import subprocess
import sys
import tempfile
import urllib.parse
from collections.abc import Callable
from pathlib import Path

KEY_FILE = Path(__file__).resolve().parents[1] / "apps" / "desktop" / "src" / "update" / "package.rs"
NAME = "Twinlex.PDF_{version}{ending}"
# End of the file name -> its keys in the list. None: for people to download, no app installs it by itself.
PACKAGES: dict[str, list[str] | None] = {
    "_aarch64.dmg": None,
    "_aarch64.app.tar.gz": ["darwin-aarch64", "darwin-aarch64-app"],
    "_x64-setup.exe": ["windows-x86_64", "windows-x86_64-nsis"],
    "_amd64.AppImage": ["linux-x86_64-appimage"],
    "_amd64.deb": ["linux-x86_64-deb"],
}


def public_key(source: str) -> str:
    """The key in the app's source: base64 of a minisign key file, whose second line is the key."""
    found = re.search(r'pub const KEY: &str = "([^"]+)"', source)
    if not found:
        raise SystemExit(f"no KEY in {KEY_FILE}")
    return base64.b64decode(found[1]).decode().splitlines()[1]


def verify(package: Path, signature: str, key: str) -> str:
    """What is wrong with a signature, empty when it is good. `signature` is the text of a minisign file."""
    with tempfile.TemporaryDirectory() as tmp:
        sig = Path(tmp, "sig")
        sig.write_text(signature)
        done = subprocess.run(["minisign", "-V", "-P", key, "-m", package, "-x", sig], capture_output=True, text=True)
    return "" if done.returncode == 0 else (done.stderr or done.stdout).strip()


def signed_version(signature: str) -> str | None:
    """The version in the trusted comment, which the signature covers."""
    comment = next((line for line in signature.splitlines() if line.startswith("trusted comment: ")), "")
    fields = comment.removeprefix("trusted comment: ").split("\t")
    return next((f.removeprefix("version:") for f in fields if f.startswith("version:")), None)


def make(folder: Path, repo: str, tag: str, check: Callable[[Path, str], str]) -> tuple[list[str], dict]:
    """Returns what is wrong with the folder, and the platforms of the list."""
    version = tag.removeprefix("v")
    problems: list[str] = []
    platforms: dict[str, dict] = {}
    expected = set()
    for ending, keys in PACKAGES.items():
        package = folder / NAME.format(version=version, ending=ending)
        sig = package.with_name(package.name + ".sig")
        wanted = [package] if keys is None else [package, sig]
        expected |= {p.name for p in wanted}
        missing = [p.name for p in wanted if not p.is_file() or not p.stat().st_size]
        problems += [f"missing or empty: {name}" for name in missing]
        if missing or keys is None:
            continue
        encoded = sig.read_text().strip()
        signature = base64.b64decode(encoded).decode()
        if wrong := check(package, signature):
            problems.append(f"{sig.name}: {wrong}")
        if (signed := signed_version(signature)) != version:
            problems.append(f"{sig.name}: signed for version {signed}, not {version}")
        url = f"https://github.com/{repo}/releases/download/{tag}/{urllib.parse.quote(package.name)}"
        platforms |= {key: {"signature": encoded, "url": url, "size": package.stat().st_size} for key in keys}
    problems += [f"not expected: {p.name}" for p in sorted(folder.iterdir()) if p.name not in expected]
    return problems, platforms


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("folder", type=Path)
    parser.add_argument("--repo", required=True)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--notes", required=True, type=Path)
    args = parser.parse_args()

    key = public_key(KEY_FILE.read_text())
    problems, platforms = make(args.folder, args.repo, args.tag, lambda package, signature: verify(package, signature, key))
    for problem in problems:
        print(f"::error::{problem}")
    if problems:
        return 1
    now = datetime.datetime.now(datetime.UTC).isoformat(timespec="seconds").replace("+00:00", "Z")
    listed = {"version": args.tag.removeprefix("v"), "notes": args.notes.read_text().strip(), "pub_date": now, "platforms": platforms}
    (args.folder / "latest.json").write_text(json.dumps(listed, indent=2, ensure_ascii=False) + "\n")
    print(f"latest.json: {', '.join(platforms)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

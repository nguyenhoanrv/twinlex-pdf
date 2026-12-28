"""Check a draft Release before it is published: every platform's files are there and `latest.json` has the right update keys.

    python3 tools/release-check.py --assets assets.json --manifest latest.json --repo OWNER/REPO --tag vX.Y.Z --out fixed.json [--arm64]

`assets.json` is `{"assets": [{"name", "id", "size"}]}` of the Release; `latest.json` is the manifest `tauri-action` wrote. Exit codes: 0 all good
(`--out` is written only when the manifest had to be changed), 1 something is missing or wrong that this script cannot repair.

The Linux update keys are decided here, not left to the bundler: the AppImage and the `.deb` each update themselves with
their own file, so `latest.json` holds `linux-x86_64-appimage` and `linux-x86_64-deb` (plus the `aarch64` pair with --arm64)
and no other `linux-*` key. A generic key such as `linux-x86_64` is what an install of another kind falls back to, and it
would get a file it cannot install. A missing key is rebuilt from the `.sig` asset of the Release, because two build jobs
writing the manifest at once can lose one entry.

Every download address is the public one (`github.com/.../releases/download/TAG/FILE`). `tauri-action` writes the API address
(`api.github.com/.../releases/assets/ID`), which GitHub limits to 60 requests an hour per IP address without a login: the app then gets a 403.

Each entry also gets the `size` of its file in bytes, which the app shows before the user starts the download (the updater ignores it).
"""
import argparse
import json
import pathlib
import sys
import urllib.parse

# Update key -> the end of the file name it installs, per architecture.
LINUX_KEYS = {
    "x86_64": {"linux-x86_64-appimage": "_amd64.AppImage", "linux-x86_64-deb": "_amd64.deb"},
    "aarch64": {"linux-aarch64-appimage": "_aarch64.AppImage", "linux-aarch64-deb": "_arm64.deb"},
}
# Substring of the asset name -> what it is, per platform; every one must be present.
REQUIRED = {
    "macOS": [".dmg", ".app.tar.gz", ".app.tar.gz.sig"],
    "Windows": ["-setup.exe", "-setup.exe.sig"],
    "Linux x86_64": ["_amd64.AppImage", "_amd64.AppImage.sig", "_amd64.deb", "_amd64.deb.sig"],
    "Linux arm64": ["_aarch64.AppImage", "_aarch64.AppImage.sig", "_arm64.deb", "_arm64.deb.sig"],
}
REQUIRED_KEYS = ["darwin-aarch64", "windows-x86_64"]


def check(assets: list[str], manifest: dict, repo: str, tag: str, arm64: bool, signatures: dict[str, str]) -> tuple[list[str], dict, list[str]]:
    """Returns (problems, corrected manifest, what was corrected)."""
    problems: list[str] = []
    fixed: list[str] = []
    platforms = dict(manifest.get("platforms", {}))
    wanted = {"x86_64"} | ({"aarch64"} if arm64 else set())

    for platform, suffixes in REQUIRED.items():
        if platform == "Linux arm64" and not arm64:
            continue
        for suffix in suffixes:
            if not any(name.endswith(suffix) for name in assets):
                problems.append(f"{platform}: no asset ends with {suffix!r}")
    for key in REQUIRED_KEYS:
        if key not in platforms:
            problems.append(f"latest.json has no {key!r}")

    keys = {key: suffix for arch in sorted(wanted) for key, suffix in LINUX_KEYS[arch].items()}
    for key in [k for k in platforms if k.startswith("linux-") and k not in keys]:
        del platforms[key]
        fixed.append(f"removed {key!r} from latest.json (only the AppImage and .deb keys may be there)")
    for key, suffix in keys.items():
        if key in platforms:
            continue
        package = next((n for n in assets if n.endswith(suffix)), None)
        if package and package in signatures:
            url = f"https://github.com/{repo}/releases/download/{tag}/{urllib.parse.quote(package)}"
            platforms[key] = {"signature": signatures[package], "url": url}
            fixed.append(f"added {key!r} from the .sig of {package}")
        else:
            problems.append(f"latest.json has no {key!r} and it cannot be rebuilt (no package with its .sig)")
    return problems, {**manifest, "platforms": platforms}, fixed


def use_public_urls(manifest: dict, assets: list[dict], repo: str, tag: str) -> tuple[list[str], list[str]]:
    """Rewrites every API address in the manifest to the public download address; returns (problems, what was corrected).

    The address is built from the tag and the file name: what GitHub reports for a draft Release is a temporary `untagged-...` one.
    """
    problems: list[str] = []
    fixed: list[str] = []
    names = {str(a.get("id")): a["name"] for a in assets}
    for key, entry in manifest.get("platforms", {}).items():
        prefix, _, asset_id = entry["url"].rpartition("/")
        if not (prefix.startswith("https://api.github.com/") and prefix.endswith("/releases/assets")):
            continue
        if asset_id not in names:
            problems.append(f"latest.json {key!r} points to asset {asset_id}, which is not in the Release")
            continue
        entry["url"] = f"https://github.com/{repo}/releases/download/{tag}/{urllib.parse.quote(names[asset_id])}"
        fixed.append(f"changed {key!r} to the public download address")
    return problems, fixed


def add_sizes(manifest: dict, assets: list[dict]) -> list[str]:
    """Writes the size of the update file into each platform entry; returns what was added. An entry whose file is not found stays without one."""
    added: list[str] = []
    for key, entry in manifest.get("platforms", {}).items():
        # The address ends in the file name, or in the asset id for an API address.
        last = urllib.parse.unquote(entry["url"].rsplit("/", 1)[-1])
        size = next((a["size"] for a in assets if "size" in a and last in (str(a.get("id")), a["name"])), None)
        if size and entry.get("size") != size:
            entry["size"] = size
            added.append(f"added the download size of {key!r}")
    return added


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--assets", required=True)
    ap.add_argument("--manifest", required=True)
    ap.add_argument("--repo", required=True)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--arm64", action="store_true")
    ap.add_argument("--sig-dir", help="folder with the downloaded .sig files, to rebuild a missing AppImage key")
    args = ap.parse_args()

    listed = json.loads(pathlib.Path(args.assets).read_text())["assets"]
    assets = [a["name"] for a in listed]
    manifest = json.loads(pathlib.Path(args.manifest).read_text())
    signatures = {}
    if args.sig_dir:
        for sig in pathlib.Path(args.sig_dir).glob("*.sig"):
            signatures[sig.name[: -len(".sig")]] = sig.read_text().strip()
    problems, corrected, fixed = check(assets, manifest, args.repo, args.tag, args.arm64, signatures)
    url_problems, url_fixed = use_public_urls(corrected, listed, args.repo, args.tag)
    problems += url_problems
    fixed += url_fixed + add_sizes(corrected, listed)

    for line in fixed:
        print(f"fixed: {line}")
    for line in problems:
        print(f"PROBLEM: {line}")
    if fixed:
        pathlib.Path(args.out).write_text(json.dumps(corrected, indent=2) + "\n")
        print(f"wrote the corrected manifest to {args.out}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())

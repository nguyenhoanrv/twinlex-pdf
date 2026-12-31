#!/usr/bin/env bash
# Downloads the pinned PDFium library for this machine into .pdfium/ and prints its path.
# 8179 is the newest API that pdfium-render 0.9.8 binds to.
set -euo pipefail

release=8179
here=$(cd "$(dirname "$0")" && pwd)
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) asset=mac-arm64 lib=lib/libpdfium.dylib sha=44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46 ;;
  Linux-x86_64) asset=linux-x64 lib=lib/libpdfium.so sha=b4766a6bf2856efbcc6c3cc7d6ae9022bdc6bb36ddc1acdd92d1f1873f773f4b ;;
  MINGW*-x86_64 | MSYS*-x86_64) asset=win-x64 lib=bin/pdfium.dll sha=836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6 ;;
  *) echo "no pinned PDFium for $(uname -sm)" >&2; exit 1 ;;
esac

dir="$here/.pdfium/$release-$asset"
if [ ! -f "$dir/$lib" ]; then
  rm -rf "$dir"
  mkdir -p "$dir"
  curl -fsSL --retry 3 -o "$dir/pdfium.tgz" \
    "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F$release/pdfium-$asset.tgz"
  if command -v sha256sum >/dev/null; then got=$(sha256sum "$dir/pdfium.tgz"); else got=$(shasum -a 256 "$dir/pdfium.tgz"); fi
  if [ "${got%% *}" != "$sha" ]; then
    rm -rf "$dir"
    echo "sha256 of pdfium-$asset.tgz does not match" >&2
    exit 1
  fi
  tar -xzf "$dir/pdfium.tgz" -C "$dir"
  rm "$dir/pdfium.tgz"
fi
echo "$dir/$lib"

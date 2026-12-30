#!/usr/bin/env bash
# Fetch the prebuilt TinyASR shared library for this platform from the
# Adelodunpeter25/tinyasr fork releases (cdylib build; see that repo's
# .github/workflows/release.yml). Supported: Linux/macOS x64/arm64.
# Windows upstream has no verified build yet, so this is skipped there —
# the server reports TinyASR as unavailable and cloud providers still work.
# Run once per machine; the binary is not committed.
set -euo pipefail

# Pinned to the fork's release tag; bump here and in console-server.yml.
VERSION="v0.1.0-console.3"

arch="$(uname -m)"
os="$(uname -s)"
case "$os" in
Linux)
    case "$arch" in
    x86_64) asset="libtinyasr-linux-x64.so" ;;
    aarch64 | arm64) asset="libtinyasr-linux-arm64.so" ;;
    *)
        echo "unsupported linux arch: $arch" >&2; exit 1
        ;;
    esac
    out="libtinyasr.so"
    ;;
Darwin)
    case "$arch" in
    x86_64) asset="libtinyasr-macos-x64.dylib" ;;
    arm64) asset="libtinyasr-macos-arm64.dylib" ;;
    *)
        echo "unsupported macOS arch: $arch" >&2; exit 1
        ;;
    esac
    out="libtinyasr.dylib"
    ;;
*)
    echo "tinyasr is not supported on $os; skipping" >&2
    exit 0
    ;;
esac

dest="$(cd "$(dirname "$0")/.." && pwd)/third_party/tinyasr"
mkdir -p "$dest"
curl -fL "https://github.com/Adelodunpeter25/tinyasr/releases/download/${VERSION}/${asset}" \
    -o "$dest/$out"
if [ "$os" = "Darwin" ]; then
    codesign --force --sign - "$dest/$out" >/dev/null 2>&1 || true
fi
echo "tinyasr library installed to third_party/tinyasr/$out"

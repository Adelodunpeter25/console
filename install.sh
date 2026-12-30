#!/bin/sh
# Console — install script
#
# Downloads the latest multi-call `console` binary (management CLI + agent
# server in one executable) from the rolling GitHub release and installs it
# into ~/.local/bin (Unix) or %LOCALAPPDATA%\Console\bin (Windows via
# Git Bash/MSYS; PowerShell users run install.ps1).
#
# Usage:
#   curl -fsSL <raw-url>/install.sh | sh
#
# Override the install directory with:
#   CONSOLE_INSTALL_DIR=/usr/local/bin sh install.sh

set -e

REPO="Adelodunpeter25/console"
BASE_URL="https://github.com/${REPO}/releases/download/console-server"

OS=$(uname -s)
ARCH=$(uname -m)

case "$OS" in
  Linux) os="linux" ;;
  Darwin) os="macos" ;;
  MINGW* | MSYS* | CYGWIN*) os="windows" ;;
  *)
    echo "Unsupported OS: $OS (only Linux, macOS, and Windows are supported)" >&2
    exit 1
    ;;
esac

case "$ARCH" in
  x86_64 | amd64) arch="x64" ;;
  arm64 | aarch64) arch="arm64" ;;
  *)
    echo "Unsupported architecture: $ARCH" >&2
    exit 1
    ;;
esac

SUFFIX="${os}-${arch}"
PREFIX="${CONSOLE_INSTALL_DIR:-$HOME/.local/bin}"
if [ "$os" = "windows" ]; then PREFIX="${CONSOLE_INSTALL_DIR:-$HOME/AppData/Local/Console/bin}"; fi

echo "Installing Console (${SUFFIX}) to ${PREFIX}..."

mkdir -p "$PREFIX"

EXT=""; [ "$os" = "windows" ] && EXT=".exe"
# Sandbox bootstraps can stage a freshly built binary at CONSOLE_BINARY_PATH
# instead of downloading the rolling release (useful before a release exists).
if [ -n "${CONSOLE_BINARY_PATH:-}" ]; then
  cp "${CONSOLE_BINARY_PATH}" "${PREFIX}/console${EXT}"
else
  curl -fSL "${BASE_URL}/console-${SUFFIX}${EXT}" -o "${PREFIX}/console${EXT}"
fi
chmod +x "${PREFIX}/console${EXT}"

# fff native sidecar (libfff_c): the Go server dlopens it at runtime. The
# server resolves it via FFF_LIB_PATH or the binary's own directory
# (see apps/server-go/scripts/fetch-fff-lib.sh).
if [ "$os" = "linux" ]; then
  LIB_ASSET="libfff_c-${SUFFIX}.so"
  LIB_FILE="libfff_c.so"
elif [ "$os" = "windows" ]; then
  LIB_ASSET="libfff_c-${SUFFIX}.dll"
  LIB_FILE="libfff_c.dll"
else
  LIB_ASSET="libfff_c-${SUFFIX}.dylib"
  LIB_FILE="libfff_c.dylib"
fi

curl -fSL "${BASE_URL}/${LIB_ASSET}" -o "${PREFIX}/${LIB_FILE}"
chmod 644 "${PREFIX}/${LIB_FILE}"

# voxl desktop-streaming library (libvoxl): dlopened at runtime. Best-effort —
# the server runs without it; the Computer streaming tab just stays unavailable.
if [ "$os" = "windows" ]; then VOXL_FILE=""; VOXL_ASSET=""
elif [ "$os" = "linux" ]; then
  VOXL_FILE="libvoxl.so"
  VOXL_ASSET="libvoxl-${SUFFIX}.so"
else
  VOXL_FILE="libvoxl.dylib"
  VOXL_ASSET="libvoxl-${SUFFIX}.dylib"
fi
if [ -n "$VOXL_ASSET" ] && curl -fsSL "${BASE_URL}/${VOXL_ASSET}" -o "${PREFIX}/${VOXL_FILE}"; then
  chmod 644 "${PREFIX}/${VOXL_FILE}"
else
  echo "NOTE: voxl streaming library not installed (${VOXL_ASSET} unavailable); Computer tab will be disabled." >&2
  rm -f "${PREFIX}/${VOXL_FILE}"
fi

# cua native sidecar (libcua_driver_sdk): backs the computer-use capability.
# Best-effort — the server runs without it, /computer-use just stays
# unavailable until scripts/fetch-cua-lib.sh provides the library.
if [ "$os" = "linux" ]; then
  CUA_ASSET="libcua_driver_sdk-${SUFFIX}.so"
  CUA_FILE="libcua_driver_sdk.so"
elif [ "$os" = "windows" ]; then
  CUA_ASSET="cua_driver_sdk-${SUFFIX}.dll"
  CUA_FILE="cua_driver_sdk.dll"
else
  CUA_ASSET="libcua_driver_sdk-${SUFFIX}.dylib"
  CUA_FILE="libcua_driver_sdk.dylib"
fi

if curl -fsSL "${BASE_URL}/${CUA_ASSET}" -o "${PREFIX}/${CUA_FILE}"; then
  chmod 644 "${PREFIX}/${CUA_FILE}"
else
  echo "NOTE: computer-use driver not installed (${CUA_ASSET} unavailable); /computer-use will be disabled." >&2
  rm -f "${PREFIX}/${CUA_FILE}"
fi

# Tiny Linux Landlock helper (console-box-exec): re-execed per boxed
# command so spawns cost ~1ms instead of booting the multi-call binary.
# Best-effort: without it the server re-execs itself and still works.
if [ "$os" = "linux" ]; then
  if curl -fsSL "${BASE_URL}/console-box-exec-${SUFFIX}" -o "${PREFIX}/console-box-exec"; then
    chmod +x "${PREFIX}/console-box-exec"
  else
    echo "NOTE: box-exec helper not installed; boxed commands will be slower." >&2
    rm -f "${PREFIX}/console-box-exec"
  fi
fi
case ":$PATH:" in
  *":${PREFIX}:"*) ;;
  *)
    echo ""
    echo "NOTE: ${PREFIX} is not in your PATH."
    echo "Add this to your shell profile (~/.zshrc or ~/.bashrc):"
    echo "  export PATH=\"\$PATH:${PREFIX}\""
    ;;
esac

echo ""
echo "✅ Installed. Try it:"
echo "   console start --port 3000   # start the agent daemon"
echo "   console status              # check if it's running"
echo "   console stop                # stop it"

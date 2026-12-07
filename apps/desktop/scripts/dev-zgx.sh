#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DESKTOP_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
SERVERS_FILE="${XDG_CONFIG_HOME:-$HOME/.config}/console-zgx/servers"

if [[ ! -f "$SERVERS_FILE" ]]; then
    echo "No server config at $SERVERS_FILE" >&2
    echo "Pair each dev server with scripts/pair-zgx-server.sh first." >&2
    exit 1
fi

cargo build --manifest-path "$DESKTOP_DIR/Cargo.toml" -p console-zgx
exec "$DESKTOP_DIR/target/debug/console-zgx" "$@"

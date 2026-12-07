#!/usr/bin/env bash
set -euo pipefail

# Usage: pair-zgx-server.sh <name> <url> <pairing-code>
# The code is the one `console pair --dev` prints.
if [[ $# -ne 3 ]]; then
    echo "Usage: $0 <name> <url> <pairing-code>" >&2
    exit 2
fi

NAME="$1"
URL="${2%/}"
CODE="$3"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/console-zgx"
SERVERS_FILE="$CONFIG_DIR/servers"

RESPONSE=$(curl -fsS -X POST "$URL/api/auth/pair" \
    -H 'content-type: application/json' \
    -d "{\"grant\":\"$CODE\",\"deviceName\":\"console-zgx\",\"platform\":\"desktop\"}")
TOKEN=$(printf '%s' "$RESPONSE" | jq -r '.data.token')

if [[ -z "$TOKEN" || "$TOKEN" == "null" ]]; then
    echo "Pairing failed: $RESPONSE" >&2
    exit 1
fi

mkdir -p "$CONFIG_DIR"
if [[ -f "$SERVERS_FILE" ]] && grep -q $'^'"$NAME"$'\t' "$SERVERS_FILE"; then
    awk -F '\t' -v name="$NAME" -v url="$URL" -v token="$TOKEN" \
        '$1 == name { print name "\t" url "\t" token; next } { print }' \
        "$SERVERS_FILE" > "$SERVERS_FILE.tmp"
    mv "$SERVERS_FILE.tmp" "$SERVERS_FILE"
else
    printf '%s\t%s\t%s\n' "$NAME" "$URL" "$TOKEN" >> "$SERVERS_FILE"
fi
chmod 600 "$SERVERS_FILE"
echo "Paired $NAME at $URL"

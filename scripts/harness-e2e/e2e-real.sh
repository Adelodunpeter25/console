#!/usr/bin/env bash
# Server-only end-to-end checks against the real OpenCode API using the free
# muse-ember-1.1-free model (a Responses-API model, so it exercises the real
# prompt_cache_key path). Needs an OpenCode key in $HOME/.console/provider-keys.json
# or OPENCODE_API_KEY; the key is passed to the isolated server by env only.
#
#   scripts/harness-e2e/e2e-real.sh
#   KEEP=1 scripts/harness-e2e/e2e-real.sh   # keep .console-harness-e2e-real/
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
WORK="${E2E_DIR:-$ROOT/.console-harness-e2e-real}"
PORT="${E2E_PORT:-3292}"
MODEL="${E2E_MODEL:-muse-ember-1.1-free}"
BIN="$WORK/console-e2e"
H=(scripts/harness)
PASS=0; FAIL=0
ok()   { PASS=$((PASS+1)); printf '  ok   %s\n' "$*"; }
bad()  { FAIL=$((FAIL+1)); printf '  FAIL %s\n' "$*"; }
check(){ if [[ "$2" == "$3" ]]; then ok "$1 ($2)"; else bad "$1: got '$2', want '$3'"; fi; }

KEY="${OPENCODE_API_KEY:-$(jq -r '.keys.opencode.value // empty' "$HOME/.console/provider-keys.json" 2>/dev/null)}"
[[ -n "$KEY" ]] || { echo "no OpenCode key (OPENCODE_API_KEY or ~/.console/provider-keys.json)"; exit 2; }

cleanup() { "${H[@]}" stop --dir "$WORK" >/dev/null 2>&1; [[ "${KEEP:-}" == 1 ]] || rm -rf "$WORK"; }
trap cleanup EXIT
rm -rf "$WORK"; mkdir -p "$WORK"
echo "== build"; go -C apps/server-go build -o "$BIN" ./cmd/console || exit 1

start_server() {
  env -u OPENCODE_BASE_URL OPENCODE_API_KEY="$KEY" CONSOLE_SERVER_BIN="$BIN" \
    "${H[@]}" start --port "$PORT" --dir "$WORK" --no-desktop >"$WORK/start.json" 2>"$WORK/start.err" \
    || { echo "server failed to start"; cat "$WORK/start.err"; exit 1; }
  TOKEN="$(jq -r '.data.token' "$WORK/run/device.json")"; API="http://127.0.0.1:$PORT"
}
stop_server() { "${H[@]}" stop --dir "$WORK" >/dev/null 2>&1; sleep 0.5; }
post() { curl -sS -o "$WORK/resp.json" -w '%{http_code}' -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data "${2:-{\}}" "$API$1"; }
run_prompt() {
  curl -sS -N --max-time 240 -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
    --data "$(jq -n --arg p "$2" --arg m "$MODEL" '{prompt:$p,provider:"opencode",modelId:$m,approvalMode:"full-access"}')" \
    "$API/api/sessions/$1/run" >"$WORK/run.sse" 2>&1
}
reply()  { grep '^data: .*"type":"modelStreamEnd"' "$WORK/run.sse" | tail -1 | sed 's/^data: //' | jq -r '[.turn.content[]? | .text.text? // empty] | join("")' 2>/dev/null; }
sdb()    { sqlite3 "$(find "$WORK/server" -name '*.db' -path "*$1*" | head -1)" "$2"; }
usage_lines() { grep '"msg":"run usage"' "$WORK/logs/server.log" | grep "$1"; }
last_hit()    { usage_lines "$1" | tail -1 | jq -r '.hitRate'; }
hit_num()     { last_hit "$1" | tr -d '%' | cut -d. -f1; }
prefix_changes() { grep '"msg":"request prefix changed"' "$WORK/logs/server.log" | grep -c "$1"; }

echo "== start (real OpenCode, model $MODEL)"
start_server
check "health" "$(curl -fsS "$API/health" | jq -r .status)" ok

PROJ="$WORK/proj"; mkdir -p "$PROJ"; git -C "$PROJ" init -q 2>/dev/null
printf '# Rules\n- Be concise.\n' > "$PROJ/AGENTS.md"
PROJECT="$(curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data "{\"path\":\"$PROJ\"}" "$API/api/projects" | jq -r .data.id)"
SID="$(curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  --data "{\"title\":\"real\",\"cwd\":\"$PROJ\",\"projectId\":\"$PROJECT\",\"provider\":\"opencode\",\"modelId\":\"$MODEL\"}" "$API/api/sessions" | jq -r .data.id)"

echo "== seed history (no fabricated usage, so the real values are what gets measured)"
python3 - "$WORK/seed.json" "$SID" <<'PY'
import json, sys
out, sid = sys.argv[1], sys.argv[2]
pad = "Notes about the build pipeline, deployments and rollback procedures. " * 12
msgs = []
for i in range(40):
    msgs.append({"id": f"u{i}", "role": "user", "data": {"user": {"content": f"Question {i}: {pad}", "approvalMode": "full-access"}}})
    msgs.append({"id": f"a{i}", "role": "assistant", "data": {"assistant": {"id": f"a{i}", "stopReason": "stop", "content": [{"text": {"text": f"Answer {i}: {pad}"}}]}}})
json.dump({"sessionId": sid, "messages": msgs}, open(out, "w"))
PY
curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data @"$WORK/seed.json" "$API/api/debug/seed/messages" >/dev/null
check "seeded messages" "$(sdb "$SID" 'select count(*) from messages')" 80

echo "== real turns and cache behaviour"
run_prompt "$SID" "Reply with exactly the word: pong"
R="$(reply)"; echo "     reply: $R"
echo "$R" | grep -qi pong && ok "real model answered" || bad "no usable reply (see $WORK/run.sse)"
USAGE="$(sdb "$SID" "select count(*) from messages where role='assistant' and skeleton like '%usage%'")"
[[ "$USAGE" -ge 1 ]] && ok "real provider usage persisted on the assistant row" || bad "usage not persisted"
run_prompt "$SID" "Reply with exactly the word: pong"
echo "     hit rates: first $(usage_lines "$SID" | head -1 | jq -r .hitRate), second $(last_hit "$SID")"
[[ "$(hit_num "$SID")" -ge 50 ]] && ok "second turn read the prefix from cache (>=50%)" || bad "second turn cache hit below 50% ($(last_hit "$SID"))"
check "no prefix change reported across turns" "$(prefix_changes "$SID")" 0

echo "== summarizer role: smol -> $MODEL"
SMOL_CODE="$(curl -sS -o "$WORK/settings.json" -w '%{http_code}' -X PATCH -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  --data "{\"modelRoles\":{\"smol\":\"opencode/$MODEL\"}}" "$API/api/settings")"
check "smol role saved" "$SMOL_CODE" 200

echo "== manual compaction on the real server"
check "compact route" "$(post "/api/sessions/$SID/compact")" 200
sleep 1
CHK="$(sdb "$SID" 'select covered from session_compaction')"
[[ -n "$CHK" && "$CHK" -gt 0 ]] && ok "checkpoint saved (covers $CHK)" || bad "no checkpoint"
LINE="$(grep '"msg":"compaction applied"' "$WORK/logs/server.log" | tail -1)"
echo "$LINE" | jq -c '{before:.tokensBefore,after:.tokensAfter,summary,tookMs}'
check "summary written by the model" "$(echo "$LINE" | jq -r .summary)" llm
BEFORE_LABEL="$(sdb "$SID" "select json_extract(skeleton, '$.user.wakeLabel') from messages where role='user' and skeleton like '%Context compacted%' order by rowid desc limit 1")"
run_prompt "$SID" "Reply with exactly the word: pong"
sleep 1
AFTER_LABEL="$(sdb "$SID" "select json_extract(skeleton, '$.user.wakeLabel') from messages where role='user' and skeleton like '%Context compacted%' order by rowid desc limit 1")"
echo "     label provisional: $BEFORE_LABEL"
echo "     label finalized:   $AFTER_LABEL"
[[ "$AFTER_LABEL" != "$BEFORE_LABEL" ]] && ok "transcript label finalized from provider usage" || bad "transcript label was not finalized"
grep -q '"msg":"compaction label finalized"' "$WORK/logs/server.log" && ok "label finalization logged" || bad "no label finalization log line"
run_prompt "$SID" "Reply with exactly the word: pong"
echo "$(reply)" | grep -qi pong && ok "model still answers after compaction" || bad "no reply after compaction"

echo "== prompt state survives a restart (real cache)"
stop_server; start_server
run_prompt "$SID" "Reply with exactly the word: pong"
echo "     hit after restart: $(last_hit "$SID")"
[[ "$(hit_num "$SID")" -ge 50 ]] && ok "cache still hit after restart: the frozen prompt was reproduced" || bad "cache hit dropped after restart ($(last_hit "$SID"))"

echo "== section update reaches the real model without breaking the cache"
printf '\n- Project reference id: PLUM-4417. When asked for the reference id, answer with it.\n' >> "$PROJ/AGENTS.md"
run_prompt "$SID" "What is the project reference id? Answer with the id only."
R="$(reply)"; echo "     reply: $R"
echo "$R" | grep -q 'PLUM-4417' && ok "model learned the new rule mid-chat from the update message" || bad "model did not see the updated rule"
echo "     hit on the update turn: $(last_hit "$SID")"
[[ "$(hit_num "$SID")" -ge 50 ]] && ok "cache stayed warm through the section change" || bad "section change broke the cache ($(last_hit "$SID"))"

echo "== the summary itself is sensible"
OPEN="$(sdb "$SID" "select prefix from session_compaction" | jq -r '.[0]' | jq -r '.. | .content? // empty' 2>/dev/null | head -c 1500)"
echo "$OPEN" | grep -q 'Summary of the earlier conversation' && ok "checkpoint opens with a summary message" || bad "no summary header in the checkpoint"
echo "$OPEN" | sed 's/^/     | /' | head -12

echo "== update survives compaction (real model recalls it afterwards)"
python3 - "$WORK/seed2.json" "$SID" <<'PY'
import json, sys
out, sid = sys.argv[1], sys.argv[2]
pad = "More filler about monitoring dashboards and alert routing policies. " * 12
msgs = []
for i in range(40):
    msgs.append({"id": f"x{i}", "role": "user", "data": {"user": {"content": f"Later question {i}: {pad}", "approvalMode": "full-access"}}})
    msgs.append({"id": f"y{i}", "role": "assistant", "data": {"assistant": {"id": f"y{i}", "stopReason": "stop", "content": [{"text": {"text": f"Later answer {i}: {pad}"}}]}}})
json.dump({"sessionId": sid, "messages": msgs}, open(out, "w"))
PY
curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data @"$WORK/seed2.json" "$API/api/debug/seed/messages" >/dev/null
check "compact again" "$(post "/api/sessions/$SID/compact")" 200
sleep 1
run_prompt "$SID" "What is the project reference id? Answer with the id only."
R="$(reply)"; echo "     reply: $R"
echo "$R" | grep -q 'PLUM-4417' && ok "rule still known after the update message was compacted away" || bad "rule lost in compaction"

echo "== usage-triggered compaction with real numbers"
grep '"msg":"run usage"' "$WORK/logs/server.log" | tail -1 | jq -c '{input,cacheRead,cacheWrite,output,hitRate}'

echo
echo "passed $PASS, failed $FAIL"
[[ $FAIL -eq 0 ]]

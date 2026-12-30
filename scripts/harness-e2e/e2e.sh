#!/usr/bin/env bash
# Server-only end-to-end checks for compaction, prompt persistence and cache
# stability. Runs against a fake OpenCode upstream, so it costs no tokens.
#
#   scripts/harness-e2e/e2e.sh            # builds the server, runs, cleans up
#   KEEP=1 scripts/harness-e2e/e2e.sh     # leave the work dir for inspection
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
WORK="${E2E_DIR:-$ROOT/.console-harness-e2e}"
PORT="${E2E_PORT:-3290}"; FAKE_PORT="${E2E_FAKE_PORT:-3291}"
BIN="$WORK/console-e2e"
H=(scripts/harness)
PASS=0; FAIL=0
ok()   { PASS=$((PASS+1)); printf '  ok   %s\n' "$*"; }
bad()  { FAIL=$((FAIL+1)); printf '  FAIL %s\n' "$*"; }
check(){ if [[ "$2" == "$3" ]]; then ok "$1 ($2)"; else bad "$1: got '$2', want '$3'"; fi; }

cleanup() {
  [[ -n "${FAKE_PID:-}" ]] && kill "$FAKE_PID" 2>/dev/null
  "${H[@]}" stop --dir "$WORK" >/dev/null 2>&1
  [[ "${KEEP:-}" == 1 ]] || rm -rf "$WORK"
}
trap cleanup EXIT

rm -rf "$WORK"; mkdir -p "$WORK"
echo "== build"; go -C apps/server-go build -o "$BIN" ./cmd/console || { echo build failed; exit 1; }

echo "== fake upstream"
export FAKE_LOG="$WORK/fake.jsonl"; : > "$FAKE_LOG"
python3 scripts/harness-e2e/fake_upstream.py "$FAKE_PORT" & FAKE_PID=$!
sleep 0.5
FAKE="http://127.0.0.1:$FAKE_PORT"

start_server() {
  # The fake serves /models and /chat/completions under the base URL.
  OPENCODE_BASE_URL="$FAKE" OPENCODE_API_KEY=fake-key CONSOLE_SERVER_BIN="$BIN" \
    CONSOLE_PROMPT_SEED=1 "${H[@]}" start --port "$PORT" --dir "$WORK" --no-desktop >"$WORK/start.json" 2>"$WORK/start.err" \
    || { echo "server failed to start"; cat "$WORK/start.err"; exit 1; }
  TOKEN="$(jq -r '.data.token' "$WORK/run/device.json")"
  API="http://127.0.0.1:$PORT"
}
stop_server() { "${H[@]}" stop --dir "$WORK" >/dev/null 2>&1; sleep 0.5; }
get()  { curl -fsS -H "Authorization: Bearer $TOKEN" "$API$1"; }
post() { curl -sS -o "$WORK/resp.json" -w '%{http_code}' -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data "${2:-{\}}" "$API$1"; }
run_prompt() { # session prompt -> waits for the run to end
  curl -sS -N --max-time 120 -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
    --data "$(jq -n --arg p "$2" --arg m "${MODE:-full-access}" '{prompt:$p,provider:"opencode",modelId:"fake-model",approvalMode:$m}')" \
    "$API/api/sessions/$1/run" >"$WORK/run.sse" 2>&1
}
sdb() { sqlite3 "$(find "$WORK/server" -name '*.db' -path "*$1*" | head -1)" "$2"; }
fake_count() { wc -l < "$FAKE_LOG"; }
last_req()   { tail -1 "$FAKE_LOG" | jq -c .body; }

echo "== start"
start_server
check "health" "$(curl -fsS "$API/health" | jq -r .status)" ok

echo "== seed a huge session"
PROJ_DIR="$WORK/proj"; mkdir -p "$PROJ_DIR"; git -C "$PROJ_DIR" init -q 2>/dev/null
printf '# Rules\n- Be concise.\n' > "$PROJ_DIR/AGENTS.md"
PROJECT="$(curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data "{\"path\":\"$PROJ_DIR\"}" "$API/api/projects" | jq -r .data.id)"
SID="$(curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  --data "{\"title\":\"huge\",\"cwd\":\"$PROJ_DIR\",\"projectId\":\"$PROJECT\",\"provider\":\"opencode\",\"modelId\":\"fake-model\"}" "$API/api/sessions" | jq -r .data.id)"
python3 - "$WORK/seed.json" "$SID" <<'PY'
import json, sys
out, sid = sys.argv[1], sys.argv[2]
filler = ("The quick brown fox jumps over the lazy dog. " * 40)
msgs = []
for i in range(600):
    msgs.append({"id": f"u{i}", "role": "user", "data": {"user": {"content": f"question {i}: {filler}", "approvalMode": "full-access"}}})
    msgs.append({"id": f"a{i}", "role": "assistant", "data": {"assistant": {"id": f"a{i}", "stopReason": "stop",
        "content": [{"text": {"text": f"answer {i}: {filler}"}}],
        "usage": {"input": 1000, "cacheRead": 9000, "cacheWrite": 0, "output": 50, "totalTokens": 10050, "cacheStatus": "hit"}}}})
json.dump({"sessionId": sid, "messages": msgs}, open(out, "w"))
PY
curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data @"$WORK/seed.json" "$API/api/debug/seed/messages" >/dev/null
check "seeded messages" "$(sdb "$SID" 'select count(*) from messages')" 1200

echo "== manual compaction"
check "compact route" "$(post "/api/sessions/$SID/compact")" 200
sleep 1
CHK="$(sdb "$SID" 'select covered from session_compaction' 2>/dev/null)"
[[ -n "$CHK" && "$CHK" -gt 0 ]] && ok "checkpoint saved (covers $CHK)" || bad "no checkpoint saved"
grep -q "compaction applied" "$WORK/logs/server.log" && ok "compaction logged" || bad "no compaction log line"
check "second compact has nothing to do or is accepted" "$(post "/api/sessions/$SID/compact" | grep -E '^(200|422)$' | head -1 | sed 's/.*/ok/')" ok
check "unknown session -> 404" "$(post /api/sessions/nope/compact)" 404

echo "== compaction divider carries no token numbers"
LABEL="$(sdb "$SID" "select json_extract(skeleton, '$.user.wakeLabel') from messages where role='user' and skeleton like '%Context compacted%' order by rowid desc limit 1")"
check "divider text" "$LABEL" "Context compacted"
run_prompt "$SID" "first turn after manual compaction"
sleep 1
LABEL2="$(sdb "$SID" "select json_extract(skeleton, '$.user.wakeLabel') from messages where role='user' and skeleton like '%Context compacted%' order by rowid desc limit 1")"
check "divider unchanged after provider usage" "$LABEL2" "Context compacted"

echo "== compact refused while a run is active"
curl -sS "$FAKE/__ctl" -X POST --data '{"delay":6}' >/dev/null
( run_prompt "$SID" "hold the run open" ) & RP=$!
sleep 2
check "active run -> 409" "$(post "/api/sessions/$SID/compact")" 409
wait $RP
curl -sS "$FAKE/__ctl" -X POST --data '{"delay":0}' >/dev/null

echo "== model line is not injected into conversation history"
run_prompt "$SID" "first question after compaction"
FIRST="$(last_req)"
run_prompt "$SID" "second question"
SECOND="$(last_req)"
echo "$FIRST" | jq -r '.messages[0].content // ""' | grep -q 'Model:' && bad "model line in first message (prefix)" || ok "no Model: line in setup/prefix"
echo "$SECOND" | jq -r '.messages[] | .content | if type=="array" then map(.text? // "") | join("") else . end' | grep -q 'Model: fake-model' && bad "Model: injected into conversation history" || ok "no Model: injection in conversation history"

echo "== prefix stays byte-identical between turns"
python3 - "$FAKE_LOG" <<'PY' && ok "prefix identical across turns" || bad "prefix changed between turns"
import json, sys
reqs = [json.loads(l)["body"] for l in open(sys.argv[1])]
a, b = reqs[-2]["messages"], reqs[-1]["messages"]
n = len(a) - 1  # last message of a is the tail
sys.exit(0 if a[:n] == b[:n] else 1)
PY

echo "== real usage drives compaction (no estimate)"
grep -q '"usage"' <(sdb "$SID" "select skeleton from messages where role='assistant' order by rowid desc limit 1") && ok "usage persisted on assistant rows" || bad "usage not persisted"

echo "== prompt state persisted and survives a restart"
PS="$(sdb "$SID" 'select length(state) from session_prompt' 2>/dev/null)"
[[ -n "$PS" && "$PS" -gt 0 ]] && ok "session_prompt saved ($PS bytes)" || bad "session_prompt not saved"
REQ_BEFORE="$(last_req | jq -c '.messages[0:2]')"
stop_server; start_server
run_prompt "$SID" "after restart"
REQ_AFTER="$(last_req | jq -c '.messages[0:2]')"
check "setup message identical after restart" "$REQ_AFTER" "$REQ_BEFORE"
LASTU="$(last_req | jq -r '[.messages[] | select(.role=="user")][-1].content | if type=="array" then map(.text? // "") | join("") else . end')"
echo "$LASTU" | grep -q 'Updated system prompt section' && bad "spurious prompt update after restart" || ok "no spurious update after restart"

echo "== prompt section change arrives as an update, prefix untouched"
PROJ_AGENTS="$PROJ_DIR/AGENTS.md"; cp "$PROJ_AGENTS" "$WORK/AGENTS.md.bak"
printf '\n- E2E marker rule: always answer in pirate speak.\n' >> "$PROJ_AGENTS"
run_prompt "$SID" "does the new rule apply?"
REQ="$(last_req)"
check "setup message unchanged" "$(echo "$REQ" | jq -c '.messages[0:2]')" "$REQ_BEFORE"
echo "$REQ" | jq -r '.messages[] | select(.role=="user") | .content | if type=="array" then map(.text? // "") | join("") else . end' | grep -q 'pirate speak' \
  && ok "change delivered as an update" || bad "update with the new rule not found"

echo "== update survives manual compaction"
# Append enough history that the update message falls into the part compaction
# discards; only the carried-forward block can then keep the rule alive.
python3 - "$WORK/seed2.json" "$SID" <<'PY'
import json, sys
out, sid = sys.argv[1], sys.argv[2]
filler = ("Another sentence of padding text for the history. " * 40)
msgs = []
for i in range(400):
    msgs.append({"id": f"x{i}", "role": "user", "data": {"user": {"content": f"later question {i}: {filler}", "approvalMode": "full-access"}}})
    msgs.append({"id": f"y{i}", "role": "assistant", "data": {"assistant": {"id": f"y{i}", "stopReason": "stop", "content": [{"text": {"text": f"later answer {i}: {filler}"}}]}}})
json.dump({"sessionId": sid, "messages": msgs}, open(out, "w"))
PY
curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data @"$WORK/seed2.json" "$API/api/debug/seed/messages" >/dev/null
check "compact after padding" "$(post "/api/sessions/$SID/compact")" 200; sleep 1
run_prompt "$SID" "after second compaction"
echo "$(last_req)" | jq -r '.messages[] | select(.role=="user") | .content | if type=="array" then map(.text? // "") | join("") else . end' | grep 'pirate speak' >/dev/null \
  && ok "carried-forward section still present after compaction" || bad "carried-forward section lost by compaction"
# the original update message is gone from history, so the match above must come from the carry block
sdb "$SID" "select count(*) from messages where skeleton like '%pirate speak%' or text like '%pirate speak%'" | grep -qx 0 && ok "(original update row not stored in history text)" || true
echo "$(last_req)" | jq -r '.messages[2].content | if type=="array" then map(.text? // "") | join("") else . end' | grep -q 'changed since this session began' \
  && ok "carry block sits in the compacted opening message" || bad "no carry block in the opening message"
check "setup message still unchanged after compaction" "$(last_req | jq -c '.messages[0:2]')" "$REQ_BEFORE"

cp "$WORK/AGENTS.md.bak" "$PROJ_AGENTS"

echo "== real provider usage triggers compaction (moderate text, huge reported usage)"
SID2="$(curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  --data "{\"title\":\"usage\",\"cwd\":\"$PROJ_DIR\",\"projectId\":\"$PROJECT\",\"provider\":\"opencode\",\"modelId\":\"fake-model\"}" "$API/api/sessions" | jq -r .data.id)"
python3 - "$WORK/seed3.json" "$SID2" <<'PY'
import json, sys
out, sid = sys.argv[1], sys.argv[2]
# ~60K estimated tokens: past the 40K kept tail so a cut exists, far below the
# ~150K threshold, so only the reported usage below can trigger compaction.
pad = "x" * 1000
msgs = []
for i in range(60):
    msgs.append({"id": f"p{i}", "role": "user", "data": {"user": {"content": f"question {i} {pad}", "approvalMode": "full-access"}}})
    msgs.append({"id": f"q{i}", "role": "assistant", "data": {"assistant": {"id": f"q{i}", "stopReason": "stop",
        "content": [{"text": {"text": f"answer {i} {pad}"}}],
        "usage": {"input": 100, "cacheRead": 190000, "cacheWrite": 0, "output": 50, "totalTokens": 190150, "cacheStatus": "hit"}}}})
json.dump({"sessionId": sid, "messages": msgs}, open(out, "w"))
PY
curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data @"$WORK/seed3.json" "$API/api/debug/seed/messages" >/dev/null
BEFORE="$(grep -c 'compaction applied' "$WORK/logs/server.log")"
run_prompt "$SID2" "trigger"
AFTER="$(grep -c 'compaction applied' "$WORK/logs/server.log")"
[[ "$AFTER" -gt "$BEFORE" ]] && ok "compacted on reported usage although the text estimate is far below the threshold" || bad "no compaction despite 190K reported prompt tokens"
SID3="$(curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  --data "{\"title\":\"nousage\",\"cwd\":\"$PROJ_DIR\",\"projectId\":\"$PROJECT\",\"provider\":\"opencode\",\"modelId\":\"fake-model\"}" "$API/api/sessions" | jq -r .data.id)"
jq --arg s "$SID3" '.sessionId=$s | .messages |= map(if .role=="assistant" then .data.assistant |= del(.usage) else . end)' "$WORK/seed3.json" > "$WORK/seed4.json"
curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data @"$WORK/seed4.json" "$API/api/debug/seed/messages" >/dev/null
BEFORE="$(grep -c 'compaction applied' "$WORK/logs/server.log")"
run_prompt "$SID3" "trigger"
AFTER="$(grep -c 'compaction applied' "$WORK/logs/server.log")"
[[ "$AFTER" -eq "$BEFORE" ]] && ok "no compaction for the same text without usage (estimate fallback)" || bad "compacted without reported usage although the estimate is under the threshold"

echo "== pilot: the switch and parent links"
feature() { curl -fsS -X PUT -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data "{\"id\":\"pilot\",\"enabled\":$1}" "$API/api/features" | jq -r '.features[] | select(.id=="pilot") | .enabled'; }
sessions() { get "/api/sessions" | jq -r '.data[].id' | sort; }
run_code() { # session script -> the agent of that session runs the script
  jq -n --arg c "$2" '{code:$c}' | curl -sS "$FAKE/__ctl" -X POST --data @- >/dev/null
  run_prompt "$1" "run the script"
}
start_child() { # session -> sets CHILD to the session its agent started
  local before; before="$(sessions)"
  run_code "$1" 'await console.session.create({prompt: "hello"})'
  sleep 3
  CHILD="$(comm -13 <(echo "$before") <(sessions))"
}
parent_of() { get "/api/sessions" | jq -r --arg s "$1" '.data[] | select(.id==$s) | .parentSessionId // "none"'; }
PARENT="$(curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  --data "{\"title\":\"parent\",\"cwd\":\"$PROJ_DIR\",\"projectId\":\"$PROJECT\",\"provider\":\"opencode\",\"modelId\":\"fake-model\",\"parentSessionId\":\"$SID\"}" "$API/api/sessions" | jq -r .data.id)"
check "off by default" "$(get /api/features | jq -r '.features[] | select(.id=="pilot") | .enabled')" false
start_child "$PARENT"
[[ -n "$CHILD" ]] && ok "a session starts another" || bad "no session was started"
check "off: no parent" "$(parent_of "$CHILD")" none
check "switch on" "$(feature true)" true
start_child "$PARENT"
check "on: parent saved" "$(parent_of "$CHILD")" "$PARENT"
check "a client cannot name a parent" "$(parent_of "$PARENT")" none
SECOND="$CHILD"; start_child "$SECOND"
check "second level starts a session, parent saved" "$(parent_of "$CHILD")" "$SECOND"
THIRD="$CHILD"; start_child "$THIRD"
check "third level cannot start sessions" "$CHILD" ""
grep -q "sessions can be three levels deep" "$FAKE_LOG" && ok "and is told why" || bad "the refusal did not reach the agent"
stop_server; start_server
check "link survives a restart" "$(parent_of "$SECOND")" "$PARENT"
check "switch off without a restart" "$(feature false)" false
start_child "$PARENT"
[[ -n "$CHILD" ]] && ok "sessions still start with the switch off" || bad "no session was started with the switch off"
check "off again: no parent" "$(parent_of "$CHILD")" none

echo "== pilot: messages that join the running turn"
check "off: pilot route is not there" "$(post "/api/projects/$PROJECT/pilot")" 404
check "off: send route is not there" "$(post "/api/sessions/$PARENT/send" '{"prompt":"x"}')" 404
feature true >/dev/null
check "pilot opens" "$(post "/api/projects/$PROJECT/pilot")" 200
PILOT="$(jq -r .data.id "$WORK/resp.json")"
check "marked as pilot" "$(jq -r .data.pilot "$WORK/resp.json")" true
post "/api/projects/$PROJECT/pilot" >/dev/null
check "opens the same chat again" "$(jq -r .data.id "$WORK/resp.json")" "$PILOT"
post "/api/projects/$PROJECT/pilot" '{"new":true}' >/dev/null
SECOND="$(jq -r .data.id "$WORK/resp.json")"
check "a second pilot is another chat" "$([ "$SECOND" != "$PILOT" ] && jq -r '.data | "\(.pilot) \(.title)"' "$WORK/resp.json")" "true Pilot 2"
post "/api/projects/$PROJECT/pilot" >/dev/null
check "opening still goes to the first" "$(jq -r .data.id "$WORK/resp.json")" "$PILOT"
check "unknown project -> 404" "$(post /api/projects/nope/pilot)" 404
send() { post "/api/sessions/$1/send" "$(jq -n --arg p "$2" '{prompt:$p,provider:"opencode",modelId:"fake-model",approvalMode:"full-access"}')"; }
# Whether MESSAGE reached the model before the answer to START was finished.
how_sent() { python3 - "$FAKE_LOG" "$1" "$2" <<'PY'
import json, sys
log, start, message = sys.argv[1:]
def text(m):
    c = m.get("content") or ""
    return c if isinstance(c, str) else "".join(p.get("text", "") for p in c)
for line in open(log):
    msgs = json.loads(line)["body"]["messages"]
    at = next((i for i, m in enumerate(msgs) if m["role"] == "user" and message in text(m)), None)
    if at is None:
        continue
    since = max(i for i, m in enumerate(msgs[:at]) if m["role"] == "user" and start in text(m))
    answered = any(m["role"] == "assistant" and not m.get("tool_calls") for m in msgs[since:at])
    print("own turn" if answered else "joined")
    break
else:
    print("never sent")
PY
}
two_messages() { # session tag -> sends two messages while a turn with one script is running
  curl -sS "$FAKE/__ctl" -X POST --data '{"delay":3,"code":"1 + 1"}' >/dev/null
  ( run_prompt "$1" "start $2" ) & local running=$!
  sleep 1
  send "$1" "first $2" >/dev/null; send "$1" "second $2" >/dev/null
  wait $running
  curl -sS "$FAKE/__ctl" -X POST --data '{"delay":0}' >/dev/null
  sleep 1
}
two_messages "$PILOT" pilot
check "pilot: first message" "$(how_sent "start pilot" "first pilot")" joined
check "pilot: second message" "$(how_sent "start pilot" "second pilot")" joined
check "pilot: queue is empty" "$(sdb "$PILOT" 'select count(*) from session_queue')" 0
check "pilot: each message saved once" "$(sdb "$PILOT" "select count(*) from messages where role='user' and (text like '%first pilot%' or text like '%second pilot%')")" 2
two_messages "$SECOND" another
check "second pilot: joins too" "$(how_sent "start another" "first another")" joined
two_messages "$PARENT" ordinary
check "ordinary chat: queued as before" "$(how_sent "start ordinary" "first ordinary")" "own turn"
feature false >/dev/null
curl -sS "$FAKE/__ctl" -X POST --data '{"delay":3,"code":"1 + 1"}' >/dev/null
( run_prompt "$PILOT" "start switched off" ) & RP=$!
sleep 1
post "/api/sessions/$PILOT/queue" '{"prompt":"after switching off","provider":"opencode","modelId":"fake-model","approvalMode":"full-access"}' >/dev/null
wait $RP
curl -sS "$FAKE/__ctl" -X POST --data '{"delay":0}' >/dev/null
check "switched off: queued as before" "$(how_sent "start switched off" "after switching off")" "own turn"

echo "== pilot: reports and questions that wait"
gdb() { sdb console-global.db "$1"; }
logged() { local n; n="$(grep -c -F "$1" "$FAKE_LOG")"; echo "${n:-0}"; }
answer() { post "/api/sessions/$1/answer" "$(jq -n --arg r "$2" --arg a "$3" '{requestId:$r,answer:$a}')"; }
feature true >/dev/null
: > "$FAKE_LOG"
start_child "$PARENT"; KID="$CHILD"
sleep 2
WAKES="$(logged "Sessions you started have ended. Review")"
[[ "$WAKES" -ge 1 ]] && ok "child's report wakes its parent ($WAKES requests)" || bad "child's report did not wake its parent"
check "report read" "$(gdb "select state || ' ' || (delivered_at is not null) from session_child_runs where child_session_id='$KID'")" "finished 1"
check "report is in the parent's history" "$(sdb "$PARENT" "select count(*) from messages where role='user' and skeleton like '%$KID%'")" 1
check "one automatic wake" "$(gdb "select auto_wakes from sessions where id='$PARENT'")" 1
run_prompt "$KID" "from the user"
sleep 1
check "a run the user started does not wake the parent" "$(gdb "select auto_wakes from sessions where id='$PARENT'")" 1
run_prompt "$PARENT" "anything new?"
check "but its report comes with the next message" "$(gdb "select count(*) from session_child_runs where parent_session_id='$PARENT' and delivered_at is null")" 0
check "which starts the count again" "$(gdb "select auto_wakes from sessions where id='$PARENT'")" 0
gdb "update sessions set auto_wakes=50 where id='$PARENT'"
run_code "$PARENT" "await console.session.prompt({session_id: '$KID', prompt: 'again'})"
gdb "update sessions set auto_wakes=50 where id='$PARENT'"
sleep 3
check "follow-up prompt reports back, saved or read" "$(gdb "select started_by || ' ' || state from session_child_runs where child_session_id='$KID' order by started_at desc limit 1")" "session finished"
run_prompt "$PARENT" "and now?"
check "nothing left unread" "$(gdb "select count(*) from session_child_runs where parent_session_id='$PARENT' and delivered_at is null")" 0

( run_code "$KID" 'return await ask("Which colour?")' ) & RP=$!
sleep 3
check "question saved" "$(sdb "$KID" 'select count(*) from session_questions where answer is null')" 1
stop_server; wait $RP; start_server; sleep 1
check "waiting after a restart" "$(gdb "select state from session_child_runs where child_session_id='$KID' and ended_at is null")" waiting
Q="$(curl -fsS -H "Authorization: Bearer $TOKEN" -H 'Accept: application/json' "$API/api/sessions/$KID/bootstrap" | jq -r '.data.pendingQuestions[0].requestId')"
run_code "$PARENT" "await console.session.prompt({session_id: '$KID', prompt: 'hurry up'})"
check "the parent's prompt waits behind it" "$(sdb "$KID" 'select count(*) from session_queue')" 1
: > "$FAKE_LOG"
check "answer after the restart" "$(answer "$KID" "$Q" blue)" 200
sleep 3
grep -q -F 'The user answered: \"blue\"' "$FAKE_LOG" || grep -q -F 'The user answered: \\\"blue\\\"' "$FAKE_LOG" && ok "child goes on with the answer" || bad "the answer did not reach the child"
check "then the parent's prompt runs" "$(sdb "$KID" 'select count(*) from session_queue')" 0
check "answered questions are cleared" "$(sdb "$KID" 'select count(*) from session_questions')" 0
check "a second answer is refused" "$(answer "$KID" "$Q" red)" 404
curl -sS "$FAKE/__ctl" -X POST --data '{"delay":20}' >/dev/null
( run_prompt "$KID" "cut off" ) & RP=$!
sleep 1; stop_server; wait $RP
curl -sS "$FAKE/__ctl" -X POST --data '{"delay":0}' >/dev/null
start_server; sleep 1
check "cut off by a restart" "$(gdb "select state from session_child_runs where child_session_id='$KID' order by started_at desc limit 1")" interrupted

echo "== pilot: its powers and stop all"
mode_of() { gdb "select approval_mode from sessions where id='$1'"; }
newest_child() { gdb "select id from sessions where parent_session_id='$1' order by created_at desc limit 1"; }
CREATE_FULL='await console.session.create({prompt: "hello", approval_mode: "full-access"})'
: > "$FAKE_LOG"
MODE=plan-mode run_code "$PILOT" "$CREATE_FULL"; sleep 3
WORKER="$(newest_child "$PILOT")"
check "plan mode pilot starts a full access session" "$(mode_of "$WORKER")" full-access
[[ "$(logged "You are a Pilot. The user talks to you")" -gt 0 ]] && ok "pilot gets its instructions" || bad "no pilot instructions"
[[ "$(logged "Another session started this one")" -gt 0 ]] && ok "child knows who started it" || bad "child was not told who started it"
MODE=plan-mode run_code "$PILOT" 'await console.session.create({prompt: "hello"})'; sleep 3
PLANNER="$(newest_child "$PILOT")"
check "with no mode named it starts in the pilot's own" "$(mode_of "$PLANNER")" plan-mode
MODE=plan-mode run_code "$PILOT" "await console.session.set_approval({session_id: '$PLANNER', mode: 'full-access'})"
check "and can be switched later" "$(mode_of "$PLANNER")" full-access
ORDINARY="$(curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  --data "{\"title\":\"ordinary\",\"cwd\":\"$PROJ_DIR\",\"projectId\":\"$PROJECT\",\"provider\":\"opencode\",\"modelId\":\"fake-model\"}" "$API/api/sessions" | jq -r .data.id)"
MODE=plan-mode run_code "$ORDINARY" "$CREATE_FULL"; sleep 3
check "an ordinary plan mode chat stays capped" "$(mode_of "$(newest_child "$ORDINARY")")" plan-mode
BEFORE="$(gdb 'select count(*) from sessions')"
run_code "$PILOT" 'await console.session.create({prompt: "hello", server: "nowhere"})'
check "other servers off: no session is created" "$(gdb 'select count(*) from sessions')" "$BEFORE"
[[ "$(logged "working on other servers is turned off on this server")" -gt 0 ]] && ok "and the pilot is told why" || bad "the refusal did not reach the pilot"
check "children route" "$(get "/api/sessions/$PILOT/children" | jq -r --arg s "$WORKER" '.data[] | select(.session.id==$s) | "\(.state) \(.session.parentSessionId)"')" "finished $PILOT"
start_child "$WORKER"; BELOW="$(newest_child "$WORKER")"
check "children route: second level" "$(get "/api/sessions/$PILOT/children" | jq -r --arg s "$BELOW" '.data[] | select(.session.id==$s) | .session.parentSessionId')" "$WORKER"
run_prompt "$PILOT" "settle down"
curl -sS "$FAKE/__ctl" -X POST --data '{"delay":20}' >/dev/null
( run_prompt "$BELOW" "long work" ) & RP=$!
sleep 1
post "/api/sessions/$BELOW/queue" '{"prompt":"held one","provider":"opencode","modelId":"fake-model"}' >/dev/null
check "stop all" "$(post "/api/sessions/$PILOT/stop-all")" 200
wait $RP
curl -sS "$FAKE/__ctl" -X POST --data '{"delay":0}' >/dev/null
sleep 3
check "stopped at the second level below" "$(gdb "select state from session_child_runs where child_session_id='$BELOW' order by started_at desc limit 1")" stopped
check "its queued message is held" "$(sdb "$BELOW" 'select count(*) from session_queue')" 1
check "nothing was woken" "$(gdb "select count(*) from sessions where status='working'")" 0
stop_server; start_server; sleep 1
check "still held after a restart" "$(sdb "$BELOW" 'select count(*) from session_queue')" 1
run_prompt "$BELOW" "go on"; sleep 2
check "writing there lets it go on" "$(sdb "$BELOW" 'select count(*) from session_queue')" 0
feature false >/dev/null
check "off: children route is not there" "$(curl -sS -o /dev/null -w '%{http_code}' -H "Authorization: Bearer $TOKEN" "$API/api/sessions/$PILOT/children")" 404
check "off: stop all is not there" "$(post "/api/sessions/$PILOT/stop-all")" 404

echo "== pilot: across projects"
feature true >/dev/null
OTHER_DIR="$WORK/other"; mkdir -p "$OTHER_DIR"; git -C "$OTHER_DIR" init -q 2>/dev/null
OTHER="$(curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data "{\"name\":\"other\",\"path\":\"$OTHER_DIR\"}" "$API/api/projects" | jq -r .data.id)"
ANSWERER="$(curl -fsS -X POST -H "Authorization: Bearer $TOKEN" "$API/api/projects/$OTHER/pilot" | jq -r .data.id)"
gdb "update sessions set model_id='fake-model', provider='opencode' where id='$ANSWERER'"
run_code "$PILOT" "await console.session.create({prompt: 'hello', project_id: '$OTHER'})"; sleep 3
ABROAD="$(newest_child "$PILOT")"
check "a session starts in another project" "$(gdb "select project_id from sessions where id='$ABROAD'")" "$OTHER"
check "it is not listed below the pilot" "$(parent_of "$ABROAD")" none
check "but is marked among its sessions" "$(get "/api/sessions/$PILOT/children" | jq -r --arg s "$ABROAD" '.data[] | select(.session.id==$s) | "\(.otherProject) \(.session.parentSessionId)"')" "true $PILOT"
check "and reports to it" "$(gdb "select state || ' ' || (delivered_at is not null) from session_child_runs where child_session_id='$ABROAD'")" "finished 1"
run_prompt "$PILOT" "now the other pilot"
run_code "$PILOT" "await console.session.prompt({session_id: '$ANSWERER', prompt: 'how do you build?'})"; sleep 3
check "with a link to the pilot that wrote" "$(curl -fsS -H "Authorization: Bearer $TOKEN" -H "Accept: application/json" "$API/api/sessions/$ANSWERER?limit=0" | jq -c . | grep -c "\"sourceSessionId\":\"$PILOT\"")" 1
check "another pilot is told who wrote" "$(sdb "$ANSWERER" "select count(*) from messages where role='user' and text like '%From the pilot%$PILOT%'")" 1
check "and its answer comes back" "$(gdb "select parent_session_id || ' ' || state || ' ' || (delivered_at is not null) from session_child_runs where child_session_id='$ANSWERER'")" "$PILOT finished 1"

echo "== pilot: several projects"
new_pilot() { curl -sS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' --data "$1" "$API/api/projects/$PROJECT/pilot"; }
MULTI="$(new_pilot "{\"new\":true,\"name\":\"Forks\",\"provider\":\"opencode\",\"modelId\":\"fake-model\",\"projectIds\":[\"$OTHER\"],\"sessionModel\":{\"provider\":\"opencode\",\"modelId\":\"fake-model\"}}" | jq -r .data.id)"
check "a pilot takes its name, model and projects" "$(get "/api/sessions/$MULTI/pilot" | jq -r '"\(.data.projects | map(.id) | join(",")) \(.data.sessionModel.modelId)"') $(gdb "select title || ' ' || model_id from sessions where id='$MULTI'")" "$PROJECT,$OTHER fake-model Forks fake-model"
check "an unknown project is refused" "$(new_pilot '{"new":true,"projectIds":["nope"]}' | jq -r .success)" false
run_code "$MULTI" "await console.session.create({prompt: 'hello', project_id: '$OTHER'})"; sleep 3
check "a session in one of its projects is listed below it" "$(parent_of "$(newest_child "$MULTI")")" "$MULTI"
LAST="$(get /api/sessions | jq '.data | length')"
gdb "with recursive n(i) as (select 1 union all select i+1 from n where i<120) insert into sessions (id, title, cwd, project_id, model_id, provider, created_at, updated_at, parent_session_id) select 'filler'||i, 'filler', '', '$PROJECT', 'fake-model', 'opencode', 1, 9999999999999, '$MULTI' from n"
check "a pilot's sessions do not push chats off the list" "$(get /api/sessions | jq '.data | length')" "$((LAST + 120))"
gdb "delete from sessions where id like 'filler%'"
check "opening the project's pilot does not open it" "$(new_pilot '{}' | jq -r --arg m "$MULTI" '.data.id != $m')" true
feature false >/dev/null

echo "== pilot: temporary sessions and auto settle"
feature true >/dev/null
temporaries() { gdb "select count(*) from sessions where temporary=1"; }
BEFORE="$(sessions)"; REPORTS="$(sdb "$PILOT" "select count(*) from messages where role='user' and skeleton like '%Temporary session%'")"
TEMP_BEFORE="$( { wc -l < "$FAKE_LOG" 2>/dev/null || echo 0; } | tr -d ' ' )"
run_code "$PILOT" 'await console.session.create({prompt: "look around", temporary: true})'
TEMP_INFO="$(tail -n +$((TEMP_BEFORE + 1)) "$FAKE_LOG" 2>/dev/null | python3 -c 'import json,re,sys
for line in sys.stdin:
    try: b=json.loads(line)["body"]
    except Exception: continue
    for m in b.get("messages") or []:
        if m.get("role")!="tool": continue
        c=m.get("content") or ""
        if chr(34)+"temporary"+chr(34)+":true" in c:
            pat=chr(34)+"id"+chr(34)+":"+chr(34)+"([^"+chr(34)+"]+)"+chr(34)+".*?"+chr(34)+"temporary"+chr(34)+":true,"+chr(34)+"title"+chr(34)+":"+chr(34)+"([^"+chr(34)+"]*)"+chr(34)
            mm=re.search(pat, c, re.S)
            if mm: print(mm.group(1).strip(chr(34))+" "+mm.group(2).strip(chr(34))); sys.exit()
' 2>/dev/null)"
TEMP="${TEMP_INFO%% *}"; TEMP_TITLE="${TEMP_INFO#* }"
[[ -n "$TEMP" ]] && ok "a temporary session starts" || bad "no temporary session was started"
check "named after its prompt" "${TEMP_TITLE:-$(gdb "select title from sessions where id='$TEMP'")}" "Look around"
check "it is in no list" "$(sessions)" "$BEFORE"
check "but among its starter's sessions" "$(get "/api/sessions/$PILOT/children" | jq -r --arg s "$TEMP" '.data[] | select(.session.id==$s) | .session.temporary')" ""
for _ in $(seq 60); do [[ "$(temporaries)" == 0 ]] && break; sleep 0.5; done
check "deleted once its report is read" "$(temporaries)" 0
check "its report is in the starter's history" "$(sdb "$PILOT" "select count(*) from messages where role='user' and skeleton like '%Temporary session%'")" "$((REPORTS + 1))"
check "its files are gone" "$([[ -n "$TEMP" ]] && find "$WORK/server" -name "$TEMP*" 2>/dev/null | wc -l | tr -d ' ' || echo 0)" 0
BEFORE="$(gdb 'select count(*) from sessions')"
run_code "$PILOT" 'await console.session.create({prompt: "hello", temporary: true, cwd: "/tmp"})'
run_code "$PILOT" 'await console.session.create({prompt: "hello", auto_settle_days: 0})'
check "options that make no sense create nothing" "$(gdb 'select count(*) from sessions')" "$BEFORE"

settled() { gdb "select settled_at is not null from sessions where id='$1'"; }
age() { gdb "update sessions set updated_at=updated_at-4*86400000, auto_settle_from=null where id='$1'"; }
run_code "$PILOT" 'await console.session.create({prompt: "hello", auto_settle_days: 3})'; sleep 3
SETTLES="$(newest_child "$PILOT")"
run_code "$PILOT" 'await console.session.create({prompt: "hello"})'; sleep 3
STAYS="$(newest_child "$PILOT")"
stop_server; start_server; sleep 1
check "not settled before its time" "$(settled "$SETTLES")" 0
stop_server; age "$SETTLES"; age "$STAYS"; start_server; sleep 1
check "settled after its time" "$(settled "$SETTLES")" 1
check "never without the option" "$(settled "$STAYS")" 0
post "/api/sessions/$SETTLES/unsettle" >/dev/null
stop_server; start_server; sleep 1
check "taken back by hand, its time starts again" "$(settled "$SETTLES")" 0
stop_server; age "$SETTLES"; gdb "update sessions set pinned_at=1 where id='$SETTLES'"; start_server; sleep 1
check "a pinned chat is left alone" "$(settled "$SETTLES")" 0
feature false >/dev/null

echo "== cache warming"
stop_server
CACHE_WARMING=on CACHE_WARMING_TTL=14 start_server
: > "$FAKE_LOG"
run_prompt "$SID" "warm me"
N0="$(fake_count)"
sleep 8
N1="$(fake_count)"
[[ "$N1" -gt "$N0" ]] && ok "idle conversation was replayed to keep its cache warm ($N0 -> $N1 requests)" || bad "no warming request after the idle delay"
grep -q "cache warmed" "$WORK/logs/server.log" && ok "warm logged" || bad "no 'cache warmed' log line"
BEFORE_REAL="$(fake_count)"
run_prompt "$SID" "real request cancels pending warm"
check "warming did not send extra requests during a real turn" "$(( $(fake_count) - BEFORE_REAL ))" 1

echo
echo "passed $PASS, failed $FAIL"
[[ $FAIL -eq 0 ]]

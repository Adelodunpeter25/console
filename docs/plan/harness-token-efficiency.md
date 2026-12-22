# Harness Token Efficiency

Status: **in progress** (paused 2026-10-02; state and paths refreshed
2026-11-13, re-checked against the code 2026-12-21). Phase 1 done, Task 3.0
done, `sparse_line_numbers` A/B done (keep off), Phase 2 Tasks 2.1–2.2 done,
Phase 3 Tasks 3.1–3.3 done, Task 4.2 done, Task 4.4 superseded by codemode.
Still open: Task 2.3 (setup breakpoint), 2.5, 4.5, the rest of 4.6, and the
bench validation runs. See "Next steps" under Results log.

Note: since the audit below was written, the tools/providers/agent packages
moved under `internal/`. Paths in this doc reflect the current layout. As of
2026-12-21: per-turn agent wiring (tools, setup, subagent, vision swap) lives
in `internal/run/turn_exec.go`, not `turns.go`; and the test files this doc
names under `tests/agent/`, `tests/tools/`, `tests/bench/` and
`tests/providers/` are not in the current tree (only `tests/api` and
`tests/mcp` remain), so the "Test:" lines below describe intent, not files
that exist today.

## Goal

Lower the token cost of each **completed task** in the Go agent harness
(`apps/server-go`) without making the agent worse at its job.

- **Objective:** fewer price-weighted tokens per completed task.
- **Constraint:** no drop in task success on our fixed benchmark tasks.

Measure per task, not per request. Every turn resends the whole prefix (tool
definitions, system prompt, conversation so far). A change that makes each
request smaller but adds turns can cost more overall.

Background: Cursor's write-up "Improved token efficiency for longer agent
runs" (Sep 2026). They cut overall token cost about 7% by trimming the
system prompt (about 66% shorter), loading rarely used tools on demand (60%
fewer tool-description tokens), fixing their cache layout (20% fewer cold
cache misses), numbering only every 10th line in file reads (1.6% fewer
cache-read tokens), and tuning subagents. Use these numbers to judge rough
size, not as targets.

## Principles

1. **Change what the harness sends, not how hard the model tries.** Never
   tell the model to "save tokens" or "be brief". That makes models give up
   on ambitious work.
2. **Describe; don't command.** Replace MUST, NEVER and `<critical>` with
   plain descriptions of what a tool does. Keep instructions only for things
   the model can't know (product, environment, the user's process) and for
   quirks we've actually seen in transcripts.
3. **Static context is for what most turns need.** Everything else should be
   something the model can look up.
4. **Expect removals to win.**
5. **Never truncate silently.** Large output goes to a file, and the model
   gets a path and a tail.
6. **One change per commit, and every change can be rolled back.** Risky
   changes go behind a flag.

## Current state (audit, 2026-09-24; cache row updated 2026-11-13)

| Area | Where | Finding |
|---|---|---|
| Prompt assembly | `internal/agent/systemprompt/builder.go`, cached per session in `internal/run/prompt_cache.go`, wired in `internal/run/turn_exec.go` | Was one flat string. Tasks 2.1/2.2 split it into a stable `StableSystem` and a per-session `Setup` sent as a leading user message, so volatile values (date, branch, tree, model) no longer sit in the cached system prefix. |
| Tool inventory | **removed (2026-11-13)** | The `renderTools` name list duplicated the tool schemas; it is gone from the stable prompt. |
| Emphasis | `renderContextFiles`, `renderWorkstation` | Prompt-side Task 4.1 lines landed 2026-11-13: MUST/scolding lines rewritten or deleted. Remaining: tool-description tightening. |
| Workspace tree | **removed (2026-11-13)** | The tree section and `workspacetree.go` are gone; the model discovers structure with `glob`/`list_dir`. Watch turns on the next bench run. |
| Claude cache | `internal/providers/claude/convert.go` (last message, last tool), `stream.go` (stable system block) | Breakpoints on the stable system block, the last tool, and the last message. The setup user message still has **no** breakpoint (Task 2.3, still open 2026-12-21). Per-request context (mode, chat refs, background work) is appended after the last breakpoint (`AppendTail`) so it doesn't touch the cached prefix. |
| OpenCode cache | `internal/providers/opencode/stream.go` | Responses path sends `prompt_cache_key`. **The Chat path (`runChat`) sends no cache key.** |
| Usage telemetry | `loop.TurnUsage` (`internal/agent/loop/message.go`), each provider's `NormalizeUsage` | Per-turn input, cache read/write and output are recorded on the assistant message, and Phase 1 added per-run totals and a breakdown; per-tool cost share is still partial. |
| File reads | `internal/agent/tools/file_tools.go` | Task 3.0 capped default reads at 300 lines; every kept line is still numbered (`%*d: `). |
| Bash output | `internal/agent/tools/bash_tools.go` | Task 3.1 (2026-11-13): over the 50 KB cap the full output is spilled to a file and the **tail** is shown. bashJob ring-buffer drops are spilled too (2026-11-13). |
| Firecrawl / webFetch | `internal/agent/tools/firecrawl.go`, `web_fetch_tool.go` | Task 3.1 (2026-11-13): webFetch spills bodies over 512 KB (reads up to 5 MB) and keeps the head; Firecrawl scrape spills markdown over 25 KB. |
| Tools shipped | `internal/agent/codemode`, `internal/run/turn_exec.go` (`agent.ToolDefs`) | **Changed (codemode default):** only `code` and `codeReset` schemas go to the provider; the built-in tools are reached from the JS REPL, described by `codemode.SetupHint` in the setup message. (Audit-time finding was 17 full schemas per request.) |
| Compaction | `internal/agent/compaction/llm.go` | Summary prompt is already short. The full history isn't saved anywhere the agent can search. |
| Subagent | `internal/agent/loop/subagent.go` | Now gets a one-line role preamble + the parent's `StableSystem` + a report format (Answer/Evidence/Changes/Risks), and the parent's setup as its leading message (no tree any more). Still returns the child's entire streamed text as its "summary" (Task 4.6). |

## Test setup: Claude Haiku on the Claude Code provider

All cost measurements use the `claude` provider (Claude Code OAuth
subscription) with **`claude-haiku-4-5`**. That's the model with remaining
usage on the account.

Why Haiku instead of OpenCode:

- **Real cache numbers.** Anthropic reports `cache_read_input_tokens` and
  `cache_creation_input_tokens` on every response, and `NormalizeUsage`
  (`internal/providers/claude/stream.go`) already maps them into `TurnUsage`.
  We don't need to estimate caching locally.
- **Explicit cache breakpoints** are already wired up
  (`claude/convert.go:326,391`, `stream.go:162` as of 2026-12-21), so the Phase 2 work is
  measured on the provider it's actually designed for.
- **Real prices.** Haiku 4.5 list prices (per million tokens) are uncached
  input $1.00, cache read $0.10, cache write (5 min) $1.25, output $5.00.
  The bench reports weighted cost in real dollars using these prices, kept
  as a table in the bench tool so it's easy to add other models.
- More consistent quality, so each run is less noisy.

Things to know about Haiku and the subscription:

- **Minimum cacheable prefix.** Haiku 4.5 only caches a prefix of at least
  **4,096 tokens**. A cache breakpoint on a shorter prefix gets no cache
  hit, even when the prefix is identical. That matters after Phase 4.1
  trims the prompt: the tools plus stable system block may drop under
  4,096 tokens. If so, the breakpoint after the setup message (tools +
  system + setup) is the one that actually caches. Task 2.3 has to check
  this with real numbers instead of assuming.
- **The usage limit must not be exceeded.** The subscription limit is a
  hard ceiling, so the bench has a budget guard (Task 1.7) that checks the
  Claude usage report before and during a run, and stops early.
- **Keep runs small.** Default to `--runs 2` on the full 12-task set, and
  run only the tasks a change affects when checking just that change. Save
  the full set for the baseline and for final checks before flipping a
  flag's default.
- **Rate limits.** `doRequest` already retries on 429 and 529. The bench
  runs tasks one after another with a short pause between them.
- **Required identity line.** `ClaudeCodeSystemInstruction` stays as the
  first system block. Prompt trimming (4.1) never touches it.

OpenCode Go (API key) is an optional **second check** to see whether prompt
changes also work on a non-Anthropic model. The Responses path reports some
cached tokens. If we want better cache numbers on the Chat path, sending
`prompt_cache_key` there (as the Responses path already does) is a small
optional follow-up.

---

## Phase 1: Telemetry and baseline (change directly)

Everything after this depends on it.

### Task 1.1: Token totals per run
- **Files:** `internal/agent/loop/loop.go`, new `internal/agent/loop/usage.go`.
- **Change:** keep a `RunUsage` on the agent that adds up every
  `TurnUsage` in a run: turns, input, cacheRead, cacheWrite, output,
  reasoning, plus dollar cost from the bench price table. At the end of a run, emit it
  once as a new internal event, or attach it to `EventTurnDone`. Subagent
  runs add their totals to the parent under a `subagents` field, so we can
  measure the whole tree.
- **Test:** `tests/agent/usage_test.go`. Use a fake provider that emits known
  usage and check the totals, including a nested subagent.

### Task 1.2: Per-source size breakdown
- **Files:** `internal/agent/systemprompt/builder.go` (already returns
  `Sections`), new `internal/agent/loop/breakdown.go`.
- **Change:** for each request, estimate tokens (`compaction` estimator) for
  each source:
  - system-prompt sections, by `Section.Name`
  - tool definitions, per tool
  - history, split into user text, assistant text, tool results (grouped by
    tool name) and compaction summaries

  Log this at debug level. The bench tool reads it.
- **Test:** `tests/agent/breakdown_test.go`, using a known prompt and history.

### Task 1.3: Per-tool stats
- **Change:** for each run, count how many times each tool was called, how
  many of those calls returned `IsError`, and how many bytes each tool
  returned. Classify errors as `invalid_args | env | provider | timeout |
  aborted | unknown`, based on the error type from the executor
  (`agent/loop/executor.go`) and the tool. Unknown errors are harness bugs.
  Log them.
- **Test:** `tests/agent/toolstats_test.go`.

### Task 1.4: Save rendered requests
- **Change:** when `CONSOLE_DUMP_REQUESTS=<dir>` is set, write each provider
  request body as JSON (`<run>/<turn>.json`), for all providers. Off by
  default. We read these dumps by hand to spot duplicated text, changing
  values and blocks in the wrong order.
- **Where:** one helper in `internal/providers/shared`, called from each
  provider's `postJSON` or equivalent.

### Task 1.5: Bench tool and task set
- **Files:** `apps/server-go/cmd/bench/main.go` (done; the runner itself
  lives in `internal/bench/`), and task files in
  `apps/server-go/bench/tasks/*.toml`.
- **Task set:** 12 realistic tasks written the way the user really writes
  (short, slightly vague), against a copy of this repo at a pinned commit
  (a git worktree under a temp dir). Mix:
  - 3 questions about the code ("where is the cache breakpoint set for claude?")
  - 3 small edits with a checkable result ("add a `Truncated` field to X")
  - 2 bug fixes with a failing Go test the task has to make pass
  - 2 multi-step tasks (read, then edit several files, then run a test)
  - 1 long-output task (run a noisy command, find the error)
  - 1 task that tends to trigger a subagent

  Each task has a `check` command (test, grep, or a file assertion) that
  decides success automatically.

  **Current set (2026-12-21):** `bench/tasks/` holds only 7 of the original
  12 (01–05, 11, 12), plus four `20-browser-*` tasks from separate browser
  work. The bug-fix and multi-step tasks (06–10) are no longer in the tree,
  so a "full 12-task set" run as described below isn't possible until they
  are restored or replaced.
- **Runner:** for each task, repeated N times (default 2): reset the
  worktree, run the agent loop in-process with the `claude` provider and
  `claude-haiku-4-5` (using the same credential the app uses,
  `claude.LoadCredential`), run `check`, and record success, turns,
  RunUsage, dollar cost, cache hit rate, tool stats and wall time.
- **Flags:** `--provider` (default `claude`), `--model` (default
  `claude-haiku-4-5`), `--runs`, `--tasks`, `--flags key=value,...` (turns
  on harness feature flags, see Phase 4), `--max-usage-pct` (see Task 1.7),
  `--out results.json`.
- **Output:** a table per task and overall: success rate, median turns,
  median dollar cost per **successful** task, cache-read share of input,
  cold-miss rate (turns after the first with `cacheRead == 0`), tool error
  rate, and cost share by source. Also `bench compare a.json b.json` to show
  the difference.
- **Test:** `tests/bench/bench_test.go` runs the runner with a fake provider
  (no network).

### Task 1.6: Record the baseline
- Run `go run ./cmd/bench --runs 2 --out bench/results/baseline.json`
  (Claude Haiku).
- Add a short "Baseline" section to this doc: cost share by source × billing
  type, static tokens per request, turns per task, and per-tool usage and
  error rate. Rank the rest of the work with it.

### Task 1.7: Usage budget guard for the Claude subscription
- **Files:** `internal/bench/budget.go`, reusing `providers/usage`
  (`Service.GetUsage(ctx, "claude")` → `Report.Limits[].Amount`, which is a
  utilization percentage).
- **Change:**
  - Before starting, fetch the Claude usage report. Refuse to start if any
    limit (5-hour session, weekly, weekly per-model) is at or above
    `--max-usage-pct` (off by default; pass e.g. `--max-usage-pct 80` to enable).
  - Re-check between tasks (call `Service.Invalidate("claude")` first, so
    the numbers aren't cached). Stop cleanly as soon as the limit is
    crossed, and write partial results marked `"aborted": "budget"`.
  - Estimate how much a run will use before it starts: tasks × runs × the
    median cost per task from the last results file. Print the estimate,
    and ask for `--yes` when it's more than 10 percentage points of the
    remaining budget.
  - Also stop immediately on a 429 that has already used up its retries,
    since that means the limit is hit.
- **Test:** `tests/bench/budget_test.go`, with a fake usage report: refuses
  above the threshold, stops partway through, and writes partial results.

---

## Baseline (2026-09-24, Claude Haiku 4.5, commit 708a7b21)

`apps/server-go/bench/results/baseline.json`: 12 tasks × 2 runs, $1.24 total.

| Metric | Value |
| --- | --- |
| Success rate | 67% (16/24) |
| Median turns per task | 14 |
| Median cost per successful task | $0.045 |
| Share of input read from cache | 94% |
| Cold misses (later turns with no cache read) | 0% |
| Tool error rate | 12% |

Estimated input tokens by source, summed over every request:

| Source | Share |
| --- | --- |
| Tool definitions | 32.0% |
| `read_file` results | 26.7% |
| `bash` results | 9.2% |
| Tool-call arguments in history | 8.7% |
| `grep` results | 3.9% |
| System prompt (all sections) | 14.4% (repo-rules 3.9, workspace tree 3.7, skills 3.0, commands 1.4, other 2.4) |
| Assistant text | 2.7% |

What it tells us:
- Tool definitions are the largest single cost, and they are sent on every
  turn. Trimming them (Phase 3/4) is the biggest win.
- `read_file` output is next: whole files are read and kept in history.
  Output limits and read ranges (Phase 3) come second.
- The cache already works well (94%, no cold misses). Phase 2 aims to cut
  what gets written to the cache, not to fix misses.
- The 8 failures come from the model, not the harness: Haiku answers without
  searching (task 02), and edits the old TypeScript server `apps/server`
  instead of `apps/server-go` (tasks 03, 09). Keep these tasks; a harness
  change should not make them worse.
- The same task can take 15 or 39 turns, so compare runs by median, with
  at least 2 runs per task.

## Phase 2: Cache layout (change directly)

Keep the reusable prefix byte-for-byte identical across turns, and as long
as possible:

`tools → stable system prompt → [breakpoint] → setup message (skills, rules, commands, AGENTS.md, workstation) → [breakpoint] → conversation`

### Task 2.1: Split the system prompt into stable and volatile parts — **done**
- **File:** `internal/agent/systemprompt/builder.go`.
- **Change:** `Result` gets `StableSystem` and `Setup`.
  - **Stable:** identity, approval-mode instructions, what skills are for,
    and the `<critical>` block (rewritten in Phase 4).
  - **Setup** (moved out of the system prompt): skills list, rules, slash
    commands, AGENTS.md / context files, and workstation info (cwd, OS,
    arch, model — date and branch were removed on 2026-11-13; the model
    runs `date` / `git branch` when needed).
  - Keep `SystemPrompt` as the joined string, so callers that haven't been
    changed keep working.
- **Test:** `tests/agent/systemprompt_test.go`. Check that the stable part
  contains no date, cwd or branch, and is identical across two builds with
  different dates and branches.

### Task 2.2: Send setup as a leading user message — **done**
- **Files:** `internal/agent/loop/loop.go` (`TurnRequest` gets a `Setup string`,
  `SetupMessage` builds the leading user message), `internal/run/turn_exec.go`
  (was `turns.go`), and each provider's message converter.
- **Change:** providers put `Setup` in a first user message
  (`<setup>…</setup>`) before the conversation. It's built once when the
  session starts and saved with the session, so it stays the same across
  turns and is only rebuilt when cwd, model or approval mode changes, or on
  compaction. (Since 2026-11-13 the setup holds no volatile values at all —
  date and branch are gone — so nothing invalidates it mid-day.)
- **Where to cache it:** landed as an in-memory per-session cache in
  `internal/run/prompt_cache.go` (`frozenSetup`); the model is no longer part
  of the key (it rides in the request tail), and values that change mid-run
  (mode, newly enabled capabilities, background work) go in the tail too.
- **Test:** provider tests check the order: system, then setup, then
  history. A run test checks that setup stays the same across two turns.

### Task 2.3: Explicit breakpoints (Claude) — **resume here**
- **File:** `internal/providers/claude/stream.go` and `convert.go`.
- **Current state (re-checked 2026-12-21, unchanged since 2026-11-13):**
  three breakpoints exist — the last tool definition (`ConvertTools`), the
  stable system block (`BuildRequestBody`), and the last message
  (`ConvertMessages`). The setup user message gets **none**, so any
  mid-conversation prefix edit falls back to re-reading from the stable
  system block. With codemode the tool list is just `code` + `codeReset`,
  so the tools + stable system prefix is now small; the 4,096-token check
  below matters more than when this was written.
- **Change:** the system prompt becomes two blocks: the Claude Code identity
  plus the stable part, with `cache_control` on the stable block. Put a
  second breakpoint on the setup user message, and keep the existing one on
  the last message. That's 4 breakpoints in total (tools, stable system,
  setup, tail), which is Anthropic's limit.
- **Haiku minimum:** caching only works from 4,096 tokens up. Log the token
  count at each breakpoint, and when it's under 4,096, skip that breakpoint
  (it's wasted). The bench confirms the first turn shows a
  `cache_creation_input_tokens` write, and later turns show
  `cache_read_input_tokens` for tools + system + setup.
- **Test:** `tests/providers/claude_provider_test.go` checks the breakpoint
  positions.

### Task 2.4: Deterministic serialization
- **Change:** sort tool definitions by a fixed order (registry order, never
  map iteration). Check that `MergeToolDefinitions` and every converter keep
  that order. Check that JSON schemas serialize with stable key order (Go
  `encoding/json` sorts map keys; structs follow field order).
- **Test:** build the same request twice and assert the bytes are
  identical. Use the Task 1.4 dumps to confirm between real turns.
- **State (2026-12-21): partly in place.** `Registry.Definitions()` sorts
  base tools by name and appends lazily added tools in load order, and
  `loop.PrefixTracker` (`internal/agent/loop/prefix_log.go`) logs which part
  of the prefix (system, setup, tools, a message index) changed between
  requests. The byte-identical request test does not exist yet.

### Task 2.5: Don't switch models mid-conversation
- **Change:** the vision fallback in `internal/run/turn_exec.go` swaps the model for
  the whole turn, which throws away the cache. Run it as a one-off subagent
  call (describe the image, return text) instead of switching the main
  model. **Proposal only** until measured, because it changes behavior.
- **State (2026-12-21):** half there. Images in **tool results** (e.g.
  `readFile` on a png) already go through a one-off describe call
  (`internal/agent/vision`, `visionDescriber` in `internal/run/models.go`).
  Image **attachments on the user message** still swap the whole turn to the
  vision model.

### Validate Phase 2
Run bench (Haiku) against the baseline. Expect: the same success rate, a
higher cache-read share of input from turn 2 onward, and fewer cold misses
(turns after the first with `cacheRead == 0`). All of these come from real
Anthropic usage fields.

---

## Phase 3: Tool output (change directly)

**Order change (2026-09-24):** Phase 2 Tasks 2.3–2.5 are paused. `read_file`
results (26.7%) are handled before bash output (9.2%).

### Task 3.0: Smaller default reads (done)
- `read_file` with no `startLine`/`endLine` returns the first 300 lines, with
  a header like "Output truncated at line 300 of 842. Continue with
  startLine=301." Ranged reads still go up to the 2,000-line ceiling.
- Tool descriptions point to our own search tools (`grep`/`glob`), never to
  searching through the shell.
- Sparse line numbers (Task 4.3) exist behind
  `CONSOLE_HARNESS_SPARSE_LINE_NUMBERS=1`, off by default. When it's on, the
  desktop read-file view shows blanks for unnumbered lines.
- Replacing outdated copies of a re-read file in history is **deferred**. It
  rewrites older messages, which breaks the cache from that point on.
- **Validate:** one bench run against the baseline. Watch success rate, turns
  per task, and the `read_file` share. If turns go up a lot, raise the cap.
- **Test:** `tests/tools/read_file_test.go`.

### Task 3.1: Save large output to a file instead of cutting it off — **done (2026-11-13)**
- **Files:** `internal/agent/tools/bash_tools.go`,
  `internal/agent/tools/spill.go` (new), `web_fetch_tool.go`, `firecrawl.go`.
- **What landed:** output over the cap is written to
  `<tmp>/console-tool-output/<session>/...` and the result keeps the **tail**
  (50 KB) with a "full output saved to <path>" notice; webFetch keeps the
  **head** (512 KB of a 5 MB read) and spills the rest; Firecrawl scrape
  spills full markdown over 25 KB. Secrets are redacted before spilling.
  Tests: `tests/tools/spill_test.go`.
- **Validate:** one bench run against the baseline. Watch success rate, turns
  per task, and the `bash`/`read_file` shares.
- **Change:** when stdout or stderr is over the limit (keep 50 KB for now,
  and consider lowering it to about 16 KB after measuring), write the full
  stream to `<session-tmp>/tool-output/<callID>.<stdout|stderr>.log`, and
  return:
  ```
  stdout: 812 KB, 9,431 lines, full output saved to /…/call_abc.stdout.log
  --- last 80 lines ---
  …
  ```
  The model can then `grep`, or use `read_file` with a line range, on the
  saved file. Keep the tail, not the head.
- bashJob pages: done (2026-11-13) — the job manager's ring buffers spill
  whatever they drop to `<tmp>/console-tool-output/<session>/<jobID>.<stream>.log`,
  and output pages report the dropped char count and spill path instead of a
  bare `truncated: true`.
- **Test:** `tests/tools/spill_test.go`. Check large output gives a file
  with the full contents, a tail, and the stated size; small output is
  unchanged.

### Task 3.2: Strip noise from command output — **done (2026-11-13)**
- **Change (landed):** bash results are cleaned before they reach the model:
  ANSI escape sequences (CSI/OSC) are stripped and carriage-return progress
  redraws collapse to the last frame of each line. The spill file keeps the
  raw bytes. Tests: `tests/tools/edit_errors_test.go`.

### Task 3.3: Fix recurring tool errors — **done (2026-11-13)**
- **editFile not-found** now diagnoses the near-miss: it reports a
  whitespace-insensitive match (with the line number) when only indentation
  or line endings differ, CRLF mismatches, and otherwise the 3 closest
  matching lines by similarity.
- **editFile ambiguous** now lists the line numbers of every occurrence.
- **Required fields are enforced** in the generic tool executor: a call
  omitting a schema-required field fails with "Missing required fields for
  <tool>: …" instead of a confusing failure deeper in the tool (an omitted
  `oldContent` used to match the empty string everywhere).
- **Next check:** after the next bench run, see whether the `editFile` error
  rate (18/76 in baseline-v2) drops.

---

## Phase 4: Behind flags (A/B with bench)

Every task in this phase adds a flag read from `console.toml`
`[harness]` or from the environment (`CONSOLE_HARNESS_<NAME>=1`), passed
through `BuildOptions` and the tool setup. The default stays at today's
behavior until bench shows no drop in success and lower cost. Then flip the
default in a separate commit.

Put flag loading in a new `internal/agent/flags` package with a `Flags`
struct. `bench --flags` sets it directly. **Package exists (2026-11-13):**
`Flags` lives in `internal/agent/flags` with `FromEnv`; `sparse_line_numbers`
already reads through it, and the bench keeps recording active
`CONSOLE_HARNESS_*` vars into results `flags`. Future Phase 4 flags get a
struct field + a `FromEnv` entry, and read through their tool constructors.

### Task 4.1: `prompt_trim`: rewrite the system prompt
**Prompt-side changes landed 2026-11-13 (no flag, direct change):** identity
no longer asks for brevity; "Each response MUST advance the task" deleted;
informed-action line rewritten as a plain fact; plan-mode critical compressed
to one line (still names writePlan/docs/plan via the approval-mode section);
full-access lecturing removed; repo-rules header and grep line rewritten;
workstation duplicate "Today is / Working directory" line deleted.

Label every line: **keep / rewrite / delete / move**. Planned changes:

| Line / section | Action | Reason |
|---|---|---|
| `defaultIdentity` | keep, tighten | Product identity. Drop "correctly and concisely" (asks for brevity). |
| `# Tool inventory` list | **deleted (2026-11-13)** | Repeated the tool schemas. |
| "You MUST follow the context files below for all tasks:" | rewrite | → "Project rules from AGENTS.md and similar files:" |
| "Context files above are loaded automatically. Do not waste tools grepping for AGENTS.md…" | rewrite | → "These files are already loaded." (a quirk we've seen, so keep it as a fact) |
| `<critical>` "Each response MUST advance the task." | delete | Capable models do this already; emphasis. |
| `<critical>` "Default to informed action; do not ask for confirmation…" | kept as a plain stable sentence | Real quirk (stopping to ask permission). → "Use tools or the repo to answer questions instead of asking the user." The `<critical>` wrapper and the duplicate shell-search line were removed (2026-12-07). |
| Plan-mode `<critical>` | keep, rewrite | The mode depends on it. → "Plan mode: discuss and ask questions; no file writes." |
| "Today is X. Working directory is Y." | **deleted (2026-11-13)** | Repeated the workstation block. The workstation block itself now holds only session-stable facts: **date and git branch were removed too** (2026-11-13) — they went stale in the cached prompt over multi-day sessions, and the model can run `date` / `git branch` when a task needs them. No midnight cache invalidation needed. |
| Skills header sentence | keep | Tells the model the skill lookup exists. |
| Approval-mode text (`approvalModeInstructions`) | **done (2026-11-13)** | Full-access lecturing ("freedom is not a license…") removed; plan-mode text compressed, still names writePlan/docs/plan. |
| Tool descriptions (`jsonschema` tags) | **done (2026-11-13)** — bash, bashJob and editFile tightened; bash's false-timeout line replaced with the real promotion behavior. Everything else was already tight; `todo` stays as expanded in 31158ec9. (The `todo` tool was later removed entirely.) |

Also audit `SYSTEM.md` handling and the subagent preamble in the same pass.
**Measure:** static tokens per request, success, turns.

### Task 4.2: `no_workspace_tree` — **done (2026-11-13), tree removed outright**
- The workspace tree section was removed from the prompt (and
  `workspacetree.go` deleted) instead of being flag-gated: the model has
  `list_dir`/`glob` for discovery. Workstation info (OS, cwd; branch removed 2026-11-13)
  stays.
- **Watch:** turns per task and `list_dir`/`glob` calls on the code-question
  tasks in the next bench run. If turns go up enough to cancel out the
  savings, restore a minimal one-line directory hint instead of the tree.

### Task 4.3: `sparse_line_numbers`
- `read_file` numbers only line 1, every line that's a multiple of 10, and
  the last line, like this:
  ```
   1: package foo
      import "x"
  ...
  10: func Bar() {
  ```
  Keep the column width aligned so line counting stays easy.
- **Watch:** `editFile` failure rate and citation accuracy on the
  code-question tasks (the checks assert on the cited line numbers).

### Factory harness follow-ups

The Factory article reinforces several principles for this plan:

- **Minimal default tool surface:** aim for the smallest useful set, rather than
  copying Factory's exact "2 tools rather than 11" number. Keep ordinary repo
  work available and defer web access, memory, background-job inspection,
  multi-question prompts, batch writes, and MCP groups until needed.
- **Append-only discovery:** loading a tool must append its schema for the rest
  of the run, never reorder or insert into the cached prefix.
- **Structured data and compact results:** give scripts whole files and typed
  search results; return concise mutation summaries and spill large output to a
  searchable file with a bounded tail.
- **Explicitly deferred work:** background scripts, partial output, wake-up,
  and status/wait/stop controls are follow-up work, not first-iteration
  codemode requirements. Bounded autonomy and model-specific tuning are also
  later validation work.

### Task 4.4: `lazy_tools`: load rarely used tools on demand — **superseded (codemode is now the default; deferred built-ins and the flag were removed). Kept here for historical context.**
- **Always sent:** `read_file`, `list_dir`, `glob`, `grep`, `editFile`,
  `write_file`, `bash`, `todo`, `ask`, `subagent`, `readSkill`.
- **Held back:** `webSearch`, `webFetch`, `bashJob`, `askMany`, `memory`,
  `batchWrite`.
- **What landed** (`internal/run/lazy_tools.go`, wired in `turns.go`; `lazy_tools.go` has since been removed): one
  combined `loadTools` tool — `names` loads deferred built-ins, `group`
  delegates to the standard MCP loader (the registry can't hold two tools
  with the same name, so MCP's own loadTools is not added under the flag).
  Loads append at the end of the tool list; the cached prefix never changes.
  Loads persist per session (`s.lazyLoaded`, mirroring the MCP group
  restore) and subagents get their own combined loader. The setup message
  lists the deferred tools. `bashJob` auto-load: a bash tool wrapper loads
  it the moment a job starts (background=true) or a foreground command is
  promoted at timeout. Tests: `tests/agent/lazy_tools_test.go`.
- **Validate:** bench A/B against baseline-v2 before flipping the default.
  Watch calls to unknown tools, turns, and cost. Try a second configuration
  with `webFetch` always sent.

### Task 4.5: `compaction_v2`
- Before compacting, save the full history to
  `<session-dir>/history-<n>.jsonl`, and put the path at the end of the
  summary ("Full earlier history: <path>. grep it for details.").
- Carry the unfinished steps forward word for word, not paraphrased.
  (Historical: this originally read the `todo` tool's state, since removed.)
- Keep the summary prompt short. Try the current prompt against a
  one-liner, and measure summary size and success after compaction on the
  multi-step tasks (force compaction with a low threshold in bench).
- **Files:** `internal/agent/compaction/compact.go`, `summary.go`, `files.go`.
- **State (2026-12-21): not started.** Nothing in `internal/agent/compaction`
  or `internal/run/compaction_store.go` saves a `history-<n>.jsonl` or adds
  its path to the summary.

### Task 4.6: `subagent_lean`
- A subagent gets the **stable** system prompt plus a short setup (cwd, OS,
  branch). No tree and no parent-only sections.
- Replace "summarize your findings cleanly" with a return format: **Done /
  Findings / Concerns / Deviations**. Return only the child's **final**
  assistant message, not every streamed text delta.
- Keep the subagent tool description neutral. Don't push the model toward
  delegating. No model choice in the arguments (subagents always use the
  parent's model unless the harness says otherwise).
- **Files:** `internal/agent/loop/subagent.go`, `internal/agent/tools/subagent_tool.go`.
- **Watch:** cost of the whole tree (parent plus subagents, from Task 1.1).
- **State (2026-12-21): partly done, not behind a flag.**
  - Done: the subagent gets the parent's `StableSystem` (not the joined
    prompt) and the parent's frozen setup, which no longer has a tree; a
    fixed return format is appended (`subagentReportFormat`: Answer /
    Evidence / Changes / Risks, under 2,000 words) instead of "summarize
    your findings".
  - Open: it still returns every streamed text delta (`summary` collects all
    `EventText`), not just the final assistant message; the setup is the
    parent's full setup, not a short one; and the tool still takes an
    optional `model` argument, which this task said to leave out.

---

## Phase 5: Proposals only (don't implement without sign-off)

- **Model routing and reasoning effort:** send simple turns (short
  questions, no tool calls expected) to a cheaper model or lower
  `ThinkingLevel`. Needs real usage data first.
- **Vision fallback as a subagent** (Task 2.5).
- **Planner plus cheap workers** for multi-agent runs. Measure the whole
  tree; a cheaper planner can make the workers more expensive.
- **Semantic code search** alongside grep, to cut exploration turns.
- **Agent-maintained notes file** per project (line budget, rewritten rather
  than appended, loaded at start). This could build on the `memory` tool.
- **Pass back reasoning items:** check that each provider returns
  reasoning/thinking signatures on later turns (Claude thinking blocks,
  Codex encrypted reasoning, Gemini `ThoughtSignature`), and alert when
  they're missing. Move this to Phase 3 as a direct fix if the audit finds
  any being dropped.

---

## Validation and shipping rules

- For each Phase 2–4 change: `bench --runs 2` (Haiku) on the affected tasks
  before and after, then `bench compare`. Keep the budget guard on.
- **Ship when** median dollar cost per successful task goes down **and**
  success rate, tool-error rate and median turns don't get worse by more
  than noise (roughly, one task out of 12 swinging either way).
- Record null and negative results in the Results log below. Don't delete
  them.
- Before flipping any Phase 4 default: one run of the full 12-task set on
  Haiku. Optionally, a second check on OpenCode Go to see that the change
  also works on a non-Anthropic model.

## Traps to avoid

- Telling the model to use fewer tokens or do less.
- Cutting tool output off without saving the rest.
- Dropping reasoning items to save input tokens.
- Changing values, or a changing tool order, inside the cached prefix.
- Lazy-loading a tool the model needs on turn 1 or calls when it's missing.
- Emphasis-heavy prompts.
- Forcing terser output than the model is used to.
- Optimizing raw tokens instead of weighted cost, per request instead of
  per task.
- Switching models mid-conversation.

## Commit plan

One task per commit, each with a single-line message, for example:
`opencode: send system prompt on chat completions path`,
`agent: aggregate run usage across turns and subagents`,
`bench: add token-efficiency bench runner`,
`systemprompt: split stable prompt from per-session setup`, …

## Results log

| Date | Change | Runs | Success | Median turns | $ cost / success (Haiku) | Notes |
|---|---|---|---|---|---|---|
| 2026-09-24 | baseline (708a7b21) | 24 | 16/24 | 14 | $0.077 | subagent calls all failed on this commit |
| 2026-09-24 | read cap 300 lines (bca9d973) | 24 | 19/24 | 15.5 | $0.085 | more reads and turns; different code than baseline |
| 2026-09-24 | `sparse_line_numbers` (6b064876) | 24 | 19/24 | 13.5 | $0.091 | read output ~19% smaller per call; one runaway run (06 run 2: 69 turns, $0.36) skews cost; subagent fixed |

| 2026-10-02 | baseline-v2 (b808921b) | 36 (3/task) | 32/36 | 11 | $0.0458 | total $2.46; cache read 94%; read_file 3,311 B/call, 26.5% of tokens; editFile 65 calls / 9 errors |
| 2026-10-02 | `sparse_line_numbers` v2 (2cbf9bf4) | 36 (3/task) | 34/36 | 11 | $0.0465 | total $2.33 (−5%, within noise); read_file 2,934 B/call (−11%), 22.7% of tokens; editFile 76 calls / **18 errors** (2x) |

**Sparse line numbers decision (2026-10-02): keep off by default.** The two
v2 runs are a fair A/B: same harness code (commits between them only touch
model catalogs and devices) and 3 runs per task. Read output shrinks 11% and
`read_file` drops from 26.5% to 22.7% of tokens, but `editFile` errors double
(9 → 18), so cost per passed task is flat (+1%). The success gain comes from
task 09, which was already flaky. Per-task swings (e.g. 12 −53%, 08 +32%) are
noise. The flag stays available via `CONSOLE_HARNESS_SPARSE_LINE_NUMBERS=1`.
Results now record active `CONSOLE_HARNESS_*` vars in `flags`.

### Next steps (resume here, revised 2026-12-21)

Tasks 2.1 (stable/setup split) and 2.2 (setup as leading user message) are
**done** — `StableSystem`/`Setup` in `builder.go`, `SetupMessage` in
`internal/agent/loop/loop.go`, per-session caching in
`internal/run/prompt_cache.go`. (The `tests/agent/systemprompt_test.go` that
covered them is no longer in the tree.)

Task 4.4 (lazy_tools) is **superseded**: codemode is the default and only
`code`/`codeReset` schemas are sent, which goes further than lazy loading.

No Haiku token-efficiency bench run has been recorded since baseline-v2
(2026-10-02); the 2026-12-05 `browser-*.json` results are a separate
browser-task comparison on OpenCode. Whether the changes since then help or
hurt can't be told from the code; it needs live runs.

Suggested order:

1. **Bench validation run** for everything since baseline-v2 (tool
   inventory and workspace tree removed, output spill, prompt trim +
   date/branch removal, tightened tool descriptions, codemode default)
   against `bench/results/baseline-v2.json` — watch success rate, turns, and
   discovery calls (tree removal). First restore or replace the missing
   tasks 06–10 so the set matches the baseline, or compare on the shared
   tasks only.
2. **Task 2.3 setup breakpoint.** Three breakpoints exist (last tool,
   stable system block, last message); the setup message has none. Check
   the 4,096-token minimum now that the tool list is two schemas.
3. **Task 4.6 remainder:** return only the final assistant message; drop or
   justify the `model` argument.
4. **Task 4.5 compaction_v2**, **Task 2.5** (user-attachment vision swap),
   and the byte-identical request test from Task 2.4.

Also still deferred (re-checked 2026-12-21): hardening bash file-edit
tracking (bash edits bypass the session change log — `writePaths` in
`internal/run/turn_helpers.go` only covers `writeFile`/`batchWrite`/`editFile`;
plan is a conservative write-target parser feeding the existing
snapshot/diff machinery) and the SYSTEM.md / subagent-preamble audit from
Task 4.1. Optional: OpenCode `runChat` still sends no `prompt_cache_key`.

- Use `bench/results/baseline-v2.json` as the baseline (3 runs per task).
- ~~Build the `internal/agent/flags` package~~ done (2026-11-13).
- The usage guard is off by default; don't pass `--max-usage-pct` unless you
  want it on. Use `--yes` to skip the cost prompt.

# Browser benchmark + stealth improvements

Status: planned 2026-12-05. Reference clone: `reference/browse` (ignored, commit 2930b94).

## Goal

Measure whether browser-use improvements make the agent **faster and cheaper per completed browser task**, then ship:

1. browser-capable bench tasks (deterministic local fixture site),
2. token/speed improvements in the browser tool surface,
3. stealth improvements in the server-side headless Chromium (not benchmarked).

Targets: fewer model turns, fewer tokens, fewer tool calls, lower wall time on identical tasks. Success rate must not drop.

Stealth (navigator.webdriver, UA, launch flags, human-like input pacing from `reference/browse/cli/src/execute/human-input.ts`) reduces soft bot scoring only. It will not solve Turnstile/reCAPTCHA and is not measurable in the bench — verify by building and by a one-off page eval, not by bench numbers.

## Why the existing bench needs a browser mode

`internal/bench/runner.go` already runs real agent tasks in fresh worktrees and records turns, token usage, per-tool stats, cost and wall ms. Results: `apps/server-go/bench/results/*.json`. `cmd/bench` has `--provider --model --runs --tasks --task-dir --flags --out --commit --prev compare`.

But `buildAgent` uses `tools.DefaultTools()`, which never loads `browser`/`browser_reset` (they are loaded by `/browser-use`), and no task starts the headless browser manager. Tasks are pure file/research tasks. The benchmark uses Claude Haiku by default; for browser tasks use `--provider opencode --model hy-4-flash` per request.

## Design

### 1. Browser task support in the bench runner

- `Task` gains `Browser bool` (toml: `browser = true`).
- Runner starts one `browser.NewManager()` per `Run` when any selected task has `Browser: true`; it binds a `tools.BrowserHandler` per session and drops sessions after each run.
- `buildAgent` appends `browseruse.NewBrowserTool`/`NewResetTool` into the registry when `task.Browser`, with `sessionID = "bench-"+task.ID`, and loads the `/browser-use` skill so the model sees method docs.
- Cleanup: close/drop the session's browser tabs after each run, alongside worktree cleanup.
- Record `browser: true` in `flags` so results are self-describing.

### 2. Deterministic fixture page

- New `apps/server-go/bench/fixtures/browser/site.go`: tiny stdlib HTTP handler serving a local page with a search box, results table with stable data, a next-page link, and a delayed element. No real captcha.
- Runner starts one fixture server for all browser tasks and exports `BENCH_BROWSER_URL` to task `setup`/`check` shells (via `os.Setenv` for setup and `export` in the check command).
- Tasks (new files in `bench/tasks/`, names prefixed `20-browser-`):
  - `20-browser-query`: open page, extract three known fields from a table.
  - `20-browser-paginate`: extract items across 2 pages with `browser.paginate`.
  - `20-browser-find`: use `browser.find` + handle-based click to reveal hidden content.
  - `20-browser-wait`: wait for a delayed element and read it.
- Each has a checkable answer (`$BENCH_ANSWER` grep for known values), so success remains automatic.

### 3. Baseline

- Run before any code changes:
  `cd apps/server-go && go run ./cmd/bench --provider opencode --model hy-4-flash --runs 3 --tasks 20-browser-query,20-browser-paginate,20-browser-find,20-browser-wait --out bench/results/browser-baseline.json`
- Use `--runs 3` (model runs vary; compare medians). Save raw JSON.

### 4. Speed / token improvements

Only changes that reduce turns or result bytes without losing information:

- Tighten `browser` tool description and method docs; verify against browse's tool surface.
- Inspect baseline tool stats for the biggest per-call byte costs in `snapshot`, `content`, `query`. Cap/shape outputs with the existing spill pattern (`utils.SpillFile`, head + path) and keep structured data compact.
- Reduce round-trips: if a common pattern is open → waitFor → query, add one combined method only if the baseline shows it matters. Prefer smaller outputs over new features.
- One change per commit; re-run the same 4 tasks after each and compare via `cmd/bench compare`.

### 5. Stealth (unmeasured, one commit)

In `internal/services/browser/manager.go` (server-side headless Chromium):

- Launch flags: realistic UA (`chromedp.UserAgent`), `--disable-blink-features=AutomationControlled`, locale/timezone hints, window size already 1280x800.
- `navigator.webdriver` patch via `Page.addScriptToEvaluateOnNewDocument`. Keep it narrow: patch only that property, no full stealth library.
- CDP input pacing ported from `reference/browse/cli/src/execute/human-input.ts`: curved Bezier trajectory with minimum-jerk profile, tremor fading near target, occasional overshoot for long moves, Fitts-law duration, settle before press, 60–140 ms press hold, staggered keys, wheel glides. Apply in the CDP path around `Input.dispatchMouseEvent`/`dispatchKeyEvent` in `internal/services/browser/actions.go`/`driver.go`. Keep total per-action overhead bounded and document it. This makes individual actions slower by design; judge it against whole-task wall time from the bench, not per-click latency.
- Verification: `make check`, `make build-server`, one manual page eval confirming `navigator.webdriver === false` and UA. No new test files (AGENTS.md rule), no inline `#[cfg(test)]`.

### 6. Report

- `docs/plan/browser-benchmark.md` results section: before/after table (turns, input/cache tokens, tool calls, result bytes, cost, wall ms) and explicit note that stealth is not benchmarked.

## Guardrails

- No new test files per AGENTS.md; browser behavior verified by building plus the bench itself (the bench is the measurement, not a unit test).
- Don't touch unrelated user changes. Working tree is clean at start.
- Commit after each task with a single-line message; stage only touched files.
- The reference clone stays ignored — do not commit it.

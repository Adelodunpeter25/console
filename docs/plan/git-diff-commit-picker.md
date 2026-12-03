# Git-first diffs with a commit picker

## Problem

The Changes surfaces show a per-session, per-turn diff recorded by the run service (`GET /api/sessions/:id/changes` and `/changes/diff`). With codemode active, the agent writes files through the JavaScript REPL instead of the recorded `writeFile` / `editFile` tools, so the session diff no longer reflects what actually changed. Git is now the source of truth: working-tree changes and committed history are real, complete, and independent of which tool path produced them.

Users need to:

1. Choose whether the Changes surface shows **git** diffs or the legacy **session** diff.
2. Pick a commit from a dropdown and see that commit's changes — all files first, then one file's patch.

## Decisions

- **Git is the default source**, session diff remains available as a fallback for older chats and non-codemode runs. (No two-phase flip: the picker ships with git already default — see Rollout.)
- **The commit picker is global** to the Changes screen. Selecting a commit replaces the file list with the files changed in that commit; clicking a file shows only that file's patch. "Working tree" is always the first entry.
- GitHub Enterprise / other hosts remain out of scope — this is local git history only.
- The commit picker lists commits reachable from `HEAD` in the session's project checkout (the same repo path already used by `/api/git/status`). No cross-repo browsing.
- No new diff renderer. Desktop `DiffViewer` and Android `DiffView` already take unified diff text; this feature is plumbing + UI chrome.
- **Paths on the wire stay absolute**, like `GET /api/git/status` (which returns `filepath.Abs` paths). Commit files use the same convention so both clients can share one `stripRepoPrefix` / display-path helper. Diffs are requested back with the same absolute path.

## Server

### 0. Fix `GetDiff` first (`internal/services/git/git_service.go`)

Today's per-file path is broken and must be fixed before the picker ships, or the two picker modes will visibly disagree:

- `GetDiff` builds `target = " -- \"<abs>\""` and passes `"HEAD" + strings.TrimPrefix(target, " --")` as **one argv element** — i.e. `git diff 'HEAD "/abs/file"'`. That exits 128 (`fatal: ambiguous argument`), so the whole call silently falls through to bare `git diff`, which **ignores `filePath`** and returns the entire working-tree diff.
- Net effect today: every per-file diff renders the whole tree's diff, and a file with only *staged* changes renders empty (`git diff` shows unstaged only).

Fix: pass real argv — `RunGit(cwd, "diff", "HEAD", "--", abs)` — keeping the existing fallbacks in order (no-HEAD repo → plain `git diff`; untracked file → `diff --no-index /dev/null <file>`). Add a regression test (see Tests).

### 1. Git service (`internal/services/git/git_service.go`)

- `ListCommits(repoPath string, limit int) ([]types.GitCommit, error)`: run `git --no-pager log --max-count=<limit> --date=iso-strict --format=%H%x1f%h%x1f%ad%x1f%an%x1f%s`. Parse each line on `0x1f`. Clamp `limit` to 1…100 (default 30). Return a nil error and an empty slice when the dir is not a repo **or** `HEAD` is unborn (`fatal: … does not have any commits yet`), matching `GetGitStatus`. Set `IsGitRepository` from `rev-parse --is-inside-work-tree`.
- `GetCommitDiff(repoPath, sha, filePath string) (string, error)`: validate `sha` is 4–64 hex characters (reject anything else so a ref name cannot turn into a git flag), then run `git --no-pager show --format= --no-ext-diff -m --first-parent <sha>`, adding `--`, `abs` when `filePath` is set — as separate argv elements, never string concatenation.
- `GetCommitFiles(repoPath, sha string) ([]types.GitFileEntry, error)`: `git --no-pager show --format= --name-status -z -m --first-parent <sha>`, plus `git --no-pager show --format= --numstat -z -m --first-parent <sha>` for the counts. Two calls, not one: `--name-status --numstat` only emits name-status, and `--raw --numstat` interleaves raw `:(mode)` lines that need their own parser. Both are cheap and this keeps each parser obvious.
  - **`-m --first-parent` is required.** `git show` prints *nothing* for a `--no-ff` merge commit; with `-m --first-parent` it prints the merge's first-parent diff. Without it every merge in the dropdown shows an empty file list and an empty patch.
  - **Renames**: `--name-status` emits `R100\told\tnew`; map to `status="R"`, `path=new` (absolute) and keep the old path only long enough to query the diff. `--numstat` emits the pair as one `old => new` field; parse that form, and treat `-`/`-` (binary) as 0/0.
  - Statuses map to the existing `GitFileStatus` vocabulary (`M`, `A`, `D`, `R`, `C`, `T` → `M`); `staged` is meaningless for a commit and stays false.
- Keep all new commands on `RunGit` / `runGitCtx` so stderr reaches the caller.

### 2. Proto (`proto/console/v1/git.proto`)

Add (canonical omissions as elsewhere — `is_git_repository: false` omits its key):

```proto
message GitCommit {
  string sha = 1;
  string short_sha = 2;
  string subject = 3;
  string author = 4;
  string date = 5; // ISO 8601 from git's %ad
}
message GitCommitsResponse {
  repeated GitCommit commits = 1;
  bool is_git_repository = 2;
}
message GitCommitFilesResponse {
  repeated GitFileEntry files = 1;
}
```

Extend `GitDiffResponse` with `optional string commit_sha = 3;` so clients can echo back which commit a diff belongs to. Fields 1–2 are already taken by `path`/`diff`, so 3 is safe.

Regenerate Go protobuf with `make proto` (buf when present, `protoc` + local `protoc-gen-go` otherwise — buf is **not** installed on this workstation, so expect the fallback). Desktop/Android generate from the same `.proto` at build time (prost + `pbjson` for Rust, Wire for Kotlin) — no checked-in generated code for those clients, and `console-proto/build.rs` already lists `git.proto`.

### 3. Routes (`internal/routes/git.go`)

Query-parameter conventions differ per route today, so be explicit:

- `GET /api/git/log?path=<repo>&limit=<n>` → `GitCommitsResponse`.
- `GET /api/git/commit-files?path=<repo>&commit=<sha>` → `GitCommitFilesResponse`.
- `GET /api/git/diff` — the repo comes from `repoPath` (legacy) or `cwd`; the file comes from `path`. **Do not** introduce a second meaning for `path`. Add `commit=<sha>`: when present, call `GetCommitDiff(repoPath, sha, path)` and set `GitDiffResponse.commit_sha`; when absent, keep the (now fixed) working-tree behavior. Reject a `commit` that fails the hex check with 400, and require a repo path for commit mode.
- All routes stay behind the existing device-token middleware (registered in `routes.New` after `RequireDeviceToken`).

### 4. Types

Add `types.GitCommit` and `types.GitCommits` next to `GitStatusSummary` / `GitFileEntry`; keep conversions in `services.GitCommitToProto` / `GitCommitsToProto` mirroring `GitSummaryToProto`.

## Desktop client

- **Which surface**: the `ChangesReview` workspace tab (`state/workspace_tabs/changes_review.rs` → `console_ui::ReviewTab`), not the Files/inspector tree. It is the tab the "View all" affordance opens and the one users read as "the Changes screen".
- **Status vocabulary**: `ReviewTab` currently matches `"modified"/"added"/"deleted"` and renders `"?"` otherwise. Git rows carry `M/A/D/R`. Normalise at the boundary (map git letters to the review words) rather than teaching the renderer two vocabularies.
- **Source + commit are tab state**: extend `WorkspaceTabConfig::ChangesReview` with `source: DiffSource` and `commit: Option<String>` (serde-defaulted so persisted tabs keep loading). `id()` must include both, otherwise switching commit reuses the same tab and nothing re-renders.
- **Persistence**: `diffSource` is client-local, not a server setting — `ConsoleSettings` only carries `modelRoles`. Store it in `src/persistence/store.rs` alongside the other UI sections, defaulting to `git`.
- **Dropdown**: `"Working tree"` first, then `<shortSha>  <subject>  <date>` per commit from `GET /api/git/log`. Selecting a commit reloads the file list via `commit-files`; each file loads via `GET /api/git/diff?cwd=<repo>&path=<file>&commit=<sha>`.
- **Cache — do not re-key `open_diff_contents`.** It is `HashMap<String /*path*/, (DiffResult, String)>` and `state/file_comments.rs` looks diffs up by bare path; folding `(source, sha)` into that key breaks comment anchoring. Add a separate map keyed `format!("{sha}|{path}")` for commit-mode diffs, leaving the existing map for the working-tree/session path.
- Wire path: `console-core/src/services/git.rs` gets `log()`, `commit_files()`, and an optional `commit` parameter on `get_diff()`; state lives in `src/state/workspace_tabs/changes_review.rs`.

## Android client

- `DiffSource` preference in `PreferencesStore` (SharedPreferences `console_prefs`, default `GIT`), not a server setting; segmented control in the `ChangesScreen` header.
- `GitRepository` gains `getCommits(repoPath)`, `getCommitFiles(repoPath, sha)`, and `getDiff(repoPath, path, sha?)`; `ConsoleApi`/`OkHttpConsoleApi` gain the matching endpoints, decoded with the existing Wire-Moshi adapters.
- `ChangesScreen`: a dropdown above the file list with `"Working tree"` + commits. Selecting a commit reloads the list via `getCommitFiles`; tapping a file loads `getDiff` with that `sha`. The existing per-session `diffCache` stays; add a `(sha|"-", path)`-keyed cache for commit mode and clear it when the commit or source changes.
- Reuse `DiffView` and `SharedNative.parseDiff` as today — no diff parser work.

## Tests

- Go, `tests/api/git_log_test.go` — real temp git repo, reusing `gitRepo(t)` from `tests/api/fs_git_test.go` (there is no `tests/git` package; git tests live in `tests/api`). Cover: three commits in order with short sha/subject/author/date; `GetCommitDiff` returns only the selected commit's patch; invalid sha rejected; **merge commit** returns its first-parent files and patch; **rename** maps to `R` with the new path; unborn repo returns an empty list and no error.
- Go regression for §0: a staged-only change and a per-file diff still returns that file's patch (today it returns the whole tree).
- Go route tests: `/api/git/log`, `/api/git/commit-files`, and `GET /api/git/diff?commit=…` behind auth, plus 400 on a bogus `commit`.
- Proto fixtures: `proto/testdata/git/log.json`, `commit_files.json`, `diff_with_commit.json` decoded by Go, desktop, and Android tests (assert `is_git_repository` omits when false).
- Android: `ChangesScreen` selecting a commit swaps the list and loads the file diff with the sha (repository-level unit test + manual UI pass).

## Rollout

1. Server: `GetDiff` fix, proto, service, routes, fixtures, Go tests.
2. Desktop: setting + commit picker + wiring.
3. Android: setting + commit picker + wiring.
4. Leave session diff as an explicit choice forever — git is the default from step 2 on.

## Out of scope

- Commit search / filtering beyond the recent `limit`.
- Diffing arbitrary commit ranges (A…B) — one commit at a time only.
- Showing commits from remotes not reachable from local `HEAD`.
- Staging, checkout, or mutating git state from the picker.
- Two commits open for the same file at once (`Diff` tab identity is `diff:<path>`).

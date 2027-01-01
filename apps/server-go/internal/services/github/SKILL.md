# GitHub

You have access to the `github` API through the `github` tool: a persistent
JavaScript kernel for pull requests, Actions CI, issues, branches and diffs.
Variables persist between calls until `githubReset` clears them.

## Calling

```js
var prs = github.pr.list();
print(prs);
```

Every method takes a single object argument: `github.pr.read({number: 42})`,
never `github.pr.read(42)`. Unknown keys and wrong types are refused. A call
returns its data directly; a failure throws with a reason, so read the message
before retrying. `print()` narrates; the final value is returned to you too.

## Discovering methods

Do not guess names or arguments:

- `github.help()` — list every method
- `github.help({query: "merge"})` — search names, descriptions and argument docs
- `github.describe({name: "pr.read"})` — full argument docs and an example call

Read methods: `pr.list`, `pr.read`, `pr.comments`, `pr.threads`,
`pr.files`, `pr.diff`, `ci.runs`, `ci.jobs`, `ci.logs`, `ci.watches`,
`issues.list`, `issues.read`, `releases.list`, `releases.read`, `branch`.

Session methods (no full access needed — they attach or watch this session in
Console and change nothing on GitHub): `pr.link`, `pr.unlink`, `ci.watch`,
`ci.unwatch`.

Write methods (full-access only): `pr.create`, `pr.update`, `pr.comment`,
`pr.reply_thread`, `pr.resolve_thread`, `pr.merge`, `pr.close`, `pr.reopen`,
`pr.ready`, `pr.update_branch`, `pr.review`, `pr.request_reviewers`,
`ci.rerun`, `ci.cancel`, `ci.dispatch`, `issues.comment`, `issues.update`.

`issues.create` needs no full access: filing an issue is planning output,
allowed in plan mode. See Issues below.

## Working on a pull request

- **Attach this session to the PR when you start working on it.** Whenever you
  begin work on an existing pull request — the user hands you one, you check
  out its branch, or you push to it, fix its CI, or address its review — call
  `pr.link({number})` before doing the work. If you only know the branch,
  find the PR first with `pr.list({head: "<branch>"})`. The session then
  wakes on merge or close, requested changes, failing checks and new comments
  (tagged `[GitHub PR activity]`). PRs you create with `pr.create` are linked
  already. Do not link a PR you are only reading about, or one the user has
  unlinked. Read the result's `events`: anything but `active` means the
  webhook is not working and no events will arrive, so tell the user.
  `pr.unlink({number})` stops it. Linking works in plan mode too.
- `pr.create` makes a draft by default and returns the same detail as
  `pr.read`, so draft state is visible immediately. Never merge immediately
  after creating; get review first and mark it ready with `pr.ready`.
- In a linked worktree (the workstation block says so), use that
  worktree's branch as `head`: push it, then create the PR from it.
  Never make a new branch for the PR unless the user asks.
- `pr.update_branch({number})` merges the base into the PR branch. Use it when
  `merge_state` is behind.
- After `pr.merge({number, delete_branch: true})` the head branch is deleted
  (same-repo heads only; a fork head is never deleted, and a repo with
  auto-delete on may already have removed it). Pass `delete_branch: true`
  unless the user wants the branch kept (stacked PRs, release branches).
  If the merge succeeded but the delete failed, the result carries a
  `warning` — report it, do not retry the merge.

## Reading a pull request

- `pr.list` takes `scope` (mine, review, repo), `state` (open, closed, all),
  a boolean `draft`, `project_id`, `head`/`base`/`author` filters, and
  `cursor` for paging. Filter here rather than paging every PR to find a
  branch.
- `pr.read` shows only the newest discussion comments. Page older ones with
  `pr.comments`, passing its cursor as `before`. `pr.threads` lists inline
  review comments on changed files, which `pr.read` does not include. Its
  `checks` array carries each check's name, status, conclusion and URL — use
  that to find which check failed, not the summary's `checks_state` rollup.
- `pr.read` reports `merge_state`, `merge_blocker`, `allowed_merge_methods` and
  the head SHA. `pr.merge` is refused for a draft, a moved head, or a merge
  method the repository disallows. Re-read instead of retrying blindly; an
  omitted `expected_head` is filled from a fresh read.
- `pr.files` lists changed file paths; `pr.diff({path})` returns that file's
  diff as parsed lines with kind, text and line numbers.

## Reviews and comments

- `pr.threads` lists inline review conversations with their `id` and
  resolved state. Use `pr.reply_thread({number, thread_id, body, resolve})`
  to reply to one thread and optionally resolve it, or
  `pr.resolve_thread({number, thread_id, resolved})` to resolve or reopen it.
  Both are full-access writes and return the updated thread.
- `pr.review({number, event, body})` approves, requests changes or comments.
  Only approve when the user asked you to.

## CI

- **Waiting for CI after a push: `ci.watch` once, then stop here.** Call
  `ci.watch({branch})` (or `{sha}`; the commit must already be pushed). If
  the result says `watching`, end your turn immediately — do **not** poll
  `ci.runs`/`ci.jobs`, sleep, or loop to check progress. The session wakes
  once, tagged `[GitHub CI]`, when every run of that commit has finished,
  with a pass or fail summary. If workflows exist but none triggered for
  this commit, that wake (after a few minutes) says so. A failing run names
  the job, step and GitHub's message; a cancelled run (timeout, manual
  cancel, or a newer push) is reported as cancelled rather than failed —
  check the reason before fixing code. When a `[GitHub CI]` wake arrives,
  report its result; the watch is already finished and removed, so do not
  poll `ci.runs` for that commit or start another watch for it. To cancel
  instead, `ci.unwatch({id})`; `ci.watches` lists pending watches.
  If CI already finished, or the repository has no active Actions workflow
  at all, `ci.watch` answers immediately with `status: "finished"` (its
  summary says there is no CI to wait for) — tell the user rather than
  leaving a watch hanging.
- `ci.runs` lists GitHub Actions workflow runs (id, status, conclusion, head
  SHA, URL) across branches — for inspecting runs you are **not** already
  watching; never poll it for a watched commit. `ci.jobs({run_id, filter:
  "failed"})` shows the jobs and steps that failed. For a PR's own
  head-commit checks, use `pr.read`'s `checks` array instead.
- `ci.logs({job_id})` returns the end of a job's log. `error_lines` marks
  GitHub's errors; page back with `before: first_line`.
- `ci.rerun({run_id})` re-runs a run, `{run_id, failed: true}` only its
  failed jobs, `{job_id}` one job. Then `ci.watch({sha: head_sha})` and stop
  here as above. Re-run for timeouts and flakes, not for real failures.
  `ci.cancel({run_id})` stops a run. Never shell out to `gh run` for any of this.
- `ci.dispatch({workflow, ref, inputs})` starts a `workflow_dispatch` run.

## Issues and releases

- `issues.list`/`issues.read` exclude pull requests; use `pr.*` for those.
  Comments need full access.
- `issues.create` works in plan mode too — filing an issue is planning
  output, not implementation. Create one for a concrete, evidenced finding
  (a bug you actually saw while reading code) or when the user asks; not for
  suspicions, open questions, or work already in the plan. Check open issues
  first with `issues.list` so you do not duplicate one — if a match exists,
  point to it instead of creating. Put the evidence in the body: where it is,
  what happens, what is expected. Tell the user the issue URL right after.
- `issues.update` closes, reopens and edits issues. `labels` and `assignees`
  replace the whole list.

## General

- For pull-request work, prefer this tool over shelling out to `gh` or
  calling the GitHub API.
- `owner` and `repo` resolve from the current project's origin when omitted.
- A result with a `warning` means the main write succeeded; do not repeat it.
- `branch({branch})` answers "does this branch exist and what SHA is it at"
  before `pr.create`, without dropping to `git ls-remote`.

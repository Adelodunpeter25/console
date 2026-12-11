# Session ↔ pull request links

Link a pull request to the session that produced it, so a session shows its PRs and a PR shows its sessions. Modelled on t3code's thread links, simplified for Console. Reference clones live in `reference/` (gitignored).

---

## 0. How the references decide "this session made this PR"

Neither project reads chat messages, so pasting a PR URL into a chat never creates a link.

- **t3code**: (1) the git "create PR" action runs with a `threadId` and links its own result (`git/linkCreatedPullRequest.ts`, source `created`); (2) it scans only the output of commands the agent ran, taking a URL only when it is on its own line in the output of a create command (`gh pr create`), ignoring PRs the command merely names (`gh pr view 12`) and any run printing more URLs than create commands; (3) it looks up the PR for the thread's branch, only for a worktree thread still on its recorded branch, skipping PRs already merged/closed before the thread was created.
- **Paseo**: no stored link. A workspace's PR is derived from its checkout's branch.

## 1. Decisions

- **Links are stored per session**, not derived, so a PR keeps its session after the branch changes.
- **Store the PR key only** (owner, repo, number, url). Live state comes from the existing pull-request service cache; no snapshot to go stale.
- **Sources**: `created`, `agent`, `branch`, `manual`, and `dismissed` (tombstone so branch discovery never re-adds an unlinked PR).
- **Chat text is never a link source.**

## 2. What exists (verified)

- `internal/services/pull_request` (list, detail, files, create, update, merge, comment) and `routes/pull_requests.go`; `proto/console/v1/pull_requests.proto`.
- `sessions` table with `worktree_path`, `worktree_branch`, `worktree_repo`.
- Agent tools `github.pr.*` call the same service.
- No reference to sessions anywhere in the PR code.

## 3. Server

### 3.1 Storage (`db/schema.go`)

```sql
CREATE TABLE IF NOT EXISTS session_pull_requests (
  session_id TEXT NOT NULL,
  repo_owner TEXT NOT NULL,
  repo_name  TEXT NOT NULL,
  number     INTEGER NOT NULL,
  url        TEXT NOT NULL,
  source     TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (session_id, repo_owner, repo_name, number)
);
CREATE INDEX IF NOT EXISTS idx_session_prs_pr ON session_pull_requests(repo_owner, repo_name, number);
```

Repo owner/name are stored lower-cased. Deleting a session removes its rows.

### 3.2 Link sources

- **created**: `CreatePullRequestRequest` gains optional `session_id`. After a successful `Create` in `writes.go`, insert a link with source `created`. A link failure is logged and dropped; the PR already exists.
- **agent**: the `github.pr.create` tool passes the current session id into the same `Create`, so it is covered by the case above.
- **branch**: for a session with a worktree, find the PR whose head is `worktree_branch` in `worktree_repo`. Rules: repo must match the session's project; skip PRs merged/closed before the session was created; skip `dismissed` rows; cache "no PR" results briefly. Runs when the session's PR data is read, not on a timer.
- **manual**: link/unlink endpoints. Unlinking a `created`/`agent`/`branch` row writes `dismissed` instead of deleting.

PRs created by the agent through the shell (`gh pr create`) are only found by the branch rule. Scraping command output is out of scope for v1.

### 3.3 API

- `GET /api/sessions/:id/pull-requests` — links with live summaries from the PR service.
- `POST /api/sessions/:id/pull-requests` — manual link (`owner`, `repo`, `number`).
- `DELETE /api/sessions/:id/pull-requests/:owner/:repo/:number` — unlink.
- PR detail response gains `linked_sessions` (id, title, settled), excluding deleted sessions.

### 3.4 Proto (`pull_requests.proto`)

- `LinkedPullRequest { repo_owner, repo_name, number, url, source }` plus the summary for reads.
- `LinkedSession { id, title, settled_at }`.
- `session_id` on `CreatePullRequestRequest`.
- Update fixtures in `proto/testdata/pull_requests/` and run all three decode suites.

## 4. Clients

- **Desktop / Android**: PR create screens opened from a session send `session_id`. Session view shows a linked-PR chip/list; PR detail shows its linked sessions. A merged PR can later feed the existing settled state.
- PRs created from the standalone PR list stay unlinked.

## 5. Order of work

1. Table, store, `created` link, `session_id` on create, read endpoint, proto and fixtures.
2. `linked_sessions` on PR detail; client UI on desktop and Android.
3. Branch discovery.
4. Manual link/unlink with `dismissed`.

## 6. Later

- Watch a linked PR and wake the agent on failed checks or review comments (ties into `ci-outside-events.md`).
- Settle or archive a session when its PR merges (Paseo's auto-archive-on-merge).
- Scrape agent shell output for created PR URLs (t3code's rule: own-line URL from a create command only).

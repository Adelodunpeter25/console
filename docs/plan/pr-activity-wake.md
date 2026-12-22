# Plan: PR activity wakes its linked session

## Goal

When something meaningful happens on a pull request linked to a session, wake
that session with a short, tagged prompt containing the event. The session gets
the conversation context it already has, so it can react to review changes,
failing checks, or a merge without the user copying links between screens.

This replaces the old polling-first CI subscription plan (since deleted) with a
webhook-first design. Console already has a public HTTPS ingress through its
tunnel, so GitHub can POST directly to us.

## Status (2026-12-21)

The server side is built; the client UI for watch state and manual linking is
not. Paths below are under `apps/server-go/internal/` unless stated.

Built:

- [x] One GitHub repo webhook per repo with a linked PR, created, found or
  repaired with the stored PAT: `services/pull_request/hooks.go`
  (`EnsureRepoHook`), `providers/github/repo_hooks.go` (`CreateRepoHook`,
  `UpdateRepoHook`, `FindRepoHook`). State in the `github_repo_hooks` table
  (`db/schema.go`) with `active` / `waiting` (no token or no public URL yet) /
  `failed` (missing scope, no admin access; retried after 10 minutes).
- [x] Hooks are ensured on link (`OnLinked` in `routes/routes.go`) and on
  every watcher pass (`ensureHooksForLinks` in
  `services/pull_request/watcher.go`), with URL from `defaultWebhookBaseURL`.
- [x] Ingress on topic `github_pr` (`POST /api/webhooks/github_pr`):
  `run/webhooks.go` (`DeliverWebhook` → `deliverGitHubPR`) calls
  `pullrequest.HandleGitHubWebhook`, which verifies `X-Hub-Signature-256`
  against the repo secret, ignores the connected account's own activity,
  dedupes by `X-GitHub-Delivery` (and per head SHA for failing checks) in
  `github_webhook_deliveries`, and wakes each linked session through
  `promptSessionWithSource(..., "webhook", ...)` with a compact
  `[GitHub PR activity]` prompt.
- [x] Wake events: PR merged/closed, `CHANGES_REQUESTED` review, completed
  `check_run` with `failure`/`timed_out`. Beyond the original plan, new human
  PR comments also wake, batched per PR over a 30s window
  (`queueComment`/`flushComments`).
- [x] Agent tools: `github.pr.link` / `github.pr.unlink`
  (`services/github/registry.go`, `pr.go`); `pr.link` reports whether the repo
  hook is active (`LinkWithHook`).
- [x] Wake-originated turns show a "Webhook event" badge: desktop
  `apps/desktop/crates/console-ui/src/chat/message_bubble.rs`, Android
  `apps/android/app/src/main/kotlin/com/console/mobile/feature/chat/UserBubble.kt`.
- [x] Linked PRs show in chat on both apps (desktop composer chips in
  `apps/desktop/src/view/workspace_content.rs` /
  `console-ui/src/common/composer_pills.rs`; Android `PullRequestPill` in
  `feature/chat/ChatBanners.kt`), and PR detail lists linked sessions.
- [x] CI polling exists for agent-started CI watches only: `github.ci.watch`
  (`services/pull_request/ci_watch.go`), fed by `workflow_run` webhooks and
  by `pollCIWatches` when the hook is not active.

Left:

- [ ] Surface the repo hook state (`waiting` / `failed` + `last_error`) to
  clients. It is only reported to the agent through `pr.link`; no route or
  proto field carries it.
- [ ] Desktop: watch toggle/state next to each linked-PR chip.
- [ ] Android: watch state indicator next to the linked-PR pill.
- [ ] Manual link/unlink controls in both apps. The client API calls exist
  (desktop `console-core/src/services/pull_request.rs`
  `link_pull_request`/`unlink_pull_request`; Android
  `PullRequestRepository.unlinkPullRequest`, no link call yet) but no UI uses
  them.
- [ ] Polling fallback for PR merge/close, review and failing-check wakes on
  repos whose hook cannot be created (section 4). Today the PR watcher only
  publishes UI refresh events when a linked PR's state changes; it does not
  wake sessions.
- [ ] CI watches (`github.ci.watch`) have no client UI either; the "Watching
  CI on owner/repo" status card from the old CI subscription plan belongs with the
  watch-state UI above.

## Decisions

- **Webhook-first.** Use GitHub repo webhooks and Console's existing webhook
  subscriptions as the primary path. Polling is a fallback, not the default.
- **No GitHub App required.** Use the GitHub PAT Console already stores.
  Creating repo webhooks needs an appropriate PAT scope: classic
  `admin:repo_hook`, or equivalent fine-grained webhook permission. If the
  token lacks it, use the polling fallback rather than asking for an App.
- **Public URL requirement.** The Console webhook URL comes from the tunnel's
  ready public URL (`defaultWebhookBaseURL` today; `CONSOLE_PUBLIC_URL` can
  override). If no public URL is available yet, create the subscription and
  mark it waiting rather than failing.
- **Narrow wake events.** Wake only on:
  - PR merged or closed;
  - a new `CHANGES_REQUESTED` review;
  - checks transitioning to failing.
  Do not wake on labels, passing checks, routine edits, or arbitrary PR
  updates. (Built later: new human comments also wake, batched per PR.)
- **One wake per event.** Dedupe by GitHub delivery id; a redelivered webhook
  must not wake the session twice.
- **No self-loop.** Ignore events whose actor is the connected GitHub account,
  and suppress activity shortly after the session itself comments on or
  updates that PR. Otherwise the agent can wake itself forever.
- **Reuse existing primitives.** `promptSessionWithSource` wakes idle sessions
  and queues behind busy ones; webhook-originated turns already carry source
  `"webhook"`.

## What exists today

- Session ↔ PR links are stored in `session_pull_requests`, with live PR state
  read from the pull-request service. Source values are `created`,
  `agent`, `branch`, `manual`, and `dismissed`.
- `internal/services/webhooks/` stores subscriptions with topic, secret,
  nested JSON filters, prompts, one-shot/expiry, status, and fire history.
- `internal/run/webhooks.go` matches incoming webhook payloads and calls
  `promptSessionWithSource(sub.SessionID, prompt, "webhook", ...)`.
- Webhook ingress is public at `POST /api/webhooks/:topic` and
  `POST /api/webhooks/:topic/:id`, registered above device-token auth.
- `defaultWebhookBaseURL` builds full webhook URLs from a ready tunnel URL,
  with `CONSOLE_PUBLIC_URL` as an explicit override.
- The webhook filter matcher supports nested paths, so filters such as
  `pull_request.number` and `review.state` work without a new matcher.
- GitHub REST calls reuse `github.LoadCredential()` and the existing REST
  client. Creating a repo webhook is another REST call with that same token.
- Both apps show linked PRs in chat (desktop composer chips, Android pill).
  Neither app exposes manual link/unlink controls yet. Add those near the new
  watch control where practical.

## Design

### 1. Link-driven subscription lifecycle

> Built differently: there is no per-session Console webhook subscription.
> The `github_pr` topic is special-cased in `run/webhooks.go`, and the
> sessions to wake are read from `session_pull_requests` at delivery time,
> so unlinking (a `dismissed` row) stops wakes with no subscription to clean
> up. The original design is kept below for reference.

When a PR is linked to a session (`created`, `agent`, `manual`, or
`branch` discovery), ensure the session has a webhook subscription for it:

- topic: `github_pr` (or one topic per GitHub event if that reads better);
- session: the linked session id;
- secret: a random per-subscription secret, already supported;
- filter: narrow to `owner`, `repo`, `pull_request.number`, and the event
  shapes below;
- prompt: a short instruction to inspect the event and use the existing PR
  context, e.g. "Review activity on PR #N. Check the event details and take
  the appropriate next step."

Store the association between the session link and the webhook subscription so
unlinking a PR can delete or pause its subscription. If several sessions link
the same PR, give each session its own Console subscription but share one
GitHub repo webhook.

### 2. GitHub webhook registration

> Built in `services/pull_request/hooks.go` and
> `providers/github/repo_hooks.go`. The hook also subscribes to
> `pull_request_review_comment`, `issue_comment` and `workflow_run`. The
> waiting/failed state is stored but not yet surfaced in the UI.

For each repo with at least one watched PR:

- create (or reuse) a repo webhook via
  `POST /repos/{owner}/{repo}/hooks` with the public Console webhook URL,
  content type `json`, and a secret;
- subscribe to `pull_request`, `pull_request_review`, and `check_run`
  events;
- keep the hook id and repo in a small table so restarts do not create
  duplicates;
- if creation fails due to permissions or missing public URL, mark the
  subscription as waiting and surface that state in the UI.

Use HMAC verification: GitHub sends `X-Hub-Signature-256`, which the existing
webhook verifier already understands.

### 3. Event handling and dedupe

> Built in `HandleGitHubWebhook` (`services/pull_request/hooks.go`), called
> from `deliverGitHubPR` in `run/webhooks.go` rather than the generic
> `DeliverWebhook` subscription path. The "session itself acted" suppression
> is covered by the connected-account actor filter, since agent writes use the
> same PAT.

The webhook delivery handler should:

- verify HMAC using the subscription secret;
- match the subscription's nested filter;
- ignore events whose actor is the connected GitHub user;
- ignore activity within the suppression window after the session itself
  acted on that PR;
- dedupe by `X-GitHub-Delivery` before waking;
- format a compact prompt with event type, PR number, actor, and the specific
  signal (review state, failed checks, merge/close);
- call `DeliverWebhook`, which already wakes and tracks fire state.

Do not pass the whole webhook payload to the agent. Keep the prompt focused and
let the agent use `github.pr.read`/`comments`/`threads` if it needs detail.

### 4. Polling fallback

> Not built for PR activity. Only `github.ci.watch` polls
> (`pollCIWatches` in `services/pull_request/ci_watch.go`) when a repo hook
> is not active.

Keep the old watcher idea only as a fallback for repos where webhook creation
is unavailable:

- a small server-side poller per subscription, using the PAT;
- cursor/dedupe by delivery or external id;
- wake through the same `promptSessionWithSource` path;
- no new agent tool surface is required for v1; if desired later, mirror
  `console.webhooks.*` as `console.watchers.*`.

This fallback is explicitly secondary. Do not build it before webhook-first is
working.

### 5. UI

- Desktop: show linked PRs in chat (done: composer chips); add a watch
  toggle/state near each linked PR (left); show linked sessions on PR detail
  (done).
- Android: the linked-PR pill exists; add a watch state indicator next to it
  (left); show linked sessions on PR detail (done).
- Show a badge on wake-originated turns so it is clear why the session
  started (done: the "Webhook event" badge from the `webhook` source tag).
- Add manual link/unlink controls so users can correct automatic links
  (left; the HTTP routes and client API calls exist).

### 6. Verification

No new behaviour test files: AGENTS.md limits tests to golden-fixture decode
tests. Verify by building and with a harness end-to-end flow:

- `make check`, `make build-server`, `make desktop-check`;
- Android `assembleDebug`;
- run the three proto fixture suites after any proto change;
- manual/harness: link a PR, confirm GitHub hook + Console subscription,
  simulate/perform one narrow event, confirm exactly one tagged wake, then
  confirm redelivery and non-matching events do not wake.

## Out of scope for v1

- Waking on every comment, label, or passing check.
- Auto-archiving or settling a session when its PR merges.
- GitLab / Linear / generic third-party activity sources.
- New GitHub App installation.

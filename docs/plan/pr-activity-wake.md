# Plan: PR activity wakes its linked session

## Goal

When something meaningful happens on a pull request linked to a session, wake
that session with a short, tagged prompt containing the event. The session gets
the conversation context it already has, so it can react to review changes,
failing checks, or a merge without the user copying links between screens.

This replaces the old polling-first plan in `ci-outside-events.md` with a
webhook-first design. Console already has a public HTTPS ingress through its
tunnel, so GitHub can POST directly to us.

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
  Do not wake on comments, labels, passing checks, routine edits, or arbitrary
  PR updates.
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
- Neither app exposes manual link/unlink controls yet; desktop has no linked-PR
  pill in chat. Add those near the new watch control where practical.

## Design

### 1. Link-driven subscription lifecycle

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
var the agent use `github.pr.read`/`comments`/`threads` if it needs detail.

### 4. Polling fallback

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

- Desktop: show linked PRs in chat; add a watch toggle/state near each linked
  PR; show linked sessions on PR detail (already present).
- Android: the linked-PR pill exists; add a watch state indicator next to it;
  show linked sessions on PR detail (already present).
- Show a badge on wake-originated turns so it is clear why the session
  started. Reuse the source tag already carried by webhook prompts.
- Add manual link/unlink controls so users can correct automatic links.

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

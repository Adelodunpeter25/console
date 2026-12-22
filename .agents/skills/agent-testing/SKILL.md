---
name: agent-testing
description: Spin up an isolated Console server and desktop app with the harness to test real end-to-end flows, including iroh connections.
---

# Agent testing

Use this skill when a task needs a running Console stack rather than fixtures or builds: pairing a desktop app, exercising real HTTP/UI flows, or testing remote access. Do not use it for fixture-only or pure build changes; use the normal checks instead.

## Start

Run from the repo root:

```sh
# Local HTTP server + desktop app
scripts/harness start --port 3200

# iroh connection: the desktop dials console-iroh://<node-id>
scripts/harness start --port 3200 --remote on --relay iroh

# Server only, no desktop
scripts/harness start --port 3200 --no-desktop
```

Useful options: `--dir PATH` for a unique isolated work dir, `--desktop PATH` for a specific binary, and `--interactive` to keep the harness in the foreground. `start` prints one JSON object with server health, PIDs, pairing fields, iroh node ID, state dir, and log paths. Capture it and use `jq` to read fields.

## Iroh

With `--remote on --relay iroh`, the harness waits for `<workDir>/server/tunnel/iroh.json`, reads `pair.nodeId`, and launches the desktop with `CONSOLE_BACKEND_URL=console-iroh://<node-id>` plus the one-time grant. The node ID is the server's identity; do not replace it with a LAN IP unless deliberately testing plain HTTP. If `nodeId` is empty, iroh did not publish — check `<workDir>/logs/server.log`.

## Verify

- Server health: `curl -fsS <server.health>` returns `{"status":"ok"}`.
- Desktop paired: `jq -r '.servers[]?.token' <desktop.stateDir>/server-auth.json` returns a token.
- Authenticated API: `curl -H "Authorization: Bearer $TOKEN" <server.host>/api/sessions`.
- Logs: `<workDir>/logs/server.log`, `<workDir>/logs/desktop.log`, and `<workDir>/logs/pair.err`.
- The desktop profile is isolated at `<desktop.stateDir>`; never reuse the operator's real state.

## Mobile

To include an Android device/emulator, add `--mobile` to `start`:

```sh
scripts/harness start --port 3200 --mobile
scripts/harness start --port 3200 --mobile --remote on --relay iroh

# open straight onto a screen for a reproducible screenshot
scripts/harness start --port 3200 --mobile --no-desktop --mobile-route 'chat:<session-id>'
scripts/harness start --port 3200 --mobile --no-desktop --mobile-route usage --mobile-demo
```

`--mobile` builds the debug APK if needed, installs `com.console.mobile.dev`, clears that app's data so the run starts fresh, and launches `MainActivity` with `com.console.mobile.HARNESS_HOST` and `com.console.mobile.HARNESS_GRANT` extras. The app pairs through its normal `AuthRepository` path, saves the server, and dismisses onboarding. For iroh, the host extra is `console-iroh://<node-id>`; for local, it is `127.0.0.1:<port>`. Use `--no-desktop --mobile` when only the phone should be launched.

`--mobile-route R` passes `com.console.mobile.ROUTE` to `MainActivity`, which the nav graph consumes once to jump straight to a destination. Accepted values: `home`, `chat[:<session-id>]`, `pullrequests`, `usage`, `settings`, `files`, `terminal`, `changes`. `--mobile-demo` also sets `com.console.mobile.DEMO`. These extras are single-shot: they are removed from the intent after parsing so rotation cannot replay the jump. A chat id opens through the same state path a notification uses, so its transcript loads normally.

Prerequisites: `adb` on PATH, an authorized device or emulator (`adb devices`), and `apps/android/key.properties` if the debug build requires the shared signing key. Verify with `logcat -s ConsoleHarness` for `Paired harness mobile with ...`, or call the server's `/api/auth/devices` with a server token. `stop` force-stops the mobile package when `adb` was used.

To relaunch an app against a harness that is already running, signed in and paired:

```sh
scripts/harness app mobile --mobile-route 'chat:<session-id>'
scripts/harness app desktop --desktop-route 'chat:<session-id>'
```

Neither needs an account: both get a stand-in one unless `--control-plane` is given.

## Desktop launch options

The desktop gets the same kind of launch controls as mobile. All are optional and apply to `start` only:

```sh
scripts/harness start --port 3200 --desktop-route settings:usage --desktop-theme light
scripts/harness start --port 3200 --desktop-route 'chat:<session-id>' --desktop-demo
scripts/harness start --port 3200 --desktop-project /path/to/repo --desktop-env RUST_LOG=debug
```

- `--desktop-route R`: sets `CONSOLE_HARNESS_ROUTE`. After pairing and about 2.5 s for lists to load, the app jumps to `chat:<id>`, `settings[:<tab>]`, `usage`, `pullrequests`, `files`, `terminal`, `changes` or `snooze[:<session-id>]` (opens the custom snooze calendar modal on that chat, or the first seeded chat). Unknown values are logged and ignored. `terminal`, `files` and `changes` need a project or chat selected first.
- `--desktop-theme light|dark`: sets `CONSOLE_THEME`, overriding the OS appearance at startup.
- `--desktop-demo`: seeds three extra chats on top of the two default ones.
- `--desktop-project PATH`: registers PATH (instead of the repo root) as the project and seeds the chats there.
- `--desktop-args "..."`: extra arguments for the desktop binary (split on spaces).
- `--desktop-env K=V`: extra env var for the desktop; repeatable.

## Seed profile

By default, `start` seeds the isolated server with a realistic profile:

- only `opencode-creds.json` and `devin-creds.json` are copied from `$HOME/.console` (override with `HARNESS_SEED_FROM`); no account registry is copied
- the current repo (or `--desktop-project`) is registered as a project
- two labeled sessions with transcript content are created
- a dummy account session (`account.json`, 0600) + `/.account-migrated` marker in the desktop state dir, plus `CONSOLE_HARNESS_ACCOUNT=1` on the desktop launch, so the account-gated desktop lands in the app instead of stopping at the sign-in screen (the token is never sent anywhere; the harness profile uses device pairing, and the seeded dummy session is exempt from the control-plane 401 sign-out). It also seeds `state.json` with `onboarding.seen=true` so first-run panels do not cover screenshots.

The harness pairs a private `harness-seed` device so seeding uses the real API. To add or replace a provider credential after startup:

```sh
scripts/harness set-provider opencode '<api-key>'
```

## Server-only end-to-end suite

For server behaviour (compaction, prompt persistence, cache stability, warming) with no desktop and no real provider, run:

```sh
scripts/harness-e2e/e2e.sh          # builds, runs, cleans up; exit code 0 = all passed
KEEP=1 scripts/harness-e2e/e2e.sh   # keep .console-harness-e2e/ to inspect logs, DBs and fake.jsonl
```

It starts the harness with `--no-desktop` against `scripts/harness-e2e/fake_upstream.py`, a fake OpenCode upstream (`OPENCODE_BASE_URL`) that costs nothing, reports deterministic token usage, and logs every request body to `fake.jsonl`. Sessions are seeded through `/api/debug/seed/messages` (1,200 messages, plus sessions with fabricated provider usage) in a throwaway project dir, never the repo. It covers manual compaction (200/404/409), usage-driven compaction vs the estimate fallback, the model line living in the request tail, byte-identical prefixes across turns, prompt state surviving a server restart, section changes arriving as updates, those updates surviving compaction, and cache warming (`CACHE_WARMING=on`, `CACHE_WARMING_TTL=<s>`). To add a case, append a `== section` to `e2e.sh` using `run_prompt`, `last_req`, `sdb` and `check`/`ok`/`bad`.

### Against the real API (free model)

`scripts/harness-e2e/e2e-real.sh` runs the same flows against the real OpenCode API with `muse-ember-1.1-free` (a Responses-API model, so it uses the real `prompt_cache_key` path). It needs an OpenCode key in `~/.console/provider-keys.json` or `OPENCODE_API_KEY`, passed to the isolated server by env only. Override the model with `E2E_MODEL`. It checks real cache hit rates, usage persistence, manual compaction, prompt state across a restart, and that a mid-chat `AGENTS.md` change reaches the model (it must answer with a codeword that only exists in the update) and is still known after compaction. OpenCode keys its cache on `x-opencode-session`; the server derives it from the conversation id, so the post-restart hit check also verifies that.

## Cleanup

Always stop the harness when done:

```sh
scripts/harness stop --dir <workDir>
```

`--interactive` also stops it on Ctrl+C. Stop kills only the PIDs the harness started and removes its pid/grant files. Use a unique `--dir` per test case to avoid collisions, and never point the harness at `~/.console` or the user's real desktop state.

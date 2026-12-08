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
```

`--mobile` builds the debug APK if needed, installs `com.console.mobile.dev`, clears that app's data so the run starts fresh, and launches `MainActivity` with `com.console.mobile.HARNESS_HOST` and `com.console.mobile.HARNESS_GRANT` extras. The app pairs through its normal `AuthRepository` path, saves the server, and dismisses onboarding. For iroh, the host extra is `console-iroh://<node-id>`; for local, it is `127.0.0.1:<port>`. Use `--no-desktop --mobile` when only the phone should be launched.

Prerequisites: `adb` on PATH, an authorized device or emulator (`adb devices`), and `apps/android/key.properties` if the debug build requires the shared signing key. Verify with `logcat -s ConsoleHarness` for `Paired harness mobile with ...`, or call the server's `/api/auth/devices` with a server token. `stop` force-stops the mobile package when `adb` was used.

## Seed profile

By default, `start` seeds the isolated server with a realistic profile:

- only `opencode-creds.json` and `devin-creds.json` are copied from `$HOME/.console` (override with `HARNESS_SEED_FROM`); no account registry is copied
- the current repo is registered as a project
- two labeled sessions with transcript content are created

The harness pairs a private `harness-seed` device so seeding uses the real API. To add or replace a provider credential after startup:

```sh
scripts/harness set-provider opencode '<api-key>'
```

## Cleanup

Always stop the harness when done:

```sh
scripts/harness stop --dir <workDir>
```

`--interactive` also stops it on Ctrl+C. Stop kills only the PIDs the harness started and removes its pid/grant files. Use a unique `--dir` per test case to avoid collisions, and never point the harness at `~/.console` or the user's real desktop state.

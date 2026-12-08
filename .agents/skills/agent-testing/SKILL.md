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

The harness boots the server and desktop only. For Android, use the printed pairing URL/code with the app's Add Environment flow. There is no automatic mobile launch yet.

## Cleanup

Always stop the harness when done:

```sh
scripts/harness stop --dir <workDir>
```

`--interactive` also stops it on Ctrl+C. Stop kills only the PIDs the harness started and removes its pid/grant files. Use a unique `--dir` per test case to avoid collisions, and never point the harness at `~/.console` or the user's real desktop state.

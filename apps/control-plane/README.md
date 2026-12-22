# console control plane

One Cloudflare Worker that hosts the Console cloud services. Modules live under `src/` and each owns a slice of the URL space; `src/index.ts` mounts them. Today there are two: **account** (`src/account/`: sign-in, devices, enrollment, servers, tokens) and the **relay**, mounted last. Artifacts are planned (see `docs/plan/cloudflare-account-control-plane.md`).

## Relay module (`src/relay/`)

Cloudflare Worker + Durable Object that gives a console server a public URL on workers.dev
without opening ports: `https://control-plane.<account>.workers.dev/<name>/...`

## Flow
1. `POST /register`, authenticated with the server credential, with optional `{"name":"peter-dev"}` -> `{name, token, url}` (no name = the name the server already holds, else generated like `quiet-otter-42`; owned by another server = 409). Store these; the token is shown once, only its hash is kept. Registering again rotates the token. Taking a different name frees the old one, and so does revoking the server.
2. The server opens an outbound WebSocket to `/connect/<id>` with `Authorization: Bearer <token>`.
3. Visitors hit `/<name>/<path>`; the Worker forwards them to that id's Durable Object, which
   sends them down the server's socket. The server replays them against its local port and answers.
   A new server connection replaces an older one and fails whatever was still running on it. No connection -> 502; no response head within 2 minutes -> 504.

The server must send `relay:ping` text frames to keep idle sockets alive (answered with `relay:pong` without waking the DO). The string is prefixed because the auto-response applies to visitor websockets too, and an app that sends a plain `ping` must still reach its own server.

## Frames (binary WebSocket messages, `[type u8][stream id u32 BE][payload]`)
| type | name    | payload |
|------|---------|---------|
| 1 | REQ     | json `{method, path, tag?, headers:[[k,v]]}` (path includes query, prefix stripped; `tag` is set for `/<name>/p-<tag>/...`, absent = the console server itself) |
| 2 | DATA    | body bytes (<=256 KiB) |
| 3 | END     | end of body |
| 4 | RES     | json `{status, headers:[[k,v]]}`, then DATA..., END |
| 5 | WS_OPEN | json `{path, tag?, headers}`: a visitor opened a websocket |
| 6/7 | WS_TEXT / WS_BIN | websocket message, either direction |
| 8 | CLOSE   | json `{code, reason}`, either direction |
| 9 | RESET   | utf-8 error; aborts the stream |

Every forwarded port gets an unguessable URL: `https://control-plane.<account>.workers.dev/<name>/p-<tag>/`. The tag is an HMAC of the port under the tunnel token, computed by the console server, which only answers tags of ports it has forwarded. Dev servers use absolute paths such as `/assets/x.js`, so opening a port URL also sets a `relay_port` cookie and the Worker routes every other path from that browser to the same port. This holds for one port at a time per browser, and the cookie shadows other tunnels in that browser. (workers.dev has no per-name subdomains, so ports are path-based; a custom domain with wildcard routes would remove the cookie workaround.)

Forwarded requests carry `x-forwarded-prefix: /<name>` so the server can build correct URLs.
The payloads are opaque to the relay, so an end-to-end encryption layer can be added later.

## Develop / deploy
    npm install
    npm run typecheck
    cf deploy
    node scripts/smoke.mjs https://control-plane.<account>.workers.dev   # relay check
    node scripts/smoke.mjs https://control-plane.<account>.workers.dev account   # account check

## Preview environment
`cf build --mode preview` builds a separate Worker named `control-plane-preview` with its own
Durable Objects and data, so production accounts are never touched. Deploy it, run both smoke
scripts against `https://control-plane-preview.<account>.workers.dev`, then build without
`--mode` and deploy production. The first deploy of a new Durable Object class needs a migration.

## Account API
All JSON; errors are `{error:{code,message}}`. `/v1/auth/{signup,login,logout}`, `/v1/me`, `/.well-known/console-keys`.
Machines: `POST /v1/enroll/request` (email), `GET /v1/enroll/status?request=`, `POST /v1/enroll/code`,
`POST /v1/servers/heartbeat`. Signed-in apps: `/v1/app/servers`, `/v1/app/enroll-codes`,
`/v1/app/enrollments` (+ `/:id/approve|reject`), `/v1/app/token`.
A machine generates its own secret and sends only the sha256 of it when enrolling.

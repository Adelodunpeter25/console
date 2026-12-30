# console control plane

One Cloudflare Worker that hosts the Console cloud services. Modules live under `src/` and each owns a slice of the URL space; `src/index.ts` mounts them. Today there is one: **account** (`src/account/`: sign-in, devices, enrollment, servers, tokens). Artifacts are planned (see `docs/plan/cloudflare-account-control-plane.md`).

Forwarded dev-server ports do not go through this Worker: each port gets its own `opentunnel.xyz` address from the console server.

## Develop / deploy
    npm install
    npm run typecheck
    cf deploy
    node scripts/smoke.mjs https://control-plane.<account>.workers.dev

## Preview environment
`cf build --mode preview` builds a separate Worker named `control-plane-preview` with its own
Durable Objects and data, so production accounts are never touched. Deploy it, run the smoke
script against `https://control-plane-preview.<account>.workers.dev`, then build without
`--mode` and deploy production. The first deploy of a new Durable Object class needs a migration.

## Account API
All JSON; errors are `{error:{code,message}}`. `/v1/auth/{signup,login,logout}`, `/v1/me`, `/.well-known/console-keys`.
Machines: `POST /v1/enroll/request` (email), `GET /v1/enroll/status?request=`, `POST /v1/enroll/code`,
`POST /v1/servers/heartbeat`. Signed-in apps: `/v1/app/servers`, `/v1/app/enroll-codes`,
`/v1/app/enrollments` (+ `/:id/approve|reject`), `/v1/app/token`.
Sync: servers call `POST /v1/servers/skills/sync` and `POST /v1/servers/prompts/sync`; apps read `GET /v1/app/skills` and
`GET /v1/app/prompts`.
A machine generates its own secret and sends only the sha256 of it when enrolling.

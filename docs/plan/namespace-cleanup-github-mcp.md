# Namespace Cleanup: `github`, Unified `mcp`, and Singular `console` Aliases

## Goals
1. **Extract `github` out of `console`** into its own top-level namespace (`github.pr.*`, ready for `github.ci.*`), always available in Code Mode and backed by a `github` skill that points to `github.help()` and `github.describe()`.
2. **Unify `mcp`** by merging `console.mcp.*` into top-level `mcp.*` while keeping `console.mcp.*` working as an alias.
3. **Standardize `console` on singular namespaces** (`console.session.*`, `console.script.*`, `console.port.*`, `console.project.*`, `console.automation.*`, `console.webhook.*`) while keeping the existing plural names as aliases.

---

## 1. `github` Namespace & Skill

### Package & Kernel
- Create `apps/server-go/internal/services/github/` (mirroring `services/console/` and `services/browseruse/`):
  - `runtime.go`: `jskernel.New` with `Root: "github"`, `PlainResults: true`, holding `*pullrequest.Service` and `projectID`.
  - `pr.go`: move `prList`, `prRead`, `prComments`, `prThreads`, `prCreate`, `prUpdate`, `prComment`, `prMerge`, `prClose`, `prReopen`, `prReady` from `services/console/pull_requests.go`.
  - `registry.go`: catalog for `pr.*` plus `help` and `describe` (`github.help({query?, namespace?})`, `github.describe({name})`), with `OnlyArgs` validation and `requiresFullAccess` checks where appropriate.
  - `tools.go`: `NewGitHubTool` (`github`, `PlanSafe() bool { return true }`) and `MethodSignatures()`.
  - `SKILL.md` + `skill.go`: concise skill doc explaining `github.pr.*` (and future `github.ci.*`), pointing the model to `github.help()` and `github.describe({name})` for discovery, plus the PR rules (draft by default, `pr.comments` / `pr.threads` pagination, `pr.merge` head check).

### Wiring & Availability
- `apps/server-go/internal/run/capabilities.go`:
  - Register `github` in `Capabilities` (`AlwaysLoaded: true`, `AgentMayEnable: true`, `Tier: tools.TierRead`, `GatedTools: []string{"github"}` or ungated if `github` is always-on in Code Mode—note: if `github` is ungated in Code Mode, omit `GatedTools` so `github.pr.list()` works on turn 1 while `readSkill("github")` remains available for full rules).
- `apps/server-go/internal/agent/codemode/bootstrap.go`:
  - Add `globalThis.github = makeSubkernelProxy("github", ...)`.
- `apps/server-go/internal/agent/codemode/tool.go` & `help.go`:
  - Add `github` to `SetupHint`, `NewCodeTool` description, and `builtinCatalog` (`github.<namespace>.<method>(args)`, pointing to `github.help()` / `github.describe()`).
- Backwards compatibility in `services/console/`:
  - Keep `console.pr.*` in `consoleCatalog()` as deprecated aliases forwarding to the same `pullrequest.Service` (or delegating to `services/github`) so existing scripts/prompts don't break.

---

## 2. Unified `mcp` Namespace

### Current State
- `codemode/mcp.go` exposes `mcp.servers()`, `mcp.tools({id})`, `mcp.call({id, tool, args})`.
- `services/console/registry.go` exposes `console.mcp.list`, `tools`, `add`, `update`, `remove`, `connect`, `disconnect`, `reset_auth`, `call`.

### Target State
- Expand `codemode/mcp.go` (`mcpBridge`) to expose the full unified set at top-level `mcp.*`:
  - Read/discovery: `mcp.servers()` (alias `mcp.list()`), `mcp.tools({id})`, `mcp.call({id, tool, args})`, `mcp.connect({id})`.
  - Config/lifecycle (enforcing `permissions.FullAccess` via `b.mode()`): `mcp.add`, `mcp.update`, `mcp.remove`, `mcp.disconnect`, `mcp.reset_auth`.
- Update `codemode/help.go` (`builtinCatalog`) and `codemode/tool.go` (`SetupHint`) to document the unified `mcp.*` methods.
- Keep `console.mcp.*` in `services/console/registry.go` working as aliases (and add `console.mcp.servers` as an alias for `console.mcp.list`).

---

## 3. Singular Aliases Inside `console`

### Catalog & Registry (`apps/server-go/internal/services/console/registry.go`)
- Standardize primary names on singular `noun.verb`:
  - `session.*` (alias `sessions.*`)
  - `script.*` (alias `scripts.*`)
  - `port.*` (alias `ports.*`)
  - `project.*` (alias `projects.*`)
  - `automation.*` (already singular)
  - `webhook.*` (alias `webhooks.*`)
- Implementation approach:
  - Register both singular and plural method names in `kernelMethods(r)` pointing to the same handler and `ArgSpec`.
  - Keep `helpHandler` / `MethodSignatures()` clean by listing the canonical singular names (and accepting either singular or plural in `describeHandler` and `help({namespace})`).
- Update `apps/server-go/internal/services/console/SKILL.md` and `runtime.go` (`InterruptMessage`) to use the singular names.

---

## Verification
- `make check` (`go vet`)
- `make build-server`
- Verify in Code Mode:
  - `github.help()`, `github.describe({name: "pr.list"})`, `github.pr.list()`
  - `mcp.servers()`, `mcp.list()`, `console.mcp.list()`
  - `console.session.list()` and `console.sessions.list()`

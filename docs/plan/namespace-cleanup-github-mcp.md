# Namespace Cleanup: `github`, Unified `mcp`, and Singular `console` Names

Status: implementation complete as of 2026-12-08. Build checks pass. The live
Code Mode verification at the end of this document is still pending.

## Goals

- [x] Extract `github` from `console` into the top-level `github.pr.*` namespace.
  It is always available in Code Mode and backed by a `github` skill that points
  to `github.help()` and `github.describe()`.
- [x] Unify MCP under top-level `mcp.*`. The old `console.mcp.*` alias was
  removed after the live path landed. No saved scripts or automations in this
  repo used it.
- [x] Standardize `console` on singular namespaces (`console.session.*`,
  `console.script.*`, `console.port.*`, `console.project.*`,
  `console.automation.*`, `console.webhook.*`). Plural names remain as hidden
  aliases.

## 1. `github` Namespace and Skill

### Implementation

- [x] Create `apps/server-go/internal/services/github/`:
  - `runtime.go`: `jskernel.New` with `Root: "github"` and `PlainResults: true`,
    holding `*pullrequest.Service` and `projectID`.
  - `pr.go`: `prList`, `prRead`, `prComments`, `prThreads`, `prCreate`,
    `prUpdate`, `prComment`, `prMerge`, `prClose`, `prReopen`, and `prReady`.
  - `registry.go`: catalog for `pr.*` plus `help` and `describe`, with
    `OnlyArgs` validation and full-access checks on write methods.
  - `tools.go`: `github` tool and `githubReset`, with `MethodSignatures()`.
  - `SKILL.md` and `skill.go`: instructions for `github.pr.*`, discovery through
    `github.help()` and `github.describe({name})`, draft by default, comment and
    thread pagination, and the merge head check.
- [x] Wire `github` into `run/capabilities.go` as always loaded, read tier, and
  ungated. `readSkill("github")` remains available for full rules.
- [x] Add `globalThis.github` to `codemode/bootstrap.go`.
- [x] Add `github` to `builtinCatalog`. Generated summaries now feed
  `SetupHint` and the `code` tool description, so there is no second list to
  update.
- [x] Remove `console.pr.*` from `consoleCatalog()`, its handlers, and its
  wiring. The HTTP routes and the GitHub namespace share
  `services/pull_request`.

## 2. Unified `mcp` Namespace

### Implementation

- [x] Expand `codemode/mcp.go` to expose `mcp.servers()`, `mcp.list()`,
  `mcp.tools({id})`, `mcp.call({id, tool, args})`, `mcp.connect({id})`,
  `mcp.add`, `mcp.update`, `mcp.remove`, `mcp.disconnect`, and
  `mcp.reset_auth`. Config and lifecycle methods require full access.
- [x] Share MCP config parsing through `services/mcp/config_args.go`.
- [x] Update `builtinCatalog` for the unified `mcp.*` methods. Generated
  summaries feed `SetupHint` and the `code` tool description.
- [x] Remove `console.mcp.*` from the console registry, handlers, manager, and
  runtime. Code Mode receives the MCP manager directly from the run service.

## 3. Singular Names Inside `console`

### Implementation

- [x] Make singular names canonical in `consoleCatalog()`:
  `session.*`, `script.*`, `port.*`, `project.*`, `automation.*`, and
  `webhook.*`.
- [x] Register plural aliases through `withPluralAliases()`. Aliases work when
  called but are omitted from `MethodSignatures()`, `help()`, and the skill
  doc, so they cost no model-facing prompt space.
- [x] Update `console/SKILL.md` and the runtime interrupt message to use the
  singular names.

## Verification

- [x] `make check` (`go vet`).
- [x] `make build-server`.
- [x] Code Mode parity bench runs with catalog-generated docs, real `code`
  calls, inner call counts, and a real gated refusal.
- [ ] Live Code Mode check after the alias removal:
  - `github.help()`, `github.describe({name: "pr.list"})`, and
    `github.pr.list()`.
  - `mcp.servers()` and `mcp.list()`.
  - `console.session.list()` and `console.sessions.list()`.
  - `console.pr.list()` and `console.mcp.list()` are unavailable.

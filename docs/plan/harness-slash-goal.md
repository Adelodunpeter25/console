# Autonomous `/goal` Harness Implementation Plan

## Status (2026-12-21)

Not implemented: there is no `/goal` command, goal loop, goal markers or goal
events anywhere in `apps/server-go`, `apps/desktop` or `apps/android`. Paths
below are re-targeted from the removed TypeScript server (`apps/server`) to
`apps/server-go`.

What already exists and the plan should build on:
- Built-in slash commands are the capability table in
  `apps/server-go/internal/run/capabilities.go` (`Capability.Split`,
  `SlashCommand`, `CapabilityDescriptions()`), served to the composer popup by
  `apps/server-go/internal/routes/assist.go`. `/console` parsing lives in
  `apps/server-go/internal/services/console/invoke.go`.
- Approval modes are now only `plan-mode` (default) and `full-access`
  (`apps/server-go/internal/agent/permissions/permissions.go`); legacy
  `always-ask`/`accept-edits` normalize to `plan-mode`. Mid-run elevation is
  already implemented by the request-full-access tool in
  `apps/server-go/internal/run/turn_exec.go` (`sessions.UpdateApprovalMode`,
  `executor.SetMode`, swap in the real bash tool, broadcast
  `loop.EventSessionApprovalModeUpdated`).
- Turn chaining: `execute` / `nextTurn` in `apps/server-go/internal/run/turns.go`
  already run follow-up turns in one run (staged prompts, and
  `Prompt{Synthetic: true}` wake turns), and stop on context cancellation (the
  Stop button / abort).
- Turn cap precedent: `subagentMaxTurns` in
  `apps/server-go/internal/agent/loop/subagent.go`.
- Compaction: `apps/server-go/internal/agent/compaction/` (`ShouldCompact`,
  `Options.maxToolChars`), wired per turn via `compactionHooks` in
  `run/turn_exec.go`.
- Run events: kinds in `apps/server-go/internal/agent/loop/loop.go`, wire
  encoding in `apps/server-go/internal/run/wire.go`; clients parse them in
  `apps/desktop/crates/console-core/src/types/events.rs` and
  `apps/android/app/src/main/kotlin/com/console/mobile/data/repo/ChatRepository.kt`.

Left to do: all four phases below.

## Overview
This plan specifies the architecture and phased implementation for adding the autonomous `/goal` command to the agent harness (mirroring `oh-my-pi` patterns, implemented in `apps/server-go/internal/run` and `internal/agent`).

`/goal` transforms the standard interactive conversational agent turn into an **autonomous, long-horizon supervisory loop**. It executes continuously until the agent emits `<!-- GOAL_COMPLETE -->` or is cancelled by the user (`<!-- GOAL_CANCELLED -->` / abort signal).

---

## Key Requirements & Design Decisions
1. **Automatic Permission Bypass**:
   - `/goal` runs autonomously without interactive prompts. When triggered, the session approval mode automatically elevates to `full-access` (in Go, `permissions.FullAccess`: write and exec tools run instead of being denied) for the duration of the goal run.
2. **Autonomous Supervisory Turn Loop**:
   - Standard turns end when the model finishes its tool execution.
   - Under `/goal`, if the model stops without emitting `<!-- GOAL_COMPLETE -->`, the harness automatically prompts the agent to continue executing towards the objective.
3. **Context Window & Compaction Resiliency**:
   - Long goals spanning dozens of iterations actively leverage existing auto-compaction and tool result truncation (`internal/agent/compaction`, `Options.maxToolChars`) to stay within model token limits without context overflow.
4. **Safety & Circuit Breakers**:
   - Iteration budget cap (configurable max turns, e.g., 50–100 iterations).
   - Responsive user cancellation (run context cancellation, UI Stop button).
   - Loop detection (guards against repetitive idempotent failures).
5. **No External Evaluation Gate**:
   - The harness relies strictly on the LLM's goal completion signals rather than mandatory external test/lint runners.

---

## Architecture Flow

```
┌────────────────────────────────────────────────────────────────────────┐
│                        User triggers `/goal <task>`                    │
└───────────────────────────────────┬────────────────────────────────────┘
                                    │
                                    ▼
┌────────────────────────────────────────────────────────────────────────┐
│ 1. Parse Slash Command & Elevate Approval Mode to `full-access`        │
│ 2. Inject Goal Supervisory System Directives                           │
└───────────────────────────────────┬────────────────────────────────────┘
                                    │
                                    ▼
                      ┌───────────────────────────┐
                      │    Execute Agent Turn     │ ◄────────────────────┐
                      │ (Model + Tool Execution)  │                      │
                      └─────────────┬─────────────┘                      │
                                    │                                    │
                                    ▼                                    │
                 ┌──────────────────────────────────────┐                │
                 │ Auto-Compaction & Truncation Check   │                │
                 └──────────────────┬───────────────────┘                │
                                    │                                    │
                                    ▼                                    │
                   ┌──────────────────────────────────┐                  │
                   │ Is Goal Terminated or Cancelled? │                  │
                   └────────────────┬─────────────────┘                  │
                                    │                                    │
                  ┌─────────────────┴─────────────────┐                  │
                  │                                   │                  │
         Yes (`<!-- GOAL_COMPLETE -->`                │ No               │
              or `<!-- GOAL_CANCELLED -->`)           │ (Iter < MaxCap)  │
                  ▼                                   ▼                  │
┌───────────────────────────────────┐ ┌────────────────────────────────┐ │
│ Restore Original Approval Mode    │ │ Inject Continuation Prompt:    │─┘
│ Emit `goalEnd` Session Event      │ │ "Continue working towards goal"│
└───────────────────────────────────┘ └────────────────────────────────┘
```

---

## Implementation Phases

### Phase 1: Slash Command Parser & Approval Mode Override
- **Objective**: Recognize `/goal` from incoming prompts, extract the user objective, and temporarily elevate the session permission mode.
- **Tasks**:
  1. Add a `goal` entry to the capability table in `apps/server-go/internal/run/capabilities.go` (with a `Split` like `console.SplitInvocation`) so it shows in the `/` popup via `CapabilityDescriptions()`; it loads no tools.
  2. In the run start path (`apps/server-go/internal/run/service.go` `StartRun` / `turn_exec.go`):
     - Detect `/goal <objective>` and strip the command from the persisted text.
     - Save the current approval mode (`plan-mode` or `full-access`).
     - Elevate to `full-access` the same way the request-full-access tool does in `turn_exec.go` (`sessions.UpdateApprovalMode`, `executor.SetMode`, real bash tool, `EventSessionApprovalModeUpdated`).
  3. With `permissions.FullAccess`, `permissions.Resolve` already allows every tier (`read`, `write`, `exec`); nothing extra is needed in the executor.

---

### Phase 2: Autonomous Goal Execution Loop (`runGoalLoop`)
- **Objective**: Implement the continuous outer supervisor in `apps/server-go/internal/run/`.
- **Tasks**:
  1. Extend `execute` / `nextTurn` in `apps/server-go/internal/run/turns.go` (they already chain turns within one run and stop on cancellation):
     - Track `iterationCount` against `maxIterations` (default: 50).
     - Inspect turn output for `<!-- GOAL_COMPLETE -->` and `<!-- GOAL_CANCELLED -->`.
  2. Implement continuation mechanism:
     - If the model yields a turn without the completion marker, synthesize a continuation turn:
       `"Continue working autonomously on the goal. Inspect your progress, take next steps, and output <!-- GOAL_COMPLETE --> when fully accomplished."`
  3. Emit dedicated events (new kinds in `internal/agent/loop/loop.go`, encoded in `internal/run/wire.go`):
     - `goalStart`: `{ goal: string, maxIterations: number }`
     - `goalIteration`: `{ iteration: number, maxIterations: number }`
     - `goalComplete`: `{ totalIterations: number, reason: 'completed' | 'cancelled' | 'iteration_limit' }`

---

### Phase 3: Goal Prompting & Context Management
- **Objective**: Ensure the agent understands the goal contract and stays coherent across many turns.
- **Tasks**:
  1. Inject `/goal` system guidelines into the active turn:
     - Instruct model to work step-by-step and keep track of intermediate progress.
     - Clarify that it has full autonomy and should output `<!-- GOAL_COMPLETE -->` only when all deliverables are in place.
  2. Verify compaction behavior in `apps/server-go/internal/agent/compaction/` (`compact.go`, `cutpoint.go`):
     - Keep recent turns in full fidelity while summarizing older intermediate turns.
     - Retain active file diffs and tool summaries.

---

### Phase 4: Termination, Cleanup & UI Events
- **Objective**: Gracefully handle cancellation, iteration exhaustion, and restore session state.
- **Tasks**:
  1. Revert `approvalMode` back to the pre-goal setting when execution concludes.
  2. Handle abort signal immediately:
     - User clicking "Stop" in UI cancels the loop and emits `goalComplete` with `reason: 'cancelled'`.
  3. Stream goal progress events over the existing SSE/WT run stream (`internal/run/wire.go`) and parse them in `apps/desktop/crates/console-core/src/types/events.rs` and Android's `ChatRepository.kt`, so the UI displays active goal status and iteration count.

---

## Verification Plan
`AGENTS.md` forbids new behaviour/unit test files, so verification is by
building plus a manual run:
1. **Build**:
   - `make check` and `make build-server`.
   - If clients parse the new events: `make desktop-check` and `cd apps/android && ./gradlew :app:assembleDebug`.
   - If goal events get proto messages: add fixtures under `proto/testdata/` and run the three decode suites listed in `AGENTS.md`.
2. **Manual run** against a local server:
   - `/goal create a helper file and export a function` elevates to `full-access`, runs multi-step tool calls without prompts, and stops on `<!-- GOAL_COMPLETE -->`.
   - Reaching `maxIterations` stops gracefully with `reason: 'iteration_limit'`.
   - Stop in the UI ends the loop with `reason: 'cancelled'` and restores the previous approval mode.

package simuse

import (
	"context"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

type simInput struct {
	Code      string `json:"code" jsonschema:"description=JavaScript to run with the preinstalled sim object, e.g. sim.snapshot(). Variables persist between calls; use print() for narration."`
	TimeoutMs int    `json:"timeout_ms,omitempty" jsonschema:"description=Execution budget in milliseconds. Defaults to 300000 (5 minutes); a runaway script is stopped and reported as unknown completion."`
}

type simTool struct {
	tools.Tool
	manager   *Manager
	sessionID string
	guest     bool
}

// NewGuestSimTool is the sim tool for a chat that lives on another server.
func NewGuestSimTool(manager *Manager, chat string) tools.Tool {
	t := NewSimTool(manager, chat).(*simTool)
	t.guest = true
	return t
}

func NewSimTool(manager *Manager, sessionID string) tools.Tool {
	inner := tools.NewTool("sim",
		"Run JavaScript against iOS simulators and Android emulators with the preinstalled sim object (sim.devices(), sim.boot(), sim.snapshot(), sim.tap({ref}), sim.screenshot(), ...). One call can observe and act; variables persist until simReset. Always use this for simulators and emulators instead of adb, emulator, xcrun or simctl in bash. The sim skill documents the methods.",
		tools.TierExec,
		func(ctx context.Context, in simInput) (any, error) {
			return nil, tools.NewToolError("sim requires call context")
		})
	return &simTool{Tool: inner, manager: manager, sessionID: sessionID}
}

// PlanSafe lets plan mode drive devices: looking at an app is part of planning.
func (t *simTool) PlanSafe() bool { return true }

func (t *simTool) Methods() []string { return MethodSignatures() }

func (t *simTool) Execute(ctx context.Context, arguments json.RawMessage) (any, error) {
	var in simInput
	if err := json.Unmarshal(arguments, &in); err != nil {
		return nil, tools.NewToolError("Invalid arguments for sim: %v", err)
	}
	open := t.manager.sessionRuntime
	if t.guest {
		open = t.manager.guestRuntime
	}
	runtime, err := open(t.sessionID)
	if err != nil {
		return nil, tools.NewToolError("sim kernel unavailable: %v", err)
	}
	return runtime.Eval(ctx, in.Code, time.Duration(in.TimeoutMs)*time.Millisecond)
}

type simResetTool struct {
	tools.Tool
	manager   *Manager
	sessionID string
}

func NewSimResetTool(manager *Manager, sessionID string) tools.Tool {
	inner := tools.NewTool("simReset",
		"Forget the sim session: clear every variable and ref created by prior sim calls. Devices keep running.",
		tools.TierExec,
		func(ctx context.Context, in struct{}) (any, error) {
			return nil, tools.NewToolError("simReset requires call context")
		})
	return &simResetTool{Tool: inner, manager: manager, sessionID: sessionID}
}

func (t *simResetTool) PlanSafe() bool { return true }

func (t *simResetTool) Execute(ctx context.Context, arguments json.RawMessage) (any, error) {
	t.manager.Drop(t.sessionID)
	return []map[string]any{{"type": "text", "text": "Sim session cleared. Variables and refs are gone; take a new sim.snapshot()."}}, nil
}

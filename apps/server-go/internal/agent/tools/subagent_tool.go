// subagent tool (static registration). This instance is simulated (no
// nested run); the run service replaces it with the loop-bound real one per
// turn, the same way ask/askMany/memory get per-run handlers.
package tools

import (
	"context"
	"fmt"
)

type subagentInput struct {
	Prompt     string `json:"prompt" jsonschema:"required,description=Clear, actionable task description for the subagent"`
	Name       string `json:"name" jsonschema:"required,description=Name or identifier for the subagent to help differentiate it from other instances"`
	Role       string `json:"role,omitempty" jsonschema:"description=Role or job title for the subagent (e.g. 'Codebase Inspector', 'Test Runner')"`
	Background *bool  `json:"background,omitempty" jsonschema:"description=Run in the background and return immediately (default). You are notified automatically when it finishes with its summary, so do not poll or wait. Set false only when you need the result inline before continuing."`
	Model      string `json:"model,omitempty" jsonschema:"description=Model ID the subagent runs on. Use provider/model (e.g. opencode/muse-ember-1.1) to run on another provider; a bare ID uses the parent run's provider. Omit to use the parent run's model."`
}

// Subagent is the headless default-answer instance used by DefaultTools();
// a run with a provider replaces it with the loop-bound implementation.
var Subagent = NewTool("subagent", "Delegate a focused sub-task to an isolated subagent. It runs in the background by default; you are notified when it finishes, so do not poll or wait.", TierRead,
	func(ctx context.Context, in subagentInput) (any, error) {
		displayName := in.Name
		if displayName == "" {
			displayName = "Subagent"
		}
		return textResult(fmt.Sprintf("Subagent [%s] simulated run for: %q\n(No active provider attached to task tool context)", displayName, in.Prompt)), nil
	})

package run

import (
	"fmt"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/mcp"
)

// mcpSection names the configured MCP servers so the agent knows a service is
// reachable through mcp.* before it reaches for a CLI or an API token. Live
// states like connected/idle are folded into "ready": servers stop when idle
// and reconnect on the next call, and a section that flipped with them would
// churn the prompt every turn.
func (s *Service) mcpSection() string {
	m := s.mcpManager()
	if m == nil {
		return ""
	}
	statuses, err := m.Status()
	if err != nil {
		return ""
	}
	var lines []string
	for _, st := range statuses {
		if !st.Enabled {
			continue
		}
		state := "ready"
		switch st.Status {
		case mcp.StatusNeedsAuth:
			state = "needs sign-in (mcp.connect({id}))"
		case mcp.StatusError:
			state = "failing to connect"
		}
		name := st.ID
		if st.Label != "" && st.Label != st.ID {
			name = fmt.Sprintf("%s (%s)", st.ID, st.Label)
		}
		lines = append(lines, fmt.Sprintf("- %s: %s", name, state))
	}
	if len(lines) == 0 {
		return ""
	}
	return "# MCP servers\nThese services are available through MCP:\n" + strings.Join(lines, "\n") +
		"\nmcp.tools({id}) lists a server's tools and arguments; mcp.call({id, tool, args}) runs one."
}

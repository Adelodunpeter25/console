package codemode

import (
	"fmt"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/mcp"
)

// maxMCPToolMatches keeps a server-name query from listing its whole catalog.
const maxMCPToolMatches = 5

// mcpMatches lets help({query}) find MCP servers and their tools, so a search
// for a service name turns up its MCP server rather than only builtins. Tools
// come from live connections only: help must not start a server.
func (r *Runtime) mcpMatches(args map[string]any) []map[string]any {
	query, group := helpArgs(args)
	if query == "" || (group != "" && group != "mcp") || r.opts.MCP == nil {
		return nil
	}
	m := r.opts.MCP()
	if m == nil {
		return nil
	}
	statuses, err := m.Status()
	if err != nil {
		return nil
	}
	words := strings.Fields(strings.ToLower(query))
	matchAll := func(text string) bool {
		text = strings.ToLower(text)
		for _, w := range words {
			if !strings.Contains(text, w) {
				return false
			}
		}
		return true
	}
	var out []map[string]any
	for _, st := range statuses {
		if !st.Enabled {
			continue
		}
		serverHit := matchAll(st.ID + " " + st.Label)
		if serverHit {
			out = append(out, map[string]any{
				"name":        "mcp:" + st.ID,
				"group":       "mcp",
				"signature":   fmt.Sprintf("mcp.tools({id: %q}) | mcp.call({id: %q, tool, args})", st.ID, st.ID),
				"description": fmt.Sprintf("MCP server %s (%s), %s, %d tools.", st.ID, st.Label, st.Status, len(st.Tools)),
			})
		}
		n := 0
		for _, t := range mcp.ModelTools(st.Tools) {
			if n >= maxMCPToolMatches {
				break
			}
			if !serverHit && !matchAll(t.Name+" "+t.Description) {
				continue
			}
			if serverHit && n >= 3 {
				break
			}
			n++
			out = append(out, map[string]any{
				"name":        "mcp:" + st.ID + "/" + t.Name,
				"group":       "mcp",
				"signature":   fmt.Sprintf("mcp.call({id: %q, tool: %q, args})", st.ID, t.Name),
				"description": firstSentence(t.Description),
			})
		}
	}
	return out
}

func firstSentence(s string) string {
	if i := strings.Index(s, ". "); i >= 0 {
		return s[:i+1]
	}
	if len(s) > 200 {
		return s[:200] + "…"
	}
	return s
}

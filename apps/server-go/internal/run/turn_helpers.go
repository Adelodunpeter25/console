package run

import (
	"encoding/json"
	"fmt"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/compaction"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/systemprompt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// countUserMessages returns how many user messages a decoded history holds,
// which is the zero-based index of the next turn.
func countUserMessages(history []any) int {
	n := compaction.Turns(history)
	for _, msg := range history {
		if user, ok := msg.(loop.UserMessage); ok && !user.Synthetic {
			n++
		}
	}
	return n
}

// cappedBySender reports whether the latest prompt came from another session
// that only held plan mode.
func cappedBySender(history []any) bool {
	for i := len(history) - 1; i >= 0; i-- {
		if user, ok := history[i].(loop.UserMessage); ok && !user.Synthetic {
			return user.Source != "" && user.ApprovalMode == string(permissions.PlanMode)
		}
	}
	return false
}

// writePaths returns the files a tool call is about to modify. Each gets a
// baseline snapshot on its first touch in the turn so the recorded change
// is the net effect of the whole turn; read-only tools touch nothing.
//
// Unparseable or empty argument payloads yield no paths, which simply means
// the later recording step falls back to argument-only information.
func writePaths(call tools.ToolCall) []string {
	switch tools.CanonicalName(call.Name) {
	case "writeFile", "batchWrite", "editFile":
	default:
		return nil
	}
	if len(call.Arguments) == 0 {
		return nil
	}
	// Both tools describe their targets the same way: a "path" for
	// write_file, or "files"[].path for batchWrite. Read both shapes so one
	// unmarshal serves either tool.
	var in struct {
		Path       string `json:"path"`
		TargetFile string `json:"targetFile"`
		Files      []struct {
			Path string `json:"path"`
		} `json:"files"`
	}
	if err := json.Unmarshal(call.Arguments, &in); err != nil {
		return nil
	}
	var paths []string
	if in.Path != "" {
		paths = append(paths, in.Path)
	} else if in.TargetFile != "" {
		paths = append(paths, in.TargetFile)
	}
	for _, f := range in.Files {
		if f.Path != "" {
			paths = append(paths, f.Path)
		}
	}
	return paths
}

// replaceTool swaps a DefaultTools entry for a per-run bound instance
// (simulated subagent → loop-bound real one). Appends when absent.
func replaceTool(list []tools.Tool, name string, replacement tools.Tool) []tools.Tool {
	out := make([]tools.Tool, 0, len(list))
	replaced := false
	for _, t := range list {
		if t.Name() == name {
			if !replaced {
				out = append(out, replacement)
				replaced = true
			}
			continue
		}
		out = append(out, t)
	}
	if !replaced {
		out = append(out, replacement)
	}
	return out
}

// withoutTool filters one named tool from a list. Used for tools a nested
// subagent must not inherit even when the parent run has activated them.
func withoutTool(list []tools.Tool, name string) []tools.Tool {
	out := make([]tools.Tool, 0, len(list))
	for _, t := range list {
		if t.Name() != name {
			out = append(out, t)
		}
	}
	return out
}

// ranCode reports whether the conversation holds a code script.
func ranCode(history []any) bool {
	for _, message := range history {
		// Which tools the summarized part used is not kept; assume code, as
		// nearly every step is a script.
		if _, summarized := message.(compaction.Resumed); summarized {
			return true
		}
		assistant, ok := asAssistant(message)
		if !ok {
			continue
		}
		for _, part := range assistant.Content {
			if call, ok := part.(loop.ToolCallPart); ok && tools.CanonicalName(call.Call.Name) == "code" {
				return true
			}
		}
	}
	return false
}

// hitRate is the share of input tokens served from cache, as a percentage.
func hitRate(u loop.RunUsage) string {
	all := u.Input + u.CacheRead + u.CacheWrite
	if all == 0 {
		return "n/a"
	}
	return fmt.Sprintf("%.1f%%", float64(u.CacheRead)/float64(all)*100)
}

func nonEmpty(in []string) []string {
	out := in[:0:0]
	for _, s := range in {
		if strings.TrimSpace(s) != "" {
			out = append(out, s)
		}
	}
	return out
}

// systemSections labels the built prompt's blocks for request breakdowns.
func systemSections(sections []systemprompt.Section) []loop.NamedText {
	out := make([]loop.NamedText, len(sections))
	for i, section := range sections {
		out[i] = loop.NamedText{Name: section.Name, Content: section.Content}
	}
	return out
}

// suggestionModelID is the model the last turn ran on: the prompt's own
// choice, else the session's.
func suggestionModelID(s *Service, sessionID string, last Prompt) string {
	if last.ModelID != "" {
		return last.ModelID
	}
	if header, err := s.sessions.Header(sessionID); err == nil && header != nil {
		return header.ModelID
	}
	return ""
}

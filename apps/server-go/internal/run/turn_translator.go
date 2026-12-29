package run

import (
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

// turnTranslator converts one agent run's flat provider events into the
// desktop wire structure: model-stream parts pass through (turn triplets arrive
// bracketed from the loop with canonical snapshots), tool phases are
// bracketed by execution start/end around results.
type turnTranslator struct {
	hub      *Hub
	calls    []tools.ToolCall
	results  []tools.ToolResult
	toolOpen bool
}

func newTurnTranslator(hub *Hub) *turnTranslator {
	return &turnTranslator{hub: hub}
}

// stripResultImages returns a copy of r with inline image and file parts
// replaced by a short text placeholder. Subscribers (the desktop) don't render
// tool-result media, and multi-megabyte base64 payloads stall their SSE parser.
// The model still receives the original result.
func stripResultImages(r tools.ToolResult) tools.ToolResult {
	const placeholder = "[media omitted from event stream]"
	switch v := r.Content.(type) {
	case []map[string]any:
		out := make([]map[string]any, len(v))
		for i, item := range v {
			out[i] = item
			if item["type"] == "image" || item["type"] == "file" {
				out[i] = map[string]any{"type": "text", "text": placeholder}
			}
		}
		r.Content = out
	case []any:
		out := make([]any, len(v))
		for i, item := range v {
			out[i] = item
			if m, ok := item.(map[string]any); ok && (m["type"] == "image" || m["type"] == "file") {
				out[i] = map[string]any{"type": "text", "text": placeholder}
			}
		}
		r.Content = out
	}
	return r
}

func (t *turnTranslator) flushTools() {
	if t.toolOpen {
		t.hub.Broadcast(loop.Event{Kind: loop.EventToolExecutionEnd, Results: t.results})
		t.calls = nil
		t.results = nil
		t.toolOpen = false
	}
}

func (t *turnTranslator) translate(event loop.Event) {
	switch event.Kind {
	case loop.EventText:
		t.hub.Broadcast(loop.Event{
			Kind: loop.EventModelStreamPart,
			Part: &consolev1.ModelStreamPart{
				Part: &consolev1.ModelStreamPart_Text{Text: event.Text},
			},
		})
	case loop.EventThinking:
		t.hub.Broadcast(loop.Event{
			Kind: loop.EventModelStreamPart,
			Part: &consolev1.ModelStreamPart{
				Part: &consolev1.ModelStreamPart_Thinking{Thinking: event.Text},
			},
		})
	case loop.EventToolCall:
		if event.Call == nil {
			return
		}
		label := tools.ToolCallLabel(event.Call.Name, event.Call.Arguments)
		flags := tools.ToolKindFlags(event.Call.Name)
		icon := tools.ToolIconKey(event.Call.Name)
		t.hub.Broadcast(loop.Event{
			Kind: loop.EventModelStreamPart,
			Part: &consolev1.ModelStreamPart{
				Part: &consolev1.ModelStreamPart_ToolCall{ToolCall: &consolev1.ToolCallPreview{
					Id: event.Call.ID, Name: event.Call.Name,
					Label: &label, KindFlags: &flags, Icon: &icon,
				}},
			},
		})
		t.calls = append(t.calls, *event.Call)
	case loop.EventToolResult:
		if event.Result == nil {
			return
		}
		if !t.toolOpen {
			t.hub.Broadcast(loop.Event{Kind: loop.EventToolExecutionStart, Calls: t.calls})
			t.toolOpen = true
		}
		ui := stripResultImages(*event.Result)
		t.hub.Broadcast(loop.Event{Kind: loop.EventToolExecutionResult, Result: &ui, ResultMessageID: event.ResultMessageID})
		t.results = append(t.results, ui)
	case loop.EventModelStreamEnd, loop.EventTurnEnd:
		t.flushTools()
		t.hub.Broadcast(event)
	case loop.EventModelStreamStart:
		// A new provider turn closes any dangling tool phase first,
		// keeping execution-end strictly before the next stream start.
		t.flushTools()
		t.hub.Broadcast(event)
	case loop.EventQueueUpdated, loop.EventTurnStart, loop.EventBackgroundContinue:
		// A message that joined the turn starts a new block in the transcript.
		t.flushTools()
		t.hub.Broadcast(event)
	case loop.EventUsage, loop.EventTurnDone:
		// Token accounting and the terminal marker stay internal; they are
		// not streamed and the desktop cannot parse them.
	default:
		t.hub.Broadcast(event)
	}
}

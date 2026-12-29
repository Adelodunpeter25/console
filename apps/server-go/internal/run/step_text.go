package run

import (
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
)

// StepText encodes one connection's frames without sending a step's text twice.
// The step's closing frame normally repeats everything streamed before it. When
// this connection has carried the whole step, that copy goes out with its text
// blank and "textStreamed" set, and the client fills in what it collected.
type StepText struct {
	open           bool
	text, thinking strings.Builder
}

// WireFrame is WireFrame with the text of a fully streamed step left out.
func (s *StepText) WireFrame(f Frame) (string, any, bool) {
	switch f.Event.Kind {
	case loop.EventModelStreamStart:
		s.reset(true)
	case loop.EventModelStreamPart:
		if text, thinking, ok := deltaText(f); ok && s.open {
			if thinking {
				s.thinking.WriteString(text)
			} else {
				s.text.WriteString(text)
			}
		}
	case loop.EventModelStreamEnd:
		blank, ok := s.withoutText(f.Event.Message)
		s.reset(false)
		if !ok {
			break
		}
		event := f.Event
		event.Message = blank
		name, body, drop := WireFrame(event)
		if frame, isMap := body.(map[string]any); isMap {
			frame["textStreamed"] = true
		}
		return name, body, drop
	}
	return WireFrame(f.Event)
}

func (s *StepText) reset(open bool) {
	s.open = open
	s.text.Reset()
	s.thinking.Reset()
}

// withoutText returns message with its text blank, or false when the client
// could not rebuild it exactly from this connection.
func (s *StepText) withoutText(message any) (loop.AssistantMessage, bool) {
	m, ok := message.(loop.AssistantMessage)
	if !ok || !s.open || s.text.Len()+s.thinking.Len() == 0 {
		return m, false
	}
	content := make([]any, len(m.Content))
	texts, thoughts := 0, 0
	for i, part := range m.Content {
		switch p := part.(type) {
		case loop.TextPart:
			if texts++; texts > 1 || p.Text != s.text.String() {
				return m, false
			}
			p.Text = ""
			part = p
		case loop.ThinkingPart:
			if thoughts++; thoughts > 1 || p.Text != s.thinking.String() {
				return m, false
			}
			p.Text = ""
			part = p
		}
		content[i] = part
	}
	m.Content = content
	return m, true
}

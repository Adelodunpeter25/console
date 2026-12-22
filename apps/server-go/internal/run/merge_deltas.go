package run

import (
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

// IsDelta reports whether a frame is a text or thinking delta, the only frames
// MergeDeltas combines.
func IsDelta(f Frame) bool {
	_, _, ok := deltaText(f)
	return ok
}

func deltaText(f Frame) (text string, thinking, ok bool) {
	if f.Event.Kind != loop.EventModelStreamPart {
		return "", false, false
	}
	part, isPart := f.Event.Part.(*consolev1.ModelStreamPart)
	if !isPart {
		return "", false, false
	}
	switch p := part.GetPart().(type) {
	case *consolev1.ModelStreamPart_Text:
		return p.Text, false, true
	case *consolev1.ModelStreamPart_Thinking:
		return p.Thinking, true, true
	}
	return "", false, false
}

// MergeDeltas joins neighbouring deltas of the same kind into one frame. A few
// characters of text cost about 90 bytes of framing, so one frame per model
// token is mostly overhead. The merged frame carries the last sequence, which
// keeps it a valid resume cursor.
func MergeDeltas(frames []Frame) []Frame {
	out := make([]Frame, 0, len(frames))
	for i := 0; i < len(frames); {
		first, thinking, ok := deltaText(frames[i])
		if !ok {
			out = append(out, frames[i])
			i++
			continue
		}
		var text strings.Builder
		text.WriteString(first)
		j := i + 1
		for ; j < len(frames); j++ {
			next, nextThinking, ok := deltaText(frames[j])
			if !ok || nextThinking != thinking {
				break
			}
			text.WriteString(next)
		}
		merged := frames[j-1]
		if j-i > 1 {
			part := &consolev1.ModelStreamPart{Part: &consolev1.ModelStreamPart_Text{Text: text.String()}}
			if thinking {
				part.Part = &consolev1.ModelStreamPart_Thinking{Thinking: text.String()}
			}
			merged.Event = loop.Event{Kind: loop.EventModelStreamPart, Part: part}
		}
		out = append(out, merged)
		i = j
	}
	return out
}

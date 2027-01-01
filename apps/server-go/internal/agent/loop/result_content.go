// Shared tool-result content inspection. Token estimators and compaction
// summaries must count a result's text without its inline base64 image or
// file payloads, and add a flat per-media allowance instead.
package loop

import "github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"

// SplitImageParts returns a tool result's content with every inline image part
// removed, plus the number of parts removed. Image parts are the
// {"type":"image","data":<base64>,"mimeType":<mime>} shape produced by the
// browser, MCP, CUA, and read_file tools. Both slice shapes are recognized:
// []map[string]any as tools return them in-memory, and []any as they decode
// back from stored JSON. A plain string or any other shape is returned
// unchanged with a zero count, so callers that only need character counts keep
// counting text exactly as before.
func SplitImageParts(content any) (any, int) {
	switch v := content.(type) {
	case []map[string]any:
		images := 0
		for _, item := range v {
			if isInlineMediaPart(item) {
				images++
			}
		}
		if images == 0 {
			return content, 0
		}
		out := make([]map[string]any, 0, len(v)-images)
		for _, item := range v {
			if !isInlineMediaPart(item) {
				out = append(out, item)
			}
		}
		return out, images
	case []any:
		images := 0
		for _, item := range v {
			if isInlineMediaPart(item) {
				images++
			}
		}
		if images == 0 {
			return content, 0
		}
		out := make([]any, 0, len(v)-images)
		for _, item := range v {
			if !isInlineMediaPart(item) {
				out = append(out, item)
			}
		}
		return out, images
	default:
		return content, 0
	}
}

// isInlineMediaPart reports whether one tool-result content item carries
// inline bytes: an image part or a native file part.
func isInlineMediaPart(part any) bool {
	m, ok := part.(map[string]any)
	return ok && (m["type"] == "image" || m["type"] == "file")
}

// StripImagePayloads returns a tool result's content with every inline image
// or file part replaced by a short text placeholder naming the mime type. The
// base64 payload is dropped entirely: it is only ever useful to the model on
// the turn that produced it, and keeping it would store megabytes per file in
// the session database and re-upload them on every later turn.
//
// A result with no inline media parts is returned unchanged, so text-only
// results keep their exact shape.
func StripImagePayloads(content any) any {
	switch v := content.(type) {
	case []map[string]any:
		out := make([]map[string]any, 0, len(v))
		changed := false
		for _, item := range v {
			if isInlineMediaPart(item) {
				out = append(out, map[string]any{
					"type": "text",
					"text": imagePlaceholderText(item["mimeType"]),
				})
				changed = true
				continue
			}
			out = append(out, item)
		}
		if !changed {
			return content
		}
		return out
	case []any:
		out := make([]any, 0, len(v))
		changed := false
		for _, item := range v {
			if isInlineMediaPart(item) {
				mime := ""
				if m, ok := item.(map[string]any); ok {
					mime, _ = m["mimeType"].(string)
				}
				out = append(out, map[string]any{
					"type": "text",
					"text": imagePlaceholderText(mime),
				})
				changed = true
				continue
			}
			out = append(out, item)
		}
		if !changed {
			return content
		}
		return out
	default:
		return content
	}
}

// HasImageParts reports whether a tool result's content carries any inline
// media part. Callers use it to tell "nothing was stripped" from "the content
// changed shape", which interface equality cannot express for slice values.
func HasImageParts(content any) bool {
	switch v := content.(type) {
	case []map[string]any:
		for _, item := range v {
			if isInlineMediaPart(item) {
				return true
			}
		}
	case []any:
		for _, item := range v {
			if isInlineMediaPart(item) {
				return true
			}
		}
	}
	return false
}

// imagePlaceholderText is the stand-in left behind by stripped inline media.
// It tells the model the file existed without pretending it can still see it.
func imagePlaceholderText(mime any) string {
	if s, ok := mime.(string); ok && s != "" {
		return "[media omitted: " + s + " content was not retained]"
	}
	return "[media omitted: content was not retained]"
}

// dropSeenViewMedia replaces the viewMedia payloads (video frames, PDF pages,
// native files) in the tool results just before the newest assistant message
// with placeholders. The model has had its turn with them; keeping them would
// re-upload megabytes on every later call of the same run. Storage already
// drops them, so later runs never carry them.
func dropSeenViewMedia(history []any) {
	if len(history) < 2 {
		return
	}
	// Messages that joined the turn stand between the results and the answer.
	at := len(history) - 2
	for at > 0 {
		if _, joined := history[at].(UserMessage); !joined {
			break
		}
		at--
	}
	msg, ok := history[at].(ToolResultMessage)
	if !ok {
		return
	}
	var results []tools.ToolResult
	for i, r := range msg.Results {
		if !carriesViewMedia(r) || !HasImageParts(r.Content) {
			continue
		}
		if results == nil {
			results = append([]tools.ToolResult(nil), msg.Results...)
		}
		results[i].Content = StripImagePayloads(r.Content)
	}
	if results != nil {
		msg.Results = results
		history[at] = msg
	}
}

// carriesViewMedia reports whether a result holds viewMedia output, either
// directly or from a code-mode script that called it.
func carriesViewMedia(r tools.ToolResult) bool {
	if tools.CanonicalName(r.ToolName) == "viewMedia" {
		return true
	}
	for _, c := range r.Calls {
		if tools.CanonicalName(c.Tool) == "viewMedia" {
			return true
		}
	}
	return false
}

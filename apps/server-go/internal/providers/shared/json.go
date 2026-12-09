// Shared JSON/HTTP utilities for providers.
package shared

import (
	"fmt"
	"github.com/MoeForge/moego/json"
	"io"
	"strings"
)

// NumberField extracts a numeric field accepting float/int/json.Number.
func NumberField(m map[string]any, key string) (float64, bool) {
	v, ok := m[key]
	if !ok {
		return 0, false
	}
	switch n := v.(type) {
	case float64:
		return n, true
	case float32:
		return float64(n), true
	case int:
		return float64(n), true
	case int64:
		return float64(n), true
	case json.Number:
		f, err := n.Float64()
		return f, err == nil
	default:
		return 0, false
	}
}

// NumberFieldOr returns the numeric field or a fallback.
func NumberFieldOr(m map[string]any, key string, fallback float64) float64 {
	if v, ok := NumberField(m, key); ok {
		return v
	}
	return fallback
}

// ContentItems normalizes tool result content into a typed item list. It
// accepts the shapes providers pass around ([]map[string]any from tools,
// []any from decoded JSON) and returns nil for scalar content.
func ContentItems(content any) []map[string]any {
	switch v := content.(type) {
	case []map[string]any:
		return v
	case []any:
		items := make([]map[string]any, 0, len(v))
		for _, item := range v {
			if m, ok := item.(map[string]any); ok {
				items = append(items, m)
			}
		}
		return items
	}
	return nil
}

// ToolResultText stringifies tool result content for provider input.
func ToolResultText(content any) string {
	if s, ok := content.(string); ok {
		return s
	}
	raw, err := json.Marshal(RedactImages(content))
	if err != nil {
		return fmt.Sprint(content)
	}
	return string(raw)
}

// imageOmittedNote stands in for an image part a text-only consumer cannot
// take. It names the reason so a model does not read it as a broken tool.
var imageOmittedNote = "[image omitted: this model cannot receive images inside a tool result]"

// RedactImages swaps inline image parts for a short placeholder so base64
// never lands in a text-only tool result.
//
// The single-map case matters: flattening a result part by part and redacting
// only slices let one image part marshal its whole base64 payload into the
// prompt as text.
func RedactImages(content any) any {
	switch v := content.(type) {
	case map[string]any:
		if v["type"] == "image" {
			return map[string]any{"type": "text", "text": imageOmittedNote}
		}
		return v
	case []map[string]any:
		out := make([]map[string]any, len(v))
		for i, item := range v {
			out[i] = item
			if item["type"] == "image" {
				out[i] = map[string]any{"type": "text", "text": imageOmittedNote}
			}
		}
		return out
	case []any:
		out := make([]any, len(v))
		for i, item := range v {
			out[i] = item
			if m, ok := item.(map[string]any); ok && m["type"] == "image" {
				out[i] = map[string]any{"type": "text", "text": imageOmittedNote}
			}
		}
		return out
	}
	return content
}

// HTTPError formats a non-2xx response with a capped body snippet.
func HTTPError(provider string, statusCode int, status string, r io.Reader) error {
	raw, _ := io.ReadAll(io.LimitReader(r, 1<<20))
	return fmt.Errorf("%s request failed (%d %s): %s", provider, statusCode, status, strings.TrimSpace(string(raw)))
}

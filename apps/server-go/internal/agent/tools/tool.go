// Tool framework: struct-tag-driven schemas via invopop/jsonschema, with
// validation for free from the unmarshal step.
package tools

import (
	"context"
	"fmt"
	"github.com/MoeForge/moego/json"
	"sort"
	"strings"

	"github.com/invopop/jsonschema"
)

// ToolTier is the capability class used for permission approval.
type ToolTier string

const (
	TierRead  ToolTier = "read"
	TierWrite ToolTier = "write"
	TierExec  ToolTier = "exec"
)

// ToolCall is the model's request to run a tool.
type ToolCall struct {
	ID        string          `json:"id"`
	Name      string          `json:"name"`
	Arguments json.RawMessage `json:"arguments,omitempty"`
	// ThoughtSignature is Gemini's opaque reasoning-continuity token, echoed
	// back verbatim on replay. Unused by Claude/Codex.
	ThoughtSignature string `json:"thoughtSignature,omitempty"`
}

// VisualArtifact is a client-rendered artifact attached to a tool result. It
// is not part of the provider-facing content: providers keep reading Content,
// while the wire and persisted transcript carry the spec to the clients.
type VisualArtifact struct {
	Version uint32          `json:"version"`
	Spec    json.RawMessage `json:"spec"`
}

// HtmlArtifact is a client-rendered HTML page attached to a tool result.
// Like VisualArtifact it never reaches a model provider; Path points at a
// workspace .html file clients fetch through the sandboxed html route.
type HtmlArtifact struct {
	Path     string `json:"path"`
	Title    string `json:"title"`
	Height   uint32 `json:"height"`
	Snapshot []byte `json:"snapshot,omitempty"`
}

// McpAppArtifact marks a result an MCP App renders: the ui:// view its server
// declared for the tool. Like HtmlArtifact it never reaches a model provider.
type McpAppArtifact struct {
	ServerID    string          `json:"serverId"`
	Tool        string          `json:"tool"`
	ResourceURI string          `json:"resourceUri"`
	Input       json.RawMessage `json:"input,omitempty"`
	Result      json.RawMessage `json:"result,omitempty"`
}

// ToolResult is the outcome sent back to the model.
type ToolResult struct {
	ToolCallID string          `json:"toolCallId"`
	ToolName   string          `json:"toolName,omitempty"`
	Content    any             `json:"content"`
	IsError    bool            `json:"isError,omitempty"`
	Args       json.RawMessage `json:"args,omitempty"`
	Visual     *VisualArtifact `json:"visual,omitempty"`
	Html       *HtmlArtifact   `json:"html,omitempty"`
	McpApp     *McpAppArtifact `json:"mcpApp,omitempty"`
	Calls      []InnerCall     `json:"calls,omitempty"`
	// Data is the typed form of Content for code scripts. It is never sent to
	// a provider, a client or the transcript.
	Data any `json:"-"`
}

// UnwrapJSONString turns a JSON-encoded string back into its text. Scripts
// sometimes return JSON.stringify(text), which would otherwise display the
// quotes and escaped newlines instead of the text itself.
func UnwrapJSONString(text string) string {
	var decoded string
	if err := json.Unmarshal([]byte(text), &decoded); err != nil {
		return text
	}
	return decoded
}

// ToolResultDisplayText flattens serialized tool content for display: nested
// `content` envelopes are unwrapped, strings and `text` entries are joined,
// and anything else is pretty-printed. The serialized bytes are untouched.
func ToolResultDisplayText(content []byte) string {
	var node any
	if err := json.Unmarshal(content, &node); err != nil {
		return string(content)
	}
	for {
		object, ok := node.(map[string]any)
		if !ok {
			break
		}
		inner, ok := object["content"]
		if !ok {
			break
		}
		node = inner
	}
	switch v := node.(type) {
	case string:
		return UnwrapJSONString(v)
	case map[string]any:
		if text, ok := v["text"].(string); ok {
			return UnwrapJSONString(text)
		}
	case []any:
		parts := make([]string, 0, len(v))
		for _, item := range v {
			if text, ok := item.(string); ok {
				parts = append(parts, UnwrapJSONString(text))
				continue
			}
			if object, ok := item.(map[string]any); ok {
				if text, ok := object["text"].(string); ok {
					parts = append(parts, UnwrapJSONString(text))
				}
			}
		}
		return strings.Join(parts, "\n")
	}
	pretty, err := json.MarshalIndent(node, "", "  ")
	if err != nil {
		return fmt.Sprint(node)
	}
	return string(pretty)
}

// InnerCall is one tool call a code script made, ready to display.
type InnerCall struct {
	Tool    string `json:"tool"`
	Summary string `json:"summary"`
	IsError bool   `json:"isError,omitempty"`
}

// ToolError signals a tool failure back to the harness (result carries it
// to the model instead of throwing).
type ToolError struct {
	Msg string
}

func (e *ToolError) Error() string { return e.Msg }

// NewToolError wraps an error message for ToolResult.IsError.
func NewToolError(format string, args ...any) error {
	return &ToolError{Msg: fmt.Sprintf(format, args...)}
}

// Envelope lets a tool signal isError from a *successful* return as
// `{content, isError}` (batchWrite's partial failure reports isError this way
// without throwing — the summary text is still useful even when some writes
// failed).
type Envelope struct {
	Content any
	IsError bool
	// Visual is a client-rendered artifact carried alongside Content. Content
	// remains the only part a provider sees.
	Visual *VisualArtifact
	// Html is a client-rendered HTML page artifact; same provider boundary.
	Html *HtmlArtifact
	// McpApp is an MCP App view to render the result with; same boundary.
	McpApp *McpAppArtifact
	// Calls lists the tool calls a code script made.
	Calls []InnerCall
	// Data is the typed form of Content for code scripts, so they do not have
	// to parse text written for a model.
	Data any
}

// Tool is the agent-callable unit. Schema() is derived from the input
// struct's tags once at construction.
type Tool interface {
	Name() string
	Description() string
	Tier() ToolTier
	Schema() *jsonschema.Schema
	// Execute decodes + validates arguments into the tool's input struct,
	// then runs. Errors of type *ToolError flow to the model as results;
	// anything else aborts the turn.
	Execute(ctx context.Context, arguments json.RawMessage) (any, error)
}

// CallAwareTool is a Tool that also receives the full call (id included).
// The executor prefers ExecuteCall when implemented.
type CallAwareTool interface {
	Tool
	ExecuteCall(ctx context.Context, call ToolCall) (any, error)
}

// MethodDescriptor is implemented by tools that expose sub-methods
// (such as browser, console, or subkernel capabilities) instead of a single schema.
type MethodDescriptor interface {
	Methods() []string
}

type typedTool[I any] struct {
	name        string
	description string
	tier        ToolTier
	schema      *jsonschema.Schema
	run         func(ctx context.Context, input I) (any, error)
}

// NewTool defines a tool from its input struct + run function. The input
// struct's json/jsonschema tags are the single source of truth for the
// provider-facing schema; decoding the model's arguments into I is the
// validation step.
func NewTool[I any](name, description string, tier ToolTier, run func(ctx context.Context, input I) (any, error)) Tool {
	reflector := &jsonschema.Reflector{
		ExpandedStruct: true,
	}
	var zero I
	schema := reflector.Reflect(zero)
	return &typedTool[I]{
		name: name, description: description, tier: tier, schema: schema, run: run,
	}
}

func (t *typedTool[I]) Name() string               { return t.name }
func (t *typedTool[I]) Description() string        { return t.description }
func (t *typedTool[I]) Tier() ToolTier             { return t.tier }
func (t *typedTool[I]) Schema() *jsonschema.Schema { return t.schema }

func (t *typedTool[I]) Execute(ctx context.Context, arguments json.RawMessage) (any, error) {
	var input I
	if len(arguments) > 0 {
		// Name the missing fields explicitly: json.Unmarshal neither enforces
		// the schema's required list nor mentions it, so an omitted field
		// used to surface as a confusing failure deeper in the tool.
		var provided map[string]json.RawMessage
		_ = json.Unmarshal(arguments, &provided)
		if t.schema != nil && t.schema.Properties != nil {
			var unknown []string
			for key := range provided {
				if _, ok := t.schema.Properties.Get(key); !ok {
					unknown = append(unknown, key)
				}
			}
			if len(unknown) > 0 {
				sort.Strings(unknown)
				return nil, NewToolError("Tool %q does not take argument(s) %s; it takes: %s.", t.name, strings.Join(unknown, ", "), schemaPropertyNames(t.schema))
			}
		}
		missing := missingRequired(t.schema, provided)
		if err := json.Unmarshal(arguments, &input); err != nil {
			msg := fmt.Sprintf("Invalid arguments for %s: %v", t.name, err)
			if len(missing) > 0 {
				msg += fmt.Sprintf("\nMissing required fields: %s", strings.Join(missing, ", "))
			}
			return nil, NewToolError("%s", msg)
		}
		if len(missing) > 0 {
			return nil, NewToolError("Missing required fields for %s: %s", t.name, strings.Join(missing, ", "))
		}
	}
	return t.run(ctx, input)
}

// schemaPropertyNames lists a schema's accepted argument names, sorted.
func schemaPropertyNames(schema *jsonschema.Schema) string {
	if schema == nil || schema.Properties == nil {
		return ""
	}
	names := make([]string, 0, schema.Properties.Len())
	for key := range schema.Properties.KeysFromOldest() {
		names = append(names, key)
	}
	sort.Strings(names)
	return strings.Join(names, ", ")
}

// missingRequired lists the schema's required fields absent from the call's
// arguments.
func missingRequired(schema *jsonschema.Schema, provided map[string]json.RawMessage) []string {
	var missing []string
	for _, req := range schema.Required {
		if _, ok := provided[req]; !ok {
			missing = append(missing, req)
		}
	}
	return missing
}

// RawSchemaTool is a Tool whose input schema is arbitrary JSON (e.g. an MCP
// server's inputSchema) rather than one derived from a Go struct.
type RawSchemaTool interface {
	Tool
	RawSchema() map[string]any
}

// SchemaMap renders the schema as the JSON-serializable map providers expect
// ({"type":"object","properties":...,"required":[...]}).
func SchemaMap(t Tool) (map[string]any, error) {
	if raw, ok := t.(RawSchemaTool); ok {
		return raw.RawSchema(), nil
	}
	raw, err := json.Marshal(t.Schema())
	if err != nil {
		return nil, err
	}
	var out map[string]any
	if err := json.Unmarshal(raw, &out); err != nil {
		return nil, err
	}
	return out, nil
}

// MCP client: transports (streamable HTTP / stdio), tool listing and calls
// on top of the official go-sdk.
package mcp

import (
	"bytes"
	"context"
	"fmt"
	"github.com/MoeForge/moego/json"
	"net/http"
	"os"
	"os/exec"
	"strings"

	"github.com/modelcontextprotocol/go-sdk/auth"
	sdk "github.com/modelcontextprotocol/go-sdk/mcp"
)

// RemoteTool is one tool advertised by an MCP server.
type RemoteTool struct {
	Name        string `json:"name"`
	Description string `json:"description"`
	// InputSchema stays raw JSON: decoded, a schema takes about four times the
	// memory, and most are never read.
	InputSchema json.RawMessage `json:"inputSchema"`
	ReadOnly    bool            `json:"readOnly"`
	// UIResourceURI is the ui:// MCP App view the tool's results render in.
	UIResourceURI string `json:"uiResourceUri,omitempty"`
	// Visibility is the tool's _meta.ui.visibility. Nil means the default,
	// both "model" and "app"; an empty list means neither.
	Visibility []string `json:"visibility,omitempty"`
}

// VisibleToModel reports whether the agent may see and call the tool.
func (t RemoteTool) VisibleToModel() bool { return t.visibleTo("model") }

// VisibleToApp reports whether an MCP App view may call the tool.
func (t RemoteTool) VisibleToApp() bool { return t.visibleTo("app") }

func (t RemoteTool) visibleTo(who string) bool {
	if t.Visibility == nil {
		return true
	}
	for _, v := range t.Visibility {
		if v == who {
			return true
		}
	}
	return false
}

// ModelTools drops the tools an MCP server marked app-only.
func ModelTools(remote []RemoteTool) []RemoteTool {
	out := make([]RemoteTool, 0, len(remote))
	for _, t := range remote {
		if t.VisibleToModel() {
			out = append(out, t)
		}
	}
	return out
}

// toolUIMeta reads _meta.ui.resourceUri and _meta.ui.visibility, falling back
// to the deprecated flat _meta["ui/resourceUri"] key some servers still send.
func toolUIMeta(meta map[string]any) (uri string, visibility []string) {
	if ui, ok := meta["ui"].(map[string]any); ok {
		uri, _ = ui["resourceUri"].(string)
		if list, ok := ui["visibility"].([]any); ok {
			visibility = []string{}
			for _, v := range list {
				if s, ok := v.(string); ok {
					visibility = append(visibility, s)
				}
			}
		}
	}
	if uri == "" {
		uri, _ = meta["ui/resourceUri"].(string)
	}
	if !strings.HasPrefix(uri, "ui://") {
		uri = ""
	}
	return uri, visibility
}

// Client is a connected MCP session.
type Client struct {
	session *sdk.ClientSession
}

func newSDKClient(onToolsChanged func()) *sdk.Client {
	// Setting Capabilities replaces the SDK default, so roots is restated.
	caps := &sdk.ClientCapabilities{RootsV2: &sdk.RootCapabilities{ListChanged: true}}
	caps.AddExtension(AppsExtension, map[string]any{"mimeTypes": []string{AppMIMEType}})
	opts := &sdk.ClientOptions{Capabilities: caps}
	if onToolsChanged != nil {
		opts.ToolListChangedHandler = func(context.Context, *sdk.ToolListChangedRequest) { onToolsChanged() }
	}
	return sdk.NewClient(&sdk.Implementation{Name: "console", Version: "1.0.0"}, opts)
}

// staticHeaderTransport adds a fixed Authorization header to every request.
type staticHeaderTransport struct {
	header string
	base   http.RoundTripper
}

func (t staticHeaderTransport) RoundTrip(req *http.Request) (*http.Response, error) {
	req = req.Clone(req.Context())
	req.Header.Set("Authorization", t.header)
	return t.base.RoundTrip(req)
}

// buildTransport turns a server config into an SDK transport. handler is only
// used for oauth2 http servers; creds resolves static credentials.
func buildTransport(cfg ServerConfig, creds *CredentialStore, handler auth.OAuthHandler) (sdk.Transport, error) {
	switch cfg.Transport {
	case TransportStdio:
		cmd := exec.Command(cfg.Command, cfg.Args...)
		cmd.Env = os.Environ()
		for k, v := range cfg.Env {
			cmd.Env = append(cmd.Env, k+"="+v)
		}
		return &processTransport{cmd: cmd}, nil
	case TransportHTTP:
		t := &sdk.StreamableClientTransport{Endpoint: cfg.URL}
		if cfg.Auth != nil {
			switch cfg.Auth.Type {
			case AuthStatic:
				c, ok, err := creds.Get(cfg.Auth.TokenRef)
				if err != nil {
					return nil, err
				}
				if !ok || c.Header == "" {
					return nil, fmt.Errorf("no credential stored for %s; set a token first", cfg.ID)
				}
				t.HTTPClient = &http.Client{Transport: staticHeaderTransport{header: c.Header, base: http.DefaultTransport}}
			case AuthOAuth2:
				t.OAuthHandler = handler
			}
		}
		return t, nil
	}
	return nil, fmt.Errorf("unknown transport %q", cfg.Transport)
}

// ListTools returns every tool the server advertises. first is true for the
// listing made while connecting, before any call can run.
func (c *Client) ListTools(ctx context.Context, first bool) ([]RemoteTool, error) {
	var out []RemoteTool
	for t, err := range c.session.Tools(ctx, nil) {
		if err != nil {
			return nil, err
		}
		rt := RemoteTool{Name: t.Name, Description: t.Description, InputSchema: rawSchema(t.InputSchema)}
		// The SDK may cache this same tool for the session. It reads raw JSON
		// as well, so hand it ours instead of keeping the decoded copy alive.
		// Later listings can race with a call reading the cache.
		if first {
			t.InputSchema = rt.InputSchema
		}
		if t.Annotations != nil {
			rt.ReadOnly = t.Annotations.ReadOnlyHint
		}
		rt.UIResourceURI, rt.Visibility = toolUIMeta(t.Meta)
		out = append(out, rt)
	}
	return out, nil
}

// rawSchema encodes a tool's input schema, defaulting it to an object.
func rawSchema(v any) json.RawMessage {
	if raw, ok := v.(json.RawMessage); ok {
		return raw
	}
	m, _ := v.(map[string]any)
	if m == nil {
		m = map[string]any{}
	}
	if _, ok := m["type"]; !ok {
		m["type"] = "object"
	}
	raw, err := json.Marshal(m)
	if err != nil {
		return json.RawMessage(`{"type":"object"}`)
	}
	return bytes.Clone(raw)
}

func (c *Client) Call(ctx context.Context, name string, args map[string]any) (*sdk.CallToolResult, error) {
	return c.session.CallTool(ctx, &sdk.CallToolParams{Name: name, Arguments: args})
}

func (c *Client) ReadResource(ctx context.Context, uri string) (*sdk.ReadResourceResult, error) {
	return c.session.ReadResource(ctx, &sdk.ReadResourceParams{URI: uri})
}

// Wait blocks until the session ends.
func (c *Client) Wait() error { return c.session.Wait() }

// Close ends the session (and stops a stdio subprocess).
func (c *Client) Close() error { return c.session.Close() }

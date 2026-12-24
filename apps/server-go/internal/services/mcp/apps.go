// MCP Apps (SEP-1865, extension io.modelcontextprotocol/ui): a tool names a
// ui:// HTML view its results render in. This file fetches and caches those
// views, builds the host page that frames them, and proxies the calls a view
// makes back to its own server.
//
// The view is third-party code. It runs in an iframe sandboxed to an opaque
// origin, under a Content-Security-Policy built from the domains its server
// declared, and it never sees an auth token: clients fetch the host page with
// their normal auth and load it as an HTML string.
package mcp

import (
	"context"
	_ "embed"
	"encoding/json"
	"fmt"
	"log/slog"
	"mime"
	"regexp"
	"strings"

	sdk "github.com/modelcontextprotocol/go-sdk/mcp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/htmlrender"
)

const (
	AppsExtension = "io.modelcontextprotocol/ui"
	AppMIMEType   = "text/html;profile=mcp-app"

	maxViewBytes = 2 << 20
	// maxCachedViewBytes caps the views one connection keeps.
	maxCachedViewBytes = 4 << 20
	// maxAppPayloadBytes caps the tool input and result a transcript keeps
	// for a view, since every history page carries them.
	maxAppPayloadBytes = 256 << 10
	maxDeclaredDomains = 32

	defaultViewHeight = 360
	defaultViewMax    = 640
)

//go:embed appshell.html
var appShell string

var appShellHead, appShellTail, _ = strings.Cut(appShell, "{{DATA}}")

// UIResource is a fetched MCP App view.
type UIResource struct {
	// HTML is the document with its policy injected, encoded once as a JSON
	// string so drawing the view again only copies it into the host page.
	HTML json.RawMessage
	CSP  AppCSP
}

// AppCSP is the view's declared _meta.ui.csp, keeping only well-formed origins.
type AppCSP struct {
	ConnectDomains  []string `json:"connectDomains,omitempty"`
	ResourceDomains []string `json:"resourceDomains,omitempty"`
	FrameDomains    []string `json:"frameDomains,omitempty"`
	BaseURIDomains  []string `json:"baseUriDomains,omitempty"`
}

// Policy is the CSP the view runs under: the spec's restrictive default,
// widened only by the declared domains.
func (c AppCSP) Policy() string {
	res := strings.Join(c.ResourceDomains, " ")
	orNone := func(list []string) string {
		if len(list) == 0 {
			return "'none'"
		}
		return strings.Join(list, " ")
	}
	baseURI := "'self'"
	if len(c.BaseURIDomains) > 0 {
		baseURI = strings.Join(c.BaseURIDomains, " ")
	}
	directives := []string{
		"default-src 'none'",
		"script-src 'self' 'unsafe-inline' " + res,
		"style-src 'self' 'unsafe-inline' " + res,
		"img-src 'self' data: " + res,
		"font-src 'self' " + res,
		"media-src 'self' data: " + res,
		"connect-src " + orNone(c.ConnectDomains),
		"frame-src " + orNone(c.FrameDomains),
		"object-src 'none'",
		"base-uri " + baseURI,
		"form-action 'none'",
	}
	for i, d := range directives {
		directives[i] = strings.TrimSpace(d)
	}
	return strings.Join(directives, "; ")
}

// cspSource accepts a scheme://host[:port][/path] origin, with an optional
// leading *. wildcard label. Anything else (keywords, quotes, separators)
// could widen or break the policy, so it is dropped.
var cspSource = regexp.MustCompile(`^(https|wss|http|ws)://(\*\.)?[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*(:[0-9]{1,5})?(/[A-Za-z0-9._~%/-]*)?$`)

func declaredOrigins(v any) []string {
	list, _ := v.([]any)
	var out []string
	for _, item := range list {
		s, _ := item.(string)
		if s == "" || !cspSource.MatchString(s) {
			if s != "" {
				slog.Warn("mcp app: dropped malformed CSP domain", "domain", s)
			}
			continue
		}
		out = append(out, s)
		if len(out) == maxDeclaredDomains {
			break
		}
	}
	return out
}

func isAppMIME(t string) bool {
	mt, params, err := mime.ParseMediaType(t)
	if err != nil || mt != "text/html" {
		return false
	}
	profile := params["profile"]
	return profile == "" || profile == "mcp-app"
}

// parseView picks the view out of a resources/read result.
func parseView(uri string, res *sdk.ReadResourceResult) (*UIResource, error) {
	var c *sdk.ResourceContents
	for _, rc := range res.Contents {
		if rc != nil && rc.URI == uri {
			c = rc
			break
		}
	}
	if c == nil && len(res.Contents) > 0 {
		c = res.Contents[0]
	}
	if c == nil {
		return nil, fmt.Errorf("view %s has no content", uri)
	}
	if !isAppMIME(c.MIMEType) {
		return nil, fmt.Errorf("view %s has type %q, not %s", uri, c.MIMEType, AppMIMEType)
	}
	html := c.Text
	if html == "" {
		html = string(c.Blob)
	}
	if strings.TrimSpace(html) == "" {
		return nil, fmt.Errorf("view %s is empty", uri)
	}
	if len(html) > maxViewBytes {
		return nil, fmt.Errorf("view %s exceeds %d bytes", uri, maxViewBytes)
	}
	view := &UIResource{}
	ui, _ := c.Meta["ui"].(map[string]any)
	if ui == nil {
		ui, _ = res.Meta["ui"].(map[string]any)
	}
	if csp, ok := ui["csp"].(map[string]any); ok {
		view.CSP = AppCSP{
			ConnectDomains:  declaredOrigins(csp["connectDomains"]),
			ResourceDomains: declaredOrigins(csp["resourceDomains"]),
			FrameDomains:    declaredOrigins(csp["frameDomains"]),
			BaseURIDomains:  declaredOrigins(csp["baseUriDomains"]),
		}
	}
	encoded, err := json.Marshal(injectCSP(html, view.CSP.Policy()))
	if err != nil {
		return nil, err
	}
	view.HTML = encoded
	return view, nil
}

var leadingDoctype = regexp.MustCompile(`(?is)^[\s\x{FEFF}]*<!doctype[^>]*>`)

// injectCSP puts the policy first in the document, ahead of anything the
// view wrote, so none of the view's own markup or scripts runs before it.
func injectCSP(html, policy string) string {
	meta := `<meta http-equiv="Content-Security-Policy" content="` + strings.ReplaceAll(policy, `"`, "&quot;") + `">`
	if loc := leadingDoctype.FindStringIndex(html); loc != nil {
		return html[:loc[1]] + meta + html[loc[1]:]
	}
	return "<!DOCTYPE html>" + meta + html
}

// AppArtifact is the marker a tool result carries when its tool has a view.
// A result too large for the transcript keeps only its text and structured
// content; past that the view is skipped and the text result stands alone.
func AppArtifact(serverID string, t RemoteTool, args map[string]any, res *sdk.CallToolResult) *tools.McpAppArtifact {
	if args == nil {
		args = map[string]any{}
	}
	input, err := json.Marshal(args)
	if err != nil {
		return nil
	}
	result, err := json.Marshal(res)
	if err != nil {
		return nil
	}
	if len(input)+len(result) > maxAppPayloadBytes {
		trimmed := &sdk.CallToolResult{Meta: res.Meta, StructuredContent: res.StructuredContent, IsError: res.IsError, Content: []sdk.Content{}}
		for _, c := range res.Content {
			if text, ok := c.(*sdk.TextContent); ok {
				trimmed.Content = append(trimmed.Content, text)
			}
		}
		result, err = json.Marshal(trimmed)
		if err != nil || len(input)+len(result) > maxAppPayloadBytes {
			slog.Warn("mcp app: result too large to keep for its view", "server", serverID, "tool", t.Name)
			return nil
		}
	}
	return &tools.McpAppArtifact{
		ServerID: serverID, Tool: t.Name, ResourceURI: t.UIResourceURI,
		Input: input, Result: result,
	}
}

// AppTool looks up one tool of a connected server by its own name.
func (m *Manager) AppTool(ctx context.Context, id, name string) (RemoteTool, error) {
	if err := m.Ensure(ctx, id); err != nil {
		return RemoteTool{}, err
	}
	if t, ok := m.Tool(id, name); ok {
		return t, nil
	}
	return RemoteTool{}, fmt.Errorf("mcp server %q has no tool %q", id, name)
}

// ReadView fetches a ui:// view one of the server's tools declared, cached
// for the life of the connection.
func (m *Manager) ReadView(ctx context.Context, id, uri string) (*UIResource, error) {
	st, client, release, err := m.useForView(ctx, id)
	if err != nil {
		return nil, err
	}
	defer release()
	m.mu.Lock()
	cached := st.views[uri]
	declared := false
	for _, t := range st.tools {
		if t.UIResourceURI == uri {
			declared = true
			break
		}
	}
	m.mu.Unlock()
	if cached != nil {
		return cached, nil
	}
	if !declared {
		return nil, fmt.Errorf("no tool on %s declares the view %s", id, uri)
	}
	readCtx, cancel := context.WithTimeout(ctx, CallTimeout)
	defer cancel()
	res, err := client.ReadResource(readCtx, uri)
	if err != nil {
		return nil, fmt.Errorf("read view %s: %w", uri, err)
	}
	view, err := parseView(uri, res)
	if err != nil {
		return nil, err
	}
	slog.Info("mcp app view loaded", "server", id, "uri", uri, "bytes", len(view.HTML),
		"connectDomains", view.CSP.ConnectDomains, "resourceDomains", view.CSP.ResourceDomains,
		"frameDomains", view.CSP.FrameDomains, "baseUriDomains", view.CSP.BaseURIDomains)
	m.mu.Lock()
	defer m.mu.Unlock()
	if st.client != client || st.views[uri] != nil {
		return view, nil
	}
	if st.viewBytes+len(view.HTML) > maxCachedViewBytes {
		st.dropViews()
	}
	if st.views == nil {
		st.views = map[string]*UIResource{}
	}
	st.views[uri] = view
	st.viewBytes += len(view.HTML)
	return view, nil
}

// AppViewRequest is the body of POST /api/mcp/apps/view.
type AppViewRequest struct {
	ServerID    string `json:"serverId"`
	Tool        string `json:"tool"`
	ResourceURI string `json:"resourceUri"`
	Theme       string `json:"theme"`
	Platform    string `json:"platform"`
	MaxHeight   int    `json:"maxHeight"`
	Nonce       string `json:"nonce"`
	// ScrollHandoff asks the host page to pass scrolling the view cannot use
	// back to the client, for clients that embed the card in a scrolling list
	// and listen for it (desktop). Older clients leave it off.
	ScrollHandoff bool            `json:"scrollHandoff"`
	ToolInput     json.RawMessage `json:"toolInput"`
	ToolResult    json.RawMessage `json:"toolResult"`
}

var nonceShape = regexp.MustCompile(`^[A-Za-z0-9_-]{16,128}$`)

// hostStyles maps Console's palette onto the MCP Apps standard variables.
var hostStyles = map[string]string{
	"--color-background-primary":   "--background",
	"--color-background-secondary": "--card",
	"--color-background-tertiary":  "--muted",
	"--color-text-primary":         "--foreground",
	"--color-text-secondary":       "--muted-foreground",
	"--color-text-danger":          "--destructive",
	"--color-text-success":         "--success",
	"--color-text-warning":         "--warning",
	"--color-text-info":            "--info",
	"--color-border-primary":       "--border",
	"--color-ring-primary":         "--ring",
	"--font-sans":                  "--font-sans",
	"--font-mono":                  "--font-mono",
	"--border-radius-md":           "--radius",
}

// RenderAppView builds the host page for one tool result's view.
func (m *Manager) RenderAppView(ctx context.Context, body []byte) ([]byte, error) {
	var req AppViewRequest
	if err := json.Unmarshal(body, &req); err != nil {
		return nil, fmt.Errorf("invalid request body: %w", err)
	}
	if req.ServerID == "" || !strings.HasPrefix(req.ResourceURI, "ui://") {
		return nil, fmt.Errorf("serverId and a ui:// resourceUri are required")
	}
	if !nonceShape.MatchString(req.Nonce) {
		return nil, fmt.Errorf("nonce must be 16-128 url-safe characters")
	}
	view, err := m.ReadView(ctx, req.ServerID, req.ResourceURI)
	if err != nil {
		return nil, err
	}
	theme := htmlrender.ThemeFor(req.Theme)
	vars := map[string]string{}
	for key, src := range hostStyles {
		if v, ok := theme.Variables[src]; ok {
			vars[key] = v
		}
	}
	maxHeight := req.MaxHeight
	if maxHeight <= 0 {
		maxHeight = defaultViewMax
	}
	platform := req.Platform
	if platform != "mobile" {
		platform = "desktop"
	}
	toolInfo := map[string]any{"name": req.Tool}
	if t, ok := m.Tool(req.ServerID, req.Tool); ok {
		toolInfo = map[string]any{"name": t.Name, "description": t.Description, "inputSchema": t.InputSchema}
	}
	data := map[string]any{
		"nonce":         req.Nonce,
		"csp":           view.CSP,
		"theme":         theme.Appearance,
		"variables":     vars,
		"platform":      platform,
		"maxHeight":     maxHeight,
		"initialHeight": min(defaultViewHeight, maxHeight),
		"tool":          toolInfo,
		"toolInput":     rawOrNil(req.ToolInput),
		"toolResult":    rawOrNil(req.ToolResult),
		"scrollHandoff": req.ScrollHandoff,
	}
	raw, err := json.Marshal(data)
	if err != nil {
		return nil, err
	}
	// json.Marshal escapes <, >, & and the U+2028 and U+2029 line separators,
	// so nothing in the data can end the script element early.
	const htmlKey = `{"html":`
	page := make([]byte, 0, len(appShell)+len(htmlKey)+len(view.HTML)+len(raw))
	page = append(page, appShellHead...)
	page = append(page, htmlKey...)
	page = append(page, view.HTML...)
	page = append(page, ',')
	page = append(page, raw[1:]...)
	return append(page, appShellTail...), nil
}

func rawOrNil(r json.RawMessage) any {
	if len(r) == 0 || string(r) == "null" || !json.Valid(r) {
		return nil
	}
	return r
}

// AppRPCRequest is the body of POST /api/mcp/apps/rpc: one request a view
// sent to its host, forwarded to the view's own server.
type AppRPCRequest struct {
	ServerID string          `json:"serverId"`
	Method   string          `json:"method"`
	Params   json.RawMessage `json:"params"`
}

// AppRPC runs a view's tools/call or resources/read against its own server.
// A view may only call tools the server marked app-visible, and for now only
// read-tier ones: views act without the agent or the user asking, so a tool
// that writes is refused rather than run unprompted. A tier override in the
// server's settings can mark a tool read-only to allow it.
func (m *Manager) AppRPC(ctx context.Context, body []byte) ([]byte, error) {
	var req AppRPCRequest
	if err := json.Unmarshal(body, &req); err != nil {
		return nil, fmt.Errorf("invalid request body: %w", err)
	}
	if req.ServerID == "" {
		return nil, fmt.Errorf("serverId is required")
	}
	switch req.Method {
	case "tools/call":
		var p struct {
			Name      string         `json:"name"`
			Arguments map[string]any `json:"arguments"`
		}
		if err := json.Unmarshal(req.Params, &p); err != nil || p.Name == "" {
			return nil, fmt.Errorf("tools/call needs a tool name")
		}
		t, err := m.AppTool(ctx, req.ServerID, p.Name)
		if err != nil {
			return nil, err
		}
		if !t.VisibleToApp() {
			return nil, fmt.Errorf("tool %s is not callable from its app", p.Name)
		}
		cfg, ok, err := m.Config.Get(req.ServerID)
		if err != nil {
			return nil, err
		}
		if !ok {
			return nil, fmt.Errorf("mcp server %q not found", req.ServerID)
		}
		if tier := ResolveTier(cfg, t); tier != tools.TierRead {
			slog.Warn("mcp app tool call refused", "server", req.ServerID, "tool", p.Name, "tier", tier)
			return nil, fmt.Errorf("Console only lets apps run read-only tools for now, and %s is a %s tool", p.Name, tier)
		}
		slog.Info("mcp app tool call", "server", req.ServerID, "tool", p.Name)
		ctx, cancel := context.WithTimeout(ctx, CallTimeout)
		defer cancel()
		_, client, release, err := m.useForView(ctx, req.ServerID)
		if err != nil {
			return nil, err
		}
		defer release()
		res, err := client.Call(ctx, p.Name, p.Arguments)
		if err != nil {
			return nil, err
		}
		return json.Marshal(res)
	case "resources/read":
		var p struct {
			URI string `json:"uri"`
		}
		if err := json.Unmarshal(req.Params, &p); err != nil || p.URI == "" {
			return nil, fmt.Errorf("resources/read needs a uri")
		}
		_, client, release, err := m.useForView(ctx, req.ServerID)
		if err != nil {
			return nil, err
		}
		defer release()
		slog.Info("mcp app resource read", "server", req.ServerID, "uri", p.URI)
		ctx, cancel := context.WithTimeout(ctx, CallTimeout)
		defer cancel()
		res, err := client.ReadResource(ctx, p.URI)
		if err != nil {
			return nil, err
		}
		return json.Marshal(res)
	}
	return nil, fmt.Errorf("unsupported method %q", req.Method)
}

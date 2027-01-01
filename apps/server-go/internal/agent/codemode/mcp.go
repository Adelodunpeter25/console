package codemode

import (
	"context"
	"fmt"
	"strings"
	"time"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/mcp"
)

// mcpBridge is the single source of truth for the unified mcp.* namespace:
// discovery, calls and connection lifecycle are read-tier, while config
// writes, auth resets and disconnects change user-level state that outlives
// every session and project, so they demand full-access.
type mcpBridge struct {
	// manager resolves the MCP manager per call, so a manager attached
	// after this bridge (and its cached REPL runtime) was built is picked
	// up instead of a stale nil.
	manager func() *mcp.Manager
	mode    func() permissions.Mode
	// onApp receives the MCP App marker of an mcp.call result whose tool
	// declared a ui:// view, so the run's envelope renders the same app card
	// a direct tool call gets. Nil drops it.
	onApp func(*tools.McpAppArtifact)
	// guest is set for a chat on another server: nobody can sign in for it
	// here, and it must not see a sign-in in progress.
	guest bool
}

// GuestMCP runs an mcp.* method on this server's MCP servers for a chat that
// lives on another one.
func GuestMCP(ctx context.Context, manager func() *mcp.Manager, mode permissions.Mode, method string, args map[string]any) (json.RawMessage, error) {
	b := &mcpBridge{manager: manager, mode: func() permissions.Mode { return mode }, guest: true}
	calls := map[string]func(context.Context, map[string]any) (*jskernel.Result, error){
		"servers": b.servers, "list": b.servers, "tools": b.tools, "call": b.call, "connect": b.connect,
	}
	call, ok := calls[method]
	if !ok {
		return nil, fmt.Errorf("mcp.%s changes that server's own MCP settings or sign-ins, so it cannot be used from another server; the user can do it there", method)
	}
	res, err := aliasArgs(call)(ctx, args)
	if err != nil {
		return nil, err
	}
	return res.StructuredContent, nil
}

// ensure makes an MCP server ready for use.
func (b *mcpBridge) ensure(ctx context.Context, st mcp.ServerStatus) error {
	if b.guest {
		return b.mgr().EnsureSignedIn(ctx, st.ServerConfig)
	}
	return b.mgr().Ensure(ctx, st.ID)
}

func (b *mcpBridge) mgr() *mcp.Manager {
	if b == nil || b.manager == nil {
		return nil
	}
	return b.manager()
}

const (
	mcpPollInterval = 250 * time.Millisecond
	mcpConnectWait  = 15 * time.Second
)

func (b *mcpBridge) methods() []jskernel.Method {
	return []jskernel.Method{
		{Name: "mcp.servers", Call: aliasArgs(b.servers)},
		{Name: "mcp.list", Call: aliasArgs(b.servers)},
		{Name: "mcp.tools", Call: aliasArgs(b.tools)},
		{Name: "mcp.call", Call: aliasArgs(b.call)},
		{Name: "mcp.connect", Call: aliasArgs(b.connect)},
		{Name: "mcp.add", Call: aliasArgs(b.add)},
		{Name: "mcp.update", Call: aliasArgs(b.update)},
		{Name: "mcp.remove", Call: aliasArgs(b.remove)},
		{Name: "mcp.disconnect", Call: aliasArgs(b.disconnect)},
		{Name: "mcp.reset_auth", Call: aliasArgs(b.resetAuth)},
	}
}

// aliasArgs maps the argument names models reach for ("server", "name") onto
// the ones the mcp.* methods take, unless the real name is already present.
func aliasArgs(call func(context.Context, map[string]any) (*jskernel.Result, error)) func(context.Context, map[string]any) (*jskernel.Result, error) {
	return func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
		_, hasTool := args["tool"]
		_, hasID := args["id"]
		out := make(map[string]any, len(args))
		for k, v := range args {
			out[k] = v
		}
		for _, alias := range []string{"server", "serverId", "server_id"} {
			if v, ok := out[alias]; ok && !hasID {
				out["id"] = v
				delete(out, alias)
			}
		}
		for _, alias := range []string{"arguments", "params"} {
			if v, ok := out[alias]; ok {
				if _, has := out["args"]; !has {
					out["args"] = v
					delete(out, alias)
				}
			}
		}
		if v, ok := out["input"]; ok && out["tool"] != nil || ok && out["name"] != nil {
			if _, has := out["args"]; !has {
				out["args"] = v
				delete(out, "input")
			}
		}
		if v, ok := out["name"]; ok {
			if _, isCall := out["args"]; (isCall || hasID || out["id"] != nil) && !hasTool {
				out["tool"] = v
				delete(out, "name")
			}
		}
		return call(ctx, out)
	}
}

func (b *mcpBridge) guard() error {
	if b.mgr() == nil {
		return fmt.Errorf("MCP service is unavailable; configured MCP servers can still be loaded with tools.loadTools({group: \"mcp:<id>\"}) — the loadTools tool description lists the available groups")
	}
	return nil
}

func (b *mcpBridge) config() (*mcp.ConfigStore, error) {
	if err := b.guard(); err != nil {
		return nil, err
	}
	mgr := b.mgr()
	if mgr.Config == nil {
		return nil, fmt.Errorf("MCP config store is unavailable; edit MCP servers in Settings → MCP")
	}
	return mgr.Config, nil
}

// requireFullAccess fails closed: an unknown or absent approval mode is
// treated as plan-mode, matching permissions.Normalize.
func (b *mcpBridge) requireFullAccess(action string) error {
	mode := permissions.PlanMode
	if b.mode != nil {
		mode = permissions.Normalize(string(b.mode()))
	}
	if mode != permissions.FullAccess {
		return fmt.Errorf("mcp.%s changes user-level MCP server config that affects every session and project, so it needs this run to be at full-access; ask the user to switch the approval mode or to edit the server in Settings → MCP", action)
	}
	return nil
}

func (b *mcpBridge) status(id string) (mcp.ServerStatus, error) {
	if err := b.guard(); err != nil {
		return mcp.ServerStatus{}, err
	}
	st, ok, err := b.mgr().StatusOf(id)
	if err != nil {
		return mcp.ServerStatus{}, err
	}
	if !ok {
		return mcp.ServerStatus{}, fmt.Errorf("MCP server %q not found; see mcp.servers()", id)
	}
	return st, nil
}

func (b *mcpBridge) servers(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	if err := b.guard(); err != nil {
		return nil, err
	}
	if err := jskernel.OnlyArgs(args); err != nil {
		return nil, err
	}
	statuses, err := b.mgr().Status()
	if err != nil {
		return nil, err
	}
	out := make([]map[string]any, 0, len(statuses))
	for _, st := range statuses {
		row := map[string]any{
			"id": st.ID, "label": st.Label, "status": st.Status,
			"error": st.Error, "toolCount": len(st.Tools),
		}
		if st.Status == mcp.StatusNeedsAuth && st.AuthURL != "" && !b.guest {
			row["authUrl"] = st.AuthURL
		}
		out = append(out, row)
	}
	return marshalResult(out)
}

func (b *mcpBridge) tools(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	if err := b.guard(); err != nil {
		return nil, err
	}
	if err := jskernel.OnlyArgs(args, "id"); err != nil {
		return nil, err
	}
	id, err := stringArg(args, "id")
	if err != nil {
		return nil, err
	}
	st, err := b.status(id)
	if err != nil {
		return nil, err
	}
	mgr := b.mgr()
	if err := b.ensure(ctx, st); err != nil {
		return nil, err
	}
	remote := mcp.ModelTools(mgr.Tools(id))
	items := make([]map[string]any, 0, len(remote))
	for _, t := range remote {
		item := map[string]any{
			"name": t.Name, "description": t.Description, "inputSchema": t.InputSchema,
		}
		// The MCP Apps fields distilled from the tool's _meta.ui: without
		// them a caller can't tell whether a server declared a view at all.
		if t.UIResourceURI != "" {
			item["uiResourceUri"] = t.UIResourceURI
		}
		if t.Visibility != nil {
			item["visibility"] = t.Visibility
		}
		items = append(items, item)
	}
	return marshalResult(map[string]any{"id": id, "status": mcp.StatusConnected, "tools": items})
}

func (b *mcpBridge) call(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	if err := b.guard(); err != nil {
		return nil, err
	}
	if err := jskernel.OnlyArgs(args, "id", "tool", "args"); err != nil {
		return nil, err
	}
	id, err := stringArg(args, "id")
	if err != nil {
		return nil, err
	}
	name, err := stringArg(args, "tool")
	if err != nil {
		return nil, err
	}
	callArgs, _ := args["args"].(map[string]any)
	if callArgs == nil {
		if _, present := args["args"]; present {
			return nil, fmt.Errorf("args must be an object")
		}
		callArgs = map[string]any{}
	}
	st, err := b.status(id)
	if err != nil {
		return nil, err
	}
	cfg := st.ServerConfig
	mgr := b.mgr()
	if err := b.ensure(ctx, st); err != nil {
		return nil, err
	}
	remote, _ := mgr.Tool(id, name)
	if !remote.VisibleToModel() {
		return nil, fmt.Errorf("tool %s is only callable from its MCP App view", name)
	}
	tier := mcp.ResolveTier(cfg, remote)
	mode := permissions.PlanMode
	if b.mode != nil {
		mode = b.mode()
	}
	if permissions.Resolve(mode, tier) == permissions.Deny {
		return nil, fmt.Errorf("tool %s is denied in %s; switch to full access to run it", name, mode)
	}
	ctx, cancel := context.WithTimeout(ctx, mcp.CallTimeout)
	defer cancel()
	res, err := mgr.Call(ctx, id, name, callArgs)
	if err != nil {
		return nil, err
	}
	if remote.UIResourceURI != "" && b.onApp != nil {
		if app := mcp.AppArtifact(id, remote, callArgs, res); app != nil {
			b.onApp(app)
		}
	}
	text := mcp.ResultText(res)
	out := map[string]any{"id": id, "tool": name, "content": text, "is_error": res.IsError}
	if t := strings.TrimSpace(text); strings.HasPrefix(t, "{") || strings.HasPrefix(t, "[") {
		if raw := json.RawMessage(t); json.Valid(raw) {
			out["data"] = raw
		}
	}
	return marshalResult(out)
}

// connect waits briefly for the attempt to settle instead of returning as
// soon as it starts. An OAuth server needs sign-in in the user's browser, so
// it reports the URL rather than waiting out the whole login.
func (b *mcpBridge) connect(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	if err := b.guard(); err != nil {
		return nil, err
	}
	if err := jskernel.OnlyArgs(args, "id"); err != nil {
		return nil, err
	}
	id, err := stringArg(args, "id")
	if err != nil {
		return nil, err
	}
	if b.guest {
		st, err := b.status(id)
		if err != nil {
			return nil, err
		}
		if err := b.ensure(ctx, st); err != nil {
			return nil, err
		}
		return marshalResult(map[string]any{"id": id, "connected": true, "toolCount": len(b.mgr().Tools(id))})
	}
	if err := b.mgr().Connect(id); err != nil {
		return nil, err
	}
	deadline := time.Now().Add(mcpConnectWait)
	for {
		st, err := b.status(id)
		if err != nil {
			return nil, err
		}
		switch st.Status {
		case mcp.StatusConnected:
			return marshalResult(map[string]any{"id": id, "connected": true, "toolCount": len(st.Tools)})
		case mcp.StatusNeedsAuth:
			return marshalResult(map[string]any{
				"id": id, "needs_auth": true, "authUrl": st.AuthURL,
				"note": "sign-in is waiting on the user: ask them to finish it (or open the authUrl); call mcp.connect again once they have",
			})
		case mcp.StatusError:
			return nil, fmt.Errorf("MCP server %q failed to connect: %s", id, st.Error)
		}
		if time.Now().After(deadline) {
			return marshalResult(map[string]any{
				"id": id, "connected": false, "status": st.Status,
				"note": "still " + st.Status + "; check mcp.servers() for progress",
			})
		}
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(mcpPollInterval):
		}
	}
}

var mcpConfigArgs = []string{"id", "transport", "label", "url", "command", "args", "env", "auth", "tier_overrides", "enabled", "keep_alive"}

func (b *mcpBridge) add(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	store, err := b.config()
	if err != nil {
		return nil, err
	}
	if err := jskernel.OnlyArgs(args, mcpConfigArgs...); err != nil {
		return nil, err
	}
	if err := b.requireFullAccess("add"); err != nil {
		return nil, err
	}
	cfg, err := mcp.ConfigFromArgs(args, nil)
	if err != nil {
		return nil, err
	}
	if _, exists, err := store.Get(cfg.ID); err != nil {
		return nil, err
	} else if exists {
		return nil, fmt.Errorf("MCP server %q already exists; use mcp.update or mcp.remove", cfg.ID)
	}
	saved, err := store.Save(*cfg)
	if err != nil {
		return nil, err
	}
	return marshalResult(saved)
}

func (b *mcpBridge) update(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	store, err := b.config()
	if err != nil {
		return nil, err
	}
	// transport is fixed once a server is registered: ConfigFromArgs keeps
	// the stored value on update, so it is not an accepted argument here.
	if err := jskernel.OnlyArgs(args, "id", "label", "url", "command", "args", "env", "auth", "tier_overrides", "enabled", "keep_alive"); err != nil {
		return nil, err
	}
	if err := b.requireFullAccess("update"); err != nil {
		return nil, err
	}
	id, err := stringArg(args, "id")
	if err != nil {
		return nil, err
	}
	prev, exists, err := store.Get(id)
	if err != nil {
		return nil, err
	}
	if !exists {
		return nil, fmt.Errorf("MCP server %q not found; see mcp.servers()", id)
	}
	cfg, err := mcp.ConfigFromArgs(args, &prev)
	if err != nil {
		return nil, err
	}
	saved, err := b.mgr().Update(prev, *cfg)
	if err != nil {
		return nil, err
	}
	return marshalResult(saved)
}

func (b *mcpBridge) remove(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	store, err := b.config()
	if err != nil {
		return nil, err
	}
	if err := jskernel.OnlyArgs(args, "id"); err != nil {
		return nil, err
	}
	if err := b.requireFullAccess("remove"); err != nil {
		return nil, err
	}
	id, err := stringArg(args, "id")
	if err != nil {
		return nil, err
	}
	if _, exists, err := store.Get(id); err != nil {
		return nil, err
	} else if !exists {
		return nil, fmt.Errorf("MCP server %q not found; see mcp.servers()", id)
	}
	b.mgr().Disconnect(id)
	deleted, err := store.Delete(id)
	if err != nil {
		return nil, err
	}
	if !deleted {
		return nil, fmt.Errorf("MCP server %q not found", id)
	}
	return marshalResult(map[string]any{"removed": true})
}

func (b *mcpBridge) disconnect(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	if err := b.guard(); err != nil {
		return nil, err
	}
	if err := jskernel.OnlyArgs(args, "id"); err != nil {
		return nil, err
	}
	if err := b.requireFullAccess("disconnect"); err != nil {
		return nil, err
	}
	id, err := stringArg(args, "id")
	if err != nil {
		return nil, err
	}
	if _, err := b.status(id); err != nil {
		return nil, err
	}
	b.mgr().Disconnect(id)
	return marshalResult(map[string]any{"disconnected": true})
}

func (b *mcpBridge) resetAuth(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	if err := b.guard(); err != nil {
		return nil, err
	}
	if err := jskernel.OnlyArgs(args, "id"); err != nil {
		return nil, err
	}
	if err := b.requireFullAccess("reset_auth"); err != nil {
		return nil, err
	}
	id, err := stringArg(args, "id")
	if err != nil {
		return nil, err
	}
	if err := b.mgr().ResetAuth(id); err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"reset": true})
}

func stringArg(args map[string]any, key string) (string, error) {
	value, ok := args[key].(string)
	if !ok || value == "" {
		return "", fmt.Errorf("%s is required and must be a non-empty string", key)
	}
	return value, nil
}

func marshalResult(value any) (*jskernel.Result, error) {
	raw, err := json.Marshal(value)
	if err != nil {
		return nil, err
	}
	return &jskernel.Result{StructuredContent: raw}, nil
}

package codemode

import (
	"context"
	"errors"
	"fmt"
	"strings"

	"github.com/MoeForge/moego/json"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
)

// remoteToolsScript tells the bootstrap script that there are other servers and
// which tools run on them.
func remoteToolsScript() string {
	known := map[string]bool{}
	for _, name := range remote.Tools {
		known[name] = true
	}
	raw, _ := json.Marshal(known)
	return "globalThis.__remoteTools = " + string(raw) + ";"
}

func serversOf(caller Caller) tools.ServerCalls {
	if c, ok := caller.(serverCaller); ok {
		return c.Servers()
	}
	return nil
}

// callPlace is where one call runs. server is "" for this server.
type callPlace struct {
	server, name string
	// switched is set when console.server.use chose it, not the call.
	switched bool
}

// placeCall decides where a call runs: where the script says, or else on the
// server the chat has switched to.
func placeCall(servers tools.ServerCalls, asked, tool, method string) (callPlace, error) {
	if asked == tools.LocalServer || !remote.Runs(tool, method) {
		return callPlace{}, nil
	}
	if servers == nil {
		if asked == "" {
			return callPlace{}, nil
		}
		return callPlace{}, errors.New("other servers are not available here")
	}
	if asked != "" {
		return callPlace{server: asked, name: servers.Name(asked)}, nil
	}
	id, name := servers.Current()
	return callPlace{server: id, name: name, switched: id != ""}, nil
}

// sessionPlace refuses a new session that may be meant for the server the script
// works on: sessions follow no block and no switch.
func sessionPlace(servers tools.ServerCalls, asked, tool, method string, args any) error {
	if tool != "console" || servers == nil || method != "session.create" && method != "sessions.create" {
		return nil
	}
	if in, _ := args.(map[string]any); in["server"] != nil {
		return nil
	}
	name := ""
	if asked != "" && asked != tools.LocalServer {
		name = servers.Name(asked)
	} else if asked == "" {
		_, name = servers.Current()
	}
	if name == "" {
		return nil
	}
	return fmt.Errorf("say where the new session goes: console.%s({server: %q, prompt}) starts it on %s, {server: \"local\"} on this chat's own server. It does not follow a server block or console.server.use", method, name, name)
}

// explain says where a call failed, and why it went there if the script did
// not ask for it.
func (p callPlace) explain(msg string) string {
	if p.server == "" {
		return msg
	}
	if !strings.HasPrefix(msg, p.name+": ") {
		msg = p.name + ": " + msg
	}
	if p.switched {
		msg += fmt.Sprintf("\n[This ran on %s, not here, because console.server.use(%q) is on. server(\"local\") runs one thing here, console.server.use(\"local\") switches back.]", p.name, p.name)
	}
	return msg
}

func switchServer(ctx context.Context, servers tools.ServerCalls, tool string, input map[string]any) (*jskernel.Result, *CallTrace, error) {
	if servers == nil {
		return nil, nil, errors.New("other servers are not available here")
	}
	var out any
	if tool == "serverList" {
		list, err := servers.List(ctx)
		if err != nil {
			return nil, nil, err
		}
		out = list
	} else if tool == "serverUse" {
		name, _ := input["server"].(string)
		note, err := servers.Use(ctx, name)
		if err != nil {
			return nil, nil, err
		}
		out = note
	} else if id, name := servers.Current(); id != "" {
		out = map[string]any{"server": name, "id": id}
	} else {
		out = map[string]any{"server": tools.LocalServer}
	}
	raw, err := json.Marshal(out)
	return &jskernel.Result{StructuredContent: raw}, nil, err
}

// serverNote says where calls go after a reset, which does not undo a switch.
func (r *Runtime) serverNote() string {
	r.mu.Lock()
	servers := serversOf(r.caller)
	r.mu.Unlock()
	if servers == nil {
		return ""
	}
	if id, name := servers.Current(); id != "" {
		if !remote.Enabled() {
			// The new REPL has nothing to switch back with.
			if _, err := servers.Use(context.Background(), tools.LocalServer); err != nil {
				return " " + err.Error()
			}
			return " Working on other servers is turned off, so calls run on this chat's own server now, not on " + name + "."
		}
		return fmt.Sprintf(" console.server.use(%q) is still on, so calls still run on %s.", name, name)
	}
	return ""
}

// mcpAnywhere lets an mcp.* method run on another server.
func (r *Runtime) mcpAnywhere(m jskernel.Method) func(context.Context, map[string]any) (*jskernel.Result, error) {
	return func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
		asked, _ := args["__server"].(string)
		delete(args, "__server")
		r.mu.Lock()
		servers := serversOf(r.caller)
		r.mu.Unlock()
		on, err := placeCall(servers, asked, "mcp", "")
		if err != nil {
			return nil, err
		}
		if on.server == "" {
			return m.Call(ctx, args)
		}
		method := strings.TrimPrefix(m.Name, "mcp.")
		call := map[string]any{"tool": "mcp", "method": method, "args": args, "input": map[string]any{"method": method, "args": args}}
		if !on.switched {
			call["server"] = asked
		}
		return r.dispatchCall(ctx, call)
	}
}

// portInput turns a console.port method into what serverPort takes.
func portInput(method string, args any) (map[string]any, error) {
	_, action, _ := strings.Cut(method, ".")
	in := map[string]any{"action": action}
	given, ok := args.(map[string]any)
	if ok {
		in["port"] = given["port"]
	} else if args != nil || action != "list" {
		return nil, fmt.Errorf("console.%s takes a single object argument, such as {port: 3000}", method)
	}
	return in, nil
}

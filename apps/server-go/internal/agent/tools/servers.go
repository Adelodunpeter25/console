package tools

import "context"

// ServerCalls runs one agent's calls on the account's other servers, and keeps
// the server it chose to work on.
type ServerCalls interface {
	// Run runs a call on server, given by name or id.
	Run(ctx context.Context, server string, call ToolCall) ToolResult
	// Current is the server that calls go to when none is named, by id and
	// name. Both are "" for this one.
	Current() (id, name string)
	// Use makes server the current one, or this one again for "local". It says
	// what that means and changes nothing when it fails.
	Use(ctx context.Context, server string) (string, error)
	// List describes the servers there are.
	List(ctx context.Context) (any, error)
	// JobServer is the server a background command runs on, or "", and
	// JobsElsewhere names all that do not run here.
	JobServer(jobID string) string
	JobsElsewhere() string
	// Name is what to call server, given by name or id.
	Name(server string) string
}

// LocalServer is how a script names the server its chat is on.
const LocalServer = "local"

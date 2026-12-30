package console

import (
	"context"
	"errors"
	"fmt"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
)

// ServersFunc describes the account's other servers; cwd names the project to
// look for on each.
type ServersFunc func(ctx context.Context, cwd string) ([]remote.ServerInfo, error)

// ServerSwitch points a session's calls at another server. Pick makes sure that
// the server answers.
type ServerSwitch struct {
	Pick func(ctx context.Context, name string) (remote.Choice, error)
	Use  func(sessionID string, to remote.Choice) error
}

// serverFor finds the server a new session is to work on; the zero Choice is
// this one.
func (r *Runtime) serverFor(ctx context.Context, name string) (remote.Choice, error) {
	if name == "" || strings.EqualFold(name, "local") {
		return remote.Choice{}, nil
	}
	if !remote.Enabled() || r.serverSwitch.Pick == nil {
		return remote.Choice{}, errors.New("no session was started: working on other servers (Multi-server) is turned off here, so leave server out or ask the user to turn it on")
	}
	to, err := r.serverSwitch.Pick(ctx, name)
	if err != nil {
		return to, fmt.Errorf("no session was started: %w", err)
	}
	return to, nil
}

func (r *Runtime) serversList(ctx context.Context, _ map[string]any) (*jskernel.Result, error) {
	if r.servers == nil {
		return nil, errors.New("other servers are not available here")
	}
	list, err := r.servers(ctx, r.cwd)
	if err != nil {
		return nil, err
	}
	return marshalResult(list)
}

// serverInCode answers a call from inside the console kernel, which cannot
// change where the script around it runs.
func (r *Runtime) serverInCode(context.Context, map[string]any) (*jskernel.Result, error) {
	return nil, errors.New("call console.server.use(\"name\") and console.server.current() directly in code, not in a string passed to console(...)")
}

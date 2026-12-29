package console

import (
	"context"
	"errors"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
)

// ServersFunc describes the account's other servers; cwd names the project to
// look for on each.
type ServersFunc func(ctx context.Context, cwd string) ([]remote.ServerInfo, error)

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

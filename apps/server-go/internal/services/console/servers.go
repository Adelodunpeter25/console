package console

import (
	"context"
	"errors"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
)

// ServersFunc describes the account's other servers; cwd names the project to
// look for on each.
type ServersFunc func(ctx context.Context, cwd string) []remote.ServerInfo

func (r *Runtime) serversList(ctx context.Context, _ map[string]any) (*jskernel.Result, error) {
	if r.servers == nil {
		return nil, errors.New("other servers are not available here")
	}
	return marshalResult(r.servers(ctx, r.cwd))
}

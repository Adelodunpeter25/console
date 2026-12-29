package github

import (
	"context"
	"errors"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	pullrequest "github.com/Adelodunpeter25/console/apps/server-go/internal/services/pull_request"
)

type Runtime struct {
	kernel    *jskernel.Runtime
	pulls     *pullrequest.Service
	projectID string
	sessionID string
	ceiling   string
	// guest marks a chat that lives on another server. guestRepo is the
	// owner/name its project comes from, if that is on GitHub.
	guest     bool
	guestRepo string
}

func NewRuntime(pulls *pullrequest.Service, projectID, sessionID string) (*Runtime, error) {
	r := &Runtime{pulls: pulls, projectID: projectID, sessionID: sessionID}
	kernel, err := jskernel.New(jskernel.Options{
		Root:             "github",
		PlainResults:     true,
		InterruptMessage: "github stopped (timed out or cancelled); a call already in flight may have taken effect. Check fresh pull-request state before retrying.",
	}, kernelMethods(r))
	if err != nil {
		return nil, err
	}
	r.kernel = kernel
	return r, nil
}

func (r *Runtime) SetCeiling(mode string) { r.ceiling = mode }

func (r *Runtime) Eval(ctx context.Context, code string, timeout time.Duration) (any, error) {
	out, err := r.kernel.Eval(ctx, code, timeout)
	if err != nil {
		var kernelErr *jskernel.Error
		if errors.As(err, &kernelErr) {
			return nil, tools.NewToolError("%s", kernelErr.Report())
		}
		return nil, err
	}
	return out, nil
}

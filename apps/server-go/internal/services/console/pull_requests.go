// The console.pr.* methods are deprecated aliases for github.pr.*. They keep
// old scripts working while the github kernel owns the implementation. Calls
// still inherit the console tool's authority, and the github kernel applies
// its own per-method full-access checks.
package console

import (
	"context"
	"fmt"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	pullrequest "github.com/Adelodunpeter25/console/apps/server-go/internal/services/pull_request"
)

// SetPullRequests attaches the pull-request service the pr.* aliases serve.
func (r *Runtime) SetPullRequests(pulls *pullrequest.Service) {
	r.pulls = pulls
	runtime, err := github.NewRuntime(pulls, r.projectID)
	if err == nil {
		r.githubRuntime = runtime
	}
}

func (r *Runtime) prRuntime() (*github.Runtime, error) {
	if r.githubRuntime == nil {
		return nil, fmt.Errorf("pull-request service is unavailable")
	}
	return r.githubRuntime, nil
}

func (r *Runtime) prList(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrList(ctx, args)
}

func (r *Runtime) prRead(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrRead(ctx, args)
}

func (r *Runtime) prComments(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrComments(ctx, args)
}

func (r *Runtime) prThreads(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrThreads(ctx, args)
}

func (r *Runtime) prCreate(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrCreate(ctx, args)
}

func (r *Runtime) prUpdate(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrUpdate(ctx, args)
}

func (r *Runtime) prComment(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrComment(ctx, args)
}

func (r *Runtime) prMerge(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrMerge(ctx, args)
}

func (r *Runtime) prClose(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrClose(ctx, args)
}

func (r *Runtime) prReopen(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrReopen(ctx, args)
}

func (r *Runtime) prReady(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	runtime, err := r.prRuntime()
	if err != nil {
		return nil, err
	}
	return runtime.PrReady(ctx, args)
}

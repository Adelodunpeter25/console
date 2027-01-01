package github

import (
	"context"
	"errors"
	"fmt"
	"strconv"
	"strings"

	"github.com/MoeForge/moego/json"
	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	pullrequest "github.com/Adelodunpeter25/console/apps/server-go/internal/services/pull_request"
)

func (r *Runtime) SetPullRequests(pulls *pullrequest.Service) {
	r.pulls = pulls
}

func (r *Runtime) prService() (*pullrequest.Service, error) {
	if r.pulls == nil {
		return nil, fmt.Errorf("pull-request service is unavailable")
	}
	return r.pulls, nil
}

func (r *Runtime) prRepo(args map[string]any) (string, string, error) {
	owner, _ := args["owner"].(string)
	repo, _ := args["repo"].(string)
	if owner != "" && repo != "" {
		return owner, repo, nil
	}
	if owner, repo, ok := strings.Cut(r.guestRepo, "/"); ok {
		return owner, repo, nil
	}
	if r.projectID == "" {
		return "", "", fmt.Errorf("owner and repo are required (or run inside a project, so they resolve from its origin remote)")
	}
	pulls, err := r.prService()
	if err != nil {
		return "", "", err
	}
	return pulls.ResolveRepo(r.projectID)
}

func prNumberArg(args map[string]any) (uint32, error) {
	var value float64
	switch n := args["number"].(type) {
	case float64:
		value = n
	case int:
		value = float64(n)
	case int32:
		value = float64(n)
	case int64:
		value = float64(n)
	default:
		return 0, fmt.Errorf("number must be a whole pull-request number")
	}
	if value != float64(uint32(value)) || uint32(value) == 0 {
		return 0, fmt.Errorf("number must be a whole pull-request number")
	}
	return uint32(value), nil
}

func marshalResult(value any) (*jskernel.Result, error) {
	data, err := json.Marshal(value)
	if err != nil {
		return nil, err
	}
	return &jskernel.Result{StructuredContent: data}, nil
}

func marshalProtoResult(msg proto.Message) (*jskernel.Result, error) {
	raw, err := protojson.Marshal(msg)
	if err != nil {
		return nil, err
	}
	return marshalResult(json.RawMessage(raw))
}

func marshalWithWarning(msg proto.Message, warning string) (*jskernel.Result, error) {
	raw, err := protojson.Marshal(msg)
	if err != nil {
		return nil, err
	}
	var out map[string]any
	if err := json.Unmarshal(raw, &out); err != nil {
		return nil, err
	}
	out["warning"] = warning
	return marshalResult(out)
}

func (r *Runtime) PrList(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	scope, _ := args["scope"].(string)
	if scope == "" {
		scope = "mine"
	}
	state, _ := args["state"].(string)
	if state == "" {
		state = "open"
	}
	draft := ""
	if value, ok := args["draft"].(bool); ok {
		draft = strconv.FormatBool(value)
	}
	projectID, _ := args["project_id"].(string)
	if scope == "repo" && projectID == "" {
		projectID = r.projectID
	}
	head, _ := args["head"].(string)
	base, _ := args["base"].(string)
	author, _ := args["author"].(string)
	cursor, _ := args["cursor"].(string)
	var list *consolev1.PullRequestListResponse
	if owner, repo, ok := strings.Cut(r.guestRepo, "/"); ok && scope == "repo" && projectID == "" {
		list, err = pulls.ListRepo(ctx, owner, repo, state, draft, head, base, author, cursor)
	} else {
		list, err = pulls.List(ctx, scope, state, projectID, draft, head, base, author, cursor)
	}
	if err != nil {
		return nil, err
	}
	return marshalProtoResult(list)
}

func (r *Runtime) PrRead(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, err := r.prRepo(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	detail, err := pulls.Detail(ctx, owner, repo, number)
	if err != nil {
		return nil, err
	}
	return marshalProtoResult(detail)
}

func (r *Runtime) PrComments(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, err := r.prRepo(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	before, _ := args["before"].(string)
	page, err := pulls.Comments(ctx, owner, repo, number, before)
	if err != nil {
		return nil, err
	}
	return marshalProtoResult(page)
}

func (r *Runtime) PrThreads(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, err := r.prRepo(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	path, _ := args["path"].(string)
	threads, err := pulls.Threads(ctx, owner, repo, number, path)
	if err != nil {
		return nil, err
	}
	return marshalProtoResult(threads)
}

func (r *Runtime) PrCreate(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	req := &consolev1.CreatePullRequestRequest{}
	if r.sessionID != "" {
		sessionID := r.sessionID
		req.SessionId = &sessionID
	}
	req.Owner, req.Repo, err = r.prRepo(args)
	if err != nil {
		return nil, err
	}
	if value, ok := args["project_id"].(string); ok {
		req.ProjectId = value
	}
	req.Title, _ = args["title"].(string)
	req.Body, _ = args["body"].(string)
	req.Head, _ = args["head"].(string)
	req.Base, _ = args["base"].(string)
	if value, ok := args["draft"].(bool); ok {
		req.Draft = &value
	}
	// An unset draft is read as true by the service: an agent-created PR
	// stays a draft until a human marks it ready.
	resp, err := pulls.Create(ctx, req)
	if err != nil {
		return nil, err
	}
	// Return the fresh detail so the agent can confirm head, base, state and
	// draft status in the same call instead of following up with pr.read.
	detail, err := pulls.Detail(ctx, req.Owner, req.Repo, resp.Number)
	if err != nil {
		return marshalResult(map[string]any{
			"repo_owner": req.Owner, "repo_name": req.Repo, "number": resp.Number, "url": resp.Url,
			"warning": "The pull request was created, so do not create it again. Reading it back failed: " + err.Error(),
		})
	}
	return marshalProtoResult(detail)
}

func (r *Runtime) PrUpdate(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	req := &consolev1.UpdatePullRequestRequest{}
	req.Owner, req.Repo, err = r.prRepo(args)
	if err != nil {
		return nil, err
	}
	if req.Number, err = prNumberArg(args); err != nil {
		return nil, err
	}
	if value, ok := args["title"].(string); ok {
		req.Title = &value
	}
	if value, ok := args["body"].(string); ok {
		req.Body = &value
	}
	if value, ok := args["base"].(string); ok {
		req.Base = &value
	}
	if value, ok := args["state"].(string); ok {
		req.State = value
	}
	resp, err := pulls.Update(ctx, req)
	if err != nil {
		return nil, err
	}
	return marshalProtoResult(resp)
}

func (r *Runtime) PrComment(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	req := &consolev1.CreateCommentRequest{}
	req.Owner, req.Repo, err = r.prRepo(args)
	if err != nil {
		return nil, err
	}
	if req.Number, err = prNumberArg(args); err != nil {
		return nil, err
	}
	req.Body, _ = args["body"].(string)
	resp, err := pulls.Comment(ctx, req)
	if err != nil {
		return nil, err
	}
	return marshalProtoResult(resp)
}

func (r *Runtime) PrReplyThread(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, err := r.prRepo(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	threadID, _ := args["thread_id"].(string)
	body, _ := args["body"].(string)
	resolve, _ := args["resolve"].(bool)
	thread, err := pulls.ReplyToThread(ctx, owner, repo, number, threadID, body)
	if err != nil {
		return nil, err
	}
	if resolve && thread.GetId() != "" {
		resolved, err := pulls.ResolveThread(ctx, owner, repo, number, threadID, true)
		if err != nil {
			return marshalWithWarning(thread, "The reply was posted, so do not post it again. Resolving the thread failed: "+err.Error())
		}
		thread = resolved
	}
	return marshalProtoResult(thread)
}

func (r *Runtime) PrResolveThread(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, err := r.prRepo(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	threadID, _ := args["thread_id"].(string)
	resolved, _ := args["resolved"].(bool)
	thread, err := pulls.ResolveThread(ctx, owner, repo, number, threadID, resolved)
	if err != nil {
		return nil, err
	}
	return marshalProtoResult(thread)
}

func (r *Runtime) PrMerge(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	req := &consolev1.MergePullRequestRequest{}
	req.Owner, req.Repo, err = r.prRepo(args)
	if err != nil {
		return nil, err
	}
	if req.Number, err = prNumberArg(args); err != nil {
		return nil, err
	}
	req.Method, _ = args["method"].(string)
	req.DeleteBranch, _ = args["delete_branch"].(bool)
	if req.ExpectedHead, _ = args["expected_head"].(string); req.ExpectedHead == "" {
		detail, err := pulls.Detail(ctx, req.Owner, req.Repo, req.Number)
		if err != nil {
			return nil, err
		}
		// The fresh read pins the merge to the head GitHub reports now,
		// instead of trusting a SHA the caller copied earlier.
		req.ExpectedHead = detail.HeadRefOid
	}
	resp, err := pulls.Merge(ctx, req)
	var deleteErr *pullrequest.MergeBranchDeleteError
	if errors.As(err, &deleteErr) {
		return marshalWithWarning(resp, deleteErr.Error())
	}
	if err != nil {
		return nil, err
	}
	return marshalProtoResult(resp)
}

func (r *Runtime) PrLink(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, err := r.prRepo(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	out, err := pulls.LinkWithHook(ctx, r.sessionID, owner, repo, number)
	if err != nil {
		return nil, err
	}
	return marshalResult(out)
}

func (r *Runtime) PrUnlink(_ context.Context, args map[string]any) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	owner, repo, err := r.prRepo(args)
	if err != nil {
		return nil, err
	}
	number, err := prNumberArg(args)
	if err != nil {
		return nil, err
	}
	removed, err := pulls.UnlinkPR(r.sessionID, owner, repo, number)
	if err != nil {
		return nil, err
	}
	return marshalResult(map[string]any{"repo_owner": owner, "repo_name": repo, "number": number, "unlinked": removed})
}

func (r *Runtime) PrClose(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	return r.prStateUpdate(ctx, args, func(req *consolev1.UpdatePullRequestRequest) { req.State = "closed" })
}

func (r *Runtime) PrReopen(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	return r.prStateUpdate(ctx, args, func(req *consolev1.UpdatePullRequestRequest) { req.State = "open" })
}

func (r *Runtime) PrReady(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	return r.prStateUpdate(ctx, args, func(req *consolev1.UpdatePullRequestRequest) {
		ready := false
		req.Draft = &ready
	})
}

func (r *Runtime) prStateUpdate(ctx context.Context, args map[string]any, apply func(*consolev1.UpdatePullRequestRequest)) (*jskernel.Result, error) {
	pulls, err := r.prService()
	if err != nil {
		return nil, err
	}
	req := &consolev1.UpdatePullRequestRequest{}
	if req.Owner, req.Repo, err = r.prRepo(args); err != nil {
		return nil, err
	}
	if req.Number, err = prNumberArg(args); err != nil {
		return nil, err
	}
	apply(req)
	resp, err := pulls.Update(ctx, req)
	if err != nil {
		return nil, err
	}
	return marshalProtoResult(resp)
}

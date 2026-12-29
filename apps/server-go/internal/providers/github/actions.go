// Actions writes and job logs. These keep GitHub's own refusal message: a 403
// or 409 here usually means "this run cannot be re-run or cancelled", which
// the pull-request error vocabulary would misreport.
package github

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"path"
	"time"

	"github.com/MoeForge/moego/json"
)

// GetWorkflowRun reads one Actions run.
func GetWorkflowRun(ctx context.Context, token, owner, repo string, runID int64) (*WorkflowRun, error) {
	var out WorkflowRun
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/actions/runs/%d", owner, repo, runID), nil, &out); err != nil {
		return nil, actionsReadError(err, "workflow run")
	}
	return &out, nil
}

// GetWorkflowJob reads one job of a run.
func GetWorkflowJob(ctx context.Context, token, owner, repo string, jobID int64) (*WorkflowJob, error) {
	var out WorkflowJob
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/actions/jobs/%d", owner, repo, jobID), nil, &out); err != nil {
		return nil, actionsReadError(err, "job")
	}
	return &out, nil
}

// RerunWorkflowRun re-runs a whole run, or only its failed jobs and their
// dependents.
func RerunWorkflowRun(ctx context.Context, token, owner, repo string, runID int64, failedOnly bool) error {
	action := "rerun"
	if failedOnly {
		action = "rerun-failed-jobs"
	}
	return actionsPost(ctx, token, fmt.Sprintf("/repos/%s/%s/actions/runs/%d/%s", owner, repo, runID, action), nil)
}

// RerunWorkflowJob re-runs one job and the jobs that depend on it.
func RerunWorkflowJob(ctx context.Context, token, owner, repo string, jobID int64) error {
	return actionsPost(ctx, token, fmt.Sprintf("/repos/%s/%s/actions/jobs/%d/rerun", owner, repo, jobID), nil)
}

// CancelWorkflowRun asks GitHub to cancel a queued or running run.
func CancelWorkflowRun(ctx context.Context, token, owner, repo string, runID int64) error {
	return actionsPost(ctx, token, fmt.Sprintf("/repos/%s/%s/actions/runs/%d/cancel", owner, repo, runID), nil)
}

// DispatchWorkflow starts a workflow_dispatch run on a branch or tag. workflow
// is an id or a file name.
func DispatchWorkflow(ctx context.Context, token, owner, repo, workflow, ref string, inputs map[string]any) error {
	body := map[string]any{"ref": ref}
	if len(inputs) > 0 {
		body["inputs"] = inputs
	}
	return actionsPost(ctx, token, fmt.Sprintf("/repos/%s/%s/actions/workflows/%s/dispatches", owner, repo, url.PathEscape(path.Base(workflow))), body)
}

// maxJobLogBytes bounds a log download; only its end is kept.
const maxJobLogBytes = 64 << 20

// JobLog downloads one job's plain-text log.
func JobLog(ctx context.Context, token, owner, repo string, jobID int64) (string, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, fmt.Sprintf("%s/repos/%s/%s/actions/jobs/%d/logs", APIBase, owner, repo, jobID), nil)
	if err != nil {
		return "", err
	}
	setGitHubHeaders(req, token)
	// GitHub redirects to blob storage; Go drops the Authorization header on
	// the way. Logs can be far larger than the API reads, hence the timeout.
	client := &http.Client{Timeout: time.Minute, Transport: pullRequestClient.Transport}
	resp, err := client.Do(req)
	if err != nil {
		return "", fmt.Errorf("%w: %s", ErrUnreachable, err)
	}
	defer resp.Body.Close()
	body, readErr := io.ReadAll(io.LimitReader(resp.Body, maxJobLogBytes))
	switch resp.StatusCode {
	case http.StatusOK:
	case http.StatusNotFound, http.StatusGone:
		return "", errors.New("No log is available for this job. It may still be running, have been skipped, or its log has expired.")
	default:
		return "", actionsStatusError(resp, body)
	}
	if readErr != nil {
		return "", fmt.Errorf("Could not read the GitHub response: %w", readErr)
	}
	return string(body), nil
}

func actionsPost(ctx context.Context, token, endpoint string, payload map[string]any) error {
	var reader io.Reader
	if payload != nil {
		raw, err := json.Marshal(payload)
		if err != nil {
			return err
		}
		reader = bytes.NewReader(raw)
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, APIBase+endpoint, reader)
	if err != nil {
		return err
	}
	setGitHubHeaders(req, token)
	resp, err := pullRequestClient.Do(req)
	if err != nil {
		return fmt.Errorf("%w: %s", ErrUnreachable, err)
	}
	defer resp.Body.Close()
	body, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	if resp.StatusCode >= 200 && resp.StatusCode < 300 {
		return nil
	}
	return actionsStatusError(resp, body)
}

func actionsStatusError(resp *http.Response, body []byte) error {
	message := restValidationMessage(body)
	switch resp.StatusCode {
	case http.StatusForbidden:
		var limited *RateLimitError
		if err := forbiddenError(resp.Header); errors.As(err, &limited) {
			return err
		}
		return fmt.Errorf("GitHub refused: %s (the token needs the repo scope, or Actions read and write for a fine-grained token)", message)
	case http.StatusNotFound:
		return errors.New("Workflow, run or job not found, or the token has no access to it.")
	case http.StatusConflict, http.StatusUnprocessableEntity:
		return fmt.Errorf("GitHub refused: %s", message)
	}
	return mapRESTStatus(resp, body)
}

func actionsReadError(err error, what string) error {
	if errors.Is(err, ErrNotFound) {
		return fmt.Errorf("That %s was not found, or the token has no access to it.", what)
	}
	return err
}

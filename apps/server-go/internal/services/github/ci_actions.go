package github

import (
	"context"
	"fmt"
	"regexp"
	"strings"
	"time"

	prv "github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

const (
	defaultLogLines = 200
	maxLogLines     = 1000
	maxLogLineRunes = 500
	maxErrorLines   = 20

	rerunPollInterval = time.Second
	rerunPollAttempts = 10
)

// Matches the timestamp GitHub prefixes to every log line, and ANSI escapes.
var logNoise = regexp.MustCompile("^\\x{FEFF}?\\d{4}-\\d{2}-\\d{2}T[\\d:.]+Z |\x1b\\[[0-9;]*[A-Za-z]")

func optionalIntArg(args map[string]any, name string) (int64, error) {
	if _, present := args[name]; !present {
		return 0, nil
	}
	return int64Arg(args, name)
}

func (r *Runtime) CiRerun(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	runID, err := optionalIntArg(args, "run_id")
	if err != nil {
		return nil, err
	}
	jobID, err := optionalIntArg(args, "job_id")
	if err != nil {
		return nil, err
	}
	failedOnly, ok := args["failed"].(bool)
	if _, present := args["failed"]; present && !ok {
		return nil, fmt.Errorf("failed must be true or false")
	}
	if (runID == 0) == (jobID == 0) {
		return nil, fmt.Errorf("pass exactly one of run_id or job_id")
	}
	if jobID != 0 {
		if failedOnly {
			return nil, fmt.Errorf("failed applies to run_id, not job_id")
		}
		job, err := prv.GetWorkflowJob(ctx, token, owner, repo, jobID)
		if err != nil {
			return nil, err
		}
		runID = job.RunID
		out["job_id"] = jobID
	}
	before, err := prv.GetWorkflowRun(ctx, token, owner, repo, runID)
	if err != nil {
		return nil, err
	}
	if jobID != 0 {
		err = prv.RerunWorkflowJob(ctx, token, owner, repo, jobID)
	} else {
		err = prv.RerunWorkflowRun(ctx, token, owner, repo, runID, failedOnly)
	}
	if err != nil {
		return nil, err
	}
	if pulls, err := r.prService(); err == nil {
		pulls.ForgetCheckFailure(owner, repo, before.HeadSHA)
	}
	out["run_id"], out["head_sha"], out["url"] = runID, before.HeadSHA, before.HTMLURL

	// GitHub accepts the re-run before the run reflects it, and a ci.watch
	// started in that gap would report the previous result.
	for range rerunPollAttempts {
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(rerunPollInterval):
		}
		run, err := prv.GetWorkflowRun(ctx, token, owner, repo, runID)
		if err == nil && run.RunAttempt > before.RunAttempt {
			out["status"], out["run_attempt"] = run.Status, run.RunAttempt
			return marshalResult(out)
		}
	}
	out["status"] = "requested"
	out["note"] = "GitHub accepted the re-run but the run does not show it yet; a ci.watch started now could report the previous result."
	return marshalResult(out)
}

func (r *Runtime) CiCancel(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	runID, err := int64Arg(args, "run_id")
	if err != nil {
		return nil, err
	}
	if err := prv.CancelWorkflowRun(ctx, token, owner, repo, runID); err != nil {
		return nil, err
	}
	out["run_id"] = runID
	out["cancel_requested"] = true
	return marshalResult(out)
}

func (r *Runtime) CiLogs(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	token, err := githubToken()
	if err != nil {
		return nil, err
	}
	owner, repo, out, err := r.repoTarget(args)
	if err != nil {
		return nil, err
	}
	jobID, err := int64Arg(args, "job_id")
	if err != nil {
		return nil, err
	}
	count, err := optionalIntArg(args, "lines")
	if err != nil {
		return nil, err
	}
	if count == 0 {
		count = defaultLogLines
	}
	before, err := optionalIntArg(args, "before")
	if err != nil {
		return nil, err
	}
	raw, err := prv.JobLog(ctx, token, owner, repo, jobID)
	if err != nil {
		return nil, err
	}

	lines := strings.Split(strings.TrimRight(raw, "\n"), "\n")
	errorLines := []int{}
	for i, line := range lines {
		lines[i] = logNoise.ReplaceAllString(strings.TrimRight(line, "\r"), "")
		if strings.HasPrefix(lines[i], "##[error]") {
			errorLines = append(errorLines, i+1)
		}
	}
	if len(errorLines) > maxErrorLines {
		errorLines = errorLines[len(errorLines)-maxErrorLines:]
	}
	end := len(lines)
	if before > 0 {
		end = min(end, int(before)-1)
	}
	start := max(0, end-int(min(count, maxLogLines)))
	page := make([]string, 0, end-start)
	for _, line := range lines[start:end] {
		if runes := []rune(line); len(runes) > maxLogLineRunes {
			line = string(runes[:maxLogLineRunes]) + "…"
		}
		page = append(page, line)
	}
	out["job_id"] = jobID
	out["log"] = strings.Join(page, "\n")
	out["first_line"] = start + 1
	out["total_lines"] = len(lines)
	out["error_lines"] = errorLines
	out["has_more"] = start > 0
	return marshalResult(out)
}

package github

import (
	"context"
	"fmt"
	"slices"
	"sort"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/permissions"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
)

func str(required bool, doc string) ArgSpec {
	return ArgSpec{Type: "string", Required: required, Doc: doc}
}

func integer(required bool, doc string) ArgSpec {
	return ArgSpec{Type: "integer", Required: required, Doc: doc}
}

func boolean(required bool, doc string) ArgSpec {
	return ArgSpec{Type: "boolean", Required: required, Doc: doc}
}

func arrayArg(required bool, doc string) ArgSpec {
	return ArgSpec{Type: "array", Required: required, Doc: doc}
}

func prTarget(withNumber bool, extra map[string]ArgSpec) map[string]ArgSpec {
	out := map[string]ArgSpec{
		"owner": str(false, "repository owner; resolved from the project when omitted"),
		"repo":  str(false, "repository name; resolved from the project when omitted"),
	}
	if withNumber {
		out["number"] = integer(true, "pull request number")
	}
	for name, spec := range extra {
		out[name] = spec
	}
	return out
}

func githubCatalog() []methodDef {
	return []methodDef{
		{name: "pr.list", description: "List pull requests (30 per page): mine (default), awaiting your review, or the project's repo. Filter by head, base or author, and page with cursor.", args: map[string]ArgSpec{
			"scope":      str(false, "mine (default), review or repo"),
			"state":      str(false, "open (default), closed or all"),
			"project_id": str(false, "project whose repository to use"),
			"draft":      boolean(false, "only drafts (true) or only non-drafts (false)"),
			"head":       str(false, "only PRs whose head branch has this name"),
			"base":       str(false, "only PRs targeting this base branch"),
			"author":     str(false, "only PRs by this GitHub login"),
			"cursor":     str(false, "the cursor from the previous page; the response has_more says when another page exists"),
		}, handler: (*Runtime).PrList},
		{name: "pr.read", description: "One pull request's full detail, including merge_blocker, allowed_merge_methods and head SHA.", args: prTarget(true, nil), handler: (*Runtime).PrRead},
		{name: "pr.comments", description: "One page of a pull request's discussion comments, oldest first; pass the returned cursor as before for older ones.", args: prTarget(true, map[string]ArgSpec{
			"before": str(false, "cursor from a previous page or pr.read's comments_cursor"),
		}), handler: (*Runtime).PrComments},
		{name: "pr.threads", description: "Inline review conversations on lines of the changed files, replies included.", args: prTarget(true, map[string]ArgSpec{
			"path": str(false, "only threads on this file"),
		}), handler: (*Runtime).PrThreads},
		{name: "pr.create", description: "Open a pull request; it starts as a draft unless draft is false. Returns the same detail as pr.read.", requiresFullAccess: true, args: prTarget(false, map[string]ArgSpec{
			"project_id": str(false, "project whose repository to use"),
			"title":      str(true, "pull request title"),
			"head":       str(true, "head branch; in a linked worktree use the worktree branch — push it first, do not create a new branch"),
			"base":       str(true, "base branch"),
			"body":       str(false, "description"),
			"draft":      boolean(false, "defaults to true"),
		}), handler: (*Runtime).PrCreate},
		{name: "pr.update", description: "Patch a pull request's title, body, base or state.", requiresFullAccess: true, args: prTarget(true, map[string]ArgSpec{
			"title": str(false, "new title"),
			"body":  str(false, "new body"),
			"base":  str(false, "new base branch"),
			"state": str(false, "open or closed"),
		}), handler: (*Runtime).PrUpdate},
		{name: "pr.comment", description: "Add one top-level comment to a pull request.", requiresFullAccess: true, args: prTarget(true, map[string]ArgSpec{"body": str(true, "comment text")}), handler: (*Runtime).PrComment},
		{name: "pr.reply_thread", description: "Reply to an inline review thread and optionally resolve it.", requiresFullAccess: true, args: prTarget(true, map[string]ArgSpec{
			"thread_id": str(true, "thread id from pr.threads"),
			"body":      str(true, "reply text"),
			"resolve":   boolean(false, "resolve the thread after replying"),
		}), handler: (*Runtime).PrReplyThread},
		{name: "pr.resolve_thread", description: "Resolve or reopen an inline review thread.", requiresFullAccess: true, args: prTarget(true, map[string]ArgSpec{
			"thread_id": str(true, "thread id from pr.threads"),
			"resolved":  boolean(true, "true to resolve, false to reopen"),
		}), handler: (*Runtime).PrResolveThread},
		{name: "pr.merge", description: "Merge a pull request; refused if the head moved or it is a draft. With delete_branch, delete the head branch after the merge.", requiresFullAccess: true, args: prTarget(true, map[string]ArgSpec{
			"method":        str(false, "merge (default), squash or rebase"),
			"expected_head": str(false, "head SHA from pr.read; defaults to a fresh read"),
			"delete_branch": boolean(false, "delete the head branch after the merge (same-repo heads only; never a fork head)"),
		}), handler: (*Runtime).PrMerge},
		{name: "pr.link", description: "Attach an existing pull request to this session, even one you did not open, so the session wakes on its activity: merge or close, requested changes, failing checks, new comments. Reports whether the GitHub webhook is active; if not, events will not arrive.", args: prTarget(true, nil), handler: (*Runtime).PrLink},
		{name: "pr.unlink", description: "Stop this session waking on a pull request's activity.", args: prTarget(true, nil), handler: (*Runtime).PrUnlink},
		{name: "pr.close", description: "Close a pull request without merging.", requiresFullAccess: true, args: prTarget(true, nil), handler: (*Runtime).PrClose},
		{name: "pr.reopen", description: "Reopen a closed pull request.", requiresFullAccess: true, args: prTarget(true, nil), handler: (*Runtime).PrReopen},
		{name: "pr.ready", description: "Mark a draft pull request ready for review.", requiresFullAccess: true, args: prTarget(true, nil), handler: (*Runtime).PrReady},
		{name: "pr.update_branch", description: "Bring a pull request's branch up to date by merging its base branch into it.", requiresFullAccess: true, args: prTarget(true, map[string]ArgSpec{
			"expected_head": str(false, "head SHA from pr.read; refused if the branch moved"),
		}), handler: (*Runtime).PrUpdateBranch},
		{name: "pr.review", description: "Submit a review: approve, request changes or comment. GitHub refuses approving or requesting changes on your own pull request.", requiresFullAccess: true, args: prTarget(true, map[string]ArgSpec{
			"event": str(true, "approve, request_changes or comment"),
			"body":  str(false, "review text; required unless approving"),
		}), handler: (*Runtime).PrReview},
		{name: "pr.request_reviewers", description: "Ask users or teams to review a pull request.", requiresFullAccess: true, args: prTarget(true, map[string]ArgSpec{
			"reviewers":      arrayArg(false, "GitHub logins"),
			"team_reviewers": arrayArg(false, "team slugs"),
		}), handler: (*Runtime).PrRequestReviewers},
		{name: "ci.runs", description: "GitHub Actions workflow runs (30 per page): id, conclusion, head SHA, URL. Use this for CI across branches; use pr.read's checks for a PR's head commit.", args: prTarget(false, map[string]ArgSpec{
			"branch":   str(false, "only runs for this branch"),
			"workflow": str(false, "workflow id or file name, e.g. ci.yml"),
			"status":   str(false, "completed, in_progress or queued"),
			"cursor":   str(false, "page number from a previous result's cursor"),
		}), handler: (*Runtime).CiRuns},
		{name: "ci.jobs", description: "Jobs of one workflow run, with each step's conclusion and the job URL. Pass filter: 'failed' to see only failures.", args: prTarget(false, map[string]ArgSpec{
			"run_id": integer(true, "workflow run id from ci.runs"),
			"filter": str(false, "latest (default) or failed"),
		}), handler: (*Runtime).CiJobs},
		{name: "ci.logs", description: "The end of one job's log, timestamps removed. error_lines gives the line numbers of GitHub's errors; page back with before.", args: prTarget(false, map[string]ArgSpec{
			"job_id": integer(true, "job id from ci.jobs"),
			"lines":  integer(false, "lines to return, default 200, at most 1000"),
			"before": integer(false, "return the lines before this line number, e.g. a result's first_line"),
		}), handler: (*Runtime).CiLogs},
		{name: "ci.rerun", description: "Re-run a workflow run (run_id), only its failed jobs (run_id with failed: true), or one job (job_id). Dependent jobs re-run too. Follow with ci.watch({sha: head_sha}), then stop here — do not poll ci.runs.", requiresFullAccess: true, args: prTarget(false, map[string]ArgSpec{
			"run_id": integer(false, "workflow run id from ci.runs"),
			"job_id": integer(false, "job id from ci.jobs; use instead of run_id"),
			"failed": boolean(false, "with run_id, re-run only the failed jobs"),
		}), handler: (*Runtime).CiRerun},
		{name: "ci.cancel", description: "Cancel a queued or running workflow run.", requiresFullAccess: true, args: prTarget(false, map[string]ArgSpec{
			"run_id": integer(true, "workflow run id from ci.runs"),
		}), handler: (*Runtime).CiCancel},
		{name: "ci.watch", description: "Watch a commit's GitHub Actions runs in the background. When the result says watching, stop here and end your turn — do not poll ci.runs/ci.jobs or loop; the session wakes once, when every run has finished, with the pass/fail result. Pass branch (its current head) or sha. If CI already finished, or the repository has no active Actions workflow at all, the result comes back immediately (status finished; the summary says there is no CI to wait for).", args: prTarget(false, map[string]ArgSpec{
			"branch": str(false, "branch whose current head commit to watch"),
			"sha":    str(false, "commit SHA to watch; takes precedence over branch"),
		}), handler: (*Runtime).CiWatch},
		{name: "ci.dispatch", description: "Start a workflow by hand; it must declare the workflow_dispatch trigger.", requiresFullAccess: true, args: prTarget(false, map[string]ArgSpec{
			"workflow": str(true, "workflow id or file name, e.g. ci.yml"),
			"ref":      str(true, "branch or tag to run on"),
			"inputs":   {Type: "object", Doc: "the workflow's declared inputs"},
		}), handler: (*Runtime).CiDispatch},
		{name: "ci.watches", description: "This session's pending CI watches: id, commit and repository.", args: map[string]ArgSpec{}, handler: (*Runtime).CiWatches},
		{name: "ci.unwatch", description: "Cancel a pending CI watch.", args: map[string]ArgSpec{
			"id": str(true, "watch id from ci.watch or ci.watches"),
		}, handler: (*Runtime).CiUnwatch},
		{name: "issues.list", description: "List repository issues, newest first (PRs are excluded). Pass the returned cursor for the next page.", args: prTarget(false, map[string]ArgSpec{
			"state":  str(false, "open (default), closed or all"),
			"labels": arrayArg(false, "only issues carrying all of these label names"),
			"cursor": str(false, "page number from a previous result's cursor"),
		}), handler: (*Runtime).IssuesList},
		{name: "issues.read", description: "One issue's body, author, labels and URL; PR numbers are refused with a pointer to pr.read.", args: prTarget(true, nil), handler: (*Runtime).IssuesRead},
		{name: "issues.create", description: "Open an issue.", args: prTarget(false, map[string]ArgSpec{
			"title":  str(true, "issue title"),
			"body":   str(false, "issue body"),
			"labels": arrayArg(false, "label names to apply"),
		}), handler: (*Runtime).IssuesCreate},
		{name: "issues.comment", description: "Add one comment to an issue.", requiresFullAccess: true, args: prTarget(true, map[string]ArgSpec{"body": str(true, "comment text")}), handler: (*Runtime).IssuesComment},
		{name: "issues.update", description: "Edit, close or reopen an issue, or set its labels and assignees.", requiresFullAccess: true, args: prTarget(true, map[string]ArgSpec{
			"title":        str(false, "new title"),
			"body":         str(false, "new body"),
			"state":        str(false, "open or closed"),
			"state_reason": str(false, "completed, not_planned or reopened"),
			"labels":       arrayArg(false, "replaces all labels; [] clears them"),
			"assignees":    arrayArg(false, "replaces all assignees; [] clears them"),
		}), handler: (*Runtime).IssuesUpdate},
		{name: "releases.list", description: "List releases, newest first (30 per page).", args: prTarget(false, map[string]ArgSpec{
			"cursor": str(false, "page number from a previous result's cursor"),
		}), handler: (*Runtime).ReleasesList},
		{name: "releases.read", description: "One release's notes and downloadable files; the latest release when tag is omitted.", args: prTarget(false, map[string]ArgSpec{
			"tag": str(false, "release tag"),
		}), handler: (*Runtime).ReleasesRead},
		{name: "branch", description: "Look up one branch's head SHA and protection flag; use before pr.create to check a head branch exists.", args: prTarget(false, map[string]ArgSpec{
			"branch": str(true, "branch name"),
		}), handler: (*Runtime).Branch},
		{name: "pr.files", description: "One page of a pull request's changed files, without patches. Pass the returned cursor for the next page.", args: prTarget(true, map[string]ArgSpec{
			"cursor": str(false, "page number from a previous result's cursor"),
		}), handler: (*Runtime).PrFiles},
		{name: "pr.diff", description: "One changed file's diff as parsed lines (kind, text, old_no, new_no), or an empty diff when too_large.", args: prTarget(true, map[string]ArgSpec{
			"path": str(true, "file path from pr.files"),
		}), handler: (*Runtime).PrDiff},
		{name: "help", description: "Search github methods by keyword, or list them all.", args: map[string]ArgSpec{
			"query":     str(false, "keywords to search names and descriptions"),
			"namespace": str(false, "limit results to one namespace, e.g. pr"),
		}, handler: helpHandler},
		{name: "describe", description: "Full documentation for one github method: arguments, types and an example call.", args: map[string]ArgSpec{
			"name": str(true, "method name, e.g. pr.read or github.pr.read"),
		}, handler: describeHandler},
	}
}

// sessionMethods act on the chat that calls them.
var sessionMethods = []string{"pr.link", "pr.unlink", "ci.watch", "ci.watches", "ci.unwatch"}

func kernelMethods(r *Runtime) []jskernel.Method {
	catalog := githubCatalog()
	methods := make([]jskernel.Method, 0, len(catalog))
	for _, def := range catalog {
		def := def
		allowed := def.argNames()
		methods = append(methods, jskernel.Method{
			Name: def.name,
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				// Page size is fixed by the API wrapper; models still pass
				// limit/per_page, so accept and drop them on list methods.
				if strings.HasSuffix(def.name, ".runs") || strings.HasSuffix(def.name, ".list") {
					trimmed := make(map[string]any, len(args))
					for k, v := range args {
						if k != "limit" && k != "per_page" {
							trimmed[k] = v
						}
					}
					args = trimmed
				}
				if err := jskernel.OnlyArgs(args, allowed...); err != nil {
					return nil, err
				}
				if def.requiresFullAccess && permissions.Normalize(r.ceiling) != permissions.FullAccess {
					return nil, fmt.Errorf("github.%s requires full-access (plan mode is read-only); request full-access to make GitHub changes", def.name)
				}
				if r.guest && slices.Contains(sessionMethods, def.name) {
					return nil, fmt.Errorf("github.%s wakes a chat on the server the chat is on, which is not this one; call it as server(\"local\").github.%s", def.name, def.name)
				}
				return def.handler(r, ctx, args)
			},
		})
	}
	return methods
}

func MethodSignatures() []string {
	catalog := githubCatalog()
	out := make([]string, 0, len(catalog))
	for _, def := range catalog {
		out = append(out, "github."+def.name+def.signatureArgs())
	}
	return out
}

func findMethod(name string) (methodDef, bool) {
	name = strings.TrimPrefix(strings.TrimSpace(name), "github.")
	for _, def := range githubCatalog() {
		if def.name == name {
			return def, true
		}
	}
	return methodDef{}, false
}

func (d methodDef) argSummary() string {
	if len(d.args) == 0 {
		return ""
	}
	parts := make([]string, 0, len(d.args))
	for _, name := range d.argNames() {
		if d.args[name].Required {
			parts = append(parts, name+"*")
		} else {
			parts = append(parts, name+"?")
		}
	}
	return strings.Join(parts, ", ")
}

func (d methodDef) namespace() string {
	if i := strings.IndexByte(d.name, '.'); i >= 0 {
		return d.name[:i]
	}
	return "github"
}

func (d methodDef) example() string {
	var b strings.Builder
	b.WriteString("github.")
	b.WriteString(d.name)
	b.WriteString("({")
	first := true
	for _, name := range d.argNames() {
		spec := d.args[name]
		if !spec.Required {
			continue
		}
		if !first {
			b.WriteString(", ")
		}
		first = false
		b.WriteString(name)
		b.WriteString(": ")
		switch spec.Type {
		case "integer":
			b.WriteString("0")
		case "boolean":
			b.WriteString("true")
		case "object":
			b.WriteString("{}")
		case "array":
			b.WriteString("[]")
		default:
			b.WriteString("\"…\"")
		}
	}
	b.WriteString("})")
	return b.String()
}

func helpHandler(_ *Runtime, _ context.Context, args map[string]any) (*jskernel.Result, error) {
	query, err := optionalArgString(args, "query")
	if err != nil {
		return nil, err
	}
	namespace, err := optionalArgString(args, "namespace")
	if err != nil {
		return nil, err
	}

	var matches []methodDef
	for _, def := range githubCatalog() {
		if namespace != "" && def.namespace() != namespace {
			continue
		}
		if query == "" || scoreMethod(def, query) > 0 {
			matches = append(matches, def)
		}
	}
	if len(matches) == 0 {
		return marshalResult(map[string]any{"matches": []any{}, "note": "no methods matched; try github.help() to list everything"})
	}
	sort.SliceStable(matches, func(i, j int) bool {
		return scoreMethod(matches[i], query) > scoreMethod(matches[j], query)
	})
	if query != "" && len(matches) > 15 {
		matches = matches[:15]
	}
	out := make([]map[string]any, 0, len(matches))
	for _, def := range matches {
		entry := map[string]any{
			"name":        "github." + def.name,
			"description": def.description,
		}
		if summary := def.argSummary(); summary != "" {
			entry["args"] = summary
		}
		out = append(out, entry)
	}
	return marshalResult(map[string]any{"matches": out})
}

func scoreMethod(def methodDef, query string) int {
	words := strings.Fields(strings.ToLower(query))
	if len(words) == 0 {
		return 1
	}
	name := strings.ToLower(def.name)
	desc := strings.ToLower(def.description)
	var argText strings.Builder
	for argName, spec := range def.args {
		argText.WriteString(strings.ToLower(argName))
		argText.WriteString(" ")
		argText.WriteString(strings.ToLower(spec.Doc))
		argText.WriteString(" ")
	}
	args := argText.String()

	score := 0
	for _, word := range words {
		switch {
		case strings.Contains(name, word):
			score += 3
		case strings.Contains(desc, word) || strings.Contains(args, word):
			score++
		default:
			return 0
		}
	}
	return score
}

func describeHandler(_ *Runtime, _ context.Context, args map[string]any) (*jskernel.Result, error) {
	name, err := requiredArgString(args, "name")
	if err != nil {
		return nil, err
	}
	def, ok := findMethod(name)
	if !ok {
		return nil, fmt.Errorf("unknown github method %q; call github.help({query: %q}) to find it", name, strings.TrimPrefix(name, "github."))
	}
	argList := make([]map[string]any, 0, len(def.args))
	for _, argName := range def.argNames() {
		spec := def.args[argName]
		argList = append(argList, map[string]any{
			"name":     argName,
			"type":     spec.Type,
			"required": spec.Required,
			"doc":      spec.Doc,
		})
	}
	return marshalResult(map[string]any{
		"name":        "github." + def.name,
		"description": def.description,
		"args":        argList,
		"example":     def.example(),
	})
}

func requiredArgString(args map[string]any, name string) (string, error) {
	value, ok := args[name].(string)
	if !ok || value == "" {
		return "", fmt.Errorf("%s is required", name)
	}
	return value, nil
}

func optionalArgString(args map[string]any, name string) (string, error) {
	value, present := args[name]
	if !present {
		return "", nil
	}
	text, ok := value.(string)
	if !ok {
		return "", fmt.Errorf("%s must be a string, got %v", name, value)
	}
	return text, nil
}

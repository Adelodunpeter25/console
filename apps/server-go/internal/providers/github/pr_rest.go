// REST reads for pull requests: changed files (paths, patches) and the
// repository settings that say which merge methods are allowed. Simple
// calls where REST has the clearest shapes.
package github

import (
	"context"
	"fmt"
	"net/url"
	"time"
)

// FetchAllowedMergeMethods reads which merge methods the repository allows
// so clients never offer one GitHub will 405.
func FetchAllowedMergeMethods(ctx context.Context, token, owner, repo string) ([]string, error) {
	var repoInfo struct {
		AllowMergeCommit bool `json:"allow_merge_commit"`
		AllowSquashMerge bool `json:"allow_squash_merge"`
		AllowRebaseMerge bool `json:"allow_rebase_merge"`
	}
	if err := restGet(ctx, token, "/repos/"+owner+"/"+repo, nil, &repoInfo); err != nil {
		return nil, err
	}
	var methods []string
	if repoInfo.AllowMergeCommit {
		methods = append(methods, "merge")
	}
	if repoInfo.AllowSquashMerge {
		methods = append(methods, "squash")
	}
	if repoInfo.AllowRebaseMerge {
		methods = append(methods, "rebase")
	}
	return methods, nil
}

// FilesPageSize is how many changed files one page holds. It is GitHub's
// per-page maximum, so a page costs one request however many files it carries.
var FilesPageSize = 100

// FilesMaxPages is GitHub's own cap: it lists at most 3000 files of a PR.
var FilesMaxPages = 30

// FetchPRFilesPage reads one page of a PR's changed files, patches included.
// Pages are 1-based. hasMore is true when the page came back full, which is the
// only signal GitHub's list gives for another page behind it.
func FetchPRFilesPage(ctx context.Context, token, owner, repo string, number uint32, page int) (files []FileData, hasMore bool, err error) {
	q := url.Values{"per_page": {fmt.Sprint(FilesPageSize)}, "page": {fmt.Sprint(page)}}
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/pulls/%d/files", owner, repo, number), q, &files); err != nil {
		return nil, false, err
	}
	return files, len(files) == FilesPageSize && page < FilesMaxPages, nil
}

// PRByHead is the branch-discovery result: one PR key and when GitHub says it
// was opened (used to skip PRs older than the session).
type PRByHead struct {
	Number    uint32
	URL       string
	CreatedAt time.Time
}

// FindPRsByHead lists open pull requests whose head is the given branch. The
// REST list is filtered server-side by GitHub, so one page answers the lookup.
func FindPRsByHead(ctx context.Context, token, owner, repo, head string) ([]PRByHead, error) {
	var rows []struct {
		Number    uint32 `json:"number"`
		HTMLURL   string `json:"html_url"`
		CreatedAt string `json:"created_at"`
		Head      struct {
			Ref string `json:"ref"`
		} `json:"head"`
	}
	q := url.Values{"state": {"open"}, "head": {owner + ":" + head}, "per_page": {"100"}}
	if err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/pulls", owner, repo), q, &rows); err != nil {
		return nil, err
	}
	out := make([]PRByHead, 0, len(rows))
	for _, row := range rows {
		if row.Head.Ref != head {
			continue
		}
		created, err := time.Parse(time.RFC3339, row.CreatedAt)
		if err != nil {
			created = time.Time{}
		}
		out = append(out, PRByHead{Number: row.Number, URL: row.HTMLURL, CreatedAt: created})
	}
	return out, nil
}

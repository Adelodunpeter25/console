// REST reads for pull requests: changed files (paths, patches) and the
// repository settings that say which merge methods are allowed. Simple
// calls where REST has the clearest shapes.
package github

import (
	"context"
	"fmt"
	"net/url"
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

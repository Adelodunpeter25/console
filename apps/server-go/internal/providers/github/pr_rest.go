// REST reads for pull requests: changed files (paths, patches) and the
// repository settings that say which merge methods are allowed. Simple
// calls where REST has the clearest shapes.
package github

import (
	"context"
	"fmt"
	"net/url"

	"golang.org/x/sync/errgroup"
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

// FetchPRFiles lists a PR's changed files across all pages (GitHub caps PRs
// at 3000 files). Patches are included here; the service strips them for
// the file list and keeps them for single-file diffs.
func FetchPRFiles(ctx context.Context, token, owner, repo string, number uint32) ([]FileData, error) {
	const pageSize, maxPages, batch = 100, 30, 5
	fetch := func(ctx context.Context, page int) ([]FileData, error) {
		var out []FileData
		q := url.Values{"per_page": {fmt.Sprint(pageSize)}, "page": {fmt.Sprint(page)}}
		err := restGet(ctx, token, fmt.Sprintf("/repos/%s/%s/pulls/%d/files", owner, repo, number), q, &out)
		return out, err
	}
	// The first page alone settles the common small PR. A full page means more
	// exist, and those are independent requests, so they go out in parallel
	// batches instead of one round trip per page.
	files, err := fetch(ctx, 1)
	if err != nil || len(files) < pageSize {
		return files, err
	}
	for start := 2; start <= maxPages; start += batch {
		end := min(start+batch-1, maxPages)
		pages := make([][]FileData, end-start+1)
		group, groupCtx := errgroup.WithContext(ctx)
		for page := start; page <= end; page++ {
			group.Go(func() (err error) {
				pages[page-start], err = fetch(groupCtx, page)
				return err
			})
		}
		if err := group.Wait(); err != nil {
			return nil, err
		}
		for _, batchFiles := range pages {
			files = append(files, batchFiles...)
			if len(batchFiles) < pageSize {
				return files, nil
			}
		}
	}
	return files, nil
}

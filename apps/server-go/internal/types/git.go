// Git wire types.
package types

type GitFileStatus string // M, A, D, R, C, U, "?", "!"

type GitFileEntry struct {
	Path      string        `json:"path"`
	Status    GitFileStatus `json:"status"`
	Staged    bool          `json:"staged"`
	Additions int64         `json:"additions"`
	Deletions int64         `json:"deletions"`
}

type GitStatusSummary struct {
	Branch string         `json:"branch"`
	Clean  bool           `json:"clean"`
	Files  []GitFileEntry `json:"files"`
	// IsGitRepository is false when the path is not a repository or git
	// could not read it; Clean alone cannot tell those from an empty tree.
	IsGitRepository bool `json:"isGitRepository"`
}

type GitBranchInfo struct {
	Name    string `json:"name"`
	Current bool   `json:"current"`
	// Remote marks a remote-tracking branch (origin/…); such a branch cannot
	// be checked out with a plain switch but is a valid worktree base.
	Remote bool `json:"remote,omitempty"`
}

type GitBranchesResponse struct {
	Branches        []GitBranchInfo `json:"branches"`
	IsGitRepository bool            `json:"isGitRepository"`
}

// GitCommit is one row of "git log": the picker's list, newest first.
type GitCommit struct {
	SHA      string `json:"sha"`
	ShortSHA string `json:"shortSha"`
	Subject  string `json:"subject"`
	Author   string `json:"author"`
	Date     string `json:"date"`
}

type GitCommits struct {
	Commits []GitCommit
	// IsGitRepository is false for a plain directory, and also for a repo
	// whose HEAD is unborn — "git log" fails there exactly like it does
	// outside a repo, and the picker shows the same empty state for both.
	IsGitRepository bool
	// NextCursor is the sha to resume from; empty at the end of history.
	NextCursor string
	HasMore    bool
}

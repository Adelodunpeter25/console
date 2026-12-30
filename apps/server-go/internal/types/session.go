// Session types shared across the server.
package types

import "github.com/MoeForge/moego/json"

type SessionHeader struct {
	ID            string  `json:"id"`
	Title         string  `json:"title"`
	Cwd           string  `json:"cwd"`
	ProjectID     *string `json:"projectId,omitempty"`
	ModelID       string  `json:"modelId"`
	Provider      string  `json:"provider"`
	ApprovalMode  string  `json:"approvalMode"`
	ThinkingLevel *string `json:"thinkingLevel,omitempty"`
	CreatedAt     int64   `json:"createdAt"`
	UpdatedAt     int64   `json:"updatedAt"`
	MessageCount  int     `json:"messageCount"`
	Status        string  `json:"status"`
	DeletedAt     *int64  `json:"deletedAt,omitempty"`
	PinnedAt      *int64  `json:"pinnedAt,omitempty"`
	// SettledAt is non-nil when the chat is settled: finished enough to sit
	// in the collapsed Settled section, but never touched by any purge.
	SettledAt *int64 `json:"settledAt,omitempty"`
	// SnoozedUntil is the epoch-millis deadline while the chat is snoozed:
	// it sits in the Snoozed section and stays quiet (no unread, no banners)
	// until the deadline passes or a prompt is sent to it. An expired value
	// reads as not snoozed; the sweep just clears the column.
	SnoozedUntil *int64 `json:"snoozedUntil,omitempty"`
	// LastActivityAt is when a run last finished or stopped to ask the user
	// something; LastReadAt is when a client last showed the chat. Unread is
	// derived from the two and is the only thing clients receive.
	LastActivityAt *int64 `json:"-"`
	LastReadAt     *int64 `json:"-"`
	// Unread: a run finished or needs the user after the chat was last shown.
	Unread bool `json:"unread,omitempty"`
	// Worktree is non-nil when the session lives in its own git worktree.
	Worktree *SessionWorktree `json:"worktree,omitempty"`
	// Box is non-nil when the session runs in its own copy of a project folder.
	Box *SessionBox `json:"box,omitempty"`
	// ParentSessionID is the session that started this one, or nil.
	ParentSessionID *string `json:"parentSessionId,omitempty"`
	// OtherProject is set when the session is in none of its parent's projects. It
	// is shown in its own project then, not below its parent.
	OtherProject bool `json:"otherProject,omitempty"`
	Temporary    bool `json:"temporary,omitempty"`
	Pilot        bool `json:"pilot,omitempty"`
	// PilotProjectIDs are the projects of a pilot, its own first.
	PilotProjectIDs []string `json:"pilotProjectIds,omitempty"`
}

// SessionWorktree records the worktree a session owns.
type SessionWorktree struct {
	Path   string `json:"path"`
	Branch string `json:"branch"`
	Repo   string `json:"repo"`
}

// SessionBox records the private folder copy a session owns.
type SessionBox struct {
	Path   string `json:"path"`
	Source string `json:"source"`
	Name   string `json:"name"`
}

type CreateSessionOptions struct {
	ID            string  `json:"id,omitempty"`
	Title         string  `json:"title,omitempty"`
	Cwd           string  `json:"cwd,omitempty"`
	ProjectID     *string `json:"projectId,omitempty"`
	ModelID       string  `json:"modelId,omitempty"`
	Provider      string  `json:"provider,omitempty"`
	ApprovalMode  string  `json:"approvalMode,omitempty"`
	ThinkingLevel *string `json:"thinkingLevel,omitempty"`
	// ProjectNull tracks an explicit JSON null for projectId (scratchpad),
	// distinct from an omitted key (infer from cwd). Set by the route, which
	// is the only JSON decoder for this struct.
	ProjectNull bool `json:"-"`
	// Worktree, when non-nil, asks for a fresh worktree + branch backing
	// this session (opt-in; default off).
	Worktree *CreateWorktreeSpec `json:"worktree,omitempty"`
	// ResolvedWorktree carries the provisioned worktree into Create. Set by
	// the service facade after WorktreeAdd succeeds — never by clients.
	ResolvedWorktree *SessionWorktree `json:"-"`
	// Box asks for a private folder copy. Boxes and worktrees cannot combine.
	Box bool `json:"box,omitempty"`
	// ResolvedBox carries a provisioning result into Create — never by clients.
	ResolvedBox *SessionBox `json:"-"`
	// ParentSessionID is the session whose agent asked for this one — never set
	// by clients.
	ParentSessionID *string `json:"-"`
	// Pilot marks a project's pilot chat — never set by clients.
	Pilot bool `json:"-"`
	// Temporary marks a hidden session that is deleted once the one that started
	// it has read its report — never set by clients.
	Temporary bool `json:"-"`
	// AutoSettleDays settles the session after that many days without activity; 0
	// never does — never set by clients.
	AutoSettleDays int `json:"-"`
}

// CreateWorktreeSpec is the client-facing worktree request.
// Branch names the branch to create; empty means the server derives one.
// BaseBranch instead cuts the new branch from an existing branch — the two
// are distinct because an existing branch's name can never be reused as the
// new branch's name (`worktree add -b main` fails when main exists).
type CreateWorktreeSpec struct {
	Branch     string `json:"branch,omitempty"`
	BaseBranch string `json:"baseBranch,omitempty"`
}

type LoadedSession struct {
	Header     SessionHeader     `json:"header"`
	Messages   []json.RawMessage `json:"messages"`
	HasMore    bool              `json:"hasMore"`
	NextCursor *int64            `json:"nextCursor"`
}

type SessionFileChange struct {
	Path      string `json:"path"`
	TurnIndex int    `json:"turnIndex"`
	// UserMessageID is the user message that started the turn.
	UserMessageID string `json:"userMessageId,omitempty"`
	// ToolCallID identifies the write that produced this row (absent on legacy rows).
	ToolCallID *string `json:"toolCallId,omitempty"`
	Status     string  `json:"status"`
	Additions  int     `json:"additions"`
	Deletions  int     `json:"deletions"`
	DiffText   *string `json:"diffText,omitempty"`
	Reviewed   bool    `json:"reviewed"`
	UpdatedAt  int64   `json:"updatedAt"`
}

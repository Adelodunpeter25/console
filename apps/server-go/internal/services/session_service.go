// Session service: facade for session operations split into sub-files.
// This maintains backward compatibility while organizing code by functionality.
package services

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"sync"

	boxsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/box"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	fssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	gitsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/git"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

type SessionService struct {
	inner *session.Service
	wt    *gitsvc.WorktreeService
}

func NewSessionService(manager *db.DB) *SessionService {
	return &SessionService{inner: session.New(manager), wt: gitsvc.NewWorktreeService()}
}

// WithOrigin scopes this service to the device making the request, so the
// events it publishes carry that device as origin and the writer can skip its
// own echo. Server-initiated calls use the base service and stay untagged.
func (s *SessionService) WithOrigin(origin string) *SessionService {
	if origin == "" {
		return s
	}
	clone := *s
	clone.inner = s.inner.WithOrigin(origin)
	return &clone
}

func (s *SessionService) StorageDir() string {
	if s != nil && s.inner != nil {
		return s.inner.StorageDir()
	}
	return utils.ConsoleStorageDir()
}

// ErrWorktreeScratchpad rejects a worktree spec on a scratchpad session:
// scratchpads own a sandboxed dir, not a repo checkout.
var ErrWorktreeScratchpad = errors.New("worktree requires a project directory, not a scratchpad session")

// ErrWorktreeNeedsCwd rejects a worktree spec without an explicit repo dir.
var ErrWorktreeNeedsCwd = errors.New("worktree requires an explicit cwd pointing at a git repository")

// ErrWorktreeSessionHasMessages rejects attaching a worktree to a session
// that already has history: cwd is locked once a chat has messages.
var ErrWorktreeSessionHasMessages = errors.New("cannot attach a worktree to a session that already has messages")

// ErrWorktreeAlreadyOwned rejects attaching a worktree to a session that
// already owns one (v1 scope: convert once, no re-rooting).
var ErrWorktreeAlreadyOwned = errors.New("session already owns a worktree")

// ErrBoxWorktreeConflict rejects a session that asks for both a box and a
// worktree: the two provisioning paths produce different checkouts.
var ErrBoxWorktreeConflict = errors.New("a session cannot use both a box and a worktree")

// ErrBoxAlreadyOwned rejects attaching a second box to one session.
var ErrBoxAlreadyOwned = errors.New("session already owns a box")

// ErrSessionNotFound is returned by session operations that need to load a
// header first (e.g. AttachWorktree) when the id is unknown or deleted.
var ErrSessionNotFound = errors.New("session not found")

func (s *SessionService) Create(opts types.CreateSessionOptions) (types.SessionHeader, error) {
	if opts.Box && opts.Worktree != nil {
		return types.SessionHeader{}, ErrBoxWorktreeConflict
	}
	provisioned := false
	var wtRepo, wtPath, wtBranch string
	if opts.Worktree != nil {
		if opts.ProjectNull {
			return types.SessionHeader{}, ErrWorktreeScratchpad
		}
		if opts.Cwd == "" {
			return types.SessionHeader{}, ErrWorktreeNeedsCwd
		}
		wtRepo = opts.Cwd
		root, err := gitsvc.DefaultRoot()
		if err != nil {
			return types.SessionHeader{}, err
		}
		if err := os.MkdirAll(root, 0o755); err != nil {
			return types.SessionHeader{}, err
		}
		var branch string
		wtPath, branch, err = s.provisionWorktree(wtRepo, root, opts.Worktree.Branch, opts.Worktree.BaseBranch)
		if err != nil {
			return types.SessionHeader{}, err
		}
		provisioned = true
		wtBranch = branch
		opts.Cwd = wtPath
		opts.ResolvedWorktree = &types.SessionWorktree{Path: wtPath, Branch: branch, Repo: wtRepo}
	}
	header, err := s.inner.Create(opts)
	if err != nil && provisioned {
		// Roll back the provisioned worktree so a half-created session
		// never lingers. Force: nothing could have committed yet.
		_ = s.wt.WorktreeRemove(wtRepo, wtPath, wtBranch, true)
		return types.SessionHeader{}, err
	}
	if err == nil && header.Cwd != "" {
		// A new session means its project was just opened: start the
		// file-search index scan now so the first @-mention/grep is warm.
		fssvc.PrewarmFff(header.Cwd)
	}
	return header, err
}

// pilotMu keeps two devices that open a project's pilot chat for the
// first time from creating two.
var pilotMu sync.Mutex

// PilotOptions is what a new pilot is set up with. Anything left out follows the
// project's latest chat.
type PilotOptions struct {
	Name                        string
	Provider, ModelID, Thinking string
	// ApprovalMode is plan-mode or full-access; left out it is plan-mode.
	ApprovalMode string
	// SessionProvider and SessionModelID are what the sessions it starts run on.
	SessionProvider, SessionModelID string
	// ProjectIDs are the projects it works in besides its own.
	ProjectIDs []string
}

// OpenPilot returns the project's first pilot chat, or creates one when there is
// none.
func (s *SessionService) OpenPilot(project types.ProjectInfo) (types.SessionHeader, error) {
	pilotMu.Lock()
	defer pilotMu.Unlock()
	existing, made, err := s.inner.PilotOf(project.ID)
	if err != nil {
		return types.SessionHeader{}, err
	}
	if existing != nil {
		return *existing, nil
	}
	return s.createPilot(project, made, PilotOptions{})
}

// CreatePilot creates a pilot chat whose own folder is project.
func (s *SessionService) CreatePilot(project types.ProjectInfo, opts PilotOptions) (types.SessionHeader, error) {
	pilotMu.Lock()
	defer pilotMu.Unlock()
	_, made, err := s.inner.PilotOf(project.ID)
	if err != nil {
		return types.SessionHeader{}, err
	}
	return s.createPilot(project, made, opts)
}

func (s *SessionService) createPilot(project types.ProjectInfo, made int, opts PilotOptions) (types.SessionHeader, error) {
	title := strings.TrimSpace(opts.Name)
	switch {
	case title != "":
	case made > 0:
		title = fmt.Sprintf("Pilot %d", made+1)
	default:
		title = "Pilot"
	}
	create := types.CreateSessionOptions{
		Title: title, Cwd: project.Path, ProjectID: &project.ID,
		ModelID: opts.ModelID, Provider: opts.Provider, ApprovalMode: opts.ApprovalMode, Pilot: true,
	}
	if opts.Thinking != "" {
		create.ThinkingLevel = &opts.Thinking
	}
	if create.ModelID == "" {
		modelID, provider, thinking, err := s.inner.LatestModel(project.ID)
		if err != nil {
			return types.SessionHeader{}, err
		}
		create.ModelID, create.Provider = modelID, provider
		if create.ThinkingLevel == nil {
			create.ThinkingLevel = thinking
		}
	}
	header, err := s.Create(create)
	if err != nil {
		return types.SessionHeader{}, err
	}
	if err = s.inner.SetPilotProjects(header.ID, append([]string{project.ID}, opts.ProjectIDs...)); err == nil && opts.SessionModelID != "" {
		err = s.inner.SetSessionModel(header.ID, opts.SessionProvider, opts.SessionModelID)
	}
	if err != nil {
		if _, dropErr := s.inner.SoftDelete(header.ID); dropErr == nil {
			_, _ = s.inner.PermanentDelete(header.ID)
		}
		return types.SessionHeader{}, err
	}
	saved, err := s.inner.Header(header.ID)
	if err != nil || saved == nil {
		return header, err
	}
	return *saved, nil
}

// AttachWorktree converts an existing, message-less session in place into a
// worktree session: provisions <branch> off the session's current cwd and
// re-points the session at the new worktree path. Unlike Create, the
// session id and row never change — only its cwd/worktree columns do.
func (s *SessionService) AttachWorktree(sessionID string, spec *types.CreateWorktreeSpec) (types.SessionHeader, error) {
	header, err := s.inner.Header(sessionID)
	if err != nil {
		return types.SessionHeader{}, err
	}
	if header == nil {
		return types.SessionHeader{}, ErrSessionNotFound
	}
	if header.MessageCount > 0 {
		return types.SessionHeader{}, ErrWorktreeSessionHasMessages
	}
	if header.Worktree != nil {
		return types.SessionHeader{}, ErrWorktreeAlreadyOwned
	}
	if header.Cwd == "" {
		return types.SessionHeader{}, ErrWorktreeNeedsCwd
	}
	if strings.HasPrefix(header.Cwd, filepath.Join(utils.ConsoleStorageDir(), "scratch")) {
		return types.SessionHeader{}, ErrWorktreeScratchpad
	}

	repoDir := header.Cwd
	var wantBranch, wantBase string
	if spec != nil {
		wantBranch = spec.Branch
		wantBase = spec.BaseBranch
	}
	root, err := gitsvc.DefaultRoot()
	if err != nil {
		return types.SessionHeader{}, err
	}
	if err := os.MkdirAll(root, 0o755); err != nil {
		return types.SessionHeader{}, err
	}
	wtPath, branch, err := s.provisionWorktree(repoDir, root, wantBranch, wantBase)
	if err != nil {
		return types.SessionHeader{}, err
	}
	if err := s.inner.UpdateWorktree(sessionID, wtPath, branch, repoDir); err != nil {
		_ = s.wt.WorktreeRemove(repoDir, wtPath, branch, true)
		return types.SessionHeader{}, err
	}
	fssvc.PrewarmFff(wtPath)
	updated, err := s.inner.Header(sessionID)
	if err != nil {
		return types.SessionHeader{}, err
	}
	if updated == nil {
		return types.SessionHeader{}, ErrSessionNotFound
	}
	return *updated, nil
}

// AttachBox points a newly created session at an already provisioned box.
// The folder is copied before this call, so a failure here removes the copy.
func (s *SessionService) AttachBox(sessionID string, info boxsvc.Info) (types.SessionHeader, error) {
	header, err := s.inner.Header(sessionID)
	if err != nil {
		return types.SessionHeader{}, err
	}
	if header == nil {
		return types.SessionHeader{}, ErrSessionNotFound
	}
	if header.MessageCount > 0 {
		return types.SessionHeader{}, ErrWorktreeSessionHasMessages
	}
	if header.Box != nil {
		return types.SessionHeader{}, ErrBoxAlreadyOwned
	}
	if header.Worktree != nil {
		return types.SessionHeader{}, ErrBoxWorktreeConflict
	}
	b := types.SessionBox{Path: info.Path, Source: info.Source, Name: info.Name()}
	if err := s.inner.UpdateBox(sessionID, b); err != nil {
		_ = boxsvc.Remove(info.Path)
		return types.SessionHeader{}, err
	}
	fssvc.PrewarmFff(info.Path)
	updated, err := s.inner.Header(sessionID)
	if err != nil {
		return types.SessionHeader{}, err
	}
	if updated == nil {
		return types.SessionHeader{}, ErrSessionNotFound
	}
	return *updated, nil
}

// provisionWorktree creates a worktree at <root>/<branch> and returns its
// path and branch. An empty wantBranch generates a random adjective-city
// codename that doubles as the directory name; generated names retry on
// collision since the word-pair space is small. wantBase is the existing
// branch to cut from (empty = the repo default) and is kept distinct from
// wantBranch: the new branch always gets its own name.
func (s *SessionService) provisionWorktree(repoDir, root, wantBranch, wantBase string) (string, string, error) {
	if wantBranch != "" {
		wtPath := filepath.Join(root, wantBranch)
		if err := s.wt.WorktreeAdd(repoDir, wtPath, wantBranch, wantBase); err != nil {
			return "", "", err
		}
		return wtPath, wantBranch, nil
	}
	for range 20 {
		branch := utils.RandomCodename()
		wtPath := filepath.Join(root, branch)
		if _, err := os.Stat(wtPath); err == nil {
			continue
		}
		if err := s.wt.WorktreeAdd(repoDir, wtPath, branch, wantBase); err != nil {
			if strings.Contains(err.Error(), "already exists") {
				continue
			}
			return "", "", err
		}
		return wtPath, branch, nil
	}
	return "", "", errors.New("could not pick a unique worktree name; please retry")
}

func (s *SessionService) ListFiltered(f session.ListFilter) ([]types.SessionHeader, error) {
	return s.inner.ListFiltered(f)
}

func (s *SessionService) ListPage(f session.ListFilter) (list []types.SessionHeader, hasMore bool, err error) {
	return s.inner.ListPage(f)
}

func (s *SessionService) Load(sessionID string, limit int64, before int64) (*types.LoadedSession, error) {
	loaded, err := s.inner.Load(sessionID, limit, before)
	if err == nil && loaded != nil && loaded.Header.Cwd != "" {
		// Opening an existing session re-opens its project: same warm-up.
		fssvc.PrewarmFff(loaded.Header.Cwd)
	}
	return loaded, err
}

// LoadTurns is the turn-paged read behind the transcript endpoints.
func (s *SessionService) LoadTurns(sessionID string, limit int64, before int64, active, lazyScripts bool) (*session.LoadedTurns, error) {
	loaded, err := s.inner.LoadTurns(sessionID, limit, before, active, lazyScripts)
	if err == nil && loaded != nil && loaded.Header.Cwd != "" {
		fssvc.PrewarmFff(loaded.Header.Cwd)
	}
	return loaded, err
}

// HasMessage reports whether the session holds a stored message with this id.
func (s *SessionService) HasMessage(sessionID, messageID string) (bool, error) {
	return s.inner.HasMessage(sessionID, messageID)
}

func (s *SessionService) ToolResult(sessionID, messageID, callID string) (*consolev1.ToolResult, error) {
	return s.inner.ToolResult(sessionID, messageID, callID)
}

func (s *SessionService) ToolCall(sessionID, messageID, callID string) (*consolev1.ToolCall, error) {
	return s.inner.ToolCall(sessionID, messageID, callID)
}

func (s *SessionService) ListPrompts(sessionID string) ([]session.PromptEntry, error) {
	return s.inner.ListPrompts(sessionID)
}

func (s *SessionService) Header(sessionID string) (*types.SessionHeader, error) {
	return s.inner.Header(sessionID)
}

func (s *SessionService) HeaderIncludingDeleted(sessionID string) (*types.SessionHeader, error) {
	return s.inner.HeaderIncludingDeleted(sessionID)
}

func (s *SessionService) LoadIncludingDeleted(sessionID string, limit int64, before int64) (*types.LoadedSession, error) {
	return s.inner.LoadIncludingDeleted(sessionID, limit, before)
}

// Compaction checkpoint persistence (see services/session/compaction.go).
func (s *SessionService) SaveCompaction(sessionID string, c session.StoredCompaction) error {
	return s.inner.SaveCompaction(sessionID, c)
}

func (s *SessionService) LoadCompaction(sessionID string) (*session.StoredCompaction, error) {
	return s.inner.LoadCompaction(sessionID)
}

func (s *SessionService) SavePrompt(sessionID, state string) error {
	return s.inner.SavePrompt(sessionID, state)
}

func (s *SessionService) LoadPrompt(sessionID string) (string, error) {
	return s.inner.LoadPrompt(sessionID)
}

func (s *SessionService) SaveCompactionResume(sessionID, signature, resume string) error {
	return s.inner.SaveCompactionResume(sessionID, signature, resume)
}

func (s *SessionService) LoadSplit(sessionID string, q session.SplitQuery) ([]session.StoredSplit, error) {
	return s.inner.LoadSplit(sessionID, q)
}

// Cross-chat reference operations (see services/session/reference.go).
func (s *SessionService) ParseDollarRefs(text string) []string {
	return session.ParseDollarRefs(text)
}

func (s *SessionService) ResolveReference(currentSessionID, ref string) (*types.SessionHeader, error) {
	return s.inner.ResolveReference(currentSessionID, ref)
}

func (s *SessionService) ReadReferencedChat(currentSessionID, ref string, limit int, before int64) (string, string, string, int64, error) {
	return s.inner.ReadReferencedChat(currentSessionID, ref, limit, before)
}

// SoftDelete marks a session deleted (unconditional, idempotent success for
// known ids). When the session owns a clean
// worktree, the worktree and its branch are removed immediately as part of
// this call: no reason to make the user wait a week for disk space back on
// a worktree with nothing in it. A dirty worktree (uncommitted work) is
// left alone — the session still deletes, but the worktree and its branch
// stay on disk until permanent delete or the retention sweep. A branch with
// unique commits is likewise kept (safe `-d`). This is best-effort and
// never blocks or fails the delete itself.
func (s *SessionService) SoftDelete(sessionID string) (bool, error) {
	if err := s.inner.MoveOnly(sessionID); err != nil {
		return false, err
	}
	deleted, err := s.inner.SoftDelete(sessionID)
	if err != nil || !deleted {
		return deleted, err
	}
	if wt, wtErr := s.inner.WorktreeOf(sessionID); wtErr == nil && wt != nil {
		// Shared worktree (a fork claims the same path): never pull the
		// directory while another owner remains.
		if owners, err := s.inner.CountWorktreeOwners(wt.Path, sessionID); err != nil || owners > 0 {
			return true, nil
		}
		if dirty, dirtyErr := s.wt.IsDirty(wt.Path); dirtyErr == nil && !dirty {
			_ = s.wt.WorktreeRemove(wt.Repo, wt.Path, wt.Branch, false)
		}
		// Dirty (or undetermined) worktrees are left in place on purpose:
		// never silently destroy uncommitted work. They're cleaned up later
		// by permanent delete or the retention sweep.
	}
	return true, nil
}

func (s *SessionService) Restore(sessionID string) (bool, error) {
	return s.inner.Restore(sessionID)
}

// SetBusyCheck wires the run service's IsActive probe used by Settle's
// busy refusal. The run service already depends on this façade, so the
// probe arrives as a callback rather than an import.
func (s *SessionService) SetBusyCheck(fn func(id string) bool) {
	s.inner.SetBusyCheck(fn)
}

// Settle marks a session settled; refused with session.ErrSessionBusy while
// a run is in flight or a prompt is queued.
func (s *SessionService) Settle(sessionID string) (bool, error) {
	return s.inner.Settle(sessionID)
}

// Unsettle clears the settled mark. Succeeds for any known id.
func (s *SessionService) Unsettle(sessionID string) (bool, error) {
	if err := s.inner.MoveLock(sessionID); err != nil {
		return false, err
	}
	return s.inner.Unsettle(sessionID)
}

func (s *SessionService) ExpiredSettledSessions(cutoffMillis int64) ([]string, error) {
	return s.inner.ExpiredSettledSessions(cutoffMillis)
}

func (s *SessionService) ExpiredDeletedSessions(cutoffMillis int64) ([]string, error) {
	return s.inner.ExpiredDeletedSessions(cutoffMillis)
}

// PermanentDelete irreversibly removes an already soft-deleted session.
// Deleting from the trash (mobile + desktop) is an explicit, irreversible
// act: a worktree owned by the session is force-removed even when dirty
// (uncommitted changes) and its branch is force-deleted even when unmerged.
// Shared worktrees (forks) stay until the last owner deletes.
func (s *SessionService) PermanentDelete(sessionID string) (bool, error) {
	if err := s.inner.MoveOnly(sessionID); err != nil {
		return false, err
	}
	wt, err := s.inner.WorktreeOf(sessionID)
	if err != nil {
		return false, err
	}
	if wt != nil {
		if owners, err := s.inner.CountWorktreeOwners(wt.Path, sessionID); err == nil && owners > 0 {
			return s.inner.PermanentDelete(sessionID)
		}
		// Force: the user asked to destroy it from the trash page —
		// uncommitted work and unmerged branches go with it.
		if err := s.wt.WorktreeRemove(wt.Repo, wt.Path, wt.Branch, true); err != nil {
			return false, err
		}
	}
	bx, err := s.inner.BoxOf(sessionID)
	if err != nil {
		return false, err
	}
	if bx != nil {
		if err := boxsvc.Remove(bx.Path); err != nil {
			return false, err
		}
	}
	return s.inner.PermanentDelete(sessionID)
}

// OwnedWorktreePaths lists worktree dirs claimed by session rows (trash
// included) for orphan detection.
func (s *SessionService) OwnedWorktreePaths() ([]string, error) {
	return s.inner.OwnedWorktreePaths()
}

// Fork duplicates a session's history through messageID (inclusive) into a
// new idle session. A fork of a box session copies its box too, so the two
// experiments never share files. See session.Fork for the history copy scope.
func (s *SessionService) Fork(sourceID, messageID string) (types.SessionHeader, error) {
	if err := s.inner.MoveLock(sourceID); err != nil {
		return types.SessionHeader{}, err
	}
	source, err := s.inner.HeaderIncludingDeleted(sourceID)
	if err != nil {
		return types.SessionHeader{}, err
	}
	if source != nil && source.Box != nil && !boxsvc.Supported() {
		return types.SessionHeader{}, boxsvc.ErrUnsupported
	}
	header, err := s.inner.Fork(sourceID, messageID)
	if err != nil {
		return types.SessionHeader{}, err
	}
	if header.Box != nil {
		info, boxErr := boxsvc.Create(header.Box.Path)
		if boxErr != nil {
			_, _ = s.inner.PermanentDelete(header.ID)
			return types.SessionHeader{}, boxErr
		}
		b := types.SessionBox{Path: info.Path, Source: header.Box.Source, Name: info.Name()}
		if boxErr := s.inner.UpdateBox(header.ID, b); boxErr != nil {
			_ = boxsvc.Remove(info.Path)
			_, _ = s.inner.PermanentDelete(header.ID)
			return types.SessionHeader{}, boxErr
		}
		header.Cwd = info.Path
		header.Box = &b
	}
	if header.Cwd != "" {
		fssvc.PrewarmFff(header.Cwd)
	}
	return header, nil
}

// Moving a chat between servers (see services/session/move.go).
func (s *SessionService) MoveLock(sessionID string) error {
	return s.inner.MoveLock(sessionID)
}

func (s *SessionService) MoveOnly(sessionID string) error {
	return s.inner.MoveOnly(sessionID)
}

func (s *SessionService) MoveNote(sessionID string) string {
	return s.inner.MoveNote(sessionID)
}

func (s *SessionService) AboutMove(sessionID string) (*remote.ChatInfo, error) {
	return s.inner.AboutMove(sessionID)
}

func (s *SessionService) MarkMoved(sessionID string, to *remote.Moved) error {
	return s.inner.MarkMoved(sessionID, to)
}

func (s *SessionService) MovedChats() ([]remote.Moved, error) {
	return s.inner.MovedChats()
}

func (s *SessionService) RetireMoved(sessionID string, to remote.Moved) error {
	return s.inner.RetireMoved(sessionID, to)
}

func (s *SessionService) ReleaseBranch(repo, branch string) error {
	return s.inner.ReleaseBranch(repo, branch)
}

func (s *SessionService) PackForMove(ctx context.Context, sessionID, dir string) ([]remote.Item, error) {
	return s.inner.PackForMove(ctx, sessionID, dir)
}

func (s *SessionService) PrepareMoved(ctx context.Context, a *remote.Arrival) error {
	return s.inner.PrepareMoved(ctx, a)
}

func (s *SessionService) ActivateMoved(a *remote.Arrival, projectID string) error {
	err := s.inner.ActivateMoved(a, projectID)
	if err == nil && a.Cwd != "" {
		fssvc.PrewarmFff(a.Cwd)
	}
	return err
}

func (s *SessionService) DiscardMoved(a *remote.Arrival, projectID string) {
	s.inner.DiscardMoved(a, projectID)
}

func (s *SessionService) PublishUpdated(sessionID string) {
	s.inner.PublishUpdated(sessionID)
}

func (s *SessionService) UpdateTitle(sessionID, title string) error {
	return s.inner.UpdateTitle(sessionID, title)
}

func (s *SessionService) UpdateModel(sessionID, modelID, provider string) error {
	return s.inner.UpdateModel(sessionID, modelID, provider)
}

// UpdateCwd moves a session to a new working directory. projectGiven
// distinguishes an omitted projectId (false — keep the current link) from
// an explicit null (true with nil — drop to a scratchpad session).
func (s *SessionService) UpdateCwd(sessionID, cwd string, projectID *string, projectGiven bool) error {
	err := s.inner.UpdateCwd(sessionID, cwd, projectID, projectGiven)
	if err == nil && cwd != "" {
		// Session moved to another project root: warm that index too.
		fssvc.PrewarmFff(cwd)
	}
	return err
}

func (s *SessionService) UpdateApprovalMode(sessionID, approvalMode string) error {
	return s.inner.UpdateApprovalMode(sessionID, approvalMode)
}

// Search finds messages whose words contain every word of query. See
// session.Service.Search.
func (s *SessionService) Search(ctx context.Context, scope session.SearchScope, query string, opts session.SearchOptions) (*session.SearchResult, error) {
	return s.inner.Search(ctx, scope, query, opts)
}

// Capabilities lists the built-in capabilities switched on for a session.
func (s *SessionService) Capabilities(sessionID string) ([]string, error) {
	return s.inner.Capabilities(sessionID)
}

// AddCapability switches a built-in capability on for a session.
func (s *SessionService) AddCapability(sessionID, name string) error {
	return s.inner.AddCapability(sessionID, name)
}

func (s *SessionService) UpdateThinkingLevel(sessionID, thinkingLevel string) error {
	return s.inner.UpdateThinkingLevel(sessionID, thinkingLevel)
}

func (s *SessionService) SetPinned(sessionID string, pinned bool) error {
	return s.inner.SetPinned(sessionID, pinned)
}

func (s *SessionService) FinishRun(sessionID, status string) error {
	return s.inner.FinishRun(sessionID, status)
}

func (s *SessionService) MarkRead(sessionID string) (bool, error) {
	return s.inner.MarkRead(sessionID)
}

func (s *SessionService) MarkUnread(sessionID string) (bool, error) {
	return s.inner.MarkUnread(sessionID)
}

func (s *SessionService) Snooze(sessionID string, until int64) (bool, error) {
	return s.inner.Snooze(sessionID, until)
}

func (s *SessionService) Unsnooze(sessionID string) (bool, error) {
	return s.inner.Unsnooze(sessionID)
}

func (s *SessionService) ExpiredSnoozes() ([]string, error) {
	return s.inner.ExpiredSnoozes()
}

func (s *SessionService) UpdateStatus(sessionID, status string) error {
	return s.inner.UpdateStatus(sessionID, status)
}

func (s *SessionService) UpdateStatusOnly(sessionID, status string) error {
	return s.inner.UpdateStatusOnly(sessionID, status)
}

func (s *SessionService) ProjectByDir(dir string) (string, error) {
	return s.inner.ProjectByDir(dir)
}

func (s *SessionService) AppendMessage(sessionID string, msg types.AgentMessage) error {
	return s.inner.AppendMessage(sessionID, msg)
}

func (s *SessionService) AppendMessages(sessionID string, messages []types.AgentMessage) error {
	return s.inner.AppendMessages(sessionID, messages)
}

func (s *SessionService) UpdateMessage(sessionID, messageID string, data []byte) error {
	return s.inner.UpdateMessage(sessionID, messageID, data)
}

func (s *SessionService) AppendInterruptedResult(sessionID, assistantID string, msg types.AgentMessage) error {
	return s.inner.AppendInterruptedResult(sessionID, assistantID, msg)
}

func (s *SessionService) SaveSessionSuggestions(sessionID string, items []string) error {
	return s.inner.SaveSessionSuggestions(sessionID, items)
}

func (s *SessionService) GetSessionSuggestions(sessionID string) ([]string, error) {
	return s.inner.GetSessionSuggestions(sessionID)
}

func (s *SessionService) ClearSessionSuggestions(sessionID string) error {
	return s.inner.ClearSessionSuggestions(sessionID)
}

func (s *SessionService) RecordFileChange(sessionID string, change types.SessionFileChange) error {
	return s.inner.RecordFileChange(sessionID, change)
}

func (s *SessionService) GetSessionFileChangesWithoutDiff(sessionID string, turnIndex int) ([]types.SessionFileChange, error) {
	return s.inner.GetSessionFileChangesWithoutDiff(sessionID, turnIndex)
}

func (s *SessionService) GetFileChangeDiff(sessionID, path string, turnIndex int) (*string, error) {
	return s.inner.GetFileChangeDiff(sessionID, path, turnIndex)
}

func (s *SessionService) ClearSessionFileChanges(sessionID string) error {
	return s.inner.ClearSessionFileChanges(sessionID)
}

func (s *SessionService) SetFileChangeReviewed(sessionID, path string, turnIndex int, reviewed bool) error {
	return s.inner.SetFileChangeReviewed(sessionID, path, turnIndex, reviewed)
}

func (s *SessionService) SaveQueuedPrompt(sessionID string, qp types.QueuedPrompt) error {
	return s.inner.SaveQueuedPrompt(sessionID, qp)
}

func (s *SessionService) SaveQueuedPromptFirst(sessionID string, qp types.QueuedPrompt) error {
	return s.inner.SaveQueuedPromptFirst(sessionID, qp)
}

func (s *SessionService) ListQueuedPrompts(sessionID string) ([]types.QueuedPrompt, error) {
	return s.inner.ListQueuedPrompts(sessionID)
}

func (s *SessionService) PopQueuedPrompt(sessionID string) (*types.QueuedPrompt, error) {
	return s.inner.PopQueuedPrompt(sessionID)
}

func (s *SessionService) JoinQueuedPrompt(sessionID, queueID string, msg types.AgentMessage) (bool, error) {
	return s.inner.JoinQueuedPrompt(sessionID, queueID, msg)
}

func (s *SessionService) DeleteQueuedPrompt(sessionID, queueID string) (bool, error) {
	return s.inner.DeleteQueuedPrompt(sessionID, queueID)
}

func (s *SessionService) GetQueuedPrompt(sessionID string) (*types.QueuedPrompt, error) {
	return s.inner.GetQueuedPrompt(sessionID)
}

func (s *SessionService) ClearQueuedPrompt(sessionID string) (messageIDs []string, err error) {
	return s.inner.ClearQueuedPrompt(sessionID)
}

// StoreImage copies rendered-image bytes into the session's image store.
func (s *SessionService) StoreImage(sessionID string, body []byte) (string, error) {
	return s.inner.StoreImage(sessionID, body)
}

// CopyImagesInto re-stores a session's images in another session's store (fork).
func (s *SessionService) CopyImagesInto(srcID, dstID string) error {
	return s.inner.CopyImagesInto(srcID, dstID)
}

// Core session operations: create, list, load, soft delete.
package session

import (
	"database/sql"
	"errors"
	"fmt"
	"github.com/MoeForge/moego/json"
	"os"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// ErrSessionBusy refuses a settle: the session has a run in flight or a
// queued prompt, so it is not finished work. The routes layer maps it to 409.
var ErrSessionBusy = errors.New("session has an active run or queued prompt")

// ErrSessionSettled refuses marking a settled chat unread: settling files a
// chat away, so it is never unread. The routes layer maps it to 409.
var ErrSessionSettled = errors.New("session is settled")

// ErrCwdMissing rejects pointing a project session at a working directory
// that is no longer on disk (typically: the folder was deleted after the
// project was registered). Failing here beats a session whose every tool
// call and terminal spawn dies later. The routes layer maps it to 400.
var ErrCwdMissing = errors.New("working directory does not exist")

type Service struct {
	manager *db.DB
	// isBusy reports whether a run is in flight on a session. Wired by the
	// caller (the run service's IsActive) rather than imported, since run
	// already depends on this package.
	isBusy func(id string) bool
	// origin is the writing device id stamped on published events; empty for
	// server-initiated writes.
	origin string
}

func New(manager *db.DB) *Service {
	return &Service{manager: manager}
}

// WithOrigin returns a copy of the service that tags its events with the
// writing device. The manager and busy probe are shared; only the event origin
// differs. Callers that do not scope a request get the
// base service and publish without an origin.
func (s *Service) WithOrigin(origin string) *Service {
	if origin == "" {
		return s
	}
	clone := *s
	clone.origin = origin
	return &clone
}

// StorageDir returns the root storage directory for this session service.
func (s *Service) StorageDir() string {
	if s.manager != nil {
		return s.manager.StorageDir()
	}
	return utils.ConsoleStorageDir()
}

// SetBusyCheck wires the run-in-flight probe used by Settle. Called once at
// startup, after the run service exists; nil (tests) means never busy.
func (s *Service) SetBusyCheck(fn func(id string) bool) {
	s.isBusy = fn
	if s.manager != nil {
		s.manager.SetBusyCheck(fn)
	}
}

// Fallback model and provider used when Create is not given one.
const (
	DefaultFallbackModel    = "claude-opus-4-6-thinking"
	DefaultFallbackProvider = "antigravity"
)

// Create resolves defaults (model/provider/title/cwd/project,
// scratchpad for explicit-null projectId) then writes the index + meta rows.
func (s *Service) Create(opts types.CreateSessionOptions) (types.SessionHeader, error) {
	id := opts.ID
	// TitleFirst (not TrimSpace) so every stored title — created, generated,
	// or renamed — reads capitalized on desktop and mobile alike.
	title := utils.TitleFirst(opts.Title)
	if title == "" {
		title = "New Session"
	}
	modelID := opts.ModelID
	if modelID == "" {
		modelID = DefaultFallbackModel
	}
	provider := opts.Provider
	if provider == "" {
		provider = DefaultFallbackProvider
	}
	approvalMode := opts.ApprovalMode
	if approvalMode == "" {
		approvalMode = "plan-mode"
	}

	cwd := opts.Cwd
	var projectID *string
	if opts.ProjectNull {
		// Explicit null => scratchpad session, sandboxed cwd. The client's id is
		// kept so a launch whose reply was lost can be found; it names a folder,
		// so anything that is not a plain name is replaced.
		if id == "" || id != filepath.Base(id) || id == "." || id == ".." || strings.ContainsAny(id, `/\`) {
			id = utils.RandomID()
		}
		if cwd == "" {
			cwd = filepath.Join(utils.ConsoleStorageDir(), "scratch", id)
		}
		if err := os.MkdirAll(cwd, 0o755); err != nil {
			return types.SessionHeader{}, err
		}
	} else {
		if cwd == "" {
			if wd, err := os.Getwd(); err == nil {
				cwd = wd
			}
		}
		if cwd != "" {
			if _, err := os.Stat(cwd); err != nil {
				return types.SessionHeader{}, fmt.Errorf("%w: %s", ErrCwdMissing, cwd)
			}
		}
		if opts.ProjectID != nil {
			projectID = opts.ProjectID
		} else if cwd != "" {
			if found, err := s.projectByDir(cwd); err == nil && found != "" {
				projectID = &found
			}
		}
	}
	if id == "" {
		id = utils.RandomID()
	}
	now := utils.NowMillis()

	if _, err := s.manager.Global().Exec(`
		INSERT INTO sessions
			(id, title, cwd, project_id, model_id, provider, message_count, status, approval_mode, thinking_level, created_at, updated_at,
				worktree_path, worktree_branch, worktree_repo, box_path, box_source, box_name, parent_session_id, pilot, temporary, auto_settle_days)
		VALUES (?, ?, ?, ?, ?, ?, 0, 'idle', ?, ?, ?, ?,
			?, ?, ?, ?, ?, ?, ?, ?, ?, NULLIF(?, 0))`,
		id, title, cwd, projectID, modelID, provider, approvalMode, opts.ThinkingLevel, now, now,
		worktreeCol(opts.ResolvedWorktree, func(w *types.SessionWorktree) string { return w.Path }),
		worktreeCol(opts.ResolvedWorktree, func(w *types.SessionWorktree) string { return w.Branch }),
		worktreeCol(opts.ResolvedWorktree, func(w *types.SessionWorktree) string { return w.Repo }),
		boxCol(opts.ResolvedBox, func(b *types.SessionBox) string { return b.Path }),
		boxCol(opts.ResolvedBox, func(b *types.SessionBox) string { return b.Source }),
		boxCol(opts.ResolvedBox, func(b *types.SessionBox) string { return b.Name }),
		opts.ParentSessionID, opts.Pilot, opts.Temporary, opts.AutoSettleDays,
	); err != nil {
		return types.SessionHeader{}, err
	}

	conn, err := s.manager.Session(id, derefString(projectID))
	if err != nil {
		return types.SessionHeader{}, err
	}
	if _, err := conn.Exec(`
		INSERT INTO session_meta
			(id, title, cwd, project_id, model_id, provider, approval_mode, thinking_level, created_at, updated_at)
		VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
		title, cwd, projectID, modelID, provider, approvalMode, opts.ThinkingLevel, now, now,
	); err != nil {
		return types.SessionHeader{}, err
	}
	s.publishCreated(id)
	if opts.ParentSessionID != nil {
		s.PublishChildren(*opts.ParentSessionID)
	}

	return types.SessionHeader{
		ID: id, Title: title, Cwd: cwd, ProjectID: projectID,
		ModelID: modelID, Provider: provider, ApprovalMode: approvalMode,
		ThinkingLevel: opts.ThinkingLevel,
		CreatedAt:     now, UpdatedAt: now, MessageCount: 0, Status: "idle",
		Worktree:        opts.ResolvedWorktree,
		Box:             opts.ResolvedBox,
		ParentSessionID: opts.ParentSessionID,
		Temporary:       opts.Temporary,
		Pilot:           opts.Pilot,
	}, nil
}

// worktreeCol extracts one worktree column for INSERT, or nil (NULL) when
// the session owns no worktree.
func worktreeCol(w *types.SessionWorktree, pick func(*types.SessionWorktree) string) any {
	if w == nil {
		return nil
	}
	return pick(w)
}

func boxCol(b *types.SessionBox, pick func(*types.SessionBox) string) any {
	if b == nil {
		return nil
	}
	return pick(b)
}

// ListFilter holds the options for ListFiltered.
type ListFilter struct {
	Cwd         string
	ProjectID   string
	Query       string
	OnlyDeleted bool
	// IncludeDeleted drops the deleted filter entirely, listing live and
	// trashed sessions together. Ignored when OnlyDeleted is set.
	IncludeDeleted bool
	// ids, when set, are the only sessions to list.
	ids []string
}

// otherProject is whether the session is in a project that its parent does not
// have now: neither the parent's own nor, for a pilot, one of its list.
const otherProject = `parent_session_id IS NOT NULL
	AND (SELECT p.project_id FROM sessions p WHERE p.id = sessions.parent_session_id) IS NOT project_id
	AND NOT EXISTS (SELECT 1 FROM pilot_projects l WHERE l.session_id = sessions.parent_session_id AND l.project_id = sessions.project_id)`

// pilotProjects is a pilot's list of projects, comma separated, or NULL.
const pilotProjects = `CASE WHEN pilot = 1 THEN (
	SELECT group_concat(project_id) FROM (
		SELECT project_id FROM pilot_projects l WHERE l.session_id = sessions.id ORDER BY position)) END`

const sessionColumns = `id, title, cwd, project_id, model_id, provider, approval_mode,
	thinking_level, pinned_at, settled_at, snoozed_until, created_at, updated_at, message_count, status, deleted_at,
	worktree_path, worktree_branch, worktree_repo, box_path, box_source, box_name, last_activity_at, last_read_at,
	parent_session_id, ` + otherProject + `, temporary, pilot, ` + pilotProjects

// sessionListColumns is the subset the sidebar list and its unread derivation
// need. Header reads use sessionColumns, which also carries model settings.
const sessionListColumns = `id, title, cwd, project_id, pinned_at, settled_at, snoozed_until,
	last_activity_at, last_read_at, created_at, updated_at, message_count, status, deleted_at,
	worktree_path, worktree_branch, worktree_repo, box_path, box_source, box_name, provider,
	parent_session_id, ` + otherProject + `, temporary, pilot, ` + pilotProjects

const sessionListOrder = `ORDER BY pinned_at IS NULL, pinned_at DESC, updated_at DESC`

// ListFiltered lists sessions: limit 100, pinned first (most recently
// pinned), then newest first. Cwd takes precedence over projectId, deleted
// filter flips the condition, and Query filters title with case-insensitive LIKE.
func (s *Service) ListFiltered(f ListFilter) ([]types.SessionHeader, error) {
	return s.listSessions(f, sessionListOrder, sessionListLimit)
}

const sessionListLimit = 100

// ListPage is ListFiltered that also says whether more sessions match than it
// returned. With the Pilot experiment on, a list that is neither a search nor the
// trash is limited by family instead.
func (s *Service) ListPage(f ListFilter) (list []types.SessionHeader, hasMore bool, err error) {
	if PilotEnabled() && !f.OnlyDeleted && !f.IncludeDeleted && strings.TrimSpace(f.Query) == "" {
		if f.ids, hasMore, err = s.familyPage(f, sessionListLimit); err != nil {
			return nil, false, err
		}
		list, err = s.listSessions(f, sessionListOrder, -1)
		return list, hasMore, err
	}
	list, err = s.listSessions(f, sessionListOrder, sessionListLimit+1)
	if len(list) > sessionListLimit {
		return list[:sessionListLimit], true, err
	}
	return list, false, err
}

// familyPage picks the sessions of a list by family, a top-level session with all
// it started: the limit families that were pinned or active last, and every
// pilot's. So the sessions that a pilot starts never push other chats off the
// list. With a cwd or project, a family counts when any of it matches.
func (s *Service) familyPage(f ListFilter, limit int) (ids []string, more bool, err error) {
	matches, args := "1", []any{}
	if f.Cwd != "" {
		matches, args = "cwd = ?", append(args, f.Cwd, f.Cwd)
	} else if f.ProjectID != "" {
		matches, args = "project_id IS ?", append(args, f.ProjectID, f.ProjectID)
	}
	rows, err := s.manager.Global().Query(`
		WITH RECURSIVE family(id, root, updated_at, pinned_at, pilot, matches) AS (
			SELECT id, id, updated_at, pinned_at, pilot, `+matches+` FROM sessions
			WHERE temporary = 0 AND deleted_at IS NULL AND NOT EXISTS (
				SELECT 1 FROM sessions p WHERE p.id = sessions.parent_session_id AND p.temporary = 0 AND p.deleted_at IS NULL)
			UNION ALL
			SELECT c.id, f.root, c.updated_at, c.pinned_at, c.pilot, `+matches+`
			FROM family f JOIN sessions c ON c.parent_session_id = f.id
			WHERE c.temporary = 0 AND c.deleted_at IS NULL
		), ranked AS (
			SELECT json_group_array(id) AS ids, MAX(pilot) AS pilot, ROW_NUMBER() OVER (
				PARTITION BY MAX(pilot)
				ORDER BY MAX(pinned_at) IS NULL, MAX(pinned_at) DESC, MAX(updated_at) DESC) AS place
			FROM family GROUP BY root HAVING MAX(matches) = 1
		)
		SELECT ids, pilot = 1 OR place <= ? FROM ranked WHERE pilot = 1 OR place <= ?`, append(args, limit, limit+1)...)
	if err != nil {
		return nil, false, err
	}
	defer rows.Close()
	ids = []string{}
	for rows.Next() {
		var list string
		var listed bool
		if err := rows.Scan(&list, &listed); err != nil {
			return nil, false, err
		}
		if !listed {
			more = true
			continue
		}
		var members []string
		if err := json.Unmarshal([]byte(list), &members); err != nil {
			return nil, false, err
		}
		ids = append(ids, members...)
	}
	return ids, more, rows.Err()
}

// listSessions lists the matching sessions in the given order; a negative limit
// means all of them. Temporary ones are never among them.
func (s *Service) listSessions(f ListFilter, order string, limit int) ([]types.SessionHeader, error) {
	whereClauses := []string{"temporary = 0"}
	var args []any

	switch {
	case f.OnlyDeleted:
		whereClauses = append(whereClauses, "deleted_at IS NOT NULL")
	case f.IncludeDeleted:
		// no deleted_at filter
	default:
		whereClauses = append(whereClauses, "deleted_at IS NULL")
	}

	if f.ids != nil {
		ids, err := json.Marshal(f.ids)
		if err != nil {
			return nil, err
		}
		whereClauses = append(whereClauses, "id IN (SELECT value FROM json_each(?))")
		args = append(args, string(ids))
	}
	if f.Cwd != "" {
		whereClauses = append(whereClauses, "cwd = ?")
		args = append(args, f.Cwd)
	} else if f.ProjectID != "" {
		whereClauses = append(whereClauses, "project_id = ?")
		args = append(args, f.ProjectID)
	}

	if q := strings.TrimSpace(f.Query); q != "" {
		whereClauses = append(whereClauses, "LOWER(title) LIKE LOWER(?)")
		args = append(args, "%"+q+"%")
	}

	args = append(args, limit)
	query := fmt.Sprintf(`
		SELECT %s
		FROM sessions WHERE %s %s LIMIT ?`,
		sessionListColumns,
		strings.Join(whereClauses, " AND "),
		order,
	)
	rows, err := s.manager.Global().Query(query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	return scanSessionListRows(rows)
}

// OwnedWorktreePaths lists every worktree_path claimed by a session row
// (including soft-deleted ones — trash still owns its worktree). Used for
// orphan detection: dirs under the worktree root with no owner are orphans.
func (s *Service) OwnedWorktreePaths() ([]string, error) {
	rows, err := s.manager.Global().Query(
		`SELECT DISTINCT worktree_path FROM sessions WHERE worktree_path IS NOT NULL`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := make([]string, 0)
	for rows.Next() {
		var p string
		if err := rows.Scan(&p); err != nil {
			return nil, err
		}
		if p != "" {
			out = append(out, p)
		}
	}
	return out, rows.Err()
}

func scanSessionRows(rows *sql.Rows) ([]types.SessionHeader, error) {
	out := make([]types.SessionHeader, 0)
	for rows.Next() {
		var h types.SessionHeader
		var projectID, thinkingLevel, parentID sql.NullString
		var pinnedAt, settledAt, snoozedUntil, deletedAt, lastActivityAt, lastReadAt sql.NullInt64
		var wtPath, wtBranch, wtRepo sql.NullString
		var bxPath, bxSource, bxName, projectList sql.NullString
		if err := rows.Scan(&h.ID, &h.Title, &h.Cwd, &projectID, &h.ModelID, &h.Provider,
			&h.ApprovalMode, &thinkingLevel, &pinnedAt, &settledAt, &snoozedUntil, &h.CreatedAt, &h.UpdatedAt, &h.MessageCount, &h.Status, &deletedAt,
			&wtPath, &wtBranch, &wtRepo, &bxPath, &bxSource, &bxName, &lastActivityAt, &lastReadAt,
			&parentID, &h.OtherProject, &h.Temporary, &h.Pilot, &projectList); err != nil {
			return nil, err
		}
		if thinkingLevel.Valid && thinkingLevel.String != "" {
			v := thinkingLevel.String
			h.ThinkingLevel = &v
		}
		fillSessionHeader(&h, projectID, parentID, pinnedAt, settledAt, snoozedUntil, deletedAt, lastActivityAt, lastReadAt, wtPath, wtBranch, wtRepo, bxPath, bxSource, bxName)
		h.PilotProjectIDs = pilotProjectIDs(h, projectList)
		h.Unread = IsUnread(h)
		out = append(out, h)
	}
	return out, rows.Err()
}

func scanSessionListRows(rows *sql.Rows) ([]types.SessionHeader, error) {
	out := make([]types.SessionHeader, 0)
	for rows.Next() {
		var h types.SessionHeader
		var projectID, parentID sql.NullString
		var pinnedAt, settledAt, snoozedUntil, lastActivityAt, lastReadAt, deletedAt sql.NullInt64
		var wtPath, wtBranch, wtRepo sql.NullString
		var bxPath, bxSource, bxName, projectList sql.NullString
		if err := rows.Scan(&h.ID, &h.Title, &h.Cwd, &projectID, &pinnedAt, &settledAt, &snoozedUntil,
			&lastActivityAt, &lastReadAt, &h.CreatedAt, &h.UpdatedAt, &h.MessageCount, &h.Status, &deletedAt,
			&wtPath, &wtBranch, &wtRepo, &bxPath, &bxSource, &bxName, &h.Provider,
			&parentID, &h.OtherProject, &h.Temporary, &h.Pilot, &projectList); err != nil {
			return nil, err
		}
		fillSessionHeader(&h, projectID, parentID, pinnedAt, settledAt, snoozedUntil, deletedAt, lastActivityAt, lastReadAt, wtPath, wtBranch, wtRepo, bxPath, bxSource, bxName)
		h.PilotProjectIDs = pilotProjectIDs(h, projectList)
		h.Unread = IsUnread(h)
		out = append(out, h)
	}
	return out, rows.Err()
}

// pilotProjectIDs is a pilot's projects, its own first even when none were saved.
func pilotProjectIDs(h types.SessionHeader, list sql.NullString) []string {
	if !h.Pilot || h.ProjectID == nil {
		return nil
	}
	ids := []string{*h.ProjectID}
	for _, id := range strings.Split(list.String, ",") {
		if id != "" && id != *h.ProjectID {
			ids = append(ids, id)
		}
	}
	return ids
}

func fillSessionHeader(h *types.SessionHeader, projectID, parentID sql.NullString, pinnedAt, settledAt, snoozedUntil, deletedAt, lastActivityAt, lastReadAt sql.NullInt64, wtPath, wtBranch, wtRepo, bxPath, bxSource, bxName sql.NullString) {
	if projectID.Valid && projectID.String != "" && projectID.String != "scratch" {
		id := projectID.String
		h.ProjectID = &id
	}
	if parentID.Valid && parentID.String != "" {
		v := parentID.String
		h.ParentSessionID = &v
	}
	if pinnedAt.Valid {
		v := pinnedAt.Int64
		h.PinnedAt = &v
	}
	if deletedAt.Valid {
		v := deletedAt.Int64
		h.DeletedAt = &v
	}
	if settledAt.Valid {
		v := settledAt.Int64
		h.SettledAt = &v
	}
	if snoozedUntil.Valid {
		v := snoozedUntil.Int64
		h.SnoozedUntil = &v
	}
	if lastActivityAt.Valid {
		v := lastActivityAt.Int64
		h.LastActivityAt = &v
	}
	if lastReadAt.Valid {
		v := lastReadAt.Int64
		h.LastReadAt = &v
	}
	if wtPath.Valid && wtPath.String != "" {
		h.Worktree = &types.SessionWorktree{
			Path:   wtPath.String,
			Branch: wtBranch.String,
			Repo:   wtRepo.String,
		}
	}
	if bxPath.Valid && bxPath.String != "" {
		h.Box = &types.SessionBox{
			Path:   bxPath.String,
			Source: bxSource.String,
			Name:   bxName.String,
		}
	}
}

// Load reads the header from the global index and history from the
// per-session DB. Pagination uses a rowid cursor,
// newest page first, limit <= 0 means all messages. Messages are the stored
// content JSON with createdAt injected, exactly as the desktop parses them.
func (s *Service) Load(sessionID string, limit int64, before int64) (*types.LoadedSession, error) {
	return s.load(sessionID, limit, before, false)
}

// LoadIncludingDeleted is Load for soft-deleted (trashed) sessions too:
// sessions.read uses it to open a chat that search found in the trash.
// Unknown ids still return nil.
func (s *Service) LoadIncludingDeleted(sessionID string, limit int64, before int64) (*types.LoadedSession, error) {
	return s.load(sessionID, limit, before, true)
}

// openForRead resolves a session's header and opens its database. A nil
// header means the session is unknown (or trashed, unless includeDeleted).
func (s *Service) openForRead(sessionID string, includeDeleted bool) (*types.SessionHeader, *sql.DB, error) {
	rows, err := s.manager.Global().Query(`
		SELECT `+sessionColumns+`
		FROM sessions WHERE id = ?`, sessionID)
	if err != nil {
		return nil, nil, err
	}
	headers, err := scanSessionRows(rows)
	rows.Close()
	if err != nil {
		return nil, nil, err
	}
	if len(headers) == 0 || (!includeDeleted && headers[0].DeletedAt != nil) {
		return nil, nil, nil
	}
	conn, err := s.manager.Session(sessionID, projectIDFrom(headers[0].ProjectID))
	if err != nil {
		return nil, nil, err
	}
	return &headers[0], conn, nil
}

func (s *Service) load(sessionID string, limit int64, before int64, includeDeleted bool) (*types.LoadedSession, error) {
	header, conn, err := s.openForRead(sessionID, includeDeleted)
	if err != nil || header == nil {
		return nil, err
	}
	headers := []types.SessionHeader{*header}

	query := `SELECT skeleton, created_at, rowid, id, split_state FROM messages`
	var args []any
	if before > 0 {
		query += ` WHERE rowid < ?`
		args = append(args, before)
	}
	query += ` ORDER BY rowid DESC`
	if limit > 0 {
		query += ` LIMIT ?`
		args = append(args, limit+1)
	}
	msgRows, err := conn.Query(query, args...)
	if err != nil {
		return nil, err
	}
	fetched := make([]storedRow, 0)
	for msgRows.Next() {
		var r storedRow
		if err := msgRows.Scan(&r.skeleton, &r.createdAt, &r.rowid, &r.id, &r.state); err != nil {
			msgRows.Close()
			return nil, err
		}
		fetched = append(fetched, r)
	}
	err = msgRows.Err()
	// Close before reading parts: the session database has one connection, so a
	// second query while these rows are open would wait on itself forever.
	msgRows.Close()
	if err != nil {
		return nil, err
	}

	hasMore := limit > 0 && int64(len(fetched)) > limit
	if hasMore {
		fetched = fetched[:limit]
	}
	// Oldest first for display. Split messages are rebuilt from their parts;
	// a row that cannot be rebuilt is skipped (it is logged in materialize).
	bodies := s.materialize(sessionID, projectIDFrom(headers[0].ProjectID), conn, fetched, true)
	messages := make([]json.RawMessage, 0, len(fetched))
	for i := len(fetched) - 1; i >= 0; i-- {
		if bodies[i] == "" {
			continue
		}
		messages = append(messages, withCreatedAt(bodies[i], fetched[i].createdAt, fetched[i].id))
	}
	result := &types.LoadedSession{Header: headers[0], Messages: messages, HasMore: hasMore}
	if hasMore && len(fetched) > 0 {
		cursor := fetched[len(fetched)-1].rowid
		result.NextCursor = &cursor
	}
	return result, nil
}

// withCreatedAt injects createdAt (the row's created_at) into a stored
// message object. Non-object payloads pass through untouched.
//
// Timestamps inject as protojson strings and the row id as a string: the
// canonical shape carries both on the wrapper, absent at persist time. The
// client keys composer history recall off a user message's id so it can
// re-stage that message's image attachments; the stored payload carries
// only the role-specific fields, so without this every loaded message
// would arrive id-less.
func withCreatedAt(content string, createdAt int64, id string) json.RawMessage {
	var obj map[string]any
	if err := json.Unmarshal([]byte(content), &obj); err != nil {
		return json.RawMessage(content)
	}
	obj["createdAt"] = strconv.FormatInt(createdAt, 10)
	if id != "" {
		obj["id"] = id
	}
	out, err := json.Marshal(obj)
	if err != nil {
		return json.RawMessage(content)
	}
	return out
}

// SoftDelete marks a session deleted; retention purge is 7 days. It
// succeeds unconditionally and idempotently for known ids.
func (s *Service) SoftDelete(sessionID string) (bool, error) {
	now := utils.NowMillis()
	res, err := s.manager.Global().Exec(
		`UPDATE sessions SET deleted_at = ?, updated_at = ? WHERE id = ?`,
		now, now, sessionID)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		_, _ = s.manager.Global().Exec(`DELETE FROM automations WHERE session_id = ?`, sessionID)
		_, _ = s.manager.Global().Exec(`DELETE FROM webhook_subscriptions WHERE session_id = ?`, sessionID)
		s.publishDeleted(sessionID)
		s.PublishToStarters(sessionID)
	}
	return n > 0, nil
}

// Settle marks a session settled: finished enough to sit in the collapsed
// Settled section, but kept. Idempotent — an already-settled session keeps
// its original settled_at, so its position in the section does not jump — and
// settling does not touch updated_at, because settling is not activity. A
// session with a run in flight or a queued prompt is refused with
// ErrSessionBusy: settling is for finished work. Settling unpins: pinned and
// settled are mutually exclusive.
func (s *Service) Settle(sessionID string) (bool, error) {
	if s.isBusy != nil && s.isBusy(sessionID) {
		return false, ErrSessionBusy
	}
	if qp, err := s.GetQueuedPrompt(sessionID); err == nil && qp != nil {
		return false, ErrSessionBusy
	}
	res, err := s.manager.Global().Exec(
		`UPDATE sessions SET settled_at = COALESCE(settled_at, ?), pinned_at = NULL, snoozed_until = NULL WHERE id = ?`,
		utils.NowMillis(), sessionID)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		s.publishUpdated(sessionID)
	}
	return n > 0, nil
}

// Unsettle clears the settled mark. It succeeds for any known id, even one
// that was not settled, and has no busy limit: a settled chat is idle by
// definition.
func (s *Service) Unsettle(sessionID string) (bool, error) {
	res, err := s.manager.Global().Exec(
		`UPDATE sessions SET auto_settle_from = CASE WHEN settled_at IS NULL THEN auto_settle_from ELSE ? END, settled_at = NULL WHERE id = ?`,
		utils.NowMillis(), sessionID)
	if err != nil {
		return false, err
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		s.publishUpdated(sessionID)
	}
	return n > 0, nil
}

// UpdateTitle sets the session title in the global index and the
// per-session meta row. The incoming title is normalized like Create's, so
// a rename can't reintroduce a lowercase first letter.
func (s *Service) UpdateTitle(sessionID, title string) error {
	title = utils.TitleFirst(title)
	// A stored title is never empty (same default as Create), so clients
	// render it as-is with no fallback of their own.
	if title == "" {
		title = "New Session"
	}
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil {
		return err
	}
	if !ok {
		return nil
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return err
	}
	now := utils.NowMillis()
	if _, err := conn.Exec(`UPDATE session_meta SET title = ?, updated_at = ? WHERE id = 1`, title, now); err != nil {
		return err
	}
	if _, err := s.manager.Global().Exec(`UPDATE sessions SET title = ?, updated_at = ? WHERE id = ?`, title, now, sessionID); err != nil {
		return err
	}
	s.publishUpdated(sessionID)
	return nil
}

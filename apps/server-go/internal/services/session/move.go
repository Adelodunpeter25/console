// Moving a chat to or from another server: which chats are elsewhere, and what
// a chat consists of on disk and in the global database.
package session

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"sort"
	"strings"
	"sync"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// held are the chats that are being copied to another server, with its name.
// Once the copy is complete the mark in the database takes over.
var held sync.Map

// HoldForMove locks a chat until ReleaseMove. It returns false when it is
// locked already.
func HoldForMove(sessionID, server string) bool {
	_, taken := held.LoadOrStore(sessionID, server)
	return !taken
}

func ReleaseMove(sessionID string) { held.Delete(sessionID) }

// MoveLock returns the error for work on a chat that is on another server or on
// its way there, and nil for any other chat.
func (s *Service) MoveLock(sessionID string) error {
	if server, ok := held.Load(sessionID); ok {
		return remote.MovingError(server.(string))
	}
	to, _, err := s.moveMarks(sessionID)
	if err != nil {
		return err
	}
	if to != nil {
		return remote.MovedError(*to)
	}
	return nil
}

// MoveOnly is MoveLock for a chat on its way. One that has arrived may be
// deleted here.
func (s *Service) MoveOnly(sessionID string) error {
	err := s.MoveLock(sessionID)
	var lock *remote.MoveError
	if errors.As(err, &lock) && lock.Code == "moved" {
		return nil
	}
	return err
}

// movedFrom is what is kept about a chat that came from another server.
type movedFrom struct {
	remote.Origin
	Note string `json:"note"`
}

func (s *Service) moveMarks(sessionID string) (to *remote.Moved, from *movedFrom, err error) {
	var rawTo, rawFrom sql.NullString
	err = s.manager.Global().QueryRow(`SELECT moved_to, moved_from FROM sessions WHERE id = ?`, sessionID).Scan(&rawTo, &rawFrom)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, nil, nil
	}
	if err == nil && rawTo.String != "" {
		err = json.Unmarshal([]byte(rawTo.String), &to)
	}
	if err == nil && rawFrom.String != "" {
		err = json.Unmarshal([]byte(rawFrom.String), &from)
	}
	return to, from, err
}

// AboutMove describes a chat for a move, deleted or not.
func (s *Service) AboutMove(sessionID string) (*remote.ChatInfo, error) {
	h, err := s.HeaderIncludingDeleted(sessionID)
	if err != nil || h == nil {
		return nil, err
	}
	to, from, err := s.moveMarks(sessionID)
	if err != nil {
		return nil, err
	}
	out := &remote.ChatInfo{Cwd: h.Cwd, Provider: h.Provider, Model: h.ModelID, Moved: to,
		Scratch: h.ProjectID == nil && underDir(filepath.Join(s.StorageDir(), "scratch"), h.Cwd)}
	if from != nil {
		out.MovedFrom = &from.Origin
	}
	return out, nil
}

// MoveNote is what the agent of a chat that came from another server has to
// know, or "".
func (s *Service) MoveNote(sessionID string) string {
	_, from, err := s.moveMarks(sessionID)
	if err != nil || from == nil {
		return ""
	}
	return from.Note
}

// MarkMoved records where a chat went, or with nil that it is in use here again.
func (s *Service) MarkMoved(sessionID string, to *remote.Moved) error {
	var raw any
	if to != nil {
		text, err := json.Marshal(to)
		if err != nil {
			return err
		}
		raw = string(text)
	}
	_, err := s.manager.Global().Exec(`UPDATE sessions SET moved_to = ? WHERE id = ?`, raw, sessionID)
	return err
}

func (s *Service) MovedChats() ([]remote.Moved, error) {
	rows, err := s.manager.Global().Query(`SELECT moved_to FROM sessions WHERE moved_to IS NOT NULL ORDER BY updated_at DESC`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := []remote.Moved{}
	for rows.Next() {
		var raw string
		var to remote.Moved
		if err := rows.Scan(&raw); err != nil {
			return nil, err
		}
		if err := json.Unmarshal([]byte(raw), &to); err != nil {
			return nil, err
		}
		out = append(out, to)
	}
	return out, rows.Err()
}

// RetireMoved deletes a chat that is in use on another server now, as SoftDelete
// does. Its worktree stays until the chat is deleted for good, in case the other
// copy is lost.
func (s *Service) RetireMoved(sessionID string, to remote.Moved) error {
	raw, err := json.Marshal(to)
	if err != nil {
		return err
	}
	tx, err := s.manager.Global().Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	now := utils.NowMillis()
	if _, err := tx.Exec(`UPDATE sessions SET moved_to = ?, deleted_at = ?, updated_at = ? WHERE id = ?`, string(raw), now, now, sessionID); err != nil {
		return err
	}
	for _, table := range []string{"automations", "webhook_subscriptions", "github_ci_watches"} {
		if _, err := tx.Exec(`DELETE FROM `+table+` WHERE session_id = ?`, sessionID); err != nil {
			return err
		}
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	s.publishDeleted(sessionID)
	return nil
}

// ReleaseBranch makes deleted chats forget that they own a branch, which a chat
// that came from another server uses now.
func (s *Service) ReleaseBranch(repo, branch string) error {
	rows, err := s.manager.Global().Query(`SELECT id, worktree_repo FROM sessions WHERE worktree_branch = ? AND worktree_repo IS NOT NULL`, branch)
	if err != nil {
		return err
	}
	var ids []string
	for rows.Next() {
		var id, at string
		if err := rows.Scan(&id, &at); err != nil {
			rows.Close()
			return err
		}
		if at == repo || underDir(repo, at) {
			ids = append(ids, id)
		}
	}
	err = rows.Err()
	rows.Close()
	if err != nil {
		return err
	}
	for _, id := range ids {
		if _, err := s.manager.Global().Exec(`UPDATE sessions SET worktree_branch = '' WHERE id = ?`, id); err != nil {
			return err
		}
	}
	return nil
}

// movedTables are the rows about a chat outside its own database that go along.
// newID tables have an id of their own, which must not repeat on that server.
var movedTables = []struct {
	name  string
	newID bool
}{{"automations", true}, {"github_ci_watches", true}, {"session_pull_requests", false}, {"chat_drafts", false}}

// notCarried are the columns of a chat that belong to the server it is on.
var notCarried = []string{"id", "cwd", "project_id", "deleted_at", "worktree_path", "worktree_branch", "worktree_repo",
	"box_path", "box_source", "box_name", "moved_to", "moved_from", "parent_session_id", "auto_wakes", "held", "session_provider", "session_model_id"}

// movedFile is an attachment: the path that messages name it by, and its name
// in the archive, under uploads or pastes.
type movedFile struct {
	Old  string `json:"old"`
	Name string `json:"name"`
}

// movedChat is chat.json in the archive.
type movedChat struct {
	ID      string                      `json:"id"`
	Session map[string]any              `json:"session"`
	Tables  map[string][]map[string]any `json:"tables"`
	Files   []movedFile                 `json:"files"`
}

// PackForMove lists all that belongs to a chat, for the archive.
func (s *Service) PackForMove(ctx context.Context, sessionID, dir string) ([]remote.Item, error) {
	projectID, ok, err := s.projectIDBySession(sessionID)
	if err != nil || !ok {
		return nil, errors.Join(err, fmt.Errorf("chat %s is gone", sessionID))
	}
	conn, err := s.manager.Session(sessionID, projectID)
	if err != nil {
		return nil, err
	}
	copied := filepath.Join(dir, "chat.db")
	if _, err := conn.ExecContext(ctx, `VACUUM INTO ?`, copied); err != nil {
		return nil, err
	}
	out := movedChat{ID: sessionID, Tables: map[string][]map[string]any{}}
	rows, err := s.rowsOf("sessions", "id", sessionID)
	if err != nil {
		return nil, err
	}
	if len(rows) != 1 {
		return nil, fmt.Errorf("chat %s is gone", sessionID)
	}
	out.Session = rows[0]
	for _, t := range movedTables {
		if out.Tables[t.name], err = s.rowsOf(t.name, "session_id", sessionID); err != nil {
			return nil, err
		}
	}
	items := []remote.Item{{Name: "chat/chat.db", Path: copied}}
	add := func(kind, at, name string) {
		out.Files = append(out.Files, movedFile{Old: at, Name: kind + "/" + filepath.ToSlash(name)})
		items = append(items, remote.Item{Name: "chat/" + kind + "/" + filepath.ToSlash(name), Path: at})
	}
	for kind, root := range map[string]string{"uploads": utils.UploadsDir(), "pastes": utils.PastesDir()} {
		if err := attachments(filepath.Join(root, sessionID), sessionID, false, func(at, name string) { add(kind, at, name) }); err != nil {
			return nil, err
		}
		if err := attachments(filepath.Join(root, utils.UnsentUploadID), sessionID, true, func(at, name string) { add(kind, at, name) }); err != nil {
			return nil, err
		}
	}
	storage := s.manager.StorageDir()
	if images := utils.SessionImagesDir(storage, projectID, sessionID); isFolder(images) {
		items = append(items, remote.Item{Name: "chat/images", Path: images})
	}
	// Artifacts belong to the project. The ones this chat made go along.
	for _, m := range artifactsIn(utils.ProjectArtifactsDir(storage, projectID)) {
		if m.text("session") != sessionID {
			continue
		}
		add("artifacts", m.path(m.ext()), m.slug+m.ext())
		// Whoever holds the share token can change the public page, so it stays.
		delete(m.fields, "share")
		raw, err := json.Marshal(m.fields)
		if err != nil {
			return nil, err
		}
		about := filepath.Join(dir, "artifact-"+m.slug+".json")
		if err := os.WriteFile(about, raw, 0o600); err != nil {
			return nil, err
		}
		add("artifacts", about, m.slug+".json")
	}
	raw, err := json.Marshal(out)
	if err != nil {
		return nil, err
	}
	about := filepath.Join(dir, "chat.json")
	if err := os.WriteFile(about, raw, 0o600); err != nil {
		return nil, err
	}
	return append(items, remote.Item{Name: "chat/chat.json", Path: about}), nil
}

// attachments goes through the files under root. With marked it only takes the
// ones that were attached before this chat existed and then sent in it.
func attachments(root, sessionID string, marked bool, each func(at, name string)) error {
	err := filepath.WalkDir(root, func(at string, d fs.DirEntry, err error) error {
		if err != nil || !d.Type().IsRegular() || strings.Contains(d.Name(), utils.SentMarker) {
			return err
		}
		if marked && !utils.SentIn(at, sessionID) {
			return nil
		}
		name, err := filepath.Rel(root, at)
		if err == nil {
			each(at, name)
		}
		return err
	})
	if errors.Is(err, fs.ErrNotExist) {
		return nil
	}
	return err
}

func isFolder(path string) bool {
	info, err := os.Stat(path)
	return err == nil && info.IsDir()
}

// artifact is one artifact's description, with the fields that matter here and
// all others as they are.
type artifact struct {
	dir, slug string
	fields    map[string]json.RawMessage
}

var artifactName = regexp.MustCompile(`^[a-z0-9][a-z0-9-]*$`)

func (m artifact) text(field string) (value string) {
	_ = json.Unmarshal(m.fields[field], &value)
	return value
}

func (m artifact) path(ext string) string { return filepath.Join(m.dir, m.slug+ext) }

func (m artifact) ext() string {
	if m.text("kind") == "markdown" {
		return ".md"
	}
	return ".html"
}

// artifactsIn lists the complete artifacts in a folder.
func artifactsIn(dir string) []artifact {
	found, _ := filepath.Glob(filepath.Join(dir, "*.json"))
	var out []artifact
	for _, path := range found {
		m := artifact{dir: dir, slug: strings.TrimSuffix(filepath.Base(path), ".json")}
		raw, err := os.ReadFile(path)
		if err != nil || !artifactName.MatchString(m.slug) || json.Unmarshal(raw, &m.fields) != nil || !statFile(m.path(m.ext())) {
			continue
		}
		out = append(out, m)
	}
	return out
}

// moveArtifacts gives the artifacts that came with a chat to its new id. One
// whose name another artifact has here gets a new name; an older state of the
// same one is replaced. It returns the new name of each file.
func moveArtifacts(a *remote.Arrival, places string) (map[string]string, error) {
	names := map[string]string{}
	taken := map[string]artifact{}
	for _, m := range artifactsIn(places) {
		taken[m.slug] = m
	}
	for _, m := range artifactsIn(filepath.Join(a.Dir, "artifacts")) {
		old, ext := m.slug, m.ext()
		for n := 2; ; n++ {
			here, used := taken[m.slug]
			if used && here.text("created") != m.text("created") {
				m.slug = fmt.Sprintf("%s-%d", old, n)
				continue
			}
			delete(m.fields, "share")
			if share := here.fields["share"]; share != nil {
				m.fields["share"] = share
			}
			break
		}
		taken[m.slug] = m
		m.fields["session"], _ = json.Marshal(a.Chat)
		m.fields["slug"], _ = json.Marshal(m.slug)
		raw, err := json.MarshalIndent(m.fields, "", "  ")
		if err != nil {
			return nil, err
		}
		doc, err := os.ReadFile(filepath.Join(m.dir, old+ext))
		if err != nil {
			return nil, err
		}
		ready := artifact{dir: filepath.Join(a.Dir, "artifacts.ready"), slug: m.slug}
		if err := errors.Join(os.MkdirAll(ready.dir, 0o700), os.WriteFile(ready.path(ext), doc, 0o644), os.WriteFile(ready.path(".json"), raw, 0o644)); err != nil {
			return nil, err
		}
		names[old+ext], names[old+".json"] = m.slug+ext, m.slug+".json"
	}
	return names, nil
}

// rowsOf reads the rows of a table in which column is value. The names are ours.
func (s *Service) rowsOf(table, column, value string) ([]map[string]any, error) {
	rows, err := s.manager.Global().Query(`SELECT * FROM `+table+` WHERE `+column+` = ?`, value)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	names, err := rows.Columns()
	if err != nil {
		return nil, err
	}
	out := []map[string]any{}
	for rows.Next() {
		values, targets := make([]any, len(names)), make([]any, len(names))
		for i := range values {
			targets[i] = &values[i]
		}
		if err := rows.Scan(targets...); err != nil {
			return nil, err
		}
		row := map[string]any{}
		for i, name := range names {
			if raw, ok := values[i].([]byte); ok {
				values[i] = string(raw)
			}
			row[name] = values[i]
		}
		out = append(out, row)
	}
	return out, rows.Err()
}

func readMovedChat(dir string) (movedChat, error) {
	var in movedChat
	raw, err := os.ReadFile(filepath.Join(dir, "chat.json"))
	if err != nil {
		return in, err
	}
	dec := json.NewDecoder(strings.NewReader(string(raw)))
	// Whole numbers stay whole.
	dec.UseNumber()
	return in, dec.Decode(&in)
}

// movedPaths pairs the old path of each attachment with its new one, longest
// first, so that one that begins like another is not cut short.
func (in movedChat) paths(newID, artifactsDir string, artifacts map[string]string) (old, now []string) {
	files := slices.Clone(in.Files)
	sort.Slice(files, func(i, j int) bool { return len(files[i].Old) > len(files[j].Old) })
	for _, f := range files {
		kind, name, _ := strings.Cut(f.Name, "/")
		root := utils.UploadsSessionDir(newID)
		switch kind {
		case "pastes":
			root = utils.PastesSessionDir(newID)
		case "artifacts":
			root = artifactsDir
			if name = artifacts[name]; name == "" {
				continue
			}
		}
		to := filepath.Join(root, filepath.FromSlash(name))
		old, now = append(old, f.Old), append(now, to)
		// The same inside JSON, where a backslash is written twice.
		if a, b := quoted(f.Old), quoted(to); a != f.Old || b != to {
			old, now = append(old, a), append(now, b)
		}
	}
	return old, now
}

func quoted(text string) string {
	raw, _ := json.Marshal(text)
	return string(raw[1 : len(raw)-1])
}

// PrepareMoved makes the database of a chat from another server fit for this
// one, where its folder and its attachments are elsewhere.
func (s *Service) PrepareMoved(ctx context.Context, a *remote.Arrival) error {
	in, err := readMovedChat(a.Dir)
	if err != nil {
		return err
	}
	conn, err := db.OpenSessionFile(filepath.Join(a.Dir, "chat.db"))
	if err != nil {
		return err
	}
	defer conn.Close()
	tx, err := conn.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	for _, change := range []struct {
		sql  string
		args []any
	}{
		// The saved system prompt describes the other machine.
		{`DELETE FROM session_prompt`, nil},
		{`UPDATE session_meta SET cwd = ?`, []any{a.Cwd}},
		{`UPDATE session_meta SET model_id = ?, provider = ?, thinking_level = NULL WHERE model_id != ? OR provider != ?`,
			[]any{a.Model, a.Provider, a.Model, a.Provider}},
	} {
		if _, err := tx.Exec(change.sql, change.args...); err != nil {
			return err
		}
	}
	if a.OldCwd != "" && a.Cwd != "" {
		if err := moveChanges(tx, a.OldCwd, a.Cwd); err != nil {
			return err
		}
	}
	places := utils.ProjectArtifactsDir(s.manager.StorageDir(), a.ProjectID)
	artifacts, err := moveArtifacts(a, places)
	if err != nil {
		return err
	}
	if old, now := in.paths(a.Chat, places, artifacts); len(old) > 0 {
		if err := movePaths(tx, old, now); err != nil {
			return err
		}
	}
	return tx.Commit()
}

// moveChanges points the recorded file changes at the chat's new folder.
func moveChanges(tx *sql.Tx, old, now string) error {
	rows, err := tx.Query(`SELECT DISTINCT path FROM session_file_changes`)
	if err != nil {
		return err
	}
	var paths []string
	for rows.Next() {
		var path string
		if err := rows.Scan(&path); err != nil {
			rows.Close()
			return err
		}
		paths = append(paths, path)
	}
	err = rows.Err()
	rows.Close()
	if err != nil {
		return err
	}
	for _, path := range paths {
		rest, ok := strings.CutPrefix(path, old)
		if !ok || rest == "" || rest[0] != '/' && rest[0] != '\\' {
			continue
		}
		if rest[0] == '\\' {
			rest = strings.ReplaceAll(rest, `\`, "/")
		}
		if _, err := tx.Exec(`UPDATE OR IGNORE session_file_changes SET path = ? WHERE path = ?`, filepath.Join(now, filepath.FromSlash(rest)), path); err != nil {
			return err
		}
	}
	return nil
}

// movePaths rewrites the attachments and artifacts that messages name.
func movePaths(tx *sql.Tx, old, now []string) error {
	pairs := make([]string, 0, 2*len(old))
	for i := range old {
		pairs = append(pairs, old[i], now[i])
	}
	names := strings.NewReplacer(pairs...)
	// What the assistant wrote stays as it was.
	rows, err := tx.Query(`SELECT id, COALESCE(skeleton, ''), COALESCE(text, '') FROM messages WHERE role != 'assistant'`)
	if err != nil {
		return err
	}
	type message struct{ id, skeleton, text string }
	var changed []message
	for rows.Next() {
		var m message
		if err := rows.Scan(&m.id, &m.skeleton, &m.text); err != nil {
			rows.Close()
			return err
		}
		if skeleton, text := names.Replace(m.skeleton), names.Replace(m.text); skeleton != m.skeleton || text != m.text {
			changed = append(changed, message{m.id, skeleton, text})
		}
	}
	err = rows.Err()
	rows.Close()
	if err != nil {
		return err
	}
	for _, m := range changed {
		if _, err := tx.Exec(`UPDATE messages SET skeleton = ?, text = ? WHERE id = ?`, m.skeleton, m.text, m.id); err != nil {
			return err
		}
	}
	rows, err = tx.Query(`SELECT message_id, slot, body FROM message_parts WHERE kind = 'tool_result'`)
	if err != nil {
		return err
	}
	type part struct {
		id   string
		slot int
		body []byte
	}
	var parts []part
	for rows.Next() {
		var p part
		if err := rows.Scan(&p.id, &p.slot, &p.body); err != nil {
			rows.Close()
			return err
		}
		if body := names.Replace(string(p.body)); body != string(p.body) {
			parts = append(parts, part{p.id, p.slot, []byte(body)})
		}
	}
	err = rows.Err()
	rows.Close()
	if err != nil {
		return err
	}
	for _, p := range parts {
		if _, err := tx.Exec(`UPDATE message_parts SET body = ? WHERE message_id = ? AND slot = ?`, p.body, p.id, p.slot); err != nil {
			return err
		}
	}
	return nil
}

// movedPlaces pairs what the archive held with where Console looks for it.
func (s *Service) movedPlaces(a *remote.Arrival, projectID string) map[string]string {
	storage := s.manager.StorageDir()
	path := utils.ScratchSessionDBPath(storage, a.Chat)
	if projectID != "" {
		path = utils.SessionDBPath(storage, projectID, a.Chat)
	}
	return map[string]string{
		"chat.db": path,
		"images":  utils.SessionImagesDir(storage, projectID, a.Chat),
		"uploads": utils.UploadsSessionDir(a.Chat),
		"pastes":  utils.PastesSessionDir(a.Chat),
	}
}

// ActivateMoved brings a prepared chat into use, in projectID or, when that is
// "", without a project. Until the last step the chat does not exist, and every
// step can be repeated.
func (s *Service) ActivateMoved(a *remote.Arrival, projectID string) error {
	in, err := readMovedChat(a.Dir)
	if err != nil {
		return err
	}
	var project any
	if projectID != "" {
		project = projectID
	}
	places := s.movedPlaces(a, projectID)
	s.manager.CloseSession(a.Chat)
	if file := filepath.Join(a.Dir, "chat.db"); statFile(file) {
		conn, err := db.OpenSessionFile(file)
		if err != nil {
			return err
		}
		_, err = conn.Exec(`UPDATE session_meta SET project_id = ?`, project)
		if err = errors.Join(err, conn.Close()); err != nil {
			return err
		}
	}
	for name, to := range places {
		if err := moveInto(filepath.Join(a.Dir, name), to); err != nil {
			return err
		}
	}
	// The page goes before its description, so that a list never shows one
	// without the other.
	artifacts := utils.ProjectArtifactsDir(s.manager.StorageDir(), projectID)
	for _, m := range artifactsIn(filepath.Join(a.Dir, "artifacts.ready")) {
		for _, ext := range []string{m.ext(), ".json"} {
			if err := moveInto(m.path(ext), filepath.Join(artifacts, m.slug+ext)); err != nil {
				return err
			}
		}
	}
	if !statFile(places["chat.db"]) {
		return errors.New("the conversation did not arrive")
	}
	from, err := json.Marshal(movedFrom{Origin: a.From, Note: a.Note})
	if err != nil {
		return err
	}
	row := in.Session
	for _, name := range notCarried {
		delete(row, name)
	}
	if row["model_id"] != a.Model || row["provider"] != a.Provider {
		row["thinking_level"] = nil
	}
	if row["status"] == "running" {
		row["status"] = "idle"
	}
	row["id"], row["cwd"], row["project_id"], row["model_id"], row["provider"], row["moved_from"] = a.Chat, a.Cwd, project, a.Model, a.Provider, string(from)
	if a.Tree != nil {
		row["worktree_path"], row["worktree_branch"], row["worktree_repo"] = a.Tree.Path, a.Tree.Branch, a.Tree.Repo
	}

	tx, err := s.manager.Global().Begin()
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if err := insertRow(tx, "sessions", row); err != nil {
		return err
	}
	old, now := in.paths(a.Chat, "", nil)
	for _, t := range movedTables {
		for _, row := range in.Tables[t.name] {
			row["session_id"] = a.Chat
			if t.newID {
				row["id"] = utils.RandomID()
			}
			if t.name == "chat_drafts" {
				row["body"] = movedDraft(row["body"], a.Chat, old, now)
			}
			if err := insertRow(tx, t.name, row); err != nil {
				return err
			}
		}
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	s.manager.InvalidateProjectIDCache(a.Chat)
	s.publishCreated(a.Chat)
	return nil
}

// movedDraft is an unsent prompt under the chat's new id.
func movedDraft(body any, newID string, old, now []string) any {
	text, ok := body.(string)
	if !ok {
		return body
	}
	for i := range old {
		text = strings.ReplaceAll(text, old[i], now[i])
	}
	var draft map[string]json.RawMessage
	if json.Unmarshal([]byte(text), &draft) != nil {
		return text
	}
	id, _ := json.Marshal(newID)
	draft["sessionId"] = id
	raw, err := json.Marshal(draft)
	if err != nil {
		return text
	}
	return string(raw)
}

// insertRow adds a row from another server, whose version may know columns that
// this one does not.
func insertRow(tx *sql.Tx, table string, row map[string]any) error {
	rows, err := tx.Query(`SELECT name FROM pragma_table_info(?)`, table)
	if err != nil {
		return err
	}
	var names []string
	var values []any
	for rows.Next() {
		var name string
		if err := rows.Scan(&name); err != nil {
			rows.Close()
			return err
		}
		value, ok := row[name]
		if !ok {
			continue
		}
		if n, isNumber := value.(json.Number); isNumber {
			value = n.String()
		}
		names, values = append(names, name), append(values, value)
	}
	err = rows.Err()
	rows.Close()
	if err != nil {
		return err
	}
	marks := strings.TrimSuffix(strings.Repeat("?, ", len(names)), ", ")
	_, err = tx.Exec(`INSERT INTO `+table+` (`+strings.Join(names, ", ")+`) VALUES (`+marks+`)`, values...)
	return err
}

// moveInto moves a file or folder to its place, and does nothing when that was
// done before.
func moveInto(from, to string) error {
	if _, err := os.Lstat(from); errors.Is(err, fs.ErrNotExist) {
		return nil
	}
	if err := os.MkdirAll(filepath.Dir(to), 0o755); err != nil {
		return err
	}
	// Left by a try that did not finish.
	if err := os.RemoveAll(to); err != nil {
		return err
	}
	if os.Rename(from, to) == nil {
		return nil
	}
	// The two can be on different disks.
	info, err := os.Stat(from)
	if err != nil {
		return err
	}
	if info.IsDir() {
		err = os.CopyFS(to, os.DirFS(from))
	} else {
		var raw []byte
		if raw, err = os.ReadFile(from); err == nil {
			err = os.WriteFile(to, raw, 0o600)
		}
	}
	return err
}

// DiscardMoved removes what an ActivateMoved that failed put in place.
func (s *Service) DiscardMoved(a *remote.Arrival, projectID string) {
	s.manager.CloseSession(a.Chat)
	for name, at := range s.movedPlaces(a, projectID) {
		if name == "chat.db" {
			removeDbFile(at)
			continue
		}
		_ = os.RemoveAll(at)
	}
}

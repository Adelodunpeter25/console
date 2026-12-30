// Account prompts: this server's global prompts and the account's are kept the
// same, deletes included. Project prompts stay on their server.
package promptsync

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"errors"
	"fmt"
	"log/slog"
	"sync"
	"time"

	"google.golang.org/protobuf/encoding/protojson"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/events"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

const (
	maxBytes = 64 * 1024
	every    = 2 * time.Minute
)

type Service struct {
	Account *cloudauth.Service
	DB      *db.DB

	mu       sync.Mutex
	revision int64
	wake     chan struct{}
	stop     context.CancelFunc
}

func (s *Service) Start() {
	s.revision = -1
	s.wake = make(chan struct{}, 1)
	ctx, cancel := context.WithCancel(context.Background())
	s.stop = cancel
	go s.loop(ctx)
}

func (s *Service) Close() {
	if s.stop != nil {
		s.stop()
	}
}

// Notify is called with the account's prompts revision after each check-in.
func (s *Service) Notify(revision int64) {
	s.mu.Lock()
	changed := revision != s.revision
	s.revision = revision
	s.mu.Unlock()
	if changed {
		select {
		case s.wake <- struct{}{}:
		default:
		}
	}
}

func (s *Service) loop(ctx context.Context) {
	for {
		select {
		case <-ctx.Done():
			return
		case <-s.wake:
		case <-time.After(every):
		}
		// A second round tells the account what this server now holds.
		for range 5 {
			applied, err := s.sync(ctx)
			if err != nil {
				slog.Debug("prompt sync failed", "error", err)
			}
			if err != nil || !applied {
				break
			}
		}
	}
}

// synced is a prompt's account version and checksum when the two last matched.
type synced struct {
	version  int
	checksum string
}

func checksum(p cloudauth.AccountPrompt) string {
	sum := sha256.Sum256(fmt.Appendf(nil, "%t\x00%s\x00%s", p.Enabled, p.Name, p.Content))
	return hex.EncodeToString(sum[:])
}

func fits(p cloudauth.AccountPrompt) bool { return len(p.Name)+len(p.Content) <= maxBytes }

// sync runs one round and reports whether it changed what this server holds.
func (s *Service) sync(ctx context.Context) (bool, error) {
	cred := s.Account.Credential()
	if cred == nil || cred.AccountID == "" {
		return false, nil
	}
	last, err := s.lastSynced(cred.AccountID)
	if err != nil {
		return false, err
	}
	local, err := s.globalPrompts()
	if err != nil {
		return false, err
	}
	req := cloudauth.PromptsRequest{
		Now: utils.NowMillis(), Local: []cloudauth.AccountPrompt{}, Deleted: map[string]int{}, Applied: map[string]int{},
	}
	for id, was := range last {
		if _, ok := local[id]; ok {
			req.Applied[id] = was.version
		} else {
			req.Deleted[id] = was.version
		}
	}
	for id, p := range local {
		if fits(p) && last[id].checksum != checksum(p) {
			p.Version = last[id].version
			req.Local = append(req.Local, p)
		}
	}
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	reply, err := s.Account.SyncPrompts(ctx, req)
	if err != nil {
		return false, err
	}
	return s.apply(cred.AccountID, local, req.Deleted, reply)
}

func (s *Service) lastSynced(accountID string) (map[string]synced, error) {
	rows, err := s.DB.Global().Query(`SELECT prompt_id, version, checksum FROM prompt_sync WHERE account_id = ?`, accountID)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := map[string]synced{}
	for rows.Next() {
		var id string
		var was synced
		if err := rows.Scan(&id, &was.version, &was.checksum); err != nil {
			return nil, err
		}
		out[id] = was
	}
	return out, rows.Err()
}

func (s *Service) globalPrompts() (map[string]cloudauth.AccountPrompt, error) {
	rows, err := s.DB.Global().Query(
		`SELECT id, name, content, enabled, created_at, updated_at FROM saved_prompts WHERE project_id IS NULL`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := map[string]cloudauth.AccountPrompt{}
	for rows.Next() {
		var p cloudauth.AccountPrompt
		if err := rows.Scan(&p.ID, &p.Name, &p.Content, &p.Enabled, &p.CreatedAt, &p.UpdatedAt); err != nil {
			return nil, err
		}
		out[p.ID] = p
	}
	return out, rows.Err()
}

// apply brings this server in line with the account's reply. A prompt that was
// touched here while the request was out is left for the next round.
func (s *Service) apply(accountID string, sent map[string]cloudauth.AccountPrompt, deleted map[string]int, reply *cloudauth.PromptsReply) (bool, error) {
	tx, err := s.DB.Global().Begin()
	if err != nil {
		return false, err
	}
	defer tx.Rollback()

	var published []events.Event
	changed := false
	forget := func(id string) error {
		_, err := tx.Exec(`DELETE FROM prompt_sync WHERE prompt_id = ? AND account_id = ?`, id, accountID)
		return err
	}
	remember := func(p cloudauth.AccountPrompt) error {
		changed = true
		_, err := tx.Exec(
			`INSERT INTO prompt_sync (prompt_id, account_id, version, checksum) VALUES (?, ?, ?, ?)
			 ON CONFLICT(prompt_id) DO UPDATE SET account_id = excluded.account_id, version = excluded.version, checksum = excluded.checksum`,
			p.ID, accountID, p.Version, checksum(p))
		return err
	}

	for id := range deleted {
		if err := forget(id); err != nil {
			return false, err
		}
	}
	for _, id := range reply.Removed {
		if err := forget(id); err != nil {
			return false, err
		}
		cur, global, err := load(tx, id)
		if err != nil {
			return false, err
		}
		if cur == nil || !global || !fits(*cur) || checksum(*cur) != checksum(sent[id]) {
			continue
		}
		if _, err := tx.Exec(`DELETE FROM saved_prompts WHERE id = ?`, id); err != nil {
			return false, err
		}
		changed = true
		published = append(published, events.Event{Entity: events.EntityPrompt, ID: id, Op: events.OpDeleted})
	}

	writes := map[string]cloudauth.AccountPrompt{}
	existing := map[string]bool{}
	for _, p := range reply.Prompts {
		was, wasGlobal := sent[p.ID]
		cur, global, err := load(tx, p.ID)
		if err != nil {
			return false, err
		}
		switch {
		case wasGlobal && !global, global && checksum(*cur) == checksum(p):
			// Deleted or moved to a project just now goes up as a delete next round.
			if err := remember(p); err != nil {
				return false, err
			}
		case cur == nil:
			writes[p.ID] = p
		case global && fits(*cur) && checksum(*cur) == checksum(was):
			p.CreatedAt = cur.CreatedAt
			writes[p.ID], existing[p.ID] = p, true
		}
	}
	// Names are unique on a server, project prompts included. A prompt whose name
	// is taken waits, which can leave another one waiting on it.
	for dropped := true; dropped; {
		dropped = false
		for id, p := range writes {
			var holder string
			err := tx.QueryRow(`SELECT id FROM saved_prompts WHERE name = ? COLLATE NOCASE AND id != ?`, p.Name, id).Scan(&holder)
			if errors.Is(err, sql.ErrNoRows) {
				continue
			}
			if err != nil {
				return false, err
			}
			if _, moving := writes[holder]; !moving {
				delete(writes, id)
				dropped = true
			}
		}
	}
	for id := range writes {
		if _, err := tx.Exec(`UPDATE saved_prompts SET name = id WHERE id = ?`, id); err != nil {
			return false, err
		}
	}
	for id, p := range writes {
		if _, err := tx.Exec(
			`INSERT INTO saved_prompts (id, name, content, enabled, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)
			 ON CONFLICT(id) DO UPDATE SET name = excluded.name, content = excluded.content,
			 enabled = excluded.enabled, updated_at = excluded.updated_at`,
			id, p.Name, p.Content, p.Enabled, p.CreatedAt, p.UpdatedAt); err != nil {
			return false, err
		}
		if err := remember(p); err != nil {
			return false, err
		}
		raw, err := protojson.Marshal(&consolev1.Prompt{
			Id: id, Name: p.Name, Content: p.Content, Enabled: p.Enabled, CreatedAt: p.CreatedAt, UpdatedAt: p.UpdatedAt,
		})
		if err != nil {
			return false, err
		}
		op := events.OpCreated
		if existing[id] {
			op = events.OpUpdated
		}
		published = append(published, events.Event{Entity: events.EntityPrompt, ID: id, Op: op, Data: string(raw)})
	}
	if err := tx.Commit(); err != nil {
		return false, err
	}
	for _, e := range published {
		events.Publish(e.Entity, e.ID, e.Op, e.Data)
	}
	return changed, nil
}

func load(tx *sql.Tx, id string) (p *cloudauth.AccountPrompt, global bool, err error) {
	var row cloudauth.AccountPrompt
	err = tx.QueryRow(
		`SELECT id, name, content, enabled, created_at, updated_at, project_id IS NULL FROM saved_prompts WHERE id = ?`, id,
	).Scan(&row.ID, &row.Name, &row.Content, &row.Enabled, &row.CreatedAt, &row.UpdatedAt, &global)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, false, nil
	}
	if err != nil {
		return nil, false, err
	}
	return &row, global, nil
}

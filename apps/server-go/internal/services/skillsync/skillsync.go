// Account skills: this machine's ~/.agents/skills go up to the account, and the
// account's skills are mirrored to ~/.console/sync/skills, where discovery
// reads them. Text only; a skill's other files are not synced.
package skillsync

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"log/slog"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
)

const (
	maxBytes = 64 * 1024
	every    = 2 * time.Minute
)

var nonKey = regexp.MustCompile("[^a-z0-9]+")

// Key is the name two machines agree a skill has.
func Key(name string) string {
	key := strings.Trim(nonKey.ReplaceAllString(strings.ToLower(name), "-"), "-")
	if len(key) > 64 {
		key = strings.Trim(key[:64], "-")
	}
	return key
}

type state struct {
	FirstDone bool              `json:"firstDone"`
	Applied   map[string]int    `json:"applied"`
	Sent      map[string]string `json:"sent"`
}

type Service struct {
	Account *cloudauth.Service
	// Home holds the source skills and the mirror; StateDir holds the sync record.
	Home     string
	StateDir string

	mu       sync.Mutex
	st       state
	revision int64
	wake     chan struct{}
	stop     context.CancelFunc
}

func (s *Service) source() string { return filepath.Join(s.Home, ".agents", "skills") }
func (s *Service) mirror() string { return filepath.Join(s.Home, ".console", "sync", "skills") }
func (s *Service) statePath() string {
	return filepath.Join(s.StateDir, "skill-sync.json")
}

func (s *Service) Start() {
	s.st = state{Applied: map[string]int{}, Sent: map[string]string{}}
	if raw, err := os.ReadFile(s.statePath()); err == nil {
		_ = json.Unmarshal(raw, &s.st)
	}
	if s.st.Applied == nil {
		s.st.Applied = map[string]int{}
	}
	if s.st.Sent == nil {
		s.st.Sent = map[string]string{}
	}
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

// Notify is called with the account's skills revision after each check-in.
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
		if s.Account.Credential() == nil {
			continue
		}
		if err := s.sync(ctx); err != nil {
			slog.Debug("skill sync failed", "error", err)
		}
	}
}

func (s *Service) sync(ctx context.Context) error {
	local := s.scan()
	req := cloudauth.SkillsRequest{FirstSync: !s.st.FirstDone, Applied: s.st.Applied, Local: []cloudauth.LocalSkill{}}
	for _, l := range local {
		if req.FirstSync || s.st.Sent[Key(l.Name)] != l.Checksum {
			l.BaseVersion = s.st.Applied[Key(l.Name)]
			req.Local = append(req.Local, l)
		}
	}
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	reply, err := s.Account.SyncSkills(ctx, req)
	if err != nil {
		return err
	}
	for _, l := range req.Local {
		s.st.Sent[Key(l.Name)] = l.Checksum
	}
	for _, skill := range reply.Skills {
		dir := filepath.Join(s.mirror(), skill.Key)
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return err
		}
		if err := writeAtomic(filepath.Join(dir, "SKILL.md"), []byte(skill.Content)); err != nil {
			return err
		}
		s.st.Applied[skill.Key] = skill.Version
	}
	for _, key := range reply.Removed {
		if key == "" || strings.ContainsAny(key, "/\\.") {
			continue
		}
		_ = os.RemoveAll(filepath.Join(s.mirror(), key))
		delete(s.st.Applied, key)
	}
	s.st.FirstDone = true
	raw, _ := json.Marshal(s.st)
	return writeAtomic(s.statePath(), raw)
}

// scan reads the skill files under ~/.agents/skills: flat markdown files and
// <name>/SKILL.md. A file it cannot use is left alone.
func (s *Service) scan() []cloudauth.LocalSkill {
	var out []cloudauth.LocalSkill
	entries, err := os.ReadDir(s.source())
	if err != nil {
		return nil
	}
	for _, e := range entries {
		if strings.HasPrefix(e.Name(), ".") {
			continue
		}
		path, name := filepath.Join(s.source(), e.Name()), e.Name()
		if e.IsDir() {
			path = filepath.Join(path, "SKILL.md")
		} else if ext := strings.ToLower(filepath.Ext(name)); ext == ".md" || ext == ".mdc" || ext == ".markdown" {
			name = strings.TrimSuffix(name, filepath.Ext(name))
		} else {
			continue
		}
		info, err := os.Stat(path)
		if err != nil || info.IsDir() || info.Size() > maxBytes {
			continue
		}
		raw, err := os.ReadFile(path)
		if err != nil || strings.TrimSpace(string(raw)) == "" {
			continue
		}
		if fm := frontmatterName(string(raw)); fm != "" {
			name = fm
		}
		if Key(name) == "" {
			continue
		}
		sum := sha256.Sum256(raw)
		out = append(out, cloudauth.LocalSkill{Name: name, Content: string(raw), Checksum: hex.EncodeToString(sum[:]), Mtime: info.ModTime().UnixMilli()})
	}
	return out
}

func frontmatterName(text string) string {
	if !strings.HasPrefix(text, "---") {
		return ""
	}
	for _, line := range strings.Split(text, "\n")[1:] {
		line = strings.TrimSpace(line)
		if line == "---" {
			return ""
		}
		if v, ok := strings.CutPrefix(line, "name:"); ok {
			return strings.Trim(strings.TrimSpace(v), "\"'")
		}
	}
	return ""
}

func writeAtomic(path string, data []byte) error {
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, data, 0o600); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}

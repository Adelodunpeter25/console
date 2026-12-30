package remote

import (
	"context"
	"encoding/json"
	"errors"
	"log/slog"
	"net"
	"os"
	"path/filepath"
	"slices"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Service is both ends: ServeStream when another server works here, Call and
// the sync methods when a chat here works on another server.
type Service struct {
	// Dir is Console's storage folder.
	Dir string
	// Workspaces holds the folders that chats of other servers work in. It is
	// outside Dir, which their commands are kept out of.
	Workspaces string
	// Projects is where a project another server sent is saved.
	Projects string
	// Worktrees is where the worktrees of Console's chats are.
	Worktrees string
	// Chats is what a chat consists of, for moving it.
	Chats Chats
	// Sessions runs chats, for sessions started from one server on another.
	Sessions Sessions
	// Peers returns the account's other servers.
	Peers func() []cloudauth.Peer
	// Refresh fetches the peer list again.
	Refresh func(context.Context)
	// Announce tells the account, without waiting, that what this server allows
	// has changed.
	Announce func()
	// Runner runs tools here for other servers.
	Runner Runner
	// Facts reports whether Plan mode commands and screen control work here,
	// and whether commands are kept out of Console's folders.
	Facts func() (sandbox, screen, protected bool)
	// ProjectKey names the project in dir, whose origin remote is remote.
	ProjectKey func(remote, dir string) string
	// ListProjects and AddProject reach this Console's projects.
	ListProjects func() ([]Project, error)
	AddProject   func(dir, name string) error

	mu     sync.Mutex
	open   opener
	tasks  map[string]*task
	guests map[string]*guest
	probes map[string]*probe
	heard  map[string]time.Time
	// jobs are the background commands of chats here, by chat and job id, with
	// the server each runs on.
	jobs  map[string]cloudauth.Peer
	links map[string]*link
	awake awake
	// tunnels are both ends of the connections to ports here, with the guest that
	// uses each. forwards are the ports of other servers open here.
	tunnels  map[net.Conn]string
	forwards []*Forward

	switches sync.Map // chat -> Choice

	// moves are the chats here that are moving or have just moved.
	moves map[string]*moving

	// hosted are the sessions here that other servers started, and away the ones
	// on other servers that chats here started, both by the session's id.
	hosted map[string]hosted
	away   map[string]*away
	// closing ends when this server shuts down.
	closing chan struct{}

	// outgoing are the requests to other servers that are under way.
	outgoing map[*request]context.CancelCauseFunc

	enforceMu sync.Mutex
	// was is what the last Enforce found.
	was struct{ known, on, shared bool }

	applyMu sync.Mutex
	logMu   sync.Mutex
	repos   sync.Map // hub path -> *sync.Mutex
}

// Project is one of this Console's projects.
type Project struct {
	Key, Name, Path string
}

func (s *Service) Start() {
	s.mu.Lock()
	s.tasks, s.guests = map[string]*task{}, map[string]*guest{}
	s.probes, s.links = map[string]*probe{}, map[string]*link{}
	s.heard, s.jobs = map[string]time.Time{}, map[string]cloudauth.Peer{}
	s.outgoing = map[*request]context.CancelCauseFunc{}
	s.moves = map[string]*moving{}
	s.hosted, s.away, s.closing = map[string]hosted{}, map[string]*away{}, make(chan struct{})
	s.mu.Unlock()
	if s.Sessions != nil {
		s.loadHosted()
	}
	s.Enforce()
	if s.Sessions != nil {
		s.resumeSessions()
	}
	if s.Chats != nil {
		s.resumeMoves()
		go func() {
			defer crashreport.Recover()
			for ; ; time.Sleep(time.Hour) {
				s.sweepHeld()
			}
		}()
	}
	go func() {
		defer crashreport.Recover()
		s.tend()
	}()
}

// Close stops the work done for other servers when this one shuts down.
func (s *Service) Close() {
	s.mu.Lock()
	if s.closing != nil && !s.Closing() {
		close(s.closing)
	}
	owners := make([]string, 0, len(s.guests))
	for owner := range s.guests {
		owners = append(owners, owner)
	}
	s.mu.Unlock()
	for _, owner := range owners {
		s.stopGuest(owner, "that server is shutting down")
	}
	s.closeForwards(func(*Forward) bool { return true })
	s.awake.set(false)
}

// Closing reports whether this server is shutting down.
func (s *Service) Closing() bool {
	select {
	case <-s.closing:
		return true
	default:
		return false
	}
}

// SetOpener installs the iroh dialer once the endpoint is bound.
func (s *Service) SetOpener(open func(nodeID string) (net.Conn, error)) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.open = open
}

// On reports whether the feature is on here.
func (s *Service) On() bool { return EnabledIn(s.Dir) }

// SetOn turns the feature on or off, which takes effect at once.
func (s *Service) SetOn(on bool) error {
	if err := utils.SetFeature(s.Dir, Feature, on); err != nil {
		return err
	}
	s.Enforce()
	return nil
}

// permissions is what other servers may do here now: nothing while the feature
// is off, whatever was allowed.
func (s *Service) permissions() (Settings, error) {
	settings, err := LoadSettings(s.Dir)
	settings.Allow = settings.Allow && s.On()
	return settings, err
}

// Change is a partial update; nil fields stay as they are.
type Change struct {
	Allow   *bool     `json:"allow"`
	Exclude *[]string `json:"exclude"`
}

// Apply saves the change and stops the work it no longer allows.
func (s *Service) Apply(c Change) (Settings, error) {
	s.applyMu.Lock()
	settings, err := LoadSettings(s.Dir)
	if err == nil {
		if c.Allow != nil {
			settings.Allow = *c.Allow
		}
		if c.Exclude != nil {
			settings.Exclude = slices.Compact(slices.Sorted(slices.Values(*c.Exclude)))
		}
		err = SaveSettings(s.Dir, settings)
	}
	s.applyMu.Unlock()
	if err == nil {
		s.Enforce()
	}
	return settings, err
}

// PeerStatus is another server as the apps need to show it.
type PeerStatus struct {
	ID       string `json:"id"`
	Name     string `json:"name"`
	Allows   bool   `json:"allows"`
	Excluded bool   `json:"excluded"`
}

// Status is what GET /api/remote-servers reports.
type Status struct {
	Allow     bool         `json:"allow"`
	Protected bool         `json:"protected"`
	Peers     []PeerStatus `json:"peers"`
	Working   []Activity   `json:"working"`
}

func (s *Service) Status(ctx context.Context) (Status, error) {
	if len(s.Peers()) == 0 {
		s.Refresh(ctx)
	}
	settings, err := LoadSettings(s.Dir)
	if err != nil {
		return Status{}, err
	}
	out := Status{Allow: settings.Allow, Peers: []PeerStatus{}, Working: s.Working()}
	if s.Facts != nil {
		_, _, out.Protected = s.Facts()
	}
	for _, p := range s.Peers() {
		out.Peers = append(out.Peers, PeerStatus{ID: p.ID, Name: p.Name, Allows: p.RemoteWork, Excluded: slices.Contains(settings.Exclude, p.ID)})
	}
	return out, nil
}

const maxLog = 10 << 20

func logPath(dir string) string { return filepath.Join(dir, "remote-servers.log") }

// record writes one line per piece of work done for another server.
func (s *Service) record(t *task, err error) {
	entry := map[string]any{
		"time": t.started.UTC().Format(time.RFC3339), "server": t.peer.Name, "serverId": t.peer.ID,
		"chat": t.chat, "kind": t.kind, "what": t.summary, "ms": time.Since(t.started).Milliseconds(), "ok": err == nil,
	}
	if err != nil {
		entry["error"] = clip(err.Error(), 500)
	}
	raw, marshalErr := json.Marshal(entry)
	if marshalErr != nil {
		return
	}
	s.logMu.Lock()
	defer s.logMu.Unlock()
	path := logPath(s.Dir)
	if info, statErr := os.Stat(path); statErr == nil && info.Size() > maxLog {
		_ = os.Rename(path, path+".1")
	}
	f, openErr := os.OpenFile(path, os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o600)
	if openErr != nil {
		slog.Warn("remote: cannot write the log", "error", openErr)
		return
	}
	defer f.Close()
	if _, writeErr := f.Write(append(raw, '\n')); writeErr != nil {
		slog.Warn("remote: cannot write the log", "error", writeErr)
	}
}

func readJSON(path string, v any) (bool, error) {
	raw, err := os.ReadFile(path)
	if errors.Is(err, os.ErrNotExist) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return true, json.Unmarshal(raw, v)
}

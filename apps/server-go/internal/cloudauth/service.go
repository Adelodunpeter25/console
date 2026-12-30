package cloudauth

import (
	"context"
	"errors"
	"log/slog"
	"os"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/version"
)

// DefaultAPI is the hosted control plane.
var DefaultAPI = "https://control-plane.adelodunpeter.workers.dev"

var heartbeatEvery = 5 * time.Minute

var retryAfterFail = 30 * time.Second

// Info is what the heartbeat reports about this server.
type Info struct {
	Name      string
	NodeID    string
	PublicURL string
	// ShareInternet tells the account's other servers they may borrow it.
	ShareInternet bool
	// RemoteWork tells them they may run commands on it.
	RemoteWork bool
}

// Service keeps an enrolled server in touch with its account and verifies the
// tokens apps get from it. It is safe to create on a server that is not
// enrolled: it picks up the credential when one appears.
type Service struct {
	Dir  string
	Info func() Info
	Log  *slog.Logger
	// OnPeers receives the account's other servers after each check-in.
	OnPeers func([]Peer)
	// OnSkills receives the account's skills revision after each check-in.
	OnSkills func(int64)
	// OnPrompts receives the account's prompts revision after each check-in.
	OnPrompts func(int64)

	mu      sync.Mutex
	failed  bool
	cred    *Credential
	ver     *verifier
	revoked bool
	cancel  context.CancelFunc
	wake    chan struct{}
	peers   []Peer
	synced  time.Time
}

// Peers returns the account's other servers as of the last check-in.
func (s *Service) Peers() []Peer {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.revoked || s.cred == nil {
		return nil
	}
	return s.peers
}

// Sync checks in now, at most once every few seconds: a stranger dialing in can
// trigger it.
func (s *Service) Sync(ctx context.Context) {
	s.mu.Lock()
	cred := s.cred
	due := time.Since(s.synced) > 10*time.Second
	if due {
		s.synced = time.Now()
	}
	s.mu.Unlock()
	if cred != nil && due {
		c := *cred
		s.beat(ctx, &c)
	}
}

func (s *Service) log() *slog.Logger {
	if s.Log != nil {
		return s.Log
	}
	return slog.Default()
}

// Start runs the background loop until Close.
func (s *Service) Start() {
	ctx, cancel := context.WithCancel(context.Background())
	s.mu.Lock()
	s.cancel = cancel
	s.wake = make(chan struct{}, 1)
	s.mu.Unlock()
	go s.loop(ctx)
}

func (s *Service) Close() {
	s.mu.Lock()
	cancel := s.cancel
	s.mu.Unlock()
	if cancel != nil {
		cancel()
	}
}

// Refresh makes the loop look for a new credential right now.
func (s *Service) Refresh() {
	select {
	case s.wake <- struct{}{}:
	default:
	}
}

// Status reports the account link.
func (s *Service) Status() (cred *Credential, revoked bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.cred, s.revoked
}

func (s *Service) loop(ctx context.Context) {
	for {
		s.tick(ctx)
		wait := heartbeatEvery
		c, _ := s.Status()
		s.mu.Lock()
		failed := s.failed
		s.mu.Unlock()
		if c == nil {
			wait = 15 * time.Second
		} else if failed {
			wait = retryAfterFail
		}
		select {
		case <-ctx.Done():
			return
		case <-s.wake:
		case <-time.After(wait):
		}
	}
}

func (s *Service) tick(ctx context.Context) {
	s.mu.Lock()
	cred := s.cred
	s.mu.Unlock()
	if cred == nil {
		loaded, err := LoadCredential(s.Dir)
		if err != nil {
			return
		}
		s.mu.Lock()
		s.cred, s.ver, s.revoked = loaded, newVerifier(s.Dir, loaded), false
		cred = loaded
		s.mu.Unlock()
		s.log().Info("signed in to Console account", "server", cred.ServerID)
		s.ver.refresh(ctx, true)
	}
	s.beat(ctx, cred)
}

func (s *Service) beat(ctx context.Context, cred *Credential) {
	info := Info{Name: hostname()}
	if s.Info != nil {
		info = s.Info()
	}
	var reply heartbeatReply
	hctx, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()
	bearer := cred.ServerID + "." + cred.Secret
	if cred.AccountID != "" {
		bearer = cred.AccountID + "." + bearer
	}
	err := newClient(cred.API).do(hctx, "POST", "/v1/servers/heartbeat", bearer, heartbeatBody{
		Name: info.Name, NodeID: info.NodeID, PublicURL: info.PublicURL, Version: version.Commit(), Share: info.ShareInternet, RemoteWork: info.RemoteWork,
	}, &reply)
	var ae *apiError
	if errors.As(err, &ae) && ae.Status == 401 {
		s.log().Warn("Console account no longer recognises this server; run 'console login' again")
		if err := ClearCredential(s.Dir); err != nil {
			s.log().Warn("could not remove the rejected account credential", "error", err)
		}
		s.mu.Lock()
		s.cred, s.ver = nil, nil
		s.mu.Unlock()
		return
	}
	if err != nil {
		s.log().Debug("account heartbeat failed", "error", err)
		s.mu.Lock()
		s.failed = true
		s.mu.Unlock()
		return
	}
	s.mu.Lock()
	s.failed = false
	s.revoked = reply.Revoked
	s.peers = reply.Peers
	ver := s.ver
	s.mu.Unlock()
	if s.OnPeers != nil {
		s.OnPeers(reply.Peers)
	}
	if s.OnSkills != nil {
		s.OnSkills(reply.SkillsRev)
	}
	if s.OnPrompts != nil {
		s.OnPrompts(reply.PromptsRev)
	}
	if ver != nil {
		ver.setMinVersion(reply.TokenVersion)
		ver.refresh(ctx, false)
	}
	if reply.TokenVersion != cred.TokenVersion || (cred.AccountID == "" && reply.AccountID != "") {
		cred.TokenVersion = reply.TokenVersion
		if cred.AccountID == "" {
			cred.AccountID = reply.AccountID
		}
		if err := SaveCredential(s.Dir, *cred); err != nil {
			s.log().Warn("could not save the account credential", "error", err)
		}
	}
}

// Credential returns a copy of the enrolled credential, or nil when this
// server is not signed in. The relay manager reads it to authenticate
// /register and to resume the tunnel name the account already holds.
func (s *Service) Credential() *Credential {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.cred == nil {
		return nil
	}
	c := *s.cred
	return &c
}

// Authenticate verifies an account token. It reports false when this server is
// not enrolled or revoked, so callers fall back to other credentials.
func (s *Service) Authenticate(token string) (Claims, bool) {
	s.mu.Lock()
	ver, revoked := s.ver, s.revoked
	s.mu.Unlock()
	if ver == nil || revoked || strings.Count(token, ".") != 2 {
		return Claims{}, false
	}
	c, err := ver.verify(token, time.Now())
	return c, err == nil
}

func hostname() string {
	h, _ := os.Hostname()
	return h
}

// DefaultMachine describes this host for enrollment.
func DefaultMachine(name string) Machine {
	if strings.TrimSpace(name) == "" {
		name = hostname()
	}
	return Machine{Name: name, Platform: platformName()}
}

package remote

import (
	"context"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/cloudauth"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// Choice is the server an agent has switched to. The zero value is its own.
type Choice struct {
	ID   string `json:"id"`
	Name string `json:"name"`
}

const switchFile = "current.json"

// Pick finds the server called name and makes sure that it answers.
func (s *Service) Pick(ctx context.Context, name string) (Choice, error) {
	peer, err := s.find(ctx, name)
	if err != nil {
		return Choice{}, err
	}
	label := cleanName(peer.Name)
	ctx, cancel := context.WithTimeout(ctx, 2*probeTimeout)
	defer cancel()
	switch err := s.exchange(ctx, peer, "hello", projectRef{}, nil, nil, 0, nil); {
	case isRefused(err):
		return Choice{}, refusedf("%s: %s. Nothing was switched", label, err)
	case err != nil:
		return Choice{}, refusedf("%s does not answer, so it is probably asleep or offline. Nothing was switched", label)
	}
	return Choice{ID: peer.ID, Name: label}, nil
}

// SwitchTo makes c the server that the chat's calls go to. It is kept on disk,
// so a restart does not quietly move the chat back to its own server.
func (s *Service) SwitchTo(chat string, c Choice) error {
	dir, err := s.chatDir(chat)
	if err != nil {
		return err
	}
	path := filepath.Join(dir, switchFile)
	if c.ID == "" {
		if err := os.Remove(path); err != nil && !os.IsNotExist(err) {
			return err
		}
	} else if err := utils.WriteJSON(path, c); err != nil {
		return err
	}
	s.switches.Store(chat, c)
	return nil
}

// Switched is the server the chat's calls go to.
func (s *Service) Switched(chat string) Choice {
	if c, ok := s.switches.Load(chat); ok {
		return c.(Choice)
	}
	var c Choice
	if dir, err := s.chatDir(chat); err == nil {
		if _, err := readJSON(filepath.Join(dir, switchFile), &c); err != nil {
			slog.Warn("remote: cannot read which server a chat uses", "chat", chat, "error", err)
			// Calls fail until the agent chooses again, rather than run here.
			c = Choice{ID: "unknown", Name: "unknown"}
		}
	}
	s.switches.Store(chat, c)
	return c
}

// NameOf is what the agent calls a server, given by name or id.
func (s *Service) NameOf(server string) string {
	for _, p := range s.Peers() {
		if p.ID == server || strings.EqualFold(cleanName(p.Name), server) {
			return cleanName(p.Name)
		}
	}
	return cleanName(server)
}

// Reminder tells the agent where its calls go while a switch is on.
func (s *Service) Reminder(c Choice) string {
	if c.ID == "" {
		return ""
	}
	state := ""
	s.mu.Lock()
	if p := s.probes[c.ID]; p != nil && !p.at.IsZero() && !p.online {
		state = " It did not answer when last asked, so calls may fail; they never run here instead."
	}
	s.mu.Unlock()
	return fmt.Sprintf("You are working on %q now: console.server.use(%q) is on, so commands, files, browser, screen and the other server tools run there, not on this chat's own server.%s Go back with await console.server.use(\"local\") when the work there is done.", c.Name, c.Name, state)
}

// AddJob remembers which server a chat's background command runs on.
func (s *Service) AddJob(chat, jobID string, peer cloudauth.Peer) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.jobs[chat+"/"+jobID] = peer
}

// JobServer is the id of the server a chat's background command runs on, or ""
// when it is not on another one.
func (s *Service) JobServer(chat, jobID string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.jobs[chat+"/"+jobID].ID
}

// JobsElsewhere lists the chat's background commands on other servers.
func (s *Service) JobsElsewhere(chat string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	var lines []string
	for key, peer := range s.jobs {
		if id, ok := strings.CutPrefix(key, chat+"/"); ok {
			lines = append(lines, fmt.Sprintf("%s on %s", id, cleanName(peer.Name)))
		}
	}
	slices.Sort(lines)
	return strings.Join(lines, ", ")
}

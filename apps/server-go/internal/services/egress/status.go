package egress

import (
	"context"
	"crypto/tls"
	"errors"
	"io"
	"net"
	"net/http"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

const traceURL = "https://cloudflare.com/cdn-cgi/trace"

// PeerStatus is another server as the apps need to show it.
type PeerStatus struct {
	ID    string `json:"id"`
	Name  string `json:"name"`
	Share bool   `json:"share"`
}

// Status is what GET /api/egress reports.
type Status struct {
	Share bool   `json:"share"`
	Via   string `json:"via"`
	Panel string `json:"panel"`
	// Fallback is the setting; Offline is true while it has the agent's
	// browser going direct.
	Fallback bool         `json:"fallback"`
	Offline  bool         `json:"offline"`
	Peers    []PeerStatus `json:"peers"`
}

func (s *Service) Status(ctx context.Context) (Status, error) {
	// A check-in is a round trip to the control plane, so the known list is
	// answered at once and refreshed for the next read.
	if len(s.Peers()) == 0 {
		s.Refresh(ctx)
	} else {
		go func() {
			defer crashreport.Recover()
			s.Refresh(context.Background())
		}()
	}
	settings, err := LoadSettings(s.Dir)
	if err != nil {
		return Status{}, err
	}
	out := Status{Share: settings.Share, Via: settings.Via, Panel: settings.Panel, Peers: []PeerStatus{},
		Fallback: settings.Fallback, Offline: settings.Fallback && s.offline(settings.Via)}
	for _, p := range s.Peers() {
		out.Peers = append(out.Peers, PeerStatus{ID: p.ID, Name: p.Name, Share: p.Share})
	}
	return out, nil
}

// PublicIP asks a website which address it sees along the agent's route.
func (s *Service) PublicIP(ctx context.Context) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, 30*time.Second)
	defer cancel()
	client := http.Client{Transport: &http.Transport{
		DisableKeepAlives: true,
		TLSClientConfig:   &tls.Config{MinVersion: tls.VersionTLS12},
		DialContext: func(ctx context.Context, _, addr string) (net.Conn, error) {
			return s.dial(ctx, agentVia, addr)
		},
	}}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, traceURL, nil)
	if err != nil {
		return "", err
	}
	res, err := client.Do(req)
	if err != nil {
		return "", err
	}
	defer res.Body.Close()
	raw, err := io.ReadAll(io.LimitReader(res.Body, 4096))
	if err != nil {
		return "", err
	}
	for _, line := range strings.Split(string(raw), "\n") {
		if ip, ok := strings.CutPrefix(line, "ip="); ok {
			return ip, nil
		}
	}
	return "", errors.New("the check did not return an address")
}

package cloudauth

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"time"
)

type client struct {
	api  string
	http *http.Client
}

func newClient(api string) *client {
	return &client{api: api, http: &http.Client{Timeout: 20 * time.Second}}
}

// apiError carries the control plane's stable error shape.
type apiError struct {
	Status  int
	Code    string
	Message string
}

func (e *apiError) Error() string {
	if e.Message != "" {
		return e.Message
	}
	return fmt.Sprintf("control plane returned HTTP %d", e.Status)
}

func (c *client) do(ctx context.Context, method, path, bearer string, in, out any) error {
	var body io.Reader
	if in != nil {
		raw, _ := json.Marshal(in)
		body = bytes.NewReader(raw)
	}
	req, err := http.NewRequestWithContext(ctx, method, c.api+path, body)
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("User-Agent", "console-server")
	if bearer != "" {
		req.Header.Set("Authorization", "Bearer "+bearer)
	}
	res, err := c.http.Do(req)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	raw, _ := io.ReadAll(io.LimitReader(res.Body, 32<<20))
	if res.StatusCode >= 300 {
		var e struct {
			Error struct{ Code, Message string } `json:"error"`
		}
		_ = json.Unmarshal(raw, &e)
		return &apiError{Status: res.StatusCode, Code: e.Error.Code, Message: e.Error.Message}
	}
	if out == nil {
		return nil
	}
	return json.Unmarshal(raw, out)
}

type heartbeatBody struct {
	Name      string `json:"name"`
	NodeID    string `json:"node_id"`
	PublicURL string `json:"public_url"`
	Version   string `json:"version"`
	Share     bool   `json:"share_internet"`
	// RemoteWork is left out while the feature is off, so nothing changes on
	// the wire for servers that do not use it.
	RemoteWork bool `json:"remote_work,omitempty"`
}

type heartbeatReply struct {
	Revoked      bool   `json:"revoked"`
	Name         string `json:"name"`
	TokenVersion int    `json:"token_version"`
	AccountID    string `json:"account_id"`
	Peers        []Peer `json:"peers"`
	SkillsRev    int64  `json:"skills_revision"`
	PromptsRev   int64  `json:"prompts_revision"`
}

// Peer is another server on the same account.
type Peer struct {
	ID     string `json:"id"`
	Name   string `json:"name"`
	NodeID string `json:"node_id"`
	Share  bool   `json:"share_internet"`
	// RemoteWork reports that the server runs work for the account's others.
	RemoteWork bool   `json:"remote_work,omitempty"`
	Platform   string `json:"platform,omitempty"`
	Version    string `json:"version,omitempty"`
	// LastSeen is the last recorded check-in in Unix milliseconds.
	LastSeen int64 `json:"last_heartbeat_at,omitempty"`
}

type jwk struct {
	Kid string `json:"kid"`
	Kty string `json:"kty"`
	Crv string `json:"crv"`
	X   string `json:"x"`
	Y   string `json:"y"`
}

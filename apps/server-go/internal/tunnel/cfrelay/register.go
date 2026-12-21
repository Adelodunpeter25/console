package cfrelay

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"strings"
	"time"
)

var (
	errNameTaken = errors.New("cfrelay: that relay name is already taken")
	errBadName   = errors.New("cfrelay: that relay name is not valid")
)

var errNotEnrolled = errors.New("cfrelay: this server is not signed in to a Console account; run 'console login' first")

// bearer is the server credential /register expects:
// "<accountId>.<serverId>.<secret>", or the older "<serverId>.<secret>".
func (m *Manager) bearer() (string, bool) {
	if m.Credentials == nil {
		return "", false
	}
	cred := m.Credentials()
	if cred == nil || cred.ServerID == "" || cred.Secret == "" {
		return "", false
	}
	if cred.AccountID != "" {
		return cred.AccountID + "." + cred.ServerID + "." + cred.Secret, true
	}
	return cred.ServerID + "." + cred.Secret, true
}

// register claims a name (the configured one, or a generated one) and
// stores the identity. Only an enrolled server may register.
func (m *Manager) register(ctx context.Context, store Store) (*Identity, error) {
	cred, ok := m.bearer()
	if !ok {
		return nil, errNotEnrolled
	}
	body, _ := json.Marshal(map[string]string{"name": strings.ToLower(strings.TrimSpace(m.Name))})
	if strings.TrimSpace(m.Name) == "" {
		body = []byte("{}")
	}
	endpoint := strings.TrimRight(m.api.String(), "/") + "/register"
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, endpoint, bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("User-Agent", userAgent)
	req.Header.Set("Authorization", "Bearer "+cred)
	client := m.HTTPClient
	if client == nil {
		client = &http.Client{Timeout: 20 * time.Second}
	}
	res, err := client.Do(req)
	if err != nil {
		return nil, fmt.Errorf("cfrelay: register: %w", err)
	}
	defer res.Body.Close()
	raw, _ := io.ReadAll(io.LimitReader(res.Body, 1<<16))

	if res.StatusCode == http.StatusConflict {
		// The server already holds a name (its saved tunnel), or the name is
		// taken. If it is ours, the caller resumes it from the credential.
		var held struct {
			Name string `json:"name"`
		}
		_ = json.Unmarshal(raw, &held)
		if held.Name != "" && m.Credentials != nil {
			if c := m.Credentials(); c != nil && c.RelayName == held.Name && c.RelayToken != "" {
				return &Identity{Name: held.Name, URL: m.api.String() + "/" + held.Name, API: m.api.String(), Token: c.RelayToken}, nil
			}
		}
		return nil, errNameTaken
	}
	switch res.StatusCode {
	case http.StatusOK:
	case http.StatusBadRequest:
		return nil, fmt.Errorf("%w: %s", errBadName, strings.TrimSpace(string(raw)))
	case http.StatusUnauthorized:
		return nil, errNotEnrolled
	default:
		return nil, fmt.Errorf("cfrelay: register: HTTP %d", res.StatusCode)
	}
	var out struct {
		Name  string `json:"name"`
		Token string `json:"token"`
		URL   string `json:"url"`
	}
	if err := json.Unmarshal(raw, &out); err != nil || out.Name == "" || out.Token == "" || out.URL == "" {
		return nil, errors.New("cfrelay: register: unexpected response")
	}
	id := Identity{Name: out.Name, URL: out.URL, API: m.api.String(), Token: out.Token}
	if m.RememberRelay != nil {
		if err := m.RememberRelay(id.Name, id.Token); err != nil {
			return nil, err
		}
	}
	if err := store.Save(id); err != nil {
		return nil, err
	}
	m.log().Info("relay name registered", "url", id.URL)
	return &id, nil
}

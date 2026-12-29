package cloudauth

import (
	"context"
	"encoding/base64"
	"errors"
)

// ShareArtifact uploads an artifact snapshot to the control plane, which
// serves it publicly at an unguessable URL. Passing a previous token
// replaces that snapshot in place, keeping the URL stable. Returns the
// share token and the public URL.
func (s *Service) ShareArtifact(ctx context.Context, slug, title, kind string, content []byte, token string) (string, string, error) {
	cred := s.Credential()
	if cred == nil || cred.AccountID == "" {
		return "", "", errors.New("sharing needs a Console account; sign in first")
	}
	body := map[string]any{
		"slug":    slug,
		"title":   title,
		"kind":    kind,
		"content": base64.StdEncoding.EncodeToString(content),
	}
	if token != "" {
		body["token"] = token
	}
	var out struct {
		Token string `json:"token"`
		URL   string `json:"url"`
	}
	if err := newClient(cred.API).do(ctx, "POST", "/v1/servers/artifacts/share",
		cred.AccountID+"."+cred.ServerID+"."+cred.Secret, body, &out); err != nil {
		return "", "", err
	}
	return out.Token, out.URL, nil
}

// UnshareArtifact revokes one shared artifact snapshot.
func (s *Service) UnshareArtifact(ctx context.Context, token string) error {
	cred := s.Credential()
	if cred == nil || cred.AccountID == "" {
		return errors.New("unsharing needs a Console account; sign in first")
	}
	return newClient(cred.API).do(ctx, "POST", "/v1/servers/artifacts/unshare",
		cred.AccountID+"."+cred.ServerID+"."+cred.Secret,
		map[string]any{"token": token}, nil)
}

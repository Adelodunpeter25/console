// Sharing: publish an artifact snapshot to the control plane for a public,
// unguessable URL, and revoke it. A shared snapshot is refreshed on every
// update, so the URL always reflects the latest revision.
package artifacts

import (
	"context"
	"os"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// Sharer publishes artifact snapshots on the hosted control plane.
// cloudauth.Service implements it; nil means the server cannot share.
type Sharer interface {
	ShareArtifact(ctx context.Context, slug, title, kind string, content []byte, token string) (token2, url string, err error)
	UnshareArtifact(ctx context.Context, token string) error
}

// MaxShareBytes matches the control plane's cap, checked locally so an
// oversized artifact fails before the upload round-trip.
const MaxShareBytes = 512 * 1024

type shareInput struct {
	Slug string `json:"slug" jsonschema:"required,description=Artifact slug returned by createArtifact or listArtifact."`
}

// NewShareArtifactTool publishes an artifact and returns its public URL.
func NewShareArtifactTool(root string, sharer Sharer) tools.Tool {
	return tools.NewTool(
		"shareArtifact",
		"Publish an artifact to a public, unguessable URL that anyone can open in a browser, outside this machine. Returns the URL to give the user. Updates to the artifact refresh the shared copy.",
		tools.TierWrite,
		func(ctx context.Context, in shareInput) (any, error) {
			return executeShare(ctx, root, sharer, in)
		},
	)
}

// NewUnshareArtifactTool revokes an artifact's public URL.
func NewUnshareArtifactTool(root string, sharer Sharer) tools.Tool {
	return tools.NewTool(
		"unshareArtifact",
		"Revoke an artifact's public share URL. The URL stops working; the artifact itself stays.",
		tools.TierWrite,
		func(ctx context.Context, in shareInput) (any, error) {
			return executeUnshare(ctx, root, sharer, in)
		},
	)
}

// NewDeleteArtifactTool removes an artifact permanently.
func NewDeleteArtifactTool(root string, sharer Sharer) tools.Tool {
	return tools.NewTool(
		"deleteArtifact",
		"Permanently delete an artifact: its file and history are removed, and its public share URL is revoked. Only when the user asks to delete one.",
		tools.TierWrite,
		func(ctx context.Context, in shareInput) (any, error) {
			return executeDelete(ctx, root, sharer, in)
		},
	)
}

func executeShare(ctx context.Context, root string, sharer Sharer, in shareInput) (any, error) {
	storeMu.Lock()
	defer storeMu.Unlock()
	if sharer == nil {
		return nil, tools.NewToolError("sharing is unavailable on this server")
	}
	slug := strings.TrimSpace(in.Slug)
	if slug == "" {
		return nil, tools.NewToolError("slug is required")
	}
	meta, err := readMeta(root, slug)
	if err != nil {
		return nil, err
	}
	doc, err := readDoc(root, slug, meta.Kind)
	if err != nil {
		return nil, err
	}
	if len(doc) > MaxShareBytes {
		return nil, tools.NewToolError("%q is %d bytes; shares are capped at %d bytes", slug, len(doc), MaxShareBytes)
	}
	// A re-share passes its existing token so the URL stays stable.
	token := ""
	shared := false
	if meta.Share != nil {
		token = meta.Share.Token
		shared = true
	}
	newToken, url, err := sharer.ShareArtifact(ctx, slug, meta.Title, meta.Kind, []byte(doc), token)
	if err != nil {
		return nil, tools.NewToolError("share failed: %v", err)
	}
	meta.Share = &Share{Token: newToken, URL: url, At: time.Now().UTC()}
	if err := writeArtifactFiles(root, slug, doc, meta); err != nil {
		return nil, tools.NewToolError("%v", err)
	}
	verb := "Shared"
	if shared {
		verb = "Re-shared"
	}
	return map[string]any{
		"slug":    slug,
		"url":     url,
		"message": verb + " artifact at " + url + ". Give this URL to the user.",
	}, nil
}

func executeUnshare(ctx context.Context, root string, sharer Sharer, in shareInput) (any, error) {
	storeMu.Lock()
	defer storeMu.Unlock()
	if sharer == nil {
		return nil, tools.NewToolError("sharing is unavailable on this server")
	}
	slug := strings.TrimSpace(in.Slug)
	if slug == "" {
		return nil, tools.NewToolError("slug is required")
	}
	meta, err := readMeta(root, slug)
	if err != nil {
		return nil, err
	}
	if meta.Share == nil {
		return nil, tools.NewToolError("%q is not shared", slug)
	}
	if err := sharer.UnshareArtifact(ctx, meta.Share.Token); err != nil {
		return nil, tools.NewToolError("unshare failed: %v", err)
	}
	doc, err := readDoc(root, slug, meta.Kind)
	if err != nil {
		return nil, err
	}
	meta.Share = nil
	if err := writeArtifactFiles(root, slug, doc, meta); err != nil {
		return nil, tools.NewToolError("%v", err)
	}
	return map[string]any{"slug": slug, "unshared": true}, nil
}

// refreshShare re-uploads a shared artifact's snapshot after an update. A
// failure must not fail the update, so the returned note only reports it.
func refreshShare(ctx context.Context, sharer Sharer, slug, kind, doc string, meta *Meta) string {
	if sharer == nil || meta.Share == nil {
		return ""
	}
	token, url, err := sharer.ShareArtifact(ctx, slug, meta.Title, kind, []byte(doc), meta.Share.Token)
	if err != nil {
		return " (note: refreshing the shared copy failed: " + err.Error() + ")"
	}
	meta.Share.Token = token
	meta.Share.URL = url
	meta.Share.At = time.Now().UTC()
	return ""
}

// executeDelete removes an artifact's document and sidecar, revoking its
// public share first when one exists.
func executeDelete(ctx context.Context, root string, sharer Sharer, in shareInput) (any, error) {
	slug := strings.TrimSpace(in.Slug)
	if slug == "" {
		return nil, tools.NewToolError("slug is required")
	}
	meta, err := readMeta(root, slug)
	if err != nil {
		return nil, err
	}
	if meta.Share != nil {
		if sharer == nil {
			return nil, tools.NewToolError("%q is shared; sharing is unavailable on this server, so its public URL cannot be revoked — unshare it from a session with sharing", slug)
		}
		if err := sharer.UnshareArtifact(ctx, meta.Share.Token); err != nil {
			return nil, tools.NewToolError("revoking the public share failed: %v", err)
		}
	}
	if err := os.Remove(docPath(root, slug, meta.Kind)); err != nil && !os.IsNotExist(err) {
		return nil, tools.NewToolError("%v", err)
	}
	if err := os.Remove(metaPath(root, slug)); err != nil && !os.IsNotExist(err) {
		return nil, tools.NewToolError("%v", err)
	}
	return map[string]any{
		"slug":    slug,
		"deleted": true,
		"message": "Deleted artifact " + slug + ".",
	}, nil
}

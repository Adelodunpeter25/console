package tools

import (
	"context"
	"fmt"
	"strings"

	"github.com/MoeForge/moego/json"

	fssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
)

type showMediaInput struct {
	Path  string `json:"path" jsonschema:"required,description=Workspace media path, file:// path, http(s):// URL, or data:image/... URI."`
	Title string `json:"title,omitempty" jsonschema:"description=Optional card title shown above the media."`
}

// ShowMedia is the unbound default instance used by DefaultTools().
var ShowMedia = NewShowMediaTool("", "", nil)

// NewShowMediaTool returns showMedia bound to cwd. When store is set, local
// media bytes are copied into the session's image store so the card keeps
// working after the workspace file moves or disappears.
func NewShowMediaTool(cwd, sessionID string, store func(sessionID string, body []byte) (string, error)) Tool {
	return NewTool(
		"showMedia",
		"Show media inline in the chat for the user: images, PDFs, audio, or video. Use this when the user asks to see or show a file; reading a file only makes it visible to you. Accepts a workspace path, file:// path, http(s):// URL, or data:image/... URI.",
		TierRead,
		func(_ context.Context, in showMediaInput) (any, error) {
			return executeShowMedia(cwd, sessionID, store, in)
		},
	)
}

func executeShowMedia(cwd, sessionID string, store func(sessionID string, body []byte) (string, error), in showMediaInput) (any, error) {
	target, err := resolveMediaTarget(cwd, in.Path)
	if err != nil {
		return nil, err
	}

	title := strings.TrimSpace(in.Title)
	if len([]rune(title)) > maxTitleRunes {
		title = string([]rune(title)[:maxTitleRunes])
	}
	ref := ""
	if store != nil && len(target.body) > 0 {
		ref, _ = store(sessionID, target.body)
	}

	block := mediaVisualBlock(target, ref)
	block = pdfDisplayBlock(target, sessionID, store, block)
	spec := map[string]any{"version": 1, "blocks": []map[string]any{block}}
	if title != "" {
		spec["title"] = title
	}
	raw, err := json.Marshal(spec)
	if err != nil {
		return nil, NewToolError("failed to encode media visual: %v", err)
	}

	summary := fmt.Sprintf("Showing %s %q.", target.kind, target.label)
	if title != "" {
		summary = fmt.Sprintf("Showing %s %q (%s).", target.kind, title, target.label)
	}
	return Envelope{
		Content: []map[string]any{mediaText(summary)},
		Visual:  &VisualArtifact{Version: 1, Spec: raw},
	}, nil
}

// pdfDisplayBlock stores a rendered first page so the transcript can use the
// reliable image viewer. The webview PDF path is kept as fallback for older
// messages and headless tools with no image store.
func pdfDisplayBlock(
	target mediaTarget,
	sessionID string,
	store func(sessionID string, body []byte) (string, error),
	fallback map[string]any,
) map[string]any {
	if target.kind != mediaKindPdf || target.remote || store == nil {
		return fallback
	}
	page, err := fssvc.RenderPdfPage(target.target, 1, 120)
	if err != nil {
		return fallback
	}
	ref, err := store(sessionID, page)
	if err != nil || ref == "" {
		return fallback
	}
	return map[string]any{
		"type":     mediaKindImage,
		"path":     target.target,
		"ref":      ref,
		"alt":      target.label,
		"mimeType": "image/png",
	}
}

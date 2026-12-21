package tools

import (
	"bytes"
	"context"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"strings"

	"github.com/MoeForge/moego/base64"
	"github.com/MoeForge/moego/json"

	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
)

const maxTitleRunes = 200

type renderImageInput struct {
	Path  string `json:"path" jsonschema:"required,description=Workspace image path, file:// path, http(s):// URL, or data:image/... URI."`
	Title string `json:"title,omitempty" jsonschema:"description=Optional card title shown above the image."`
}

// RenderImage is the unbound default instance used by DefaultTools().
var RenderImage = NewRenderImageTool("", "", nil)

// NewRenderImageTool returns the renderImage tool bound to cwd. When store is
// set, local images are copied into the session's image store so the card
// keeps working after the workspace file is moved or deleted.
func NewRenderImageTool(cwd, sessionID string, store func(sessionID string, body []byte) (string, error)) Tool {
	return NewTool(
		"renderImage",
		"Show an image inline in the chat for the user. Use this when the user asks to see or show an image; reading the image file only makes it visible to you. Accepts a workspace image path, file:// path, http(s):// URL, or data:image/... URI, with an optional title.",
		TierRead,
		func(_ context.Context, in renderImageInput) (any, error) {
			return executeRenderImage(cwd, sessionID, store, in)
		},
	)
}

func executeRenderImage(cwd, sessionID string, store func(sessionID string, body []byte) (string, error), in renderImageInput) (any, error) {
	target, label, body, mime, err := resolveRenderImageTarget(cwd, in.Path)
	if err != nil {
		return nil, err
	}

	title := strings.TrimSpace(in.Title)
	if len([]rune(title)) > maxTitleRunes {
		title = string([]rune(title)[:maxTitleRunes])
	}
	block := map[string]any{
		"type": "image",
		"path": target,
	}
	if store != nil && len(body) > 0 {
		if ref, storeErr := store(sessionID, body); storeErr == nil && ref != "" {
			block["ref"] = ref
			if mime != "" {
				block["mimeType"] = mime
			}
		}
	}

	spec := map[string]any{
		"version": 1,
		"blocks":  []map[string]any{block},
	}
	if title != "" {
		spec["title"] = title
	}

	raw, err := json.Marshal(spec)
	if err != nil {
		return nil, NewToolError("failed to encode image visual: %v", err)
	}

	summary := fmt.Sprintf("Rendered image %q.", label)
	if title != "" {
		summary = fmt.Sprintf("Rendered image %q (%s).", title, label)
	}

	return Envelope{
		Content: []map[string]any{{"type": "text", "text": summary}},
		Visual:  &VisualArtifact{Version: 1, Spec: raw},
	}, nil
}

func resolveRenderImageTarget(cwd, rawPath string) (target string, label string, body []byte, mime string, err error) {
	p := strings.TrimSpace(rawPath)
	if p == "" {
		return "", "", nil, "", NewToolError("path is required")
	}

	lower := strings.ToLower(p)
	if strings.HasPrefix(lower, "http://") || strings.HasPrefix(lower, "https://") {
		u, parseErr := url.Parse(p)
		if parseErr != nil || u.Host == "" {
			return "", "", nil, "", NewToolError("invalid image URL %q", p)
		}
		name := filepath.Base(u.Path)
		if name == "" || name == "." || name == "/" {
			name = u.Host
		}
		return p, name, nil, "", nil
	}

	if strings.HasPrefix(lower, "data:") {
		if !strings.HasPrefix(lower, "data:image/") {
			return "", "", nil, "", NewToolError("data URI must have an image/* media type")
		}
		if len(p) > readMaxImageBytes {
			return "", "", nil, "", NewToolError("data URI exceeds %d byte limit", readMaxImageBytes)
		}
		decoded := dataURIBody(p)
		return p, "inline image", decoded.body, decoded.mime, nil
	}

	abs := resolveImagePath(p, cwd)
	if abs == "" {
		return "", "", nil, "", NewToolError("cannot resolve image path %q", p)
	}
	info, statErr := os.Stat(abs)
	if statErr != nil {
		return "", "", nil, "", NewToolError("cannot read %s: %v", p, statErr)
	}
	if info.IsDir() {
		return "", "", nil, "", NewToolError("%s is a directory, not an image", p)
	}
	if info.Size() > readMaxImageBytes {
		return "", "", nil, "", NewToolError("%s is %d bytes, over the %d byte limit", p, info.Size(), readMaxImageBytes)
	}
	data, readErr := os.ReadFile(abs)
	if readErr != nil {
		return "", "", nil, "", NewToolError("cannot read %s: %v", p, readErr)
	}
	n := len(data)
	if n > 512 {
		n = 512
	}
	head := data[:n]
	mime = imageutil.SniffMime(head)
	if mime == "" && looksLikeSVG(abs, head) {
		mime = "image/svg+xml"
	}
	if mime == "" {
		return "", "", nil, "", NewToolError("%s is not a supported image (png, jpeg, gif, webp, svg)", p)
	}
	return abs, filepath.Base(abs), data, mime, nil
}

type dataURIParts struct {
	body []byte
	mime string
}

func dataURIBody(p string) dataURIParts {
	comma := strings.Index(p, ",")
	if comma < 0 {
		return dataURIParts{}
	}
	mime := strings.TrimSpace(strings.SplitN(p[len("data:"):comma], ";", 2)[0])
	body, err := base64.StdEncoding.DecodeString(p[comma+1:])
	if err != nil {
		return dataURIParts{mime: mime}
	}
	return dataURIParts{body: body, mime: mime}
}

func looksLikeSVG(path string, head []byte) bool {
	if strings.ToLower(filepath.Ext(path)) != ".svg" {
		return false
	}
	return bytes.Contains(bytes.ToLower(head), []byte("<svg"))
}

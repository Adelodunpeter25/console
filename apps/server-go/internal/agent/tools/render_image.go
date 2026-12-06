package tools

import (
	"bytes"
	"context"
	"fmt"
	"io"
	"net/url"
	"os"
	"path/filepath"
	"strings"

	"github.com/MoeForge/moego/json"

	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
)

const maxTitleRunes = 200

type renderImageInput struct {
	Path    string `json:"path" jsonschema:"required,description=Workspace image path, file:// path, http(s):// URL, or data:image/... URI."`
	Title   string `json:"title,omitempty" jsonschema:"description=Optional card title shown above the image."`
	Caption string `json:"caption,omitempty" jsonschema:"description=Optional caption / alt text shown below the image."`
}

// RenderImage is the unbound default instance used by DefaultTools().
var RenderImage = NewRenderImageTool("")

// NewRenderImageTool returns the renderImage tool bound to cwd.
func NewRenderImageTool(cwd string) Tool {
	return NewTool(
		"renderImage",
		"Render an image inline in the chat for the user. Accepts a workspace image path, file:// path, http(s):// URL, or data:image/... URI, with optional title and caption.",
		TierRead,
		func(_ context.Context, in renderImageInput) (any, error) {
			return executeRenderImage(cwd, in)
		},
	)
}

func executeRenderImage(cwd string, in renderImageInput) (any, error) {
	target, label, err := resolveRenderImageTarget(cwd, in.Path)
	if err != nil {
		return nil, err
	}

	title := strings.TrimSpace(in.Title)
	if len([]rune(title)) > maxTitleRunes {
		title = string([]rune(title)[:maxTitleRunes])
	}
	caption := strings.TrimSpace(in.Caption)

	block := map[string]any{
		"type": "image",
		"path": target,
	}
	if caption != "" {
		block["alt"] = caption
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

func resolveRenderImageTarget(cwd, rawPath string) (target string, label string, err error) {
	p := strings.TrimSpace(rawPath)
	if p == "" {
		return "", "", NewToolError("path is required")
	}

	lower := strings.ToLower(p)
	if strings.HasPrefix(lower, "http://") || strings.HasPrefix(lower, "https://") {
		u, parseErr := url.Parse(p)
		if parseErr != nil || u.Host == "" {
			return "", "", NewToolError("invalid image URL %q", p)
		}
		name := filepath.Base(u.Path)
		if name == "" || name == "." || name == "/" {
			name = u.Host
		}
		return p, name, nil
	}

	if strings.HasPrefix(lower, "data:") {
		if !strings.HasPrefix(lower, "data:image/") {
			return "", "", NewToolError("data URI must have an image/* media type")
		}
		if len(p) > readMaxImageBytes {
			return "", "", NewToolError("data URI exceeds %d byte limit", readMaxImageBytes)
		}
		return p, "inline image", nil
	}

	abs := resolveImagePath(p, cwd)
	if abs == "" {
		return "", "", NewToolError("cannot resolve image path %q", p)
	}
	info, statErr := os.Stat(abs)
	if statErr != nil {
		return "", "", NewToolError("cannot read %s: %v", p, statErr)
	}
	if info.IsDir() {
		return "", "", NewToolError("%s is a directory, not an image", p)
	}
	if info.Size() > readMaxImageBytes {
		return "", "", NewToolError("%s is %d bytes, over the %d byte limit", p, info.Size(), readMaxImageBytes)
	}

	f, openErr := os.Open(abs)
	if openErr != nil {
		return "", "", NewToolError("cannot open %s: %v", p, openErr)
	}
	defer f.Close()

	var prefix [512]byte
	n, readErr := io.ReadFull(f, prefix[:])
	if readErr != nil && readErr != io.EOF && readErr != io.ErrUnexpectedEOF {
		return "", "", NewToolError("cannot read %s: %v", p, readErr)
	}
	head := prefix[:n]
	if imageutil.SniffMime(head) == "" && !looksLikeSVG(abs, head) {
		return "", "", NewToolError("%s is not a supported image (png, jpeg, gif, webp, svg)", p)
	}

	return abs, filepath.Base(abs), nil
}

func looksLikeSVG(path string, head []byte) bool {
	if strings.ToLower(filepath.Ext(path)) != ".svg" {
		return false
	}
	return bytes.Contains(bytes.ToLower(head), []byte("<svg"))
}

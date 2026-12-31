package tools

import (
	"bytes"
	"context"
	"fmt"
	"io"
	"mime"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"

	"github.com/MoeForge/moego/base64"

	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
)

const (
	mediaKindImage = "image"
	mediaKindPdf   = "pdf"
	mediaKindAudio = "audio"
	mediaKindVideo = "video"

	maxStoredMediaBytes = 10 << 20
	maxTitleRunes       = 200
)

type mediaTarget struct {
	target string
	label  string
	mime   string
	kind   string
	body   []byte
	remote bool
}

func resolveMediaTarget(cwd, raw string) (mediaTarget, error) {
	p := strings.TrimSpace(raw)
	if p == "" {
		return mediaTarget{}, NewToolError("path is required")
	}
	lower := strings.ToLower(p)

	if strings.HasPrefix(lower, "http://") || strings.HasPrefix(lower, "https://") {
		u, err := url.Parse(p)
		if err != nil || u.Host == "" {
			return mediaTarget{}, NewToolError("invalid media URL %q", p)
		}
		name := filepath.Base(u.Path)
		if name == "" || name == "." || name == "/" {
			name = u.Host
		}
		return mediaTarget{target: p, label: name, mime: mediaMimeForPath(name), kind: mediaKindForPath(name), remote: true}, nil
	}

	if strings.HasPrefix(lower, "data:") {
		if !strings.HasPrefix(lower, "data:image/") {
			return mediaTarget{}, NewToolError("data URI must have an image/* media type")
		}
		if len(p) > maxStoredMediaBytes {
			return mediaTarget{}, NewToolError("data URI exceeds %d byte limit", maxStoredMediaBytes)
		}
		parts := dataURIBody(p)
		return mediaTarget{target: p, label: "inline image", mime: parts.mime, kind: mediaKindImage, body: parts.body}, nil
	}

	abs := resolveImagePath(p, cwd)
	if abs == "" {
		return mediaTarget{}, NewToolError("cannot resolve media path %q", p)
	}
	info, err := os.Stat(abs)
	if err != nil {
		return mediaTarget{}, NewToolError("cannot read %s: %v", p, err)
	}
	if info.IsDir() {
		return mediaTarget{}, NewToolError("%s is a directory, not a media file", p)
	}
	mimeType := mediaMimeForPath(abs)
	kind := mediaKindForPath(abs)
	var head [512]byte
	f, err := os.Open(abs)
	if err != nil {
		return mediaTarget{}, NewToolError("cannot read %s: %v", p, err)
	}
	n, _ := f.Read(head[:])
	_ = f.Close()
	if sniffed := imageutil.SniffMime(head[:n]); sniffed != "" {
		mimeType, kind = sniffed, mediaKindImage
	} else if looksLikeSVG(abs, head[:n]) {
		mimeType, kind = "image/svg+xml", mediaKindImage
	}
	if kind == "" {
		return mediaTarget{}, NewToolError("%s is not a supported media file (image, PDF, audio, or video)", p)
	}
	var body []byte
	if kind == mediaKindImage && info.Size() <= maxStoredMediaBytes {
		body, err = os.ReadFile(abs)
		if err != nil {
			return mediaTarget{}, NewToolError("cannot read %s: %v", p, err)
		}
	}
	return mediaTarget{target: abs, label: filepath.Base(abs), mime: mimeType, kind: kind, body: body}, nil
}

func mediaKindForPath(path string) string {
	ext := strings.ToLower(filepath.Ext(path))
	switch ext {
	case ".pdf":
		return mediaKindPdf
	case ".mp3", ".wav", ".flac", ".ogg", ".m4a", ".aac":
		return mediaKindAudio
	case ".mp4", ".mov", ".avi", ".mkv", ".webm":
		return mediaKindVideo
	case ".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg":
		return mediaKindImage
	default:
		return ""
	}
}

func mediaMimeForPath(path string) string {
	known := map[string]string{
		".pdf": "application/pdf", ".mp3": "audio/mpeg", ".wav": "audio/wav",
		".flac": "audio/flac", ".ogg": "audio/ogg", ".m4a": "audio/mp4", ".aac": "audio/aac",
		".mp4": "video/mp4", ".mov": "video/quicktime", ".avi": "video/x-msvideo",
		".mkv": "video/x-matroska", ".webm": "video/webm",
		".svg": "image/svg+xml",
	}
	if mt := known[strings.ToLower(filepath.Ext(path))]; mt != "" {
		return mt
	}
	if mt := mime.TypeByExtension(strings.ToLower(filepath.Ext(path))); mt != "" {
		return mt
	}
	return ""
}

func mediaVisualBlock(t mediaTarget, ref string) map[string]any {
	path := t.target
	// A stored image is served by its ref, so an inline data URI would only
	// bloat every transcript page that carries the card.
	if ref != "" && strings.HasPrefix(strings.ToLower(path), "data:") {
		path = "inline-image"
	}
	block := map[string]any{"type": mediaKindImage, "path": path}
	if t.kind != mediaKindImage {
		block = map[string]any{
			"type":  "media",
			"kind":  t.kind,
			"path":  path,
			"label": t.label,
		}
	}
	if ref != "" {
		block["ref"] = ref
	}
	if t.mime != "" {
		block["mimeType"] = t.mime
	}
	return block
}

func runMediaCommand(ctx context.Context, timeout time.Duration, name string, args ...string) ([]byte, error) {
	runCtx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	out, err := exec.CommandContext(runCtx, name, args...).Output()
	if err != nil {
		return nil, fmt.Errorf("%s failed: %w", name, err)
	}
	return out, nil
}

func mediaText(text string) map[string]any {
	return map[string]any{"type": "text", "text": text}
}

func nativeFilePart(data []byte, mimeType, name string) map[string]any {
	return map[string]any{
		"type":     "file",
		"data":     base64.StdEncoding.EncodeToString(data),
		"mimeType": mimeType,
		"name":     name,
	}
}

func readFileWithinLimit(path string, limit int) ([]byte, bool) {
	f, err := os.Open(path)
	if err != nil {
		return nil, false
	}
	defer f.Close()
	data, err := io.ReadAll(io.LimitReader(f, int64(limit)+1))
	if err != nil || len(data) > limit {
		return nil, false
	}
	return data, true
}

func truncateMediaText(s string, limit int) string {
	if len(s) <= limit {
		return s
	}
	return s[:limit] + "\n[truncated]"
}

func looksLikeSVG(path string, head []byte) bool {
	if strings.ToLower(filepath.Ext(path)) != ".svg" {
		return false
	}
	return bytes.Contains(bytes.ToLower(head), []byte("<svg"))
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
	mediaType := strings.TrimSpace(strings.SplitN(p[len("data:"):comma], ";", 2)[0])
	body, err := base64.StdEncoding.DecodeString(p[comma+1:])
	if err != nil {
		return dataURIParts{mime: mediaType}
	}
	if sniffed := http.DetectContentType(body); strings.HasPrefix(sniffed, "image/") {
		mediaType = sniffed
	}
	return dataURIParts{body: body, mime: mediaType}
}

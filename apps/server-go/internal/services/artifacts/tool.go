package artifacts

import (
	"os"
	"path/filepath"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
)

// Options binds the tools to one session's workspace.
type Options struct {
	// Cwd is the session working directory; relative paths resolve against it.
	Cwd string
	// ArtifactsDir is where created artifacts live; empty disables them.
	ArtifactsDir string
	// SessionID owns artifacts this session creates; it gates rewriting
	// artifacts other sessions created.
	SessionID string
	// Sharer publishes artifact snapshots to the control plane; nil disables
	// the share tools.
	Sharer Sharer
}

// HtmlArtifact is the client-rendered page riding on a tool result. Path is
// the workspace .html file; Snapshot is an optional PNG for the collapsed
// card state.
type HtmlArtifact struct {
	Path     string `json:"path"`
	Title    string `json:"title"`
	Height   uint32 `json:"height"`
	Snapshot []byte `json:"snapshot,omitempty"`
}

// validatePage reads/validates path or inline html without writing a scratch file.
func validatePage(opts Options, pathArg, htmlArg string) (absPath string, html string, isInline bool, err error) {
	pathArg = strings.TrimSpace(pathArg)
	htmlArg = strings.TrimSpace(htmlArg)
	if (pathArg == "") == (htmlArg == "") {
		return "", "", false, tools.NewToolError("pass exactly one of path or html")
	}
	if pathArg != "" {
		if !IsHTMLPath(pathArg) {
			return "", "", false, tools.NewToolError("%q is not an .html file", pathArg)
		}
		abs := resolveWorkspacePath(opts.Cwd, pathArg)
		data, err := os.ReadFile(abs)
		if err != nil {
			return "", "", false, tools.NewToolError("cannot read %s: %v", pathArg, err)
		}
		if len(data) > MaxFileBytes {
			return "", "", false, tools.NewToolError("%s is %d bytes; pages are capped at %d", pathArg, len(data), MaxFileBytes)
		}
		doc := string(data)
		if !LooksLikeDocument(doc) {
			return "", "", false, tools.NewToolError("%s does not look like an HTML document (must start with <!doctype html> or <html>)", pathArg)
		}
		return abs, doc, false, nil
	}
	if len(htmlArg) > MaxInlineBytes {
		return "", "", false, tools.NewToolError("inline html is %d bytes; cap is %d — write it to a file and pass path instead", len(htmlArg), MaxInlineBytes)
	}
	if !LooksLikeDocument(htmlArg) {
		return "", "", false, tools.NewToolError("html must start with <!doctype html> or <html>")
	}
	return "", htmlArg, true, nil
}

// resolveWorkspacePath resolves a tool input path against the session cwd.

func resolveWorkspacePath(cwd, p string) string {
	p = fs.ResolvePath(p)
	if filepath.IsAbs(p) {
		return filepath.Clean(p)
	}
	if cwd != "" {
		return filepath.Join(cwd, p)
	}
	abs, _ := filepath.Abs(p)
	return abs
}

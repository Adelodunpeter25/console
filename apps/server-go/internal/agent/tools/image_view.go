// Image inspection for read_file: magic-byte sniffing, text/binary
// classification, and the inline image part shape shared with the browser,
// MCP, and CUA tools.
package tools

import (
	"bytes"
	"context"
	"fmt"
	"github.com/MoeForge/moego/base64"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"unicode/utf8"

	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
)

// readMaxImageBytes is the ingest ceiling for a supported image, checked
// before the payload is read.
const readMaxImageBytes = 10 * 1024 * 1024

const imageShowHint = " This image is shown to you only, not the user; call showMedia with its path to display it."

// ImageDescriber renders an image to prose for a run model that cannot see
// one. A non-nil error means the attempt was made and failed, and its text
// reaches the model: a configured-but-broken vision model (expired credential,
// exhausted quota, timeout) is a different problem from an absent one, and
// collapsing the two into "no vision model is configured" sent an agent
// hunting for a bug in the wrong place.
type ImageDescriber interface {
	// Describe returns a concise visual description. hint carries the file
	// path so the description can refer to what was read.
	Describe(ctx context.Context, mime string, data []byte, hint string) (description string, err error)
}

// ReadFileOptions tunes the read_file tool. The zero value is the static
// default used by DefaultTools().
type ReadFileOptions struct {
	// CanSeeImages is true when the image part will actually reach the run
	// model — the model declares image support *and* the provider delivers
	// images inside a tool result. When true, Describe is unused.
	CanSeeImages bool
	// Describer describes an image for a model that cannot see it; nil falls
	// back to a placeholder.
	Describer ImageDescriber
	// MaxImageBytes overrides readMaxImageBytes.
	MaxImageBytes int
	// RunModel is the active run model id and VisionModel the resolved vision
	// role ("provider/model"), both used only to label the handoff text.
	RunModel    string
	VisionModel string
	// Cwd is the session working directory used to resolve the image path
	// in the VisualArtifact so clients can fetch it via the fs endpoints.
	// Empty resolves relative paths against the process working directory.
	Cwd string
}

// resolveImagePath turns a read_file path into the absolute path an
// image block carries: file:// URLs are unwrapped, ~ expands to the home
// directory, relative paths join against the session cwd, and the result
// is cleaned to an absolute path.
func resolveImagePath(path, cwd string) string {
	if strings.HasPrefix(path, "file://") {
		if u, err := url.Parse(path); err == nil && u.Path != "" {
			path = u.Path
		} else {
			path = strings.TrimPrefix(path, "file://")
		}
	}
	if path == "~" || strings.HasPrefix(path, "~/") || strings.HasPrefix(path, `~\`) {
		if home, err := os.UserHomeDir(); err == nil {
			path = filepath.Join(home, path[1:])
		}
	}
	if !filepath.IsAbs(path) && cwd != "" {
		path = filepath.Join(cwd, path)
	}
	abs, err := filepath.Abs(path)
	if err != nil {
		return ""
	}
	return abs
}

// ResolvePath is the absolute path a file tool uses for path.
func ResolvePath(path, cwd string) string { return resolveImagePath(path, cwd) }

// imagePart renders raw image bytes as the inline content part every provider
// adapter understands.
func imagePart(mime string, data []byte) map[string]any {
	return map[string]any{
		"type":     "image",
		"data":     base64.StdEncoding.EncodeToString(data),
		"mimeType": mime,
	}
}

// imageTextLine labels an emitted image part with its path, mime, and
// dimensions when known.
func imageTextLine(path string, p imageutil.Payload) string {
	if p.Width > 0 && p.Height > 0 {
		return fmt.Sprintf("Image read: %s (%s, %dx%d).%s", path, p.Mime, p.Width, p.Height, imageShowHint)
	}
	return fmt.Sprintf("Image read: %s (%s).%s", path, p.Mime, imageShowHint)
}

// imageDescriptor renders "mime, WxH, N KB" (dimensions omitted when unknown).
func imageDescriptor(p imageutil.Payload) string {
	kb := (len(p.Data) + 1023) / 1024
	if p.Width > 0 && p.Height > 0 {
		return fmt.Sprintf("%s, %dx%d, %d KB", p.Mime, p.Width, p.Height, kb)
	}
	return fmt.Sprintf("%s, %d KB", p.Mime, kb)
}

// describeImageText labels a description produced by the vision role so the
// run model can tell it apart from what it would have seen itself.
func describeImageText(path string, p imageutil.Payload, visionModel, description string) string {
	header := fmt.Sprintf("Image: %s (%s)%s", path, imageDescriptor(p), imageShowHint)
	if visionModel != "" {
		return fmt.Sprintf("%s\nThis model cannot view images; described by vision model %s:\n%s", header, visionModel, description)
	}
	return fmt.Sprintf("%s\nThis model cannot view images; described by the configured vision model:\n%s", header, description)
}

// placeholderImageText is the recoverable dead end: it names the image, why it
// cannot be seen, and the fix. visionFailure carries the real reason a handoff
// was attempted and failed, when there was one.
func placeholderImageText(path string, p imageutil.Payload, runModel, visionFailure string) string {
	header := fmt.Sprintf("Cannot view %s: %s.", path, imageDescriptor(p))
	if visionFailure != "" {
		return header + " The vision model failed, so the image was not described: " + visionFailure +
			". Fix that model's credential or quota in Settings → Models → Vision, or read the file as text." + imageShowHint
	}
	who := "The active model"
	if runModel != "" {
		who = fmt.Sprintf("The active model (%s)", runModel)
	}
	return header + " " + who + " cannot take image input and no vision model is configured." +
		" Set one in Settings → Models → Vision, or read the file as text." + imageShowHint
}

// binaryExtensions are known-binary, non-image suffixes rejected without
// reading further. Image suffixes are deliberately absent: images are decided
// by magic bytes, so a text file named ".png" must still read as text.
var binaryExtensions = map[string]bool{
	".pdf": true, ".zip": true, ".gz": true, ".tgz": true, ".tar": true,
	".bz2": true, ".xz": true, ".zst": true, ".7z": true, ".rar": true,
	".jar": true, ".war": true, ".class": true, ".pyc": true, ".pyo": true,
	".o": true, ".obj": true, ".a": true, ".lib": true, ".so": true,
	".dylib": true, ".dll": true, ".exe": true, ".bin": true, ".wasm": true,
	".sqlite": true, ".sqlite3": true, ".db": true, ".mdb": true, ".pack": true,
	".woff": true, ".woff2": true, ".ttf": true, ".otf": true, ".eot": true,
	".mp3": true, ".m4a": true, ".wav": true, ".flac": true, ".ogg": true,
	".oga": true, ".mp4": true, ".mov": true, ".avi": true, ".mkv": true,
	".webm": true, ".dmg": true, ".iso": true, ".img": true,
}

// isBinaryFile reports whether a non-image file should be refused instead of
// rendered as line-numbered text. A known-binary extension is decisive; on
// content, a NUL byte or invalid UTF-8 is decisive, and more than 30% control
// bytes marks binary. Ported from OpenCode's content heuristics.
func isBinaryFile(path string, prefix []byte) bool {
	if binaryExtensions[strings.ToLower(filepath.Ext(path))] {
		return true
	}
	if len(prefix) == 0 {
		return false
	}
	if bytes.IndexByte(prefix, 0) >= 0 {
		return true
	}
	if !utf8ValidPrefix(prefix) {
		return true
	}
	controls := 0
	for _, b := range prefix {
		if b < 9 || (b > 13 && b < 32) {
			controls++
		}
	}
	return float64(controls)/float64(len(prefix)) > 0.3
}

// utf8ValidPrefix is utf8.Valid, tolerating up to three trailing bytes of a
// rune cut by the read boundary.
func utf8ValidPrefix(b []byte) bool {
	if utf8.Valid(b) {
		return true
	}
	for i := 1; i <= 3 && i < len(b); i++ {
		if utf8.Valid(b[:len(b)-i]) {
			return true
		}
	}
	return false
}

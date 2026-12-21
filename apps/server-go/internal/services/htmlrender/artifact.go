// Artifacts: named, revisable HTML pages. Unlike the retired render tool's
// one-shot scratch pages, an artifact has identity (a slug), a title, and a
// revision history in a sidecar JSON file, so it can be updated in place and
// referenced after the turn that created it.
package htmlrender

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"time"
	"unicode"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// Revision is one published state of an artifact.
type Revision struct {
	N    int       `json:"n"`
	At   time.Time `json:"at"`
	Note string    `json:"note,omitempty"`
}

// Meta is the sidecar state stored next to each artifact file.
type Meta struct {
	Title     string     `json:"title"`
	Slug      string     `json:"slug"`
	Created   time.Time  `json:"created"`
	Revisions []Revision `json:"revisions"`
}

// Revision returns the current revision number; zero means no artifact yet.
func (m *Meta) Revision() int {
	if len(m.Revisions) == 0 {
		return 0
	}
	return m.Revisions[len(m.Revisions)-1].N
}

// Edit is one exact text replacement applied by updateArtifact.
type Edit struct {
	Old string `json:"old"`
	New string `json:"new"`
}

type createInput struct {
	Title string `json:"title" jsonschema:"required,description=Human-readable artifact name; also derives its slug."`
	HTML  string `json:"html" jsonschema:"required,description=The full HTML document (starts with <!doctype html> or <html>; inline CSS/JS, workspace images via absolute /api/fs/file/raw URLs)."`
	Note  string `json:"note,omitempty" jsonschema:"description=Short description of this first version."`
}

type updateInput struct {
	Slug        string `json:"slug" jsonschema:"required,description=Artifact slug returned by createArtifact."`
	HTML        string `json:"html,omitempty" jsonschema:"description=Full replacement document. Mutually exclusive with edits."`
	Edits       []Edit `json:"edits,omitempty" jsonschema:"description=Exact text replacements: each old snippet must appear exactly once in the current document. Mutually exclusive with html."`
	BaseRevision int   `json:"baseRevision,omitempty" jsonschema:"description=Revision the edits were written against. The update is rejected when the artifact has moved past it."`
	Note        string `json:"note,omitempty" jsonschema:"description=Short description of what changed."`
}

type readInput struct {
	Slug string `json:"slug" jsonschema:"required,description=Artifact slug."`
}

// NewCreateArtifactTool creates a named artifact in the session artifacts dir.
func NewCreateArtifactTool(root string) tools.Tool {
	return tools.NewTool(
		"createArtifact",
		"Create a persistent artifact: a named, revisable HTML page (prototype, dashboard, chart, interactive document) that the user can open full-page and that you can update in place later. Pass the complete HTML document.",
		tools.TierWrite,
		func(_ context.Context, in createInput) (any, error) {
			return executeCreate(root, in)
		},
	)
}

// NewUpdateArtifactTool patches or rewrites an existing artifact.
func NewUpdateArtifactTool(root string) tools.Tool {
	return tools.NewTool(
		"updateArtifact",
		"Update an existing artifact: pass edits (exact old/new text replacements) for small changes, or html for a full rewrite. The artifact keeps its name and history.",
		tools.TierWrite,
		func(_ context.Context, in updateInput) (any, error) {
			return executeUpdate(root, in)
		},
	)
}

// NewReadArtifactTool returns an artifact's current document and history.
func NewReadArtifactTool(root string) tools.Tool {
	return tools.NewTool(
		"readArtifact",
		"Read an artifact's current HTML document, title, and revision history. Use this before editing to see exactly what you are changing.",
		tools.TierRead,
		func(_ context.Context, in readInput) (any, error) {
			return executeRead(root, in)
		},
	)
}

func executeCreate(root string, in createInput) (any, error) {
	title := strings.TrimSpace(in.Title)
	if title == "" {
		return nil, tools.NewToolError("title is required")
	}
	title = truncateTitle(title)
	doc, err := validatedDoc(in.HTML)
	if err != nil {
		return nil, err
	}
	if err := RejectViewportUnits(doc); err != nil {
		return nil, tools.NewToolError("%v", err)
	}
	meta := Meta{Title: title, Created: time.Now().UTC()}
	slug, err := storeArtifact(root, slugify(title, root), doc, &meta, in.Note)
	if err != nil {
		return nil, tools.NewToolError("%v", err)
	}
	return artifactEnvelope(root, slug, meta, fmt.Sprintf("Created artifact %q (revision %d).", title, meta.Revision()))
}

func executeUpdate(root string, in updateInput) (any, error) {
	slug := strings.TrimSpace(in.Slug)
	if slug == "" {
		return nil, tools.NewToolError("slug is required")
	}
	meta, err := readMeta(root, slug)
	if err != nil {
		return nil, err
	}
	if in.BaseRevision != 0 && in.BaseRevision != meta.Revision() {
		return nil, tools.NewToolError("artifact is at revision %d, not %d; call readArtifact to see the current document", meta.Revision(), in.BaseRevision)
	}
	doc, err := readDoc(root, slug)
	if err != nil {
		return nil, err
	}
	switch {
	case len(in.Edits) > 0 && strings.TrimSpace(in.HTML) != "":
		return nil, tools.NewToolError("pass either html or edits, not both")
	case len(in.Edits) > 0:
		for i, e := range in.Edits {
			if e.Old == "" {
				return nil, tools.NewToolError("edit %d has an empty old snippet", i+1)
			}
			if strings.Count(doc, e.Old) != 1 {
				return nil, tools.NewToolError("edit %d: the old snippet appears %d times (must appear exactly once); call readArtifact and copy it exactly", i+1, strings.Count(doc, e.Old))
			}
			doc = strings.Replace(doc, e.Old, e.New, 1)
		}
	case strings.TrimSpace(in.HTML) != "":
		doc, err = validatedDoc(in.HTML)
		if err != nil {
			return nil, err
		}
	default:
		return nil, tools.NewToolError("pass html or edits")
	}
	if err := RejectViewportUnits(doc); err != nil {
		return nil, tools.NewToolError("%v", err)
	}
	if err := writeArtifact(root, slug, doc, &meta, in.Note); err != nil {
		return nil, tools.NewToolError("%v", err)
	}
	return artifactEnvelope(root, slug, meta, fmt.Sprintf("Updated artifact %q to revision %d.", meta.Title, meta.Revision()))
}

func executeRead(root string, in readInput) (any, error) {
	slug := strings.TrimSpace(in.Slug)
	if slug == "" {
		return nil, tools.NewToolError("slug is required")
	}
	meta, err := readMeta(root, slug)
	if err != nil {
		return nil, err
	}
	doc, err := readDoc(root, slug)
	if err != nil {
		return nil, err
	}
	history := make([]string, 0, len(meta.Revisions))
	for _, r := range meta.Revisions {
		line := fmt.Sprintf("r%d (%s)", r.N, r.At.Format("2006-01-02 15:04"))
		if r.Note != "" {
			line += ": " + r.Note
		}
		history = append(history, line)
	}
	return map[string]any{
		"slug":     meta.Slug,
		"title":    meta.Title,
		"revision": meta.Revision(),
		"history":  history,
		"html":     doc,
	}, nil
}

// validatedDoc applies the shared document checks to new or replacement HTML.
func validatedDoc(html string) (string, error) {
	html = strings.TrimSpace(html)
	if len(html) > MaxFileBytes {
		return "", tools.NewToolError("document is %d bytes; artifacts are capped at %d", len(html), MaxFileBytes)
	}
	if !LooksLikeDocument(html) {
		return "", tools.NewToolError("html must start with <!doctype html> or <html>")
	}
	return html, nil
}

// artifactEnvelope is the tool result: model-facing text plus the Html card
// the client renders (Height 0 means auto-fit).
func artifactEnvelope(root, slug string, meta Meta, text string) (any, error) {
	meta, err := readMeta(root, slug)
	if err != nil {
		return nil, err
	}
	return tools.Envelope{
		Content: []map[string]any{{"type": "text", "text": text}},
		Html: &tools.HtmlArtifact{
			Path:  docPath(root, slug),
			Title: meta.Title,
		},
	}, nil
}

func docPath(root, slug string) string { return filepath.Join(root, slug+".html") }
func metaPath(root, slug string) string { return filepath.Join(root, slug+".json") }

func readMeta(root, slug string) (Meta, error) {
	if !slugRe.MatchString(slug) {
		return Meta{}, tools.NewToolError("invalid artifact slug %q", slug)
	}
	data, err := os.ReadFile(metaPath(root, slug))
	if err != nil {
		if os.IsNotExist(err) {
			return Meta{}, tools.NewToolError("no artifact named %q", slug)
		}
		return Meta{}, err
	}
	var meta Meta
	if err := json.Unmarshal(data, &meta); err != nil {
		return Meta{}, err
	}
	return meta, nil
}

func readDoc(root, slug string) (string, error) {
	data, err := os.ReadFile(docPath(root, slug))
	if err != nil {
		if os.IsNotExist(err) {
			return "", tools.NewToolError("no artifact named %q", slug)
		}
		return "", err
	}
	return string(data), nil
}

func writeArtifact(root, slug, doc string, meta *Meta, note string) error {
	meta.Revisions = append(meta.Revisions, Revision{N: meta.Revision() + 1, At: time.Now().UTC(), Note: strings.TrimSpace(note)})
	return writeArtifactFiles(root, slug, doc, *meta)
}

// storeArtifact writes the first version, refusing to overwrite an existing
// slug. The caller passes a slug already made unique against the directory.
func storeArtifact(root, slug, doc string, meta *Meta, note string) (string, error) {
	if err := os.MkdirAll(root, 0o755); err != nil {
		return "", err
	}
	if _, err := os.Stat(metaPath(root, slug)); err == nil {
		return "", fmt.Errorf("artifact %q already exists", slug)
	}
	meta.Slug = slug
	if err := writeArtifact(root, slug, doc, meta, note); err != nil {
		return "", err
	}
	return slug, nil
}

func writeArtifactFiles(root, slug, doc string, meta Meta) error {
	if err := os.WriteFile(docPath(root, slug), []byte(doc), 0o644); err != nil {
		return err
	}
	data, err := json.MarshalIndent(meta, "", "  ")
	if err != nil {
		return err
	}
	return os.WriteFile(metaPath(root, slug), data, 0o644)
}

// slugify derives a filesystem-safe slug from the title, appending -2, -3…
// until it names no existing artifact file.
func slugify(title, root string) string {
	var b strings.Builder
	lastDash := true // swallow leading separators
	for _, r := range strings.ToLower(title) {
		switch {
		case unicode.IsLetter(r) || unicode.IsDigit(r):
			b.WriteRune(r)
			lastDash = false
		default:
			if !lastDash {
				b.WriteByte('-')
				lastDash = true
			}
		}
	}
	base := strings.Trim(b.String(), "-")
	if base == "" {
		base = "artifact"
	}
	slug := base
	for n := 2; ; n++ {
		if _, err := os.Stat(metaPath(root, slug)); os.IsNotExist(err) {
			return slug
		}
		slug = fmt.Sprintf("%s-%d", base, n)
	}
}

func truncateTitle(title string) string {
	if len([]rune(title)) > MaxTitleRunes {
		return string([]rune(title)[:MaxTitleRunes])
	}
	return title
}

var slugRe = regexp.MustCompile(`^[a-z0-9][a-z0-9-]*$`)

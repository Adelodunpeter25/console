// The artifact tools: createArtifact, updateArtifact, readArtifact. Handlers
// validate input, then delegate persistence to the store in meta.go.
package artifacts

import (
	"context"
	"fmt"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

type Edit struct {
	Old string `json:"old"`
	New string `json:"new"`
}

type createInput struct {
	Title    string `json:"title" jsonschema:"required,description=Human-readable artifact name; also derives its slug."`
	Kind     string `json:"kind,omitempty" jsonschema:"description=html (default) for a visual/interactive page, or markdown for a document such as a plan or report."`
	HTML     string `json:"html,omitempty" jsonschema:"description=For kind html: the full HTML document (starts with <!doctype html> or <html>; inline CSS/JS, workspace images via absolute /api/fs/file/raw URLs)."`
	Markdown string `json:"markdown,omitempty" jsonschema:"description=For kind markdown: the Markdown source of the document."`
	Note     string `json:"note,omitempty" jsonschema:"description=Short description of this first version."`
}

type updateInput struct {
	Slug         string `json:"slug" jsonschema:"required,description=Artifact slug returned by createArtifact."`
	HTML         string `json:"html,omitempty" jsonschema:"description=For kind html: full replacement document. Mutually exclusive with edits."`
	Markdown     string `json:"markdown,omitempty" jsonschema:"description=For kind markdown: full replacement Markdown source. Mutually exclusive with edits."`
	Edits        []Edit `json:"edits,omitempty" jsonschema:"description=Exact text replacements: each old snippet must appear exactly once in the current document. Mutually exclusive with html/markdown."`
	BaseRevision int    `json:"baseRevision,omitempty" jsonschema:"description=Revision the edits were written against. The update is rejected when the artifact has moved past it."`
	Note         string `json:"note,omitempty" jsonschema:"description=Short description of what changed."`
}

type readInput struct {
	Slug string `json:"slug" jsonschema:"required,description=Artifact slug."`
}

// planSafeArtifact marks the artifact write tools as writes plan mode allows
// without an approval prompt. Like writePlan's confinement to docs/plan, they
// write only into the project artifacts store and never touch the workspace.
type planSafeArtifact struct{ tools.Tool }

func (planSafeArtifact) PlanSafe() bool { return true }

// NewCreateArtifactTool creates a named artifact in the project artifacts dir.
func NewCreateArtifactTool(root, sessionID string) tools.Tool {
	return planSafeArtifact{tools.NewTool(
		"createArtifact",
		"Create a persistent artifact: a named, revisable page the user can open full-page and that you can update in place later. kind html (default) takes html (a prototype, dashboard, or interactive page); kind markdown takes markdown (a plan, report, or document).",
		tools.TierWrite,
		func(_ context.Context, in createInput) (any, error) {
			return executeCreate(root, sessionID, in)
		},
	)}
}

// NewUpdateArtifactTool patches or rewrites an existing artifact.
func NewUpdateArtifactTool(root, sessionID string, sharer Sharer) tools.Tool {
	return planSafeArtifact{tools.NewTool(
		"updateArtifact",
		"Update an existing artifact: pass edits (exact old/new text replacements) for small changes, or html/markdown (matching the artifact's kind) for a full rewrite. The artifact keeps its name and history.",
		tools.TierWrite,
		func(ctx context.Context, in updateInput) (any, error) {
			return executeUpdate(ctx, root, sessionID, sharer, in)
		},
	)}
}

// NewReadArtifactTool returns an artifact's current document and history.
func NewReadArtifactTool(root string) tools.Tool {
	return tools.NewTool(
		"readArtifact",
		"Read an artifact's current document (HTML or Markdown), title, and revision history. Use this before editing to see exactly what you are changing.",
		tools.TierRead,
		func(_ context.Context, in readInput) (any, error) {
			return executeRead(root, in)
		},
	)
}

type listInput struct {
	Kind string `json:"kind,omitempty" jsonschema:"description=Optional filter: html or markdown."`
}

// NewListArtifactTool lists every artifact in the project, including ones
// other sessions created; those are readable, but updating them requires a note.
func NewListArtifactTool(root, sessionID string) tools.Tool {
	return tools.NewTool(
		"listArtifact",
		"List the project's artifacts with their slugs, kinds, revisions and owners. Call this when the user refers to an artifact you have not seen, then readArtifact the slug.",
		tools.TierRead,
		func(_ context.Context, in listInput) (any, error) {
			return executeList(root, sessionID, in)
		},
	)
}

func executeList(root, sessionID string, in listInput) (any, error) {
	kind := strings.ToLower(strings.TrimSpace(in.Kind))
	if kind != "" && kind != KindHTML && kind != KindMarkdown {
		return nil, tools.NewToolError("kind must be %q or %q", KindHTML, KindMarkdown)
	}
	metas, err := listMetas(root)
	if err != nil {
		return nil, tools.NewToolError("%v", err)
	}
	items := make([]map[string]any, 0, len(metas))
	for _, m := range metas {
		if kind != "" && m.Kind != kind {
			continue
		}
		updated := m.Created
		if len(m.Revisions) > 0 {
			updated = m.Revisions[len(m.Revisions)-1].At
		}
		items = append(items, map[string]any{
			"slug":     m.Slug,
			"title":    m.Title,
			"kind":     m.Kind,
			"revision": m.Revision(),
			"created":  m.Created.Format(time.RFC3339),
			"updated":  updated.Format(time.RFC3339),
			"mine":     m.Session != "" && m.Session == sessionID,
		})
	}
	return map[string]any{"artifacts": items}, nil
}

func executeCreate(root, sessionID string, in createInput) (any, error) {
	title := strings.TrimSpace(in.Title)
	if title == "" {
		return nil, tools.NewToolError("title is required")
	}
	title = truncateTitle(title)
	kind, doc, err := createContent(in)
	if err != nil {
		return nil, err
	}
	meta := Meta{Title: title, Kind: kind, Session: sessionID, Created: time.Now().UTC()}
	// Picking a free slug and writing it must be one step, or two creates
	// with the same title would both take the same slug.
	storeMu.Lock()
	slug, err := storeArtifact(root, slugify(title, root), doc, &meta, in.Note)
	storeMu.Unlock()
	if err != nil {
		return nil, tools.NewToolError("%v", err)
	}
	return artifactEnvelope(root, slug, meta, fmt.Sprintf("Created artifact %q (revision %d).", title, meta.Revision()))
}

// createContent resolves the kind and validates the matching content field.
func createContent(in createInput) (string, string, error) {
	kind := KindHTML
	if strings.TrimSpace(in.Kind) != "" {
		kind = strings.ToLower(strings.TrimSpace(in.Kind))
	}
	if kind != KindHTML && kind != KindMarkdown {
		return "", "", tools.NewToolError("kind must be %q or %q", KindHTML, KindMarkdown)
	}
	switch kind {
	case KindHTML:
		if strings.TrimSpace(in.HTML) == "" {
			return "", "", tools.NewToolError("html is required for kind html")
		}
		doc, err := validatedDoc(in.HTML)
		if err != nil {
			return "", "", err
		}
		return kind, doc, nil
	default: // markdown
		if strings.TrimSpace(in.Markdown) == "" {
			return "", "", tools.NewToolError("markdown is required for kind markdown")
		}
		doc, err := validatedMarkdown(in.Markdown)
		if err != nil {
			return "", "", err
		}
		return kind, doc, nil
	}
}

// executeUpdate holds the store lock from reading the revision to writing the
// next one, so parallel updates cannot both build on the same revision and
// lose one.
func executeUpdate(ctx context.Context, root, sessionID string, sharer Sharer, in updateInput) (any, error) {
	storeMu.Lock()
	defer storeMu.Unlock()
	return updateLocked(ctx, root, sessionID, sharer, in)
}

func updateLocked(ctx context.Context, root, sessionID string, sharer Sharer, in updateInput) (any, error) {
	slug := strings.TrimSpace(in.Slug)
	if slug == "" {
		return nil, tools.NewToolError("slug is required")
	}
	meta, err := readMeta(root, slug)
	if err != nil {
		return nil, err
	}
	// Another session's artifact is readable freely, but rewriting it needs
	// an explicit note so the revision history records who changed it and why.
	if meta.Session != "" && sessionID != "" && meta.Session != sessionID && strings.TrimSpace(in.Note) == "" {
		return nil, tools.NewToolError("%q was created by another chat; pass a note explaining why you are changing it", slug)
	}
	if in.BaseRevision != 0 && in.BaseRevision != meta.Revision() {
		return nil, tools.NewToolError("artifact is at revision %d, not %d; call readArtifact to see the current document", meta.Revision(), in.BaseRevision)
	}
	doc, err := readDoc(root, slug, meta.Kind)
	if err != nil {
		return nil, err
	}
	switch {
	case len(in.Edits) > 0 && (strings.TrimSpace(in.HTML) != "" || strings.TrimSpace(in.Markdown) != ""):
		return nil, tools.NewToolError("pass either html/markdown or edits, not both")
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
	case strings.TrimSpace(in.HTML) != "" || strings.TrimSpace(in.Markdown) != "":
		if meta.Kind == KindMarkdown && strings.TrimSpace(in.HTML) != "" {
			return nil, tools.NewToolError("%q is a markdown artifact; pass markdown, not html", slug)
		}
		if meta.Kind != KindMarkdown && strings.TrimSpace(in.Markdown) != "" {
			return nil, tools.NewToolError("%q is an html artifact; pass html, not markdown", slug)
		}
		if meta.Kind == KindMarkdown {
			doc, err = validatedMarkdown(in.Markdown)
		} else {
			doc, err = validatedDoc(in.HTML)
		}
		if err != nil {
			return nil, err
		}
	default:
		return nil, tools.NewToolError("pass html or edits")
	}
	if err := writeArtifact(root, slug, doc, &meta, in.Note); err != nil {
		return nil, tools.NewToolError("%v", err)
	}
	// The public snapshot follows the local write, never leads it. A refresh
	// failure is noted on the revision instead of failing the update.
	if meta.Share != nil {
		if suffix := refreshShare(ctx, sharer, slug, meta.Kind, doc, &meta); suffix != "" {
			last := &meta.Revisions[len(meta.Revisions)-1]
			last.Note = strings.TrimSpace(last.Note + suffix)
		}
		if err := writeArtifactFiles(root, slug, doc, meta); err != nil {
			return nil, tools.NewToolError("%v", err)
		}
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
	doc, err := readDoc(root, slug, meta.Kind)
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
		"kind":     meta.Kind,
		"revision": meta.Revision(),
		"history":  history,
		"content":  doc,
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

// validatedMarkdown applies the size cap to Markdown content; there is no
// structural requirement beyond being non-empty text.
func validatedMarkdown(md string) (string, error) {
	md = strings.TrimSpace(md) + "\n"
	if len(md) > MaxFileBytes {
		return "", tools.NewToolError("document is %d bytes; artifacts are capped at %d", len(md), MaxFileBytes)
	}
	return md, nil
}

// artifactEnvelope is the tool result: model-facing text plus, for html
// artifacts, the card the client renders (Height 0 means auto-fit). Markdown
// artifacts carry no card; the agent links them in its reply instead.
func artifactEnvelope(root, slug string, meta Meta, text string) (any, error) {
	meta, err := readMeta(root, slug)
	if err != nil {
		return nil, err
	}
	// The result text carries a ready markdown link to the artifact file, so
	// the model's reply can be clickable without inventing the path.
	path := docPath(root, slug, meta.Kind)
	text = fmt.Sprintf("%s\nThe stored content is exactly what you sent — nothing is truncated. Do not re-create the artifact to \"fix\" it; use updateArtifact only when the content itself must change.\n\nOpen it: [%s](%s)", text, meta.Title, path)
	env := tools.Envelope{Content: []map[string]any{{"type": "text", "text": text}}}
	if meta.Kind != KindMarkdown {
		env.Html = &tools.HtmlArtifact{
			Path:  docPath(root, slug, meta.Kind),
			Title: meta.Title,
		}
	}
	return env, nil
}

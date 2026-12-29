// The artifact store: metadata sidecars, revision history, and slug naming on
// disk. Each artifact is <slug>.html or <slug>.md plus <slug>.json in the
// session artifacts dir.
package artifacts

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"sync"
	"time"
	"unicode"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

// storeMu serializes artifact writes: slug allocation on create and the
// read-modify-write of an update. Writes are rare, so one lock is enough.
var storeMu sync.Mutex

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
	Kind      string     `json:"kind"` // "html" or "markdown"
	Session   string     `json:"session,omitempty"`
	Created   time.Time  `json:"created"`
	Revisions []Revision `json:"revisions"`
	// Share records a published snapshot on the control plane, if any. The
	// snapshot is from the last share or update; the URL never changes.
	Share *Share `json:"share,omitempty"`
}

// Share is one artifact's public URL state.
type Share struct {
	Token string    `json:"token"`
	URL   string    `json:"url"`
	At    time.Time `json:"at"`
}

const (
	KindHTML     = "html"
	KindMarkdown = "markdown"
)

// Revision returns the current revision number; zero means no artifact yet.
func (m *Meta) Revision() int {
	if len(m.Revisions) == 0 {
		return 0
	}
	return m.Revisions[len(m.Revisions)-1].N
}

func docPath(root, slug, kind string) string {
	if kind == KindMarkdown {
		return filepath.Join(root, slug+".md")
	}
	return filepath.Join(root, slug+".html")
}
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
	if meta.Kind == "" {
		meta.Kind = KindHTML // artifacts created before kinds existed
	}
	return meta, nil
}

func readDoc(root, slug, kind string) (string, error) {
	data, err := os.ReadFile(docPath(root, slug, kind))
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
	if err := os.WriteFile(docPath(root, slug, meta.Kind), []byte(doc), 0o644); err != nil {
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

// listMetas reads every sidecar in the artifacts dir, oldest first. Broken
// sidecars are skipped: a listing must survive one corrupt file.
func listMetas(root string) ([]Meta, error) {
	entries, err := os.ReadDir(root)
	if err != nil {
		if os.IsNotExist(err) {
			return nil, nil
		}
		return nil, err
	}
	var out []Meta
	for _, e := range entries {
		name := e.Name()
		if e.IsDir() || !strings.HasSuffix(name, ".json") {
			continue
		}
		slug := strings.TrimSuffix(name, ".json")
		if !slugRe.MatchString(slug) {
			continue
		}
		meta, err := readMeta(root, slug)
		if err != nil {
			continue
		}
		out = append(out, meta)
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Created.Before(out[j].Created) })
	return out, nil
}

func truncateTitle(title string) string {
	if len([]rune(title)) > MaxTitleRunes {
		return string([]rune(title)[:MaxTitleRunes])
	}
	return title
}

var slugRe = regexp.MustCompile(`^[a-z0-9][a-z0-9-]*$`)

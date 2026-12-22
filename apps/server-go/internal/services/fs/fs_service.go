// Filesystem operations: browsing, directory walks, search, and content grep.
package fs

import (
	"bytes"
	"errors"
	"fmt"
	"mime"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/fff"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// manager is set once at startup; nil means fff is not wired.
var manager *fff.Manager

// Score bands for search ranking. fff scores files roughly 40-200, so the
// bands below keep the useful cases in the order a user expects: a directory
// whose own name matches leads, a directory that only matches deeper in its
// path trails real file hits, and the fff-less fallback sits under both.
const (
	dirPathScore  = 25 // directory matching only further up its path
	fileBaseScore = 20
)

// dirNameScore decays for very short queries. At one character almost every
// directory "matches", so the full bonus would push files off the list
// entirely; by three characters the query is specific enough to lead with
// folders.
func dirNameScore(queryLen int) float64 {
	switch {
	case queryLen <= 1:
		return 55
	case queryLen == 2:
		return 68
	default:
		return 80
	}
}

// SetFffManager wires the fff index manager into the fs service.
func SetFffManager(m *fff.Manager) { manager = m }

// PrewarmFff starts the file-search index scan for cwd when fff is wired.
// nil manager means fff is disabled; callers treat that as a no-op.
func PrewarmFff(cwd string) {
	if manager != nil {
		manager.Prewarm(cwd)
	}
}

type FsService struct{}

func NewFsService() *FsService { return &FsService{} }

// ResolvePath expands ~ or ~/ prefix to the user's home directory.
func ResolvePath(p string) string {
	if p == "~" {
		if home, err := os.UserHomeDir(); err == nil {
			return home
		}
	}
	if strings.HasPrefix(p, "~/") || strings.HasPrefix(p, `~\`) {
		if home, err := os.UserHomeDir(); err == nil {
			return filepath.Join(home, p[2:])
		}
	}
	return p
}

// BrowseDirectory lists one directory for the file picker UI.
func (s *FsService) BrowseDirectory(targetPath string, showHidden bool) (types.FsBrowseResult, error) {
	home, _ := os.UserHomeDir()
	resolved := ResolvePath(targetPath)
	if resolved == "" {
		resolved = home
	}
	resolved, err := filepath.Abs(resolved)
	if err != nil {
		return types.FsBrowseResult{}, err
	}
	parent := filepath.Dir(resolved)
	var parentPath *string
	if parent != resolved {
		parentPath = &parent
	}

	dirEntries, err := os.ReadDir(resolved)
	if err != nil {
		return types.FsBrowseResult{}, err
	}
	ignored := IgnoredPaths(resolved)
	entries := make([]types.FsTreeEntry, 0)
	for _, de := range dirEntries {
		hidden := utils.IsHiddenName(de.Name())
		if hidden && !showHidden {
			continue
		}
		abs := filepath.Join(resolved, de.Name())
		rel, _ := filepath.Rel(resolved, abs)
		rel = filepath.ToSlash(rel)
		hidden = hidden || ignored[rel] || ignored[rel+"/"]
		if utils.IsPathIgnored(de.Name()) {
			continue
		}
		entry := types.FsTreeEntry{
			Name:   de.Name(),
			Path:   abs,
			IsDir:  de.IsDir(),
			Hidden: hidden,
		}
		if info, err := de.Info(); err == nil {
			size := info.Size()
			entry.Size = &size
		}
		entries = append(entries, entry)
	}
	sortEntries(entries)
	return types.FsBrowseResult{CurrentPath: resolved, ParentPath: parentPath, Entries: entries}, nil
}

func sortEntries(entries []types.FsTreeEntry) {
	sort.Slice(entries, func(i, j int) bool {
		if entries[i].IsDir != entries[j].IsDir {
			return entries[i].IsDir
		}
		return numericLess(entries[i].Name, entries[j].Name)
	})
}

// numericLess approximates locale-aware numeric alphabetical ordering.
func numericLess(a, b string) bool {
	return strings.Compare(a, b) < 0
}

// EntriesOptions is the exported form used by route handlers.
type EntriesOptions struct {
	WithSizes  bool
	MaxEntries int
}

// ListAllEntries walks a tree DFS-style: directories first, each directory
// immediately followed by its subtree, capped at maxEntries.
func (s *FsService) ListAllEntries(targetPath string, maxDepth int, showHidden bool, opts EntriesOptions) ([]types.FsTreeEntry, error) {
	resolved, err := filepath.Abs(ResolvePath(targetPath))
	if err != nil {
		return nil, err
	}
	if opts.MaxEntries <= 0 {
		opts.MaxEntries = 30000
	}
	counter := 0
	truncated := false
	ignored := IgnoredPaths(resolved)
	var flat []types.FsTreeEntry
	// dirSpans records each directory's index in flat and where its subtree
	// ends, so Children can be sliced out once flat has stopped growing.
	type dirSpan struct{ idx, end int }
	var spans []dirSpan
	var walk func(dir string, depth int)
	walk = func(dir string, depth int) {
		if depth > maxDepth || truncated {
			return
		}
		dirEntries, err := os.ReadDir(dir)
		if err != nil {
			return
		}
		visible := make([]os.DirEntry, 0, len(dirEntries))
		hiddenByEntry := make(map[string]bool, len(dirEntries))
		for _, de := range dirEntries {
			abs := filepath.Join(dir, de.Name())
			rel, _ := filepath.Rel(resolved, abs)
			rel = filepath.ToSlash(rel)
			isIgnored := ignored[rel] || ignored[rel+"/"]
			hidden := utils.IsHiddenName(de.Name()) || isIgnored
			if hidden && !showHidden {
				continue
			}
			if utils.IsPathIgnored(de.Name()) {
				continue
			}
			hiddenByEntry[de.Name()] = hidden
			visible = append(visible, de)
		}
		sort.Slice(visible, func(i, j int) bool {
			if visible[i].IsDir() != visible[j].IsDir() {
				return visible[i].IsDir()
			}
			return numericLess(visible[i].Name(), visible[j].Name())
		})

		// The cap counts a directory's own entries before any subtree, so
		// truncation keeps the same entries as a level-by-level count.
		local := make([]types.FsTreeEntry, 0, len(visible))
		for _, de := range visible {
			if truncated || counter >= opts.MaxEntries {
				truncated = true
				break
			}
			counter++
			entry := types.FsTreeEntry{
				Name:   de.Name(),
				Path:   filepath.Join(dir, de.Name()),
				IsDir:  de.IsDir(),
				Hidden: hiddenByEntry[de.Name()],
			}
			if opts.WithSizes && !de.IsDir() {
				if info, err := de.Info(); err == nil {
					size := info.Size()
					entry.Size = &size
				}
			}
			local = append(local, entry)
		}
		// Each directory is followed immediately by its subtree.
		for _, entry := range local {
			flat = append(flat, entry)
			if !entry.IsDir {
				continue
			}
			idx := len(flat) - 1
			walk(entry.Path, depth+1)
			spans = append(spans, dirSpan{idx: idx, end: len(flat)})
		}
	}
	walk(resolved, 1)
	for _, sp := range spans {
		if sp.end > sp.idx+1 {
			flat[sp.idx].Children = flat[sp.idx+1 : sp.end : sp.end]
		}
	}
	return flat, nil
}

// GetDirectoryTree renders the list-dir tool's tree format.
func (s *FsService) GetDirectoryTree(targetPath string, maxDepth int, showHidden bool) (string, error) {
	entries, err := s.ListAllEntries(targetPath, maxDepth, showHidden, EntriesOptions{WithSizes: false, MaxEntries: 3000})
	if err != nil {
		return "", err
	}
	depthNote := fmt.Sprintf(" (recursive, max depth %d)", maxDepth)
	header := fmt.Sprintf("Directory: %s%s\n", targetPath, depthNote)
	if len(entries) == 0 {
		return header + "(empty directory)", nil
	}
	var buf bytes.Buffer
	renderTree(&buf, entries, "")
	return header + buf.String(), nil
}

func renderTree(buf *bytes.Buffer, entries []types.FsTreeEntry, prefix string) {
	for i, entry := range entries {
		isLast := i == len(entries)-1
		connector := "├── "
		childPrefix := "│   "
		if isLast {
			connector = "└── "
			childPrefix = "    "
		}
		if entry.IsDir {
			buf.WriteString(prefix + connector + entry.Name + "/\n")
			if len(entry.Children) == 0 {
				buf.WriteString(prefix + childPrefix + "(empty)\n")
			} else {
				renderTree(buf, entry.Children, prefix+childPrefix)
			}
		} else {
			sizeStr := ""
			if entry.Size != nil {
				sizeStr = " (" + formatBytes(*entry.Size) + ")"
			}
			buf.WriteString(prefix + connector + entry.Name + sizeStr + "\n")
		}
	}
}

type FileContentMeta struct {
	Content   string `json:"content"`
	SizeBytes int64  `json:"sizeBytes"`
	MtimeMs   int64  `json:"mtimeMs"`
}

// ReadFileContentWithMeta reads text content with preview gating.
func (s *FsService) ReadFileContentWithMeta(path string, startLine, endLine int) (FileContentMeta, error) {
	path = ResolvePath(path)
	info, err := os.Stat(path)
	if err != nil {
		return FileContentMeta{}, err
	}
	if blocked := checkPreviewGate(path, info.Size()); blocked != nil {
		return FileContentMeta{}, blocked
	}
	raw, err := os.ReadFile(path)
	if err != nil {
		return FileContentMeta{}, err
	}
	content := sliceLines(string(raw), startLine, endLine)
	return FileContentMeta{
		Content:   content,
		SizeBytes: info.Size(),
		MtimeMs:   info.ModTime().UnixMilli(),
	}, nil
}

// sliceLines extracts [startLine, endLine] (1-based, inclusive).
func sliceLines(text string, startLine, endLine int) string {
	if startLine == 0 && endLine == 0 {
		return text
	}
	lines := strings.Split(text, "\n")
	count := len(lines)
	start0 := startLine
	if start0 < 1 {
		start0 = 1
	}
	endExcl := endLine
	if endExcl <= 0 || endExcl > count {
		endExcl = count
	}
	if start0-1 >= count || endExcl <= start0-1 {
		return ""
	}
	return strings.Join(lines[start0-1:endExcl], "\n")
}

type ImageMeta struct {
	MimeType  string `json:"mimeType"`
	SizeBytes int64  `json:"sizeBytes"`
	MtimeMs   int64  `json:"mtimeMs"`
}

// GetImageMeta validates and describes an image file for raw preview.
func (s *FsService) GetImageMeta(path string) (ImageMeta, error) {
	path = ResolvePath(path)
	ext := strings.ToLower(filepath.Ext(path))
	if !imageExtensions[ext] {
		return ImageMeta{}, &PreviewBlocked{Code: "BINARY_FILE", Status: 403,
			Msg: fmt.Sprintf("%q is not a previewable image.", filepath.Base(path))}
	}
	info, err := os.Stat(path)
	if err != nil {
		return ImageMeta{}, err
	}
	if info.Size() > imageMaxBytes {
		return ImageMeta{}, &PreviewBlocked{Code: "FILE_TOO_LARGE", Status: 413,
			Msg:    fmt.Sprintf("%q is %s — image previews are capped at %s.", filepath.Base(path), formatBytes(info.Size()), formatBytes(imageMaxBytes)),
			Detail: map[string]any{"sizeBytes": info.Size(), "maxBytes": imageMaxBytes}}
	}
	mimeType := mime.TypeByExtension(ext)
	if ext == ".svg" {
		mimeType = "image/svg+xml"
	}
	return ImageMeta{MimeType: mimeType, SizeBytes: info.Size(), MtimeMs: info.ModTime().UnixMilli()}, nil
}

// StatMedia validates a video/audio/PDF file for the /api/fs/file/media
// endpoint from a single stat. Players hit that endpoint once per Range chunk,
// so it must not spawn ffprobe or read the file head.
func (s *FsService) StatMedia(path string) (MediaMeta, error) {
	path = ResolvePath(path)
	kind := PreviewKindForPath(path)
	if kind != PreviewKindVideo && kind != PreviewKindAudio && kind != PreviewKindPdf {
		return MediaMeta{}, &PreviewBlocked{Code: "BINARY_FILE", Status: 403,
			Msg: fmt.Sprintf("%q is not a media file (video, audio, or PDF).", filepath.Base(path))}
	}
	info, err := os.Stat(path)
	if err != nil {
		return MediaMeta{}, err
	}
	if info.IsDir() {
		return MediaMeta{}, fmt.Errorf("%q is a directory", filepath.Base(path))
	}
	if info.Size() > mediaMaxBytes {
		return MediaMeta{}, &PreviewBlocked{Code: "FILE_TOO_LARGE", Status: 413,
			Msg:    fmt.Sprintf("%q is %s — media previews are capped at %s.", filepath.Base(path), formatBytes(info.Size()), formatBytes(mediaMaxBytes)),
			Detail: map[string]any{"sizeBytes": info.Size(), "maxBytes": mediaMaxBytes}}
	}
	return MediaMeta{
		Kind:      kind,
		MimeType:  mediaMimeType(strings.ToLower(filepath.Ext(path))),
		SizeBytes: info.Size(),
		MtimeMs:   info.ModTime().UnixMilli(),
	}, nil
}

// GetMediaMeta is StatMedia plus duration (ffprobe) for video/audio. The
// probe result is cached per path, size and mtime, so it runs once per file
// version.
func (s *FsService) GetMediaMeta(path string) (MediaMeta, error) {
	meta, err := s.StatMedia(path)
	if err != nil {
		return meta, err
	}
	switch meta.Kind {
	case PreviewKindVideo, PreviewKindAudio:
		meta.DurationMs = cachedDurationMs(ResolvePath(path), meta.SizeBytes, meta.MtimeMs)
	}
	return meta, nil
}

// PathExists stats a path for transcript file-link icons. A missing path is a
// normal answer; permission and other IO errors are not.
func (s *FsService) PathExists(path string) (bool, bool, error) {
	info, err := os.Stat(ResolvePath(path))
	if errors.Is(err, os.ErrNotExist) {
		return false, false, nil
	}
	if err != nil {
		return false, false, err
	}
	return true, info.IsDir(), nil
}

func (s *FsService) DeleteFile(path string) (bool, error) {
	if err := os.Remove(ResolvePath(path)); err != nil {
		return false, err
	}
	return true, nil
}

func (s *FsService) CreateDirectory(path string) (bool, error) {
	if err := os.MkdirAll(ResolvePath(path), 0o755); err != nil {
		return false, err
	}
	return true, nil
}

func (s *FsService) DeleteDirectory(path string) (bool, error) {
	if err := os.RemoveAll(ResolvePath(path)); err != nil {
		return false, err
	}
	return true, nil
}

// dirMatchScore ranks a directory with no fff score of its own. It mirrors the
// name-first ordering that makes file matches feel relevant: a directory whose
// own name matches outranks one that only matches deeper in its path, and
// shallower paths win ties. The result is always below any fff file score, so a
// directory never displaces a genuinely relevant file.
func dirMatchScore(rel, name, cleanQuery string) float64 {
	score := float64(dirPathScore)
	nameLower := strings.ToLower(name)
	// An empty query matches every name, so the name/prefix bonuses only apply
	// when there is a real query to score against.
	if cleanQuery != "" && strings.Contains(nameLower, cleanQuery) {
		score = dirNameScore(len(cleanQuery))
		if len(cleanQuery) > 1 && strings.HasPrefix(nameLower, cleanQuery) {
			score += 20
		}
	}
	// Each extra level costs one point: nearer directories are more likely to
	// be what "@" is aiming at.
	return score - float64(strings.Count(rel, "/"))
}

// searchDirs walks the tree for directories matching query. The walk is capped
// at maxDirs matches plus a small slack, since callers rank and trim the
// combined list afterwards.
func (s *FsService) searchDirs(resolved, query string, maxDirs int) []types.FileSearchResult {
	cleanQuery := strings.Trim(strings.ToLower(query), "/. ")
	var dirs []types.FileSearchResult
	_ = filepath.WalkDir(resolved, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return nil
		}
		if !d.IsDir() {
			return nil
		}
		if path == resolved {
			return nil
		}
		name := d.Name()
		if utils.IsPathIgnored(name) {
			return filepath.SkipDir
		}
		rel, err := filepath.Rel(resolved, path)
		if err != nil {
			return nil
		}
		matches := false
		if cleanQuery == "" {
			// For an empty query, list direct and shallow subdirectories
			depth := strings.Count(rel, string(filepath.Separator))
			if depth <= 1 {
				matches = true
			}
		} else {
			relLower := strings.ToLower(rel)
			nameLower := strings.ToLower(name)
			matches = strings.Contains(relLower, cleanQuery) || strings.Contains(nameLower, cleanQuery)
		}
		if matches {
			dirs = append(dirs, types.FileSearchResult{
				RelativePath: rel,
				AbsolutePath: path,
				IsDir:        true,
				Score:        dirMatchScore(rel, name, cleanQuery),
			})
			if len(dirs) >= maxDirs {
				return filepath.SkipAll
			}
		}
		return nil
	})
	return dirs
}

// SearchFiles serves /api/fs/search and /api/assist/*/search.
//
// fff answers from its in-memory index: one mixed search returns files and
// directories already interleaved by descending score. The empty query behind
// a bare "@" has nothing to score, so directories are listed on their own and
// lead the result, which is the useful first step into a tree.
//
// Without fff (absent library, or an index that is not warm yet) it falls back
// to walking the tree, which carries its own scoring so ordering stays sane.
func (s *FsService) SearchFiles(root, query string, limit int, includeDirs bool) ([]types.FileSearchResult, error) {
	resolved, err := filepath.Abs(ResolvePath(root))
	if err != nil {
		return nil, err
	}
	if limit <= 0 {
		limit = 20
	}
	cleanQuery := strings.Trim(strings.ToLower(query), "/. ")

	var dirs, files []types.FileSearchResult
	indexed := false
	if manager != nil && manager.Enabled() {
		if cleanQuery == "" {
			// A bare "@" wants folders, and a mixed search scores nothing
			// without text, so ask for directories alone.
			if includeDirs {
				if items, ok := manager.SearchDirsAsync(root, "", limit); ok {
					dirs = toSearchResults(resolved, items)
					indexed = true
				}
			}
			if items, ok := manager.SearchAsync(root, ".", limit); ok {
				files = toSearchResults(resolved, items)
				indexed = true
			}
		} else if items, ok := manager.SearchMixedAsync(root, query, limit); ok {
			// fff orders the merged list already; keep that order rather than
			// re-ranking, or the score that produced it is lost.
			ranked := toSearchResults(resolved, items)
			if !includeDirs {
				ranked = filterOutDirs(ranked)
			}
			if len(ranked) > limit {
				ranked = ranked[:limit]
			}
			return ranked, nil
		}
	}

	if !indexed {
		// Cold index or no library: walk once, scoring as we go.
		if includeDirs {
			maxDirs := limit / 2
			if maxDirs < 10 {
				maxDirs = 10
			}
			dirs = s.searchDirs(resolved, query, maxDirs)
		}
		files = s.walkFiles(resolved, cleanQuery, limit)
	}

	return rankSearchResults(dirs, files, cleanQuery, limit), nil
}

// toSearchResults maps fff items onto the API shape. fff reports directory
// paths with a trailing slash; the API has always sent them without.
func toSearchResults(resolved string, items []fff.Item) []types.FileSearchResult {
	out := make([]types.FileSearchResult, 0, len(items))
	for _, item := range items {
		rel := item.RelPath
		if item.IsDir {
			rel = strings.TrimSuffix(rel, "/")
		}
		if rel == "" {
			// The root itself is not a useful suggestion.
			continue
		}
		out = append(out, types.FileSearchResult{
			RelativePath: rel,
			AbsolutePath: filepath.Join(resolved, rel),
			IsDir:        item.IsDir,
			Score:        float64(item.Score),
		})
	}
	return out
}

func filterOutDirs(items []types.FileSearchResult) []types.FileSearchResult {
	out := make([]types.FileSearchResult, 0, len(items))
	for _, item := range items {
		if !item.IsDir {
			out = append(out, item)
		}
	}
	return out
}

// rankSearchResults merges directories and files into one ranked list, used
// only on the fff-less path: an empty query puts directories first — the bare
// "@" case, where folders are the useful entry point and there is no relevance
// to sort by — and anything else orders by score.
func rankSearchResults(dirs, files []types.FileSearchResult, cleanQuery string, limit int) []types.FileSearchResult {
	combined := make([]types.FileSearchResult, 0, len(dirs)+len(files))
	combined = append(combined, dirs...)
	combined = append(combined, files...)

	if cleanQuery == "" {
		sort.SliceStable(combined, func(i, j int) bool {
			if combined[i].IsDir != combined[j].IsDir {
				return combined[i].IsDir
			}
			if combined[i].Score != combined[j].Score {
				return combined[i].Score > combined[j].Score
			}
			return combined[i].RelativePath < combined[j].RelativePath
		})
	} else {
		sort.SliceStable(combined, func(i, j int) bool {
			if combined[i].Score != combined[j].Score {
				return combined[i].Score > combined[j].Score
			}
			if combined[i].IsDir != combined[j].IsDir {
				return !combined[i].IsDir
			}
			return combined[i].RelativePath < combined[j].RelativePath
		})
	}

	// Directories are exempt from the file cap so a limit of 20 cannot swallow
	// every folder slot on a short query.
	if len(combined) <= limit {
		return combined
	}
	out := make([]types.FileSearchResult, 0, limit+len(dirs))
	fileCount := 0
	for _, item := range combined {
		if item.IsDir || fileCount < limit {
			out = append(out, item)
			if !item.IsDir {
				fileCount++
			}
		}
	}
	return out
}

// fallbackPathMatches is the substring test used when fff is unavailable,
// ignoring separators so "ptymanager" still finds pty_manager.go.
func fallbackPathMatches(rel, cleanQuery string) bool {
	if strings.Contains(rel, cleanQuery) {
		return true
	}
	strip := func(value string) string {
		return strings.Map(func(r rune) rune {
			if r == '_' || r == '-' || r == '/' || r == '.' {
				return -1
			}
			return r
		}, value)
	}
	return strings.Contains(strip(rel), strip(cleanQuery))
}

// fallbackFileScore ranks a file when fff is not in play. It keeps the fallback
// ordering aligned with fff's: a basename hit beats a path-only hit, a prefix
// beats a mid-string one, and shallower paths win ties.
func fallbackFileScore(rel, cleanQuery string) float64 {
	score := float64(fileBaseScore)
	if cleanQuery == "" {
		return score - float64(strings.Count(rel, "/"))
	}
	relLower := strings.ToLower(rel)
	base := relLower[strings.LastIndex(relLower, "/")+1:]
	if strings.Contains(base, cleanQuery) {
		score += 40
		if strings.HasPrefix(base, cleanQuery) {
			score += 25
		}
	} else if strings.Contains(relLower, cleanQuery) {
		score += 10
	}
	return score - float64(strings.Count(relLower, "/"))
}

// walkFiles is the fff-less fallback: a substring walk with its own scoring.
func (s *FsService) walkFiles(resolved, cleanQuery string, limit int) []types.FileSearchResult {
	var files []types.FileSearchResult
	addItem := func(abs string) bool {
		rel, err := filepath.Rel(resolved, abs)
		if err != nil {
			rel = abs
		}
		files = append(files, types.FileSearchResult{
			RelativePath: rel, AbsolutePath: abs, IsDir: false,
			Score: fallbackFileScore(rel, cleanQuery),
		})
		return len(files) >= limit
	}
	_ = filepath.WalkDir(resolved, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return nil
		}
		if d.IsDir() {
			if path != resolved && utils.IsPathIgnored(d.Name()) {
				return filepath.SkipDir
			}
			return nil
		}
		if utils.IsPathIgnored(d.Name()) {
			return nil
		}
		if cleanQuery != "" {
			rel := strings.ToLower(path[len(resolved)+1:])
			if !fallbackPathMatches(rel, cleanQuery) {
				return nil
			}
		}
		if addItem(path) {
			return filepath.SkipAll
		}
		return nil
	})
	return files
}

// GrepOptions carries the /api/fs/grep query params, mirroring the global
// search panel's Aa/ab/.* toggles.
type GrepOptions struct {
	Mode         fff.GrepMode
	Case         fff.CaseMode
	WholeWord    bool
	ContextLines int
	MaxMatches   int
	Cursor       uint32
}

// grepPageSize is how many matches each index page asks for when a search is
// unlimited.
const grepPageSize = 1000

// ErrFffUnavailable is returned when the fff index isn't wired in for this
// server (e.g. missing native library), so the caller can render an empty
// state instead of a hard error.
var ErrFffUnavailable = fmt.Errorf("content search index is unavailable")

// Grep serves /api/fs/grep — content search across a workspace root for the
// global search panel (⌘⇧F). Requires the fff index; there is no filesystem
// walk fallback here since the panel is a fast/interactive UI, not the
// agent's best-effort tool.
func (s *FsService) Grep(root, query string, opts GrepOptions) (types.GrepResult, error) {
	if manager == nil || !manager.Enabled() {
		return types.GrepResult{}, ErrFffUnavailable
	}
	resolvedRoot, err := filepath.Abs(ResolvePath(root))
	if err != nil {
		return types.GrepResult{}, err
	}
	lease, err := manager.GetOrCreate(resolvedRoot)
	if err != nil {
		return types.GrepResult{}, err
	}
	defer lease.Release()

	fetch := func(cursor uint32, pageSize int) (fff.GrepResult, error) {
		return lease.GrepWithOptions(query, fff.GrepOptions{
			Mode:         opts.Mode,
			Case:         opts.Case,
			WholeWord:    opts.WholeWord,
			ContextLines: opts.ContextLines,
			MaxMatches:   pageSize,
			Cursor:       cursor,
		})
	}

	var result fff.GrepResult
	if opts.MaxMatches > 0 {
		result, err = fetch(opts.Cursor, opts.MaxMatches)
		if err != nil {
			return types.GrepResult{}, err
		}
	} else {
		// Unlimited: keep following the cursor until the index has no more
		// files to scan. The cursor must advance or we would loop forever.
		cursor := opts.Cursor
		for {
			page, perr := fetch(cursor, grepPageSize)
			if perr != nil {
				return types.GrepResult{}, perr
			}
			result.Matches = append(result.Matches, page.Matches...)
			result.TotalMatched += page.TotalMatched
			result.FilteredFiles = page.FilteredFiles
			if page.RegexError != nil {
				result.RegexError = page.RegexError
			}
			if !page.HasMore || page.NextCursor == cursor {
				break
			}
			cursor = page.NextCursor
		}
	}

	matches := make([]types.GrepMatch, 0, len(result.Matches))
	for _, m := range result.Matches {
		ranges := make([]types.GrepMatchRange, 0, len(m.MatchRanges))
		for _, r := range m.MatchRanges {
			ranges = append(ranges, types.GrepMatchRange{Start: r.Start, End: r.End})
		}
		matches = append(matches, types.GrepMatch{
			RelPath:     m.RelPath,
			LineNumber:  m.LineNumber,
			LineContent: m.LineContent,
			MatchRanges: ranges,
		})
	}

	out := types.GrepResult{
		Matches:       matches,
		TotalMatched:  result.TotalMatched,
		FilteredFiles: result.FilteredFiles,
		NextCursor:    result.NextCursor,
		HasMore:       result.HasMore,
	}
	if result.RegexError != nil {
		out.RegexError = result.RegexError.Message
	}
	return out, nil
}

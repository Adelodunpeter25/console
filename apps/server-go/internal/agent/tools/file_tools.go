// Initial file tools: read_file, write_file, list_dir, glob, grep.
// Each tool is a struct + run function; schemas come from the struct tags.
package tools

import (
	"context"
	"fmt"
	"github.com/MoeForge/moego/regexp"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"

	agentflags "github.com/Adelodunpeter25/console/apps/server-go/internal/agent/flags"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/fff"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
)

// fffManager is set once at startup (see SetFffManager) so glob/grep can use
// fff's native, frecency-ranked search instead of walking the filesystem.
var fffManager *fff.Manager

// SetFffManager wires the shared fff manager into the glob/grep tools.
func SetFffManager(m *fff.Manager) { fffManager = m }

type readFileInput struct {
	Path      string `json:"path" jsonschema:"required,description=Absolute path to the file to read"`
	StartLine int    `json:"startLine,omitempty" jsonschema:"description=1-based start line (inclusive)"`
	EndLine   int    `json:"endLine,omitempty" jsonschema:"description=1-based end line (inclusive)"`
	Raw       bool   `json:"raw,omitempty" jsonschema:"description=Return the exact file bytes with no header or line numbers, for read-modify-write. Reads the whole file (errors instead of truncating when it is too large)."`
}

// readMaxBytes/readMaxLines are the read tool's safety ceilings. The capped
// bytes are read in one shot rather than streamed, so only the *content*
// ceiling matters here.
const (
	readMaxBytes = 512 * 1024
	readMaxLines = 2000
	// readDefaultLines caps a read with no startLine/endLine, so a whole
	// file isn't pulled into history when only part of it is needed.
	readDefaultLines = 300
	// readSniffBytes is the prefix read for magic-byte and binary detection,
	// taken before the file is read in full.
	readSniffBytes = 4096
)

// sparseLineNumbers reports whether read_file should number only the first
// line, every 10th line and the last line (see the agent flags package).
func sparseLineNumbers() bool {
	return agentflags.FromEnv(os.Getenv).SparseLineNumbers
}

// textResult wraps a formatted string as the MCP-style content array that is
// always sent over the wire (everything except this array + isError is
// stripped before it reaches the client) — the desktop UI parses this exact
// shape, not raw Go structs.
func textResult(text string) []map[string]any {
	return []map[string]any{{"type": "text", "text": text}}
}

// NewReadFileTool builds read_file with the given options. ReadFile is the
// zero-options instance used by DefaultTools().
func NewReadFileTool(opts ReadFileOptions) Tool {
	maxImageBytes := opts.MaxImageBytes
	if maxImageBytes <= 0 {
		maxImageBytes = readMaxImageBytes
	}
	return NewTool("readFile", "Read a file on disk. Images (png, jpeg, gif, webp) are returned for viewing; other binary files are rejected. Without startLine/endLine, returns the first 300 lines; pass a range to read further.", TierRead,
		func(ctx context.Context, in readFileInput) (any, error) {
			return readFileExecute(ctx, in, opts, maxImageBytes)
		})
}

// ReadFile is the zero-options default used by DefaultTools() (static
// registration, headless CLI, test fixtures).
var ReadFile = NewReadFileTool(ReadFileOptions{})

func readFileExecute(ctx context.Context, in readFileInput, opts ReadFileOptions, maxImageBytes int) (any, error) {
	if in.Path == "" {
		return nil, NewToolError("path is required")
	}
	// Resolve once up front so stat/open and the image Visual all see the
	// same absolute path (relative paths are session-cwd relative).
	readPath := resolveImagePath(in.Path, opts.Cwd)
	if readPath == "" {
		readPath = in.Path
	}
	info, err := os.Stat(readPath)
	if err != nil {
		return nil, NewToolError("Cannot read %s: %v", in.Path, err)
	}
	if info.IsDir() {
		return textResult(fmt.Sprintf("%q is a directory. Use listDir to browse directories.", in.Path)), nil
	}
	sizeBytes := info.Size()

	f, err := os.Open(readPath)
	if err != nil {
		return nil, NewToolError("Cannot read %s: %v", in.Path, err)
	}
	defer f.Close()
	prefix := make([]byte, readSniffBytes)
	n, err := io.ReadFull(f, prefix)
	if err != nil && err != io.EOF && err != io.ErrUnexpectedEOF {
		return nil, NewToolError("Cannot read %s: %v", in.Path, err)
	}
	prefix = prefix[:n]

	// Images are decided by magic bytes, never by extension; a text file named
	// ".png" falls through to the text path below.
	if mime := imageutil.SniffMime(prefix); mime != "" {
		if sizeBytes > int64(maxImageBytes) {
			return nil, NewToolError("Cannot read %s: image is %d bytes, over the %d byte limit.", in.Path, sizeBytes, maxImageBytes)
		}
		data := prefix
		if sizeBytes > int64(len(prefix)) {
			rest, err := io.ReadAll(io.LimitReader(f, int64(maxImageBytes)+1))
			if err != nil {
				return nil, NewToolError("Cannot read %s: %v", in.Path, err)
			}
			data = append(append(make([]byte, 0, len(prefix)+len(rest)), prefix...), rest...)
		}
		payload, err := imageutil.Fit(data, mime)
		if err != nil {
			return nil, NewToolError("Cannot read %s: %v (limit %d bytes).", in.Path, err, imageutil.MaxBase64)
		}
		if opts.CanSeeImages {
			return Envelope{
				Content: []map[string]any{
					imagePart(payload.Mime, payload.Data),
					{"type": "text", "text": imageTextLine(in.Path, payload)},
				},
			}, nil
		}
		if opts.Describer != nil {
			desc, descErr := opts.Describer.Describe(ctx, payload.Mime, payload.Data, in.Path)
			if descErr == nil && strings.TrimSpace(desc) != "" {
				return Envelope{Content: textResult(describeImageText(in.Path, payload, opts.VisionModel, desc))}, nil
			}
			reason := "the vision model returned nothing"
			if descErr != nil {
				reason = descErr.Error()
			}
			return Envelope{Content: textResult(placeholderImageText(in.Path, payload, opts.RunModel, reason))}, nil
		}
		return Envelope{Content: textResult(placeholderImageText(in.Path, payload, opts.RunModel, ""))}, nil
	}

	// Binary detection runs before the line splitter so a binary file is never
	// rendered as mojibake.
	if isBinaryFile(in.Path, prefix) {
		return nil, NewToolError("Cannot read %s: binary file. It is not a supported image (png, jpeg, gif, webp) and cannot be read as text.", in.Path)
	}

	rest, err := io.ReadAll(io.LimitReader(f, int64(readMaxBytes)+1))
	if err != nil {
		return nil, NewToolError("Cannot read %s: %v", in.Path, err)
	}
	data := append(append(make([]byte, 0, len(prefix)+len(rest)), prefix...), rest...)
	byteCapped := false
	if len(data) > readMaxBytes {
		data = data[:readMaxBytes]
		byteCapped = true
	}
	if in.Raw {
		if byteCapped {
			return nil, NewToolError("Cannot read %s raw: file is over the %d byte limit; read a line range instead, or use a shell command.", in.Path, readMaxBytes)
		}
		if in.StartLine == 0 && in.EndLine == 0 {
			return textResult(string(data)), nil
		}
		rawLines := strings.Split(string(data), "\n")
		from, to := in.StartLine, in.EndLine
		if from < 1 {
			from = 1
		}
		if to < 1 || to > len(rawLines) {
			to = len(rawLines)
		}
		if from > to {
			return textResult(""), nil
		}
		return textResult(strings.Join(rawLines[from-1:to], "\n")), nil
	}
	if len(data) == 0 {
		return textResult(fmt.Sprintf("File is empty: %s", in.Path)), nil
	}
	allLines := strings.Split(string(data), "\n")
	totalLines := len(allLines)
	start := in.StartLine
	if start < 1 {
		start = 1
	}
	if start > totalLines {
		return textResult(fmt.Sprintf("Offset beyond EOF. The file has %d lines. Try a smaller startLine.", totalLines)), nil
	}
	naturalEnd := totalLines
	if in.EndLine > 0 && in.EndLine < naturalEnd {
		naturalEnd = in.EndLine
	}
	if start > naturalEnd {
		return textResult(fmt.Sprintf("startLine (%d) must be less than or equal to endLine (%d).", start, naturalEnd)), nil
	}
	end := naturalEnd
	maxLines := readMaxLines
	if in.StartLine == 0 && in.EndLine == 0 {
		maxLines = readDefaultLines
	}
	if emitEnd := start + maxLines - 1; end > emitEnd {
		end = emitEnd
	}
	truncated := byteCapped || end < naturalEnd

	lines := allLines[start-1 : end]
	eofReached := !truncated && end == totalLines
	rangeDescription := fmt.Sprintf("lines %d–%d", start, end)
	if eofReached {
		if start == 1 {
			rangeDescription = fmt.Sprintf("all %d lines", totalLines)
		} else {
			rangeDescription = fmt.Sprintf("lines %d–%d of %d", start, end, totalLines)
		}
	}

	showing := "Showing: " + rangeDescription
	if truncated {
		showing += " (truncated)"
	}
	header := []string{
		"File: " + in.Path,
		showing,
		fmt.Sprintf("Size: %d bytes", sizeBytes),
	}
	if truncated {
		header = append(header, fmt.Sprintf("Output truncated at line %d of %d. Continue with startLine=%d.", end, totalLines, end+1))
	}
	header = append(header, "")

	width := len(fmt.Sprintf("%d", end))
	sparse := sparseLineNumbers()
	pad := strings.Repeat(" ", width+2)
	numbered := make([]string, len(lines))
	for i, line := range lines {
		n := start + i
		if sparse && n != start && n != end && n%10 != 0 {
			numbered[i] = pad + line
			continue
		}
		numbered[i] = fmt.Sprintf("%*d: %s", width, n, line)
	}

	return textResult(strings.Join(header, "\n") + strings.Join(numbered, "\n")), nil
}

type writeFileInput struct {
	Path    string `json:"path" jsonschema:"required,description=File path to write (relative to the session project directory)"`
	Content string `json:"content" jsonschema:"required,description=Full file content to write (overwrites)"`
}

// NewWriteFileTool builds writeFile bound to a session cwd: relative paths
// resolve against it instead of the server's launch directory. The per-run
// guard confines writes to the same root, so this covers guarded and
// unguarded callers alike.
func NewWriteFileTool(cwd string) Tool {
	return NewTool("writeFile", "Create or overwrite a file with the given content. Parent directories are created automatically.", TierWrite,
		func(ctx context.Context, in writeFileInput) (any, error) {
			if in.Path == "" {
				return nil, NewToolError("path is required")
			}
			path := in.Path
			if !filepath.IsAbs(path) && cwd != "" {
				path = filepath.Join(cwd, path)
			}
			if dir := filepath.Dir(path); dir != "" {
				if err := os.MkdirAll(dir, 0o755); err != nil {
					return nil, NewToolError("Cannot create parent dir for %s: %v", in.Path, err)
				}
			}
			if err := os.WriteFile(path, []byte(in.Content), 0o644); err != nil {
				return nil, NewToolError("Cannot write %s: %v", in.Path, err)
			}
			lineCount := strings.Count(in.Content, "\n") + 1
			return textResult(fmt.Sprintf("Written: %s\n  Bytes: %d\n  Lines: %d", path, len(in.Content), lineCount)), nil
		})
}

// WriteFile is the unbound default (relative paths resolve against the
// process working directory); runs bind it with NewWriteFileTool(header.Cwd).
var WriteFile = NewWriteFileTool("")

type listDirInput struct {
	Path       string `json:"path" jsonschema:"required,description=Directory to list (relative to the session project directory)"`
	ShowHidden bool   `json:"showHidden,omitempty" jsonschema:"description=Include dotfiles"`
}

type dirEntry struct {
	Name  string `json:"name"`
	IsDir bool   `json:"dir"`
	Size  int64  `json:"size"`
}

// formatBytes renders a byte count as a short human-readable size.
func formatBytes(n int64) string {
	switch {
	case n < 1024:
		return fmt.Sprintf("%d B", n)
	case n < 1024*1024:
		return fmt.Sprintf("%.0f KB", float64(n)/1024)
	default:
		return fmt.Sprintf("%.1f MB", float64(n)/(1024*1024))
	}
}

// renderDirTree renders directory entries as a tree: box-drawing connectors,
// "N/" for directories, "  [size]" for files.
func renderDirTree(entries []dirEntry) []string {
	lines := make([]string, 0, len(entries))
	for i, e := range entries {
		connector := "├── "
		if i == len(entries)-1 {
			connector = "└── "
		}
		if e.IsDir {
			lines = append(lines, connector+e.Name+"/")
		} else {
			lines = append(lines, fmt.Sprintf("%s%s  [%s]", connector, e.Name, formatBytes(e.Size)))
		}
	}
	return lines
}

// NewListDirTool builds listDir bound to a session cwd: relative paths
// resolve against it instead of the server's launch directory. The
// per-run guard does the same rewriting, so this is belt-and-braces for
// callers that run without a guard.
func NewListDirTool(cwd string) Tool {
	return NewTool("listDir", "List files and directories at a path.", TierRead,
		func(ctx context.Context, in listDirInput) (any, error) {
			if in.Path == "" {
				return nil, NewToolError("path is required")
			}
			path := in.Path
			if !filepath.IsAbs(path) && cwd != "" {
				path = filepath.Join(cwd, path)
			}
			info, err := os.Stat(path)
			if err != nil {
				if os.IsNotExist(err) {
					return nil, NewToolError("Directory not found: %s", path)
				}
				return nil, NewToolError("%v", err)
			}
			if !info.IsDir() {
				return nil, NewToolError("%q is not a directory. Use readFile to read files.", in.Path)
			}
			entries, err := os.ReadDir(path)
			if err != nil {
				return nil, NewToolError("Cannot read directory %q: %v", path, err)
			}
			out := make([]dirEntry, 0, len(entries))
			for _, e := range entries {
				if !in.ShowHidden && strings.HasPrefix(e.Name(), ".") {
					continue
				}
				entry := dirEntry{Name: e.Name(), IsDir: e.IsDir()}
				if !e.IsDir() {
					if fi, err := e.Info(); err == nil {
						entry.Size = fi.Size()
					}
				}
				out = append(out, entry)
			}
			sort.Slice(out, func(i, j int) bool {
				if out[i].IsDir != out[j].IsDir {
					return out[i].IsDir
				}
				return out[i].Name < out[j].Name
			})

			header := fmt.Sprintf("Directory: %s (top-level only)\n", path)
			body := "(empty directory)"
			if len(out) > 0 {
				body = strings.Join(renderDirTree(out), "\n")
			}
			return Envelope{Content: textResult(header + body), Data: out}, nil
		})
}

// ListDir is the unbound default (relative paths resolve against the
// process working directory); runs bind it with NewListDirTool(header.Cwd).
var ListDir = NewListDirTool("")

type globInput struct {
	Pattern    string `json:"pattern" jsonschema:"required,description=Glob pattern relative to root, e.g. src/**/*.ts"`
	Root       string `json:"root,omitempty" jsonschema:"description=Directory the pattern is relative to (default: the session project directory)"`
	MaxResults int    `json:"maxResults,omitempty" jsonschema:"description=Maximum number of results to return (default 200)"`
}

// NewGlobTool builds glob bound to a session cwd: an omitted or relative
// root resolves against it instead of the server's launch directory.
func NewGlobTool(cwd string) Tool {
	return NewTool("glob", "Find files matching a glob pattern (e.g. 'src/**/*.ts', '**/*.json').", TierRead,
		func(ctx context.Context, in globInput) (any, error) {
			if in.Pattern == "" {
				return nil, NewToolError("pattern is required")
			}
			root := in.Root
			if root == "" {
				root = cwd
			}
			if root == "" {
				root = "."
			} else if !filepath.IsAbs(root) && cwd != "" {
				root = filepath.Join(cwd, root)
			}
			maxResults := in.MaxResults
			if maxResults <= 0 {
				maxResults = 200
			}
			resolvedRoot, err := filepath.Abs(root)
			if err != nil {
				return nil, NewToolError("Invalid root %s: %v", in.Root, err)
			}
			// One extra match tells a full list from a cut one.
			matches, ok := fffGlob(resolvedRoot, in.Pattern, maxResults+1)
			if !ok {
				if matches, err = walkGlob(ctx, resolvedRoot, in.Pattern, maxResults+1); err != nil {
					return nil, NewToolError("Invalid glob pattern %s: %v", in.Pattern, err)
				}
			}
			sort.Strings(matches)
			truncated := len(matches) > maxResults
			if truncated {
				matches = matches[:maxResults]
			}
			text := formatGlobMatches(matches, in.Pattern, resolvedRoot)
			if truncated {
				text += fmt.Sprintf("\n(more files match; raise maxResults above %d to see them)", maxResults)
			}
			return Envelope{Content: textResult(text), Data: globData{Paths: matches, Truncated: truncated}}, nil
		})
}

// globData is glob's result for code scripts.
type globData struct {
	Paths     []string `json:"paths"`
	Truncated bool     `json:"truncated"`
}

// fffGlob lists matches from fff's index. ok is false when fff is unavailable
// or refuses the pattern.
func fffGlob(root, pattern string, limit int) (matches []string, ok bool) {
	if fffManager == nil || !fffManager.Enabled() {
		return nil, false
	}
	lease, err := fffManager.GetOrCreate(root)
	if err != nil {
		return nil, false
	}
	defer lease.Release()
	items, err := lease.Glob(pattern, limit)
	if err != nil {
		return nil, false
	}
	matches = make([]string, 0, len(items))
	for _, item := range items {
		matches = append(matches, item.RelPath)
	}
	return matches, true
}

// walkGlob is glob without fff: it walks root and matches paths relative to it.
func walkGlob(ctx context.Context, root, pattern string, limit int) ([]string, error) {
	re, err := regexp.Compile(globToRegex(filepath.ToSlash(strings.TrimPrefix(pattern, "./"))))
	if err != nil {
		return nil, err
	}
	wantsHidden := strings.HasPrefix(pattern, ".") || strings.Contains(pattern, "/.")
	matches := []string{}
	err = walkFiles(ctx, root, wantsHidden, func(path, rel string) bool {
		if re.MatchString(rel) {
			matches = append(matches, rel)
		}
		return len(matches) < limit
	})
	return matches, err
}

// walkFiles visits the regular files under root that searches cover, until
// visit returns false. rel is slash-separated and relative to root.
func walkFiles(ctx context.Context, root string, hidden bool, visit func(path, rel string) bool) error {
	return filepath.WalkDir(root, func(path string, d os.DirEntry, err error) error {
		if ctx.Err() != nil {
			return ctx.Err()
		}
		if err != nil {
			return nil
		}
		if d.IsDir() {
			if path != root && (utils.IsPathIgnored(d.Name()) || !hidden && strings.HasPrefix(d.Name(), ".")) {
				return filepath.SkipDir
			}
			return nil
		}
		if !d.Type().IsRegular() {
			return nil
		}
		rel, err := filepath.Rel(root, path)
		if err != nil {
			return nil
		}
		if path == root {
			rel = d.Name() // root is itself a file
		}
		if !visit(path, filepath.ToSlash(rel)) {
			return filepath.SkipAll
		}
		return nil
	})
}

// Glob is the unbound default (roots resolve against the process working
// directory); runs bind it with NewGlobTool(header.Cwd).
var Glob = NewGlobTool("")

// formatGlobMatches renders the glob tool's result text.
func formatGlobMatches(matches []string, pattern, searchRoot string) string {
	if len(matches) == 0 {
		return fmt.Sprintf("No files matched pattern %q in %s", pattern, searchRoot)
	}
	header := fmt.Sprintf("Found %d file(s) matching %q in %s:\n", len(matches), pattern, searchRoot)
	return header + strings.Join(matches, "\n")
}

type grepInput struct {
	Pattern         string `json:"pattern" jsonschema:"required,description=Regular expression to search for"`
	Root            string `json:"root,omitempty" jsonschema:"description=Directory to search recursively (default: the session project directory)"`
	Include         string `json:"include,omitempty" jsonschema:"description=Only search files matching this glob: *.go matches file names; a pattern with a slash (src/**/*.ts) matches paths relative to root"`
	MaxResults      int    `json:"maxResults,omitempty" jsonschema:"description=Maximum matches to return (default 50)"`
	Mode            string `json:"mode,omitempty" jsonschema:"description=\"regex\" (default)\\, \"plain\"\\, or \"fuzzy\""`
	CaseInsensitive bool   `json:"caseInsensitive,omitempty" jsonschema:"description=Case-insensitive search (legacy; prefer caseMode)"`
	CaseMode        string `json:"caseMode,omitempty" jsonschema:"description=Case mode: smart (default)\\, sensitive\\, or insensitive"`
	WholeWord       bool   `json:"wholeWord,omitempty" jsonschema:"description=Match whole words only (plain and regex modes)"`
	ContextLines    int    `json:"contextLines,omitempty" jsonschema:"description=Lines to show around each match (default 0)"`
}

type grepMatch struct {
	Path   string   `json:"path"`
	Line   int      `json:"line"`
	Text   string   `json:"text"`
	Before []string `json:"before,omitempty"`
	After  []string `json:"after,omitempty"`
}

// grepData is grep's result for code scripts.
type grepData struct {
	Matches       []grepMatch `json:"matches"`
	Truncated     bool        `json:"truncated"`
	FilesSearched int         `json:"filesSearched"`
	// Note says when the pattern was not searched as written.
	Note string `json:"note,omitempty"`
}

// NewGrepTool builds grep bound to a session cwd: an omitted or relative
// root resolves against it instead of the server's launch directory.
func NewGrepTool(cwd string) Tool {
	return NewTool("grep", "Search file contents by pattern. Use for finding definitions, usages, or references.", TierRead,
		func(ctx context.Context, in grepInput) (any, error) {
			if in.Pattern == "" {
				return nil, NewToolError("pattern is required")
			}
			root := in.Root
			if root == "" {
				root = cwd
			}
			if root == "" {
				root = "."
			} else if !filepath.IsAbs(root) && cwd != "" {
				root = filepath.Join(cwd, root)
			}
			max := in.MaxResults
			if max <= 0 {
				max = 50
			}
			resolvedRoot, err := filepath.Abs(root)
			if err != nil {
				return nil, NewToolError("Invalid root %s: %v", in.Root, err)
			}
			include, err := includeFilter(in.Include)
			if err != nil {
				return nil, NewToolError("Invalid include filter %s: %v", in.Include, err)
			}
			caseMode, err := fff.ParseCaseMode(in.CaseMode)
			if err != nil {
				return nil, NewToolError("%v", err)
			}
			if in.CaseInsensitive && caseMode == fff.CaseSmart {
				caseMode = fff.CaseInsensitive
			}
			// One extra match tells a full list from a cut one.
			data, ok := fffGrep(ctx, resolvedRoot, in, caseMode, include, max+1)
			if !ok {
				if data, err = walkGrep(ctx, resolvedRoot, in, caseMode, include, max+1); err != nil {
					return nil, err
				}
			}
			if len(data.Matches) > max {
				data.Matches, data.Truncated = data.Matches[:max], true
			}
			text := formatGrepMatches(data, max, in.Pattern, root)
			if data.Note != "" {
				text += "\nNote: " + data.Note
			}
			return Envelope{Content: textResult(text), Data: data}, nil
		})
}

// includeFilter compiles grep's include glob. A pattern with a slash matches
// the path relative to the search root, any other the file name.
func includeFilter(include string) (func(rel string) bool, error) {
	if include == "" {
		return func(string) bool { return true }, nil
	}
	include = strings.TrimPrefix(filepath.ToSlash(include), "./")
	re, err := regexp.Compile(globToRegex(include))
	if err != nil {
		return nil, err
	}
	byPath := strings.Contains(include, "/")
	return func(rel string) bool {
		rel = filepath.ToSlash(rel)
		if !byPath {
			rel = rel[strings.LastIndexByte(rel, '/')+1:]
		}
		return re.MatchString(rel)
	}, nil
}

// fffGrep searches fff's index. fff cannot filter by file, so with an include
// filter it reads further pages until enough matches pass. ok is false when
// fff is unavailable or fails.
func fffGrep(ctx context.Context, root string, in grepInput, caseMode fff.CaseMode, include func(string) bool, limit int) (data grepData, ok bool) {
	if fffManager == nil || !fffManager.Enabled() {
		return data, false
	}
	lease, err := fffManager.GetOrCreate(root)
	if err != nil {
		return data, false
	}
	defer lease.Release()
	options := fff.GrepOptions{
		Mode: fff.GrepModeRegex, Case: caseMode, WholeWord: in.WholeWord,
		ContextLines: max(in.ContextLines, 0), MaxMatches: limit,
	}
	switch in.Mode {
	case "plain":
		options.Mode = fff.GrepModePlain
	case "fuzzy":
		options.Mode = fff.GrepModeFuzzy
	}
	if in.Include != "" {
		options.MaxMatches = max(limit, 1000)
	}
	data.Matches = []grepMatch{}
	for {
		page, err := lease.GrepWithOptions(in.Pattern, options)
		if err != nil {
			return data, false
		}
		data.FilesSearched += page.FilesSearched
		if page.RegexError != nil {
			data.Note = fmt.Sprintf("regex was invalid (%s); results are from a literal fallback.", page.RegexError.Message)
		}
		for _, m := range page.Matches {
			if len(data.Matches) < limit && include(m.RelPath) {
				data.Matches = append(data.Matches, grepMatch{
					Path: m.RelPath, Line: int(m.LineNumber), Text: m.LineContent,
					Before: m.ContextBefore, After: m.ContextAfter,
				})
			}
		}
		// The cursor must move forward, or a page would repeat forever.
		if in.Include == "" || len(data.Matches) >= limit || !page.HasMore || page.NextCursor <= options.Cursor || ctx.Err() != nil {
			return data, true
		}
		options.Cursor = page.NextCursor
	}
}

// walkGrep is grep without fff: it reads the files under root with Go regexp.
func walkGrep(ctx context.Context, root string, in grepInput, caseMode fff.CaseMode, include func(string) bool, limit int) (grepData, error) {
	data := grepData{Matches: []grepMatch{}}
	pattern := in.Pattern
	switch in.Mode {
	case "", "regex":
	case "plain":
		pattern = regexp.QuoteMeta(pattern)
	default:
		return data, NewToolError("grep mode %q needs the fff search library, which is not available here. Use mode \"regex\" or \"plain\".", in.Mode)
	}
	if in.WholeWord {
		pattern = `\b(?:` + pattern + `)\b`
	}
	if caseMode == fff.CaseInsensitive || caseMode == fff.CaseSmart && in.Pattern == strings.ToLower(in.Pattern) {
		pattern = "(?i)" + pattern
	}
	re, err := regexp.Compile(pattern)
	if err != nil {
		return data, NewToolError("Invalid regex %s: %v", in.Pattern, err)
	}
	err = walkFiles(ctx, root, false, func(path, rel string) bool {
		if !include(rel) {
			return true
		}
		content, err := os.ReadFile(path)
		if err != nil || strings.ContainsRune(string(content[:min(len(content), 4096)]), 0) {
			return true // binary or unreadable
		}
		data.FilesSearched++
		lines := strings.Split(string(content), "\n")
		for i, line := range lines {
			if !re.MatchString(line) {
				continue
			}
			around := max(in.ContextLines, 0)
			data.Matches = append(data.Matches, grepMatch{
				Path: rel, Line: i + 1, Text: line,
				Before: lines[max(i-around, 0):i],
				After:  lines[i+1 : min(i+1+around, len(lines))],
			})
			if len(data.Matches) >= limit {
				return false
			}
		}
		return true
	})
	if err != nil {
		return data, NewToolError("Search stopped: %v", err)
	}
	return data, nil
}

// Grep is the unbound default (roots resolve against the process working
// directory); runs bind it with NewGrepTool(header.Cwd).
var Grep = NewGrepTool("")

// formatGrepMatches renders the grep tool's result text: a header line,
// then matches grouped by file under "── path ──" with "→ line: text" rows.
func formatGrepMatches(data grepData, max int, pattern, searchPath string) string {
	if len(data.Matches) == 0 {
		return fmt.Sprintf("No matches found for %q in %s\n(searched %d files)", pattern, searchPath, data.FilesSearched)
	}
	lines := make([]string, 0, len(data.Matches)+8)
	header := fmt.Sprintf("Found %d match(es) across files", len(data.Matches))
	if data.Truncated {
		header = fmt.Sprintf("Showing the first %d matches; there are more, raise maxResults to see them", max)
	}
	header += fmt.Sprintf("  [searched %d files]\n", data.FilesSearched)
	lines = append(lines, header)

	currentFile := ""
	for _, m := range data.Matches {
		if m.Path != currentFile {
			if currentFile != "" {
				lines = append(lines, "")
			}
			lines = append(lines, fmt.Sprintf("── %s ──", m.Path))
			currentFile = m.Path
		}
		for i, text := range m.Before {
			lines = append(lines, fmt.Sprintf("  %4d- %s", m.Line-len(m.Before)+i, text))
		}
		lines = append(lines, fmt.Sprintf("→ %4d: %s", m.Line, m.Text))
		for i, text := range m.After {
			lines = append(lines, fmt.Sprintf("  %4d- %s", m.Line+1+i, text))
		}
	}
	return strings.Join(lines, "\n")
}

// globToRegex converts a path glob into a regex: * and ? stay within one path
// segment, ** crosses them, and {a,b} and [abc] mean what they do in a shell.
func globToRegex(glob string) string {
	var b strings.Builder
	b.WriteString("^")
	runes := []rune(glob)
	braces := 0
	for i := 0; i < len(runes); i++ {
		switch r := runes[i]; r {
		case '*':
			if i+1 >= len(runes) || runes[i+1] != '*' {
				b.WriteString("[^/]*")
				continue
			}
			i++
			if i+1 < len(runes) && runes[i+1] == '/' {
				i++
				b.WriteString("(?:.*/)?")
			} else {
				b.WriteString(".*")
			}
		case '?':
			b.WriteString("[^/]")
		case '{':
			braces++
			b.WriteString("(?:")
		case '}':
			if braces == 0 {
				b.WriteString(`\}`)
				continue
			}
			braces--
			b.WriteString(")")
		case ',':
			if braces > 0 {
				b.WriteString("|")
			} else {
				b.WriteString(",")
			}
		case '[':
			end := i + 1
			for end < len(runes) && runes[end] != ']' {
				end++
			}
			if end == len(runes) || end == i+1 {
				b.WriteString(`\[`)
				continue
			}
			class := strings.ReplaceAll(string(runes[i+1:end]), `\`, `\\`)
			if class[0] == '!' {
				class = "^" + class[1:]
			}
			b.WriteString("[" + class + "]")
			i = end
		default:
			b.WriteString(regexp.QuoteMeta(string(r)))
		}
	}
	b.WriteString("$")
	return b.String()
}

// DefaultTools is the default toolset. The `browser` tool (the /browser-use
// kernel) is not here: it loads through the always-loaded browser-use
// capability, which needs the run's desktop handler.
func DefaultTools() []Tool {
	return []Tool{ReadFile, WriteFile, ListDir, Glob, Grep, EditFile, BatchWrite, ReadSkill, Fetch, WebSearch, Ask, AskMany, Bash, BashJob, Subagent, ShowMedia, ViewMedia}
}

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
		return textResult(fmt.Sprintf("%q is a directory. Use list_dir to browse directories.", in.Path)), nil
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
	Name  string
	IsDir bool
	Size  int64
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
				return nil, NewToolError("%q is not a directory. Use read_file to read files.", in.Path)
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
			return textResult(header + body), nil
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
			if fffManager != nil && fffManager.Enabled() {
				if resolvedRoot, err := filepath.Abs(root); err == nil {
					if lease, err := fffManager.GetOrCreate(resolvedRoot); err == nil {
						defer lease.Release()
						items, err := lease.Glob(in.Pattern, maxResults)
						if err == nil {
							matches := make([]string, 0, len(items))
							for _, item := range items {
								matches = append(matches, item.RelPath)
							}
							sort.Strings(matches)
							return textResult(formatGlobMatches(matches, in.Pattern, resolvedRoot)), nil
						}
					}
				}
			}
			// Fallback: plain filesystem glob when fff is unavailable or errors.
			pattern := in.Pattern
			if root != "." {
				pattern = filepath.Join(root, in.Pattern)
			}
			matches, err := filepath.Glob(pattern)
			if err != nil {
				return nil, NewToolError("Invalid glob pattern %s: %v", in.Pattern, err)
			}
			sort.Strings(matches)
			if len(matches) > maxResults {
				matches = matches[:maxResults]
			}
			resolvedRoot, _ := filepath.Abs(root)
			return textResult(formatGlobMatches(matches, in.Pattern, resolvedRoot)), nil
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
	Include         string `json:"include,omitempty" jsonschema:"description=File name glob filter, e.g. *.go"`
	MaxResults      int    `json:"maxResults,omitempty" jsonschema:"description=Maximum matches to return (default 50)"`
	Mode            string `json:"mode,omitempty" jsonschema:"description=\"regex\" (default)\\, \"plain\"\\, or \"fuzzy\""`
	CaseInsensitive bool   `json:"caseInsensitive,omitempty" jsonschema:"description=Case-insensitive search (legacy; prefer caseMode)"`
	CaseMode        string `json:"caseMode,omitempty" jsonschema:"description=Case mode: smart (default)\\, sensitive\\, or insensitive"`
	WholeWord       bool   `json:"wholeWord,omitempty" jsonschema:"description=Match whole words only (plain and regex modes)"`
	ContextLines    int    `json:"contextLines,omitempty" jsonschema:"description=Lines of context around each match (default 2)"`
}

type grepMatch struct {
	Path string `json:"path"`
	Line int    `json:"line"`
	Text string `json:"text"`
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
			if fffManager != nil && fffManager.Enabled() {
				if resolvedRoot, err := filepath.Abs(root); err == nil {
					if lease, err := fffManager.GetOrCreate(resolvedRoot); err == nil {
						defer lease.Release()
						mode := fff.GrepModeRegex
						switch in.Mode {
						case "plain":
							mode = fff.GrepModePlain
						case "fuzzy":
							mode = fff.GrepModeFuzzy
						}
						caseMode, cmErr := fff.ParseCaseMode(in.CaseMode)
						if cmErr != nil {
							return nil, NewToolError("%v", cmErr)
						}
						if in.CaseInsensitive && caseMode == fff.CaseSmart {
							caseMode = fff.CaseInsensitive
						}
						contextLines := in.ContextLines
						if contextLines <= 0 {
							contextLines = 2
						}
						result, err := lease.GrepWithOptions(in.Pattern, fff.GrepOptions{
							Mode:         mode,
							Case:         caseMode,
							WholeWord:    in.WholeWord,
							ContextLines: contextLines,
							MaxMatches:   max,
						})
						if err == nil {
							matches := make([]grepMatch, 0, len(result.Matches))
							for _, m := range result.Matches {
								matches = append(matches, grepMatch{
									Path: m.RelPath, Line: int(m.LineNumber), Text: m.LineContent,
								})
							}
							text := formatGrepMatches(matches, result.FilesSearched, max, in.Pattern, root)
							if result.RegexError != nil {
								text += fmt.Sprintf("\nNote: regex was invalid (%s); results are from a literal fallback.", result.RegexError.Message)
							}
							return textResult(text), nil
						}
					}
				}
			}
			// Fallback: plain filesystem walk with Go regexp when fff is
			// unavailable or errors. Only regex mode is meaningful here.
			re, err := regexp.Compile(in.Pattern)
			if err != nil {
				return nil, NewToolError("Invalid regex %s: %v", in.Pattern, err)
			}
			var includeRe *regexp.Regexp
			if in.Include != "" {
				if includeRe, err = regexp.Compile(globToRegex(in.Include)); err != nil {
					return nil, NewToolError("Invalid include filter %s: %v", in.Include, err)
				}
			}
			matches := make([]grepMatch, 0)
			filesSearched := 0
			_ = filepath.WalkDir(root, func(path string, d os.DirEntry, err error) error {
				if err != nil {
					return nil
				}
				if len(matches) >= max {
					return filepath.SkipAll
				}
				if d.IsDir() {
					if strings.HasPrefix(d.Name(), ".") || utils.IsPathIgnored(d.Name()) {
						if path != root {
							return filepath.SkipDir
						}
					}
					return nil
				}
				if includeRe != nil && !includeRe.MatchString(d.Name()) {
					return nil
				}
				if d.Type().IsRegular() {
					data, rerr := os.ReadFile(path)
					if rerr != nil || strings.ContainsRune(string(data[:min(len(data), 4096)]), 0) {
						return nil // binary or unreadable
					}
					filesSearched++
					for i, line := range strings.Split(string(data), "\n") {
						if re.MatchString(line) {
							matches = append(matches, grepMatch{Path: path, Line: i + 1, Text: line})
							if len(matches) >= max {
								return filepath.SkipAll
							}
						}
					}
				}
				return nil
			})
			return textResult(formatGrepMatches(matches, filesSearched, max, in.Pattern, root)), nil
		})
}

// Grep is the unbound default (roots resolve against the process working
// directory); runs bind it with NewGrepTool(header.Cwd).
var Grep = NewGrepTool("")

// formatGrepMatches renders the grep tool's result text: a header line,
// then matches grouped by file under "── path ──" with "→ line: text" rows.
func formatGrepMatches(matches []grepMatch, filesSearched, max int, pattern, searchPath string) string {
	if len(matches) == 0 {
		return fmt.Sprintf("No matches found for %q in %s\n(searched %d files)", pattern, searchPath, filesSearched)
	}
	truncated := len(matches) >= max
	lines := make([]string, 0, len(matches)+8)
	header := fmt.Sprintf("Found %d match(es) across files", len(matches))
	if truncated {
		header += fmt.Sprintf(" (showing first %d)", max)
	}
	header += fmt.Sprintf("  [searched %d files]\n", filesSearched)
	lines = append(lines, header)

	currentFile := ""
	for _, m := range matches {
		if m.Path != currentFile {
			if currentFile != "" {
				lines = append(lines, "")
			}
			lines = append(lines, fmt.Sprintf("── %s ──", m.Path))
			currentFile = m.Path
		}
		lines = append(lines, fmt.Sprintf("→ %4d: %s", m.Line, m.Text))
	}
	return strings.Join(lines, "\n")
}

// globToRegex converts a simple *.ext glob into a name regex.
func globToRegex(glob string) string {
	var b strings.Builder
	b.WriteString("^")
	for _, r := range glob {
		switch r {
		case '*':
			b.WriteString(".*")
		case '?':
			b.WriteString(".")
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

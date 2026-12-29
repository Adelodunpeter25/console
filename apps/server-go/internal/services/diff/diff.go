// Package diff parses unified diff text into the display lines clients
// render (console.v1.ParsedDiff). The server owns diff generation, so it
// owns parsing too: clients never re-parse patch text.
//
// Parsing semantics intentionally match the old client-side parser in
// console-shared (parse_unified_diff): lines before the first hunk are
// skipped, a backslash line is skipped, and any other unprefixed line
// inside a hunk counts as context.
package diff

import (
	"fmt"
	"strconv"
	"strings"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

// maxDiffLines is how many lines of a diff are sent. A rewritten generated file
// runs to hundreds of thousands, which no one reads and the clients must lay out.
const maxDiffLines = 50000

// ParseUnifiedDiff parses raw unified diff output into display lines with
// 1-based line numbers and added/removed counts. The counts always cover the
// whole diff; lines past maxDiffLines are replaced by one note.
func ParseUnifiedDiff(raw string) *consolev1.ParsedDiff {
	out := &consolev1.ParsedDiff{}
	var oldNo, newNo uint32
	inHunk := false
	hidden := 0
	for line := range strings.SplitSeq(raw, "\n") {
		if strings.HasPrefix(line, "@@") {
			inHunk = true
			if oldStart, newStart, ok := parseHunkHeader(line); ok {
				oldNo, newNo = oldStart, newStart
			}
			continue
		}
		if !inHunk {
			continue
		}
		if len(out.Lines) >= maxDiffLines {
			switch {
			case strings.HasPrefix(line, "+"):
				out.Added++
			case strings.HasPrefix(line, "-"):
				out.Removed++
			case strings.HasPrefix(line, "\\"):
				continue
			}
			hidden++
			continue
		}
		switch {
		case strings.HasPrefix(line, "+"):
			out.Lines = append(out.Lines, &consolev1.DiffLine{
				Kind: consolev1.DiffLineKind_DIFF_LINE_KIND_ADDED,
				Text: line[1:], NewNo: newNo,
			})
			out.Added++
			newNo++
		case strings.HasPrefix(line, "-"):
			out.Lines = append(out.Lines, &consolev1.DiffLine{
				Kind: consolev1.DiffLineKind_DIFF_LINE_KIND_REMOVED,
				Text: line[1:], OldNo: oldNo,
			})
			out.Removed++
			oldNo++
		case strings.HasPrefix(line, " "):
			out.Lines = append(out.Lines, &consolev1.DiffLine{
				Kind: consolev1.DiffLineKind_DIFF_LINE_KIND_CONTEXT,
				Text: line[1:], OldNo: oldNo, NewNo: newNo,
			})
			oldNo++
			newNo++
		case strings.HasPrefix(line, "\\"):
			continue
		default:
			out.Lines = append(out.Lines, &consolev1.DiffLine{
				Kind: consolev1.DiffLineKind_DIFF_LINE_KIND_CONTEXT,
				Text: line, OldNo: oldNo, NewNo: newNo,
			})
			oldNo++
			newNo++
		}
	}
	if hidden > 0 {
		out.Lines = append(out.Lines, &consolev1.DiffLine{
			Kind: consolev1.DiffLineKind_DIFF_LINE_KIND_CONTEXT,
			Text: fmt.Sprintf("… %d more lines not shown, this diff is too large", hidden),
		})
	}
	return out
}

func parseHunkHeader(header string) (uint32, uint32, bool) {
	parts := strings.Split(header, "@@")
	if len(parts) < 2 {
		return 0, 0, false
	}
	ranges := strings.Fields(strings.TrimSpace(parts[1]))
	if len(ranges) < 2 {
		return 0, 0, false
	}
	oldStart, ok1 := parseRangeStart(ranges[0], '-')
	newStart, ok2 := parseRangeStart(ranges[1], '+')
	return oldStart, newStart, ok1 && ok2
}

func parseRangeStart(rng string, prefix byte) (uint32, bool) {
	if len(rng) == 0 || rng[0] != prefix {
		return 0, false
	}
	num := rng[1:]
	if i := strings.IndexByte(num, ','); i >= 0 {
		num = num[:i]
	}
	n, err := strconv.ParseUint(num, 10, 32)
	if err != nil {
		return 0, false
	}
	return uint32(n), true
}

// DiffText parses raw unified diff text, returning nil for empty input so
// optional proto fields stay absent rather than empty.
func DiffText(raw string) *consolev1.ParsedDiff {
	if raw == "" {
		return nil
	}
	return ParseUnifiedDiff(raw)
}

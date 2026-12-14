package session

import (
	"path/filepath"
	"strings"
	"unicode"
	"unicode/utf8"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
)

// Display resolution for user messages: the server resolves file-comment
// blocks and mention chips once at load (see AssembleTurns) so clients
// render display_text + mentions verbatim instead of re-matching labels
// against context_files on every paint. Ports of the client-side
// bubble::resolve and split_file_comments, byte-for-byte.

var (
	fileCommentOpenTag  = "<file_comment path=\""
	fileCommentCloseTag = "</file_comment>"
)

// splitFileComments splits content into the user's own text and the staged
// file-comment blocks appended to it.
func splitFileComments(content string) (string, []*consolev1.MessageMention) {
	var text strings.Builder
	var comments []*consolev1.MessageMention
	rest := content
	for {
		start := strings.Index(rest, fileCommentOpenTag)
		if start < 0 {
			break
		}
		afterOpen := rest[start+len(fileCommentOpenTag):]
		path, tail, ok := strings.Cut(afterOpen, "\" lines=\"")
		if !ok {
			break
		}
		lines, tail, ok := strings.Cut(tail, "\">")
		if !ok {
			break
		}
		body, tail, ok := strings.Cut(tail, fileCommentCloseTag)
		if !ok {
			break
		}
		text.WriteString(rest[:start])
		comments = append(comments, &consolev1.MessageMention{
			Path:    strings.ReplaceAll(path, "&quot;", "\""),
			Lines:   &lines,
			Comment: strPtr(strings.Trim(body, "\n")),
			Kind:    strPtr("file_comment"),
		})
		rest = tail
	}
	text.WriteString(rest)
	return strings.TrimSpace(text.String()), comments
}

func strPtr(s string) *string { return &s }

// ResolveMentions computes display_text and mention ranges for a user
// message. Desktop sends context_files without @-needles; mobile-sent
// prompts keep @path in their text, so @-needles dedupe against the same
// context files. Streaming messages pass includeAtNeedles=true on mobile
// and false on desktop; settled history always includes them.
func ResolveMentions(content string, contextFiles []string, includeAtNeedles bool) (string, []*consolev1.MessageMention) {
	type pill struct{ needle, path string }
	var pills []pill
	var pastePaths []string
	for _, path := range contextFiles {
		if isPastePath(path) {
			pastePaths = append(pastePaths, path)
			continue
		}
		label := MentionLabel(path)
		pills = append(pills, pill{label, path}, pill{path, path})
		if includeAtNeedles {
			pills = append(pills, pill{"@" + path, path}, pill{"@" + label, path})
		}
	}
	if includeAtNeedles {
		for _, p := range atMentionPaths(content) {
			pills = append(pills, pill{p, p}, pill{"@" + p, p})
		}
	}
	if len(pills) == 0 && len(pastePaths) == 0 {
		mentions := appendChatAndModelRefs(content, nil)
		return content, mentions
	}

	var text strings.Builder
	var mentions []*consolev1.MessageMention
	remaining := content
	nextPaste := 0
	for remaining != "" {
		var earliestStart, earliestEnd, earliestIdx = -1, -1, -1
		for i, p := range pills {
			if p.needle == "" {
				continue
			}
			pos := strings.Index(remaining, p.needle)
			if pos < 0 {
				continue
			}
			if !boundaryBefore(remaining, pos) || !boundaryAfter(remaining, pos+len(p.needle)) {
				continue
			}
			if earliestStart < 0 || pos < earliestStart || (pos == earliestStart && pos+len(p.needle) > earliestEnd) {
				earliestStart, earliestEnd, earliestIdx = pos, pos+len(p.needle), i
			}
			break
		}
		pasteStart, pasteEnd := -1, -1
		if nextPaste < len(pastePaths) {
			pasteStart, pasteEnd = findPasteLabel(remaining)
		}
		if pasteStart >= 0 && (earliestStart < 0 || pasteStart < earliestStart) {
			pushPrefix(&text, remaining[:pasteStart])
			label := remaining[pasteStart:pasteEnd]
			start := text.Len()
			text.WriteString(label)
			mentions = append(mentions, &consolev1.MessageMention{
				Start: uint32(start), End: uint32(text.Len()),
				Path: pastePaths[nextPaste], Label: label,
			})
			nextPaste++
			remaining = trimChipPadding(remaining[pasteEnd:])
			continue
		}
		if earliestStart < 0 {
			text.WriteString(remaining)
			break
		}
		pushPrefix(&text, remaining[:earliestStart])
		needle, path := pills[earliestIdx].needle, pills[earliestIdx].path
		label := needle
		if strings.HasPrefix(needle, "@") {
			label = MentionLabel(path)
		}
		start := text.Len()
		text.WriteString(label)
		m := &consolev1.MessageMention{Start: uint32(start), End: uint32(text.Len()), Path: path, Label: label}
		switch {
		case strings.HasPrefix(path, "skill:"):
			m.Kind = strPtr("skill")
		case strings.HasPrefix(path, "chat:"):
			m.Kind = strPtr("chat")
		case strings.HasPrefix(path, "model:"):
			m.Kind = strPtr("model")
		case strings.HasPrefix(path, "image:"):
			m.Kind = strPtr("image")
		}
		mentions = append(mentions, m)
		remaining = trimChipPadding(remaining[earliestEnd:])
	}
	out := text.String()
	return out, appendChatAndModelRefs(out, mentions)
}

func trimChipPadding(s string) string {
	if strings.HasPrefix(s, "  ") {
		s = strings.TrimLeft(s, " ")
		if s != "" {
			s = " " + s
		}
	}
	return s
}

func pushPrefix(text *strings.Builder, prefix string) {
	if prefix == "" {
		return
	}
	if strings.TrimSpace(prefix) == "" && text.Len() == 0 {
		return
	}
	if last, _ := utf8.DecodeLastRuneInString(prefix); unicode.IsSpace(last) {
		trimmed := strings.TrimRight(prefix, " ")
		text.WriteString(trimmed)
		if text.Len() > 0 && !strings.HasSuffix(text.String(), "\n") {
			text.WriteString(" ")
		}
		return
	}
	text.WriteString(prefix)
}

func boundaryBefore(s string, pos int) bool {
	if pos == 0 {
		return true
	}
	r, _ := utf8.DecodeLastRuneInString(s[:pos])
	return unicode.IsSpace(r)
}

func boundaryAfter(s string, pos int) bool {
	if pos >= len(s) {
		return true
	}
	r, _ := utf8.DecodeRuneInString(s[pos:])
	return unicode.IsSpace(r)
}

func findPasteLabel(s string) (int, int) {
	const prefix = "pasted "
	from := 0
	for {
		rel := strings.Index(s[from:], prefix)
		if rel < 0 {
			return -1, -1
		}
		start := from + rel
		if !boundaryBefore(s, start) {
			from = start + len(prefix)
			continue
		}
		end := start + len(prefix)
		digits := 0
		for end+digits < len(s) && (isASCIIDigit(s[end+digits]) || s[end+digits] == ',') {
			digits++
		}
		end += digits
		if digits > 0 && strings.HasPrefix(s[end:], " lines") {
			after := end + len(" lines")
			if after >= len(s) || boundaryAfter(s, after) {
				return start, after
			}
		}
		from = start + len(prefix)
	}
}

func isPastePath(path string) bool {
	if strings.Contains(path, "/pastes/") {
		return true
	}
	return strings.HasPrefix(filepath.Base(path), "pasted-")
}

func atMentionPaths(content string) []string {
	var paths []string
	for i, r := range content {
		if r != '@' {
			continue
		}
		if i > 0 && !boundaryBefore(content, i) {
			continue
		}
		start := i + 1
		end := start
		for end < len(content) {
			c := content[end]
			if c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' || c == '_' || c == '-' || c == '.' || c == '/' {
				end++
				continue
			}
			break
		}
		if end > start {
			paths = append(paths, content[start:end])
		}
	}
	return paths
}

func appendChatAndModelRefs(text string, mentions []*consolev1.MessageMention) []*consolev1.MessageMention {
	mentions = appendModelRefMentions(text, mentions)
	// Chat refs ($slug) mirror ParseDollarRefs boundaries; ranges cover
	// the $ and the (edge-trimmed) slug characters.
	for i := 0; i < len(text); i++ {
		if text[i] != '$' {
			continue
		}
		if i > 0 {
			prev, _ := utf8.DecodeLastRuneInString(text[:i])
			if !unicode.IsSpace(prev) && !strings.ContainsRune("([{'\"<", prev) {
				continue
			}
		}
		j := i + 1
		for j < len(text) && isRefChar(text[j]) {
			j++
		}
		raw := text[i+1 : j]
		slug := strings.Trim(raw, "-_")
		if slug == "" {
			continue
		}
		if slug[0] >= '0' && slug[0] <= '9' && !(strings.Contains(slug, "-") && len(slug) >= 8) {
			continue
		}
		start, end := i, j
		if overlaps(mentions, start, end) {
			continue
		}
		mentions = append(mentions, &consolev1.MessageMention{
			Start: uint32(start), End: uint32(end),
			Path: "chat:" + slug, Label: "$" + slug, Kind: strPtr("chat"),
		})
		i = j - 1
	}
	return mentions
}

func appendModelRefMentions(text string, mentions []*consolev1.MessageMention) []*consolev1.MessageMention {
	for _, word := range strings.Fields(text) {
		id, ok := strings.CutPrefix(word, "#")
		if !ok || id == "" {
			continue
		}
		valid := true
		for _, r := range id {
			if r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' || r == '-' || r == '_' || r == '.' {
				continue
			}
			valid = false
			break
		}
		if !valid {
			continue
		}
		start := strings.Index(text, word)
		if start < 0 {
			continue
		}
		end := start + len(word)
		if overlaps(mentions, start, end) {
			continue
		}
		mentions = append(mentions, &consolev1.MessageMention{
			Start: uint32(start), End: uint32(end),
			Path: "model:" + id, Label: "#" + id, Kind: strPtr("model"),
		})
	}
	return mentions
}

func overlaps(mentions []*consolev1.MessageMention, start, end int) bool {
	for _, m := range mentions {
		if int(m.Start) < end && int(m.End) > start {
			return true
		}
	}
	return false
}

func isASCIIDigit(b byte) bool { return b >= '0' && b <= '9' }

// MentionLabel is the chip text for a mention path: /name for skills,
// $slug for chat refs, [Image N] for images, #id for models, basename
// otherwise.
func MentionLabel(path string) string {
	switch {
	case strings.HasPrefix(path, "skill:"):
		return "/" + strings.TrimPrefix(path, "skill:")
	case strings.HasPrefix(path, "chat:"):
		return "$" + strings.TrimPrefix(path, "chat:")
	case strings.HasPrefix(path, "image:"):
		return "[Image " + strings.TrimPrefix(path, "image:") + "]"
	case strings.HasPrefix(path, "model:"):
		rest := strings.TrimPrefix(path, "model:")
		if _, id, ok := strings.Cut(rest, ":"); ok {
			return "#" + id
		}
		return "#" + rest
	default:
		clean := strings.TrimRight(path, "/\\")
		if clean == "" {
			return clean
		}
		return filepath.Base(clean)
	}
}

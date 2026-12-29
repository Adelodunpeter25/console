// Searching what people said. One function does the work; the agent's
// console.sessions.search calls it today, and a future Cmd+F in the chat view
// calls the same one, so there is a single definition of "a match".
//
// Only words are searched: what the user wrote, what the assistant replied, and
// one line per tool call. Tool output, thinking, images and server-injected
// messages are never searched, because nobody wrote them to be read.
package session

import (
	"cmp"
	"context"
	"fmt"
	"slices"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

const (
	// DefaultSearchLimit and MaxSearchLimit bound the hits returned in total.
	DefaultSearchLimit = 20
	MaxSearchLimit     = 100
	// DefaultPerSession keeps one chatty session from filling the whole result.
	DefaultPerSession = 3
	// searchTime bounds one search. A query that matches little has to open
	// every session in scope; the caller can carry on from NextCursor.
	searchTime = 10 * time.Second
	// MaxQueryWords bounds how many words a query may contain.
	MaxQueryWords = 8
	// searchMessageWindow bounds the newest matching messages read per
	// session; text matching happens in Go, so older rows stay on disk.
	searchMessageWindow = 2000
	// snippetRadius is how many characters of context surround a match.
	snippetRadius = 60
)

// SearchScope says which sessions to look in. SessionID wins; otherwise
// Cwd, then ProjectID; with none of them, every session.
type SearchScope struct {
	SessionID string
	ProjectID string
	Cwd       string
	// Exclude lists sessions to skip, such as the one the caller is running in.
	Exclude []string
	// IncludeDeleted also searches soft-deleted (trashed) sessions.
	IncludeDeleted bool
}

// SearchOptions tunes a search.
type SearchOptions struct {
	// Roles limits which messages count: "user", "assistant". Empty means both.
	Roles []string
	// Limit caps total hits; PerSession caps hits from one session.
	Limit      int
	PerSession int
	// Cursor carries on from an earlier result's NextCursor.
	Cursor string
}

// Match locates one occurrence of the query inside a message's text, in
// characters (not bytes), so a UI can highlight exactly that span.
type Match struct {
	Start  int `json:"start"`
	Length int `json:"length"`
}

// SearchHit is one message that matched.
type SearchHit struct {
	SessionID    string `json:"session_id"`
	SessionTitle string `json:"session_title"`
	MessageID    string `json:"message_id"`
	Role         string `json:"role"`
	CreatedAt    int64  `json:"created_at"`
	Snippet      string `json:"snippet"`
	// SessionDeleted is true when the session the hit came from is
	// soft-deleted (in the trash); such a session is only readable
	// through a reader that includes deleted sessions.
	SessionDeleted bool `json:"session_deleted,omitempty"`
	// Matches are the occurrences within the message's full searchable text.
	Matches []Match `json:"matches"`
	// SnippetStart is where the snippet begins within that text, in characters,
	// so Matches can be shifted into the snippet.
	SnippetStart int `json:"snippet_start"`
}

// SearchResult is the outcome of a search.
type SearchResult struct {
	Query string      `json:"query"`
	Hits  []SearchHit `json:"hits"`
	// SessionsSearched counts sessions actually read, out of SessionsInScope.
	SessionsSearched int `json:"sessions_searched"`
	SessionsInScope  int `json:"sessions_in_scope"`
	// Truncated is true when the search stopped early (the hit limit or the
	// time limit) or left out older messages, so "no more results" is not the
	// same as "nothing more exists".
	Truncated bool `json:"truncated"`
	// NextCursor is set when sessions are left to search.
	NextCursor string `json:"next_cursor,omitempty"`
	// Note explains a truncation in words.
	Note string `json:"note,omitempty"`
}

// ParseQuery splits a query into lowercase words. Every word must appear in a
// message for it to match.
func ParseQuery(q string) ([]string, error) {
	fields := strings.Fields(strings.ToLower(q))
	if len(fields) == 0 {
		return nil, fmt.Errorf("query is empty")
	}
	if len(fields) > MaxQueryWords {
		return nil, fmt.Errorf("query has %d words; the limit is %d", len(fields), MaxQueryWords)
	}
	return fields, nil
}

// Search finds messages whose words contain every word of query.
func (s *Service) Search(ctx context.Context, scope SearchScope, query string, opts SearchOptions) (*SearchResult, error) {
	words, err := ParseQuery(query)
	if err != nil {
		return nil, err
	}
	limit := opts.Limit
	if limit <= 0 {
		limit = DefaultSearchLimit
	}
	if limit > MaxSearchLimit {
		limit = MaxSearchLimit
	}
	perSession := opts.PerSession
	if perSession <= 0 {
		perSession = DefaultPerSession
	}
	roles, err := normalizeRoles(opts.Roles)
	if err != nil {
		return nil, err
	}

	from, err := parseSearchCursor(opts.Cursor)
	if err != nil {
		return nil, err
	}
	started := time.Now()
	headers, err := s.searchScope(scope)
	if err != nil {
		return nil, err
	}
	skip := make(map[string]bool, len(scope.Exclude))
	for _, id := range scope.Exclude {
		skip[id] = true
	}

	res := &SearchResult{Query: strings.Join(words, " ")}
	var candidates []types.SessionHeader
	for _, h := range headers {
		if !skip[h.ID] && from.leftToSearch(h) {
			candidates = append(candidates, h)
		}
	}
	res.SessionsInScope = len(candidates)

	stopped, olderLeft := "", false
	for i, h := range candidates {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		if len(res.Hits) >= limit {
			stopped = "stopped at the result limit"
		} else if i > 0 && time.Since(started) > searchTime {
			stopped = "ran out of time"
		}
		if stopped != "" {
			last := candidates[i-1]
			res.NextCursor = searchCursor{at: last.UpdatedAt, id: last.ID, since: started.UnixMilli()}.String()
			break
		}
		// One unreadable session must not hide the others.
		hits, older, err := s.searchSession(ctx, h, words, roles, min(perSession, limit-len(res.Hits)))
		if err != nil {
			continue
		}
		olderLeft = olderLeft || older
		res.SessionsSearched++
		for _, hit := range hits {
			hit.SessionDeleted = h.DeletedAt != nil
			res.Hits = append(res.Hits, hit)
		}
	}
	var notes []string
	if stopped != "" {
		notes = append(notes, fmt.Sprintf("%s after the %d most recent of %d sessions; pass next_cursor as cursor to search the rest",
			stopped, res.SessionsSearched, res.SessionsInScope))
	}
	if olderLeft {
		notes = append(notes, fmt.Sprintf("only the newest %d messages per session were searched", searchMessageWindow))
	}
	res.Truncated = len(notes) > 0
	res.Note = strings.Join(notes, "; ")
	// Newest message first across sessions.
	slices.SortStableFunc(res.Hits, func(a, b SearchHit) int {
		return cmp.Compare(b.CreatedAt, a.CreatedAt)
	})
	return res, nil
}

// searchCursor is the last session an earlier search looked at, and when that
// search began: a session used since then has moved to the front, so it is
// searched again rather than missed.
type searchCursor struct {
	at    int64
	id    string
	since int64
}

func (c searchCursor) String() string {
	return fmt.Sprintf("%d.%d.%s", c.at, c.since, c.id)
}

func parseSearchCursor(raw string) (c searchCursor, err error) {
	if raw == "" {
		return c, nil
	}
	if n, err := fmt.Sscanf(raw, "%d.%d.%s", &c.at, &c.since, &c.id); err != nil || n != 3 {
		return c, fmt.Errorf("cursor %q is not a next_cursor from an earlier search", raw)
	}
	return c, nil
}

func (c searchCursor) leftToSearch(h types.SessionHeader) bool {
	return c.id == "" || h.UpdatedAt < c.at || (h.UpdatedAt == c.at && h.ID < c.id) || h.UpdatedAt >= c.since
}

func normalizeRoles(roles []string) ([]string, error) {
	if len(roles) == 0 {
		return []string{"user", "assistant"}, nil
	}
	seen := map[string]bool{}
	var out []string
	for _, r := range roles {
		r = strings.ToLower(strings.TrimSpace(r))
		if r != "user" && r != "assistant" {
			return nil, fmt.Errorf(`role %q is not searchable; use "user" or "assistant"`, r)
		}
		if !seen[r] {
			seen[r] = true
			out = append(out, r)
		}
	}
	return out, nil
}

func (s *Service) searchScope(scope SearchScope) ([]types.SessionHeader, error) {
	if scope.SessionID != "" {
		h, err := s.HeaderIncludingDeleted(scope.SessionID)
		if err != nil {
			return nil, err
		}
		if h == nil || (h.DeletedAt != nil && !scope.IncludeDeleted) {
			return nil, fmt.Errorf("session %q not found", scope.SessionID)
		}
		return []types.SessionHeader{*h}, nil
	}
	filter := ListFilter{Cwd: scope.Cwd, ProjectID: scope.ProjectID, IncludeDeleted: scope.IncludeDeleted}
	return s.listSessions(filter, "ORDER BY updated_at DESC, id DESC", -1)
}

// searchSession finds up to perSession hits in one session, newest first.
// older is true when the session has more matching rows than the window read.
func (s *Service) searchSession(ctx context.Context, h types.SessionHeader, words, roles []string, perSession int) ([]SearchHit, bool, error) {
	projectID := projectIDFrom(h.ProjectID)
	conn, release, err := s.manager.SessionOnce(h.ID, projectID)
	if err != nil {
		return nil, false, err
	}
	defer release()

	roleMarks := strings.TrimSuffix(strings.Repeat("?,", len(roles)), ",")
	args := make([]any, 0, len(roles)+1)
	for _, r := range roles {
		args = append(args, r)
	}
	args = append(args, searchMessageWindow+1)
	// Matching happens in Go, not SQL: SQLite's lower() folds only ASCII, so a
	// SQL filter would discard "ÉCOLE" before a search for "école" ever saw it.
	// Read a bounded newest window so no-hit searches do not stream a whole
	// history; the extra row reports whether older messages were left out.
	rows, err := conn.QueryContext(ctx,
		`SELECT id, role, created_at, text FROM (
			SELECT id, role, created_at, text, rowid AS rid FROM messages
			 WHERE role IN (`+roleMarks+`) AND text IS NOT NULL AND text != ''
			 ORDER BY created_at DESC, rid DESC LIMIT ?)
		 ORDER BY created_at DESC, rid DESC`, args...)
	if err != nil {
		return nil, false, err
	}
	// Close before returning, and never run another query on this single
	// connection while the rows are open.
	defer rows.Close()

	var hits []SearchHit
	seen := 0
	older := false
	for rows.Next() {
		seen++
		if seen > searchMessageWindow {
			older = true
			break
		}
		var id, role, text string
		var created int64
		if err := rows.Scan(&id, &role, &created, &text); err != nil {
			return nil, false, err
		}
		matches := findMatches(text, words)
		if matches == nil {
			continue
		}
		snippet, start := makeSnippet(text, matches)
		hits = append(hits, SearchHit{
			SessionID: h.ID, SessionTitle: h.Title, MessageID: id, Role: role,
			CreatedAt: created, Snippet: snippet, SnippetStart: start, Matches: matches,
		})
		if len(hits) >= perSession {
			break
		}
	}
	if err := rows.Err(); err != nil {
		return nil, false, err
	}
	return hits, older, nil
}

// findMatches returns every occurrence of every word in text, in characters,
// or nil when any word is absent. Matching is case-insensitive using Unicode
// simple folding, so "É" matches "é".
func findMatches(text string, words []string) []Match {
	runes := []rune(text)
	folded := make([]rune, len(runes))
	for i, r := range runes {
		folded[i] = unicode.ToLower(r)
	}
	var out []Match
	for _, w := range words {
		wr := []rune(w)
		for i := range wr {
			wr[i] = unicode.ToLower(wr[i])
		}
		found := false
		for i := 0; i+len(wr) <= len(folded); i++ {
			if equalRunes(folded[i:i+len(wr)], wr) {
				out = append(out, Match{Start: i, Length: len(wr)})
				found = true
				i += len(wr) - 1
			}
		}
		if !found {
			return nil
		}
	}
	slices.SortFunc(out, func(a, b Match) int {
		return cmp.Compare(a.Start, b.Start)
	})
	return out
}

func equalRunes(a, b []rune) bool {
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

// makeSnippet cuts a window around the first match and returns it with the
// character offset where the window starts. Whitespace runs are collapsed so a
// snippet is one tidy line; offsets stay relative to the original text, so
// callers that highlight should use Matches against the full text instead.
func makeSnippet(text string, matches []Match) (string, int) {
	runes := []rune(text)
	first := matches[0]
	from := first.Start - snippetRadius
	if from < 0 {
		from = 0
	}
	to := first.Start + first.Length + snippetRadius
	if to > len(runes) {
		to = len(runes)
	}
	snippet := string(runes[from:to])
	snippet = strings.Join(strings.Fields(snippet), " ")
	if from > 0 {
		snippet = "…" + snippet
	}
	if to < len(runes) {
		snippet += "…"
	}
	if !utf8.ValidString(snippet) {
		snippet = strings.ToValidUTF8(snippet, "")
	}
	return snippet, from
}

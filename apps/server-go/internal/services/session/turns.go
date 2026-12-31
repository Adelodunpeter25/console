// Turn assembly: the server groups stored LLM rows into the transcript
// structure clients render, so no client re-derives runs, wake splits or
// tool-call/result pairing.
package session

import (
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"errors"
	"strconv"
	"strings"

	"github.com/MoeForge/moego/base64"
	"github.com/MoeForge/moego/json"

	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

// InlineResultLimit is the largest tool-result body kept inside a turn.
// Bigger bodies are dropped and fetched on expand (see ToolResult), so a
// first page of a tool-heavy chat stays small.
const InlineResultLimit = 4096

const defaultWakeLabel = "Background work completed, continuing agent"

var rowUnmarshal = protojson.UnmarshalOptions{DiscardUnknown: true}

// LoadedTurns is one page of whole turns, newest page first. NextCursor is
// the rowid of the oldest returned turn's first row: pass it as before to
// get the turns preceding this page.
type LoadedTurns struct {
	Header     types.SessionHeader
	Turns      []*consolev1.TranscriptTurn
	HasMore    bool
	NextCursor *int64
}

// LoadTurns returns up to limit whole turns older than the before rowid
// (limit <= 0 means every turn). A turn starts at a user row, real or
// synthetic wake, and is never split across pages. active marks the newest
// turn as still running. With lazyScripts, long scripts are left out for the
// client to load with ToolCall.
func (s *Service) LoadTurns(sessionID string, limit int64, before int64, active, lazyScripts bool) (*LoadedTurns, error) {
	header, conn, err := s.openForRead(sessionID, false)
	if err != nil || header == nil {
		return nil, err
	}
	lower, hasMore, err := turnLowerBound(conn, limit, before)
	if err != nil {
		return nil, err
	}
	rows, err := readTurnRows(conn, lower, before, "")
	if err != nil {
		return nil, err
	}
	msgs, err := s.readTranscript(sessionID, projectIDFrom(header.ProjectID), conn, rows)
	if err != nil {
		return nil, err
	}
	out := &LoadedTurns{Header: *header, Turns: AssembleTurns(msgs, active), HasMore: hasMore}
	for _, turn := range out.Turns {
		limitTurn(turn, lazyScripts)
	}
	if hasMore {
		cursor := lower
		out.NextCursor = &cursor
	}
	return out, nil
}

// turnLowerBound finds the rowid of the first row to read for a page of
// limit turns. User rows are indexed, so this walks the index instead of
// scanning messages.
func turnLowerBound(conn *sql.DB, limit, before int64) (lower int64, hasMore bool, err error) {
	if limit <= 0 {
		return 0, false, nil
	}
	query := "SELECT rowid FROM messages WHERE role = 'user'"
	var args []any
	if before > 0 {
		query += " AND rowid < ?"
		args = append(args, before)
	}
	query += " ORDER BY rowid DESC LIMIT ?"
	args = append(args, limit+1)
	rs, err := conn.Query(query, args...)
	if err != nil {
		return 0, false, err
	}
	defer rs.Close()
	var starts []int64
	for rs.Next() {
		var id int64
		if err := rs.Scan(&id); err != nil {
			return 0, false, err
		}
		starts = append(starts, id)
	}
	if err := rs.Err(); err != nil {
		return 0, false, err
	}
	if int64(len(starts)) > limit {
		return starts[limit-1], true, nil
	}
	return 0, false, nil
}

func readTurnRows(conn *sql.DB, lower, before int64, id string) ([]storedRow, error) {
	query := "SELECT skeleton, created_at, rowid, id, split_state FROM messages"
	var conds []string
	var args []any
	if id != "" {
		conds = append(conds, "id = ?")
		args = append(args, id)
	}
	if lower > 0 {
		conds = append(conds, "rowid >= ?")
		args = append(args, lower)
	}
	if before > 0 {
		conds = append(conds, "rowid < ?")
		args = append(args, before)
	}
	if len(conds) > 0 {
		query += " WHERE " + strings.Join(conds, " AND ")
	}
	query += " ORDER BY rowid"
	rs, err := conn.Query(query, args...)
	if err != nil {
		return nil, err
	}
	// Closed before the caller reads parts: the session database has one
	// connection, so a second query while these rows are open would deadlock.
	defer rs.Close()
	var rows []storedRow
	for rs.Next() {
		var r storedRow
		if err := rs.Scan(&r.skeleton, &r.createdAt, &r.rowid, &r.id, &r.state); err != nil {
			return nil, err
		}
		rows = append(rows, r)
	}
	return rows, rs.Err()
}

// ErrToolResultNotFound is returned when a message or call id does not exist.
var ErrToolResultNotFound = errors.New("tool result not found")

// ErrToolCallNotFound is returned when a message or call id does not exist.
var ErrToolCallNotFound = errors.New("tool call not found")

// HasMessage reports whether the session holds a stored message with this id.
func (s *Service) HasMessage(sessionID, messageID string) (bool, error) {
	header, conn, err := s.openForRead(sessionID, true)
	if err != nil || header == nil {
		return false, err
	}
	var one int
	err = conn.QueryRow(`SELECT 1 FROM messages WHERE id = ?`, messageID).Scan(&one)
	if errors.Is(err, sql.ErrNoRows) {
		return false, nil
	}
	return err == nil, err
}

// ToolResult returns the full result of one tool call from the tool-result
// message that holds it.
func (s *Service) ToolResult(sessionID, messageID, callID string) (*consolev1.ToolResult, error) {
	header, conn, err := s.openForRead(sessionID, true)
	if err != nil {
		return nil, err
	}
	if header == nil {
		return nil, ErrToolResultNotFound
	}
	rows, err := readTurnRows(conn, 0, 0, messageID)
	if err != nil {
		return nil, err
	}
	if len(rows) == 0 {
		isErr := true
		rawContent, _ := json.Marshal("Tool execution was interrupted (server stopped or restarted).")
		return &consolev1.ToolResult{
			ToolCallId: callID,
			Content:    rawContent,
			IsError:    &isErr,
		}, nil
	}
	bodies := s.materialize(sessionID, projectIDFrom(header.ProjectID), conn, rows, true)
	if bodies[0] == "" {
		return nil, ErrToolResultNotFound
	}
	var m consolev1.AgentMessage
	if err := rowUnmarshal.Unmarshal(json.RawMessage(bodies[0]), &m); err != nil {
		return nil, err
	}
	for _, res := range m.GetToolResult().GetResults() {
		if res.GetToolCallId() == callID {
			return res, nil
		}
	}
	return nil, ErrToolResultNotFound
}

// ToolCall returns one tool call in full from the assistant message that made it.
func (s *Service) ToolCall(sessionID, messageID, callID string) (*consolev1.ToolCall, error) {
	header, conn, err := s.openForRead(sessionID, true)
	if err != nil {
		return nil, err
	}
	if header == nil {
		return nil, ErrToolCallNotFound
	}
	rows, err := readTurnRows(conn, 0, 0, messageID)
	if err != nil {
		return nil, err
	}
	msgs, err := s.readTranscript(sessionID, projectIDFrom(header.ProjectID), conn, rows)
	if err != nil {
		return nil, err
	}
	for _, m := range msgs {
		for _, part := range m.Msg.GetAssistant().GetContent() {
			if call := part.GetToolCall(); call != nil && call.GetId() == callID {
				return call, nil
			}
		}
	}
	return nil, ErrToolCallNotFound
}

// RowMessage is a decoded stored row with its rowid.
type RowMessage struct {
	Rowid int64
	Msg   *consolev1.AgentMessage
	// Omitted has the size of each result whose body was too big to read.
	Omitted map[*consolev1.ToolResult]uint32
}

// stripInlineImages replaces hydrated attachment image bytes with a compact
// "ref:<sha256>" marker. The bytes stay in the per-session image store and are
// served by GET /api/sessions/:id/images/:ref, so transcript pages stay small.
func stripInlineImages(m *consolev1.AgentMessage) {
	u := m.GetUser()
	if u == nil {
		return
	}
	for _, a := range u.GetAttachments() {
		if a.Data == "" || strings.HasPrefix(a.Data, "ref:") {
			continue
		}
		raw, err := base64.StdEncoding.DecodeString(a.Data)
		if err != nil || len(raw) == 0 {
			a.Data = ""
			continue
		}
		sum := sha256.Sum256(raw)
		a.Data = "ref:" + hex.EncodeToString(sum[:])
	}
	for _, ann := range u.GetAnnotations() {
		s := ann.GetScreenshotBase64()
		if s == "" || strings.HasPrefix(s, "ref:") {
			continue
		}
		raw, err := base64.StdEncoding.DecodeString(s)
		if err != nil || len(raw) == 0 {
			ann.ScreenshotBase64 = nil
			continue
		}
		sum := sha256.Sum256(raw)
		v := "ref:" + hex.EncodeToString(sum[:])
		ann.ScreenshotBase64 = &v
	}
}

// AssembleTurns groups rows (oldest first) into turns. Rows before the first
// user row belong to no turn and are dropped. With active set, the newest
// turn is reported as working.
func AssembleTurns(rows []RowMessage, active bool) []*consolev1.TranscriptTurn {
	var turns []*consolev1.TranscriptTurn
	var cur *consolev1.TranscriptTurn
	var last int64
	calls := map[string]*consolev1.RunToolCall{}

	finish := func() {
		if cur == nil {
			return
		}
		if run := cur.Run; run != nil && last > cur.CreatedAt {
			run.ElapsedMs = last - cur.CreatedAt
		}
		turns = append(turns, cur)
		cur = nil
		clear(calls)
	}

	for _, row := range rows {
		m := row.Msg
		at := m.GetCreatedAt()
		if u := m.GetUser(); u != nil {
			finish()
			cur = &consolev1.TranscriptTurn{Id: turnID(m, row.Rowid), CreatedAt: at}
			if u.GetSynthetic() {
				label := u.GetWakeLabel()
				if label == "" {
					label = defaultWakeLabel
				}
				cur.WakeLabel = &label
				cur.WakeReports = u.GetReports()
			} else {
				resolveUserDisplay(m)
				cur.UserMessage = m
			}
			cur.Run = &consolev1.RunActivity{RunId: cur.Id, StartedAt: at, Status: consolev1.RunStatus_RUN_STATUS_COMPLETED}
			last = at
			continue
		}
		if cur == nil {
			continue
		}
		last = at
		switch {
		case m.GetAssistant() != nil:
			asst := m.GetAssistant()
			if !hasToolCall(asst) {
				cur.Responses = append(cur.Responses, m)
				continue
			}
			for _, part := range asst.GetContent() {
				switch p := part.GetPart().(type) {
				case *consolev1.AssistantContentPart_Thinking:
					if strings.TrimSpace(p.Thinking.GetText()) != "" {
						cur.Run.Events = append(cur.Run.Events, textEvent(cur, true, p.Thinking.GetText()))
					}
				case *consolev1.AssistantContentPart_Text:
					if strings.TrimSpace(p.Text.GetText()) != "" {
						cur.Run.Events = append(cur.Run.Events, textEvent(cur, false, p.Text.GetText()))
					}
				case *consolev1.AssistantContentPart_ToolCall:
					tc := &consolev1.RunToolCall{Call: p.ToolCall, CallMessageId: m.GetId()}
					calls[p.ToolCall.GetId()] = tc
					cur.Run.Events = append(cur.Run.Events, &consolev1.RunActivityEvent{
						Id:    p.ToolCall.GetId(),
						Event: &consolev1.RunActivityEvent_ToolCall{ToolCall: tc},
					})
				}
			}
		case m.GetToolResult() != nil:
			for _, res := range m.GetToolResult().GetResults() {
				if tc := calls[res.GetToolCallId()]; tc != nil {
					tc.Result, tc.ResultSize = summarizeResult(res, row.Omitted[res])
					tc.ResultMessageId = m.GetId()
				}
			}
		}
	}
	finish()

	var isWorkingTurn bool
	if active && len(turns) > 0 {
		run := turns[len(turns)-1].Run
		run.Status = consolev1.RunStatus_RUN_STATUS_WORKING
		run.ElapsedMs = 0
		isWorkingTurn = true
	}
	for i, t := range turns {
		if t.Run != nil && len(t.Run.Events) == 0 && t.Run.Status != consolev1.RunStatus_RUN_STATUS_WORKING {
			t.Run = nil
			continue
		}
		if t.Run != nil && (!isWorkingTurn || i < len(turns)-1) {
			for _, ev := range t.Run.Events {
				if tc := ev.GetToolCall(); tc != nil && tc.Result == nil {
					isErr := true
					rawContent, _ := json.Marshal("Tool execution was interrupted (server stopped or restarted).")
					toolName := tc.Call.GetName()
					tc.Result = &consolev1.ToolResult{
						ToolCallId: tc.Call.GetId(),
						ToolName:   &toolName,
						Content:    rawContent,
						IsError:    &isErr,
					}
					tc.ResultSize = uint32(len(rawContent))
				}
			}
		}
	}
	return turns
}

func turnID(m *consolev1.AgentMessage, rowid int64) string {
	if id := m.GetId(); id != "" {
		return id
	}
	return strconv.FormatInt(rowid, 10)
}

func hasToolCall(a *consolev1.AgentAssistantMessage) bool {
	for _, p := range a.GetContent() {
		if p.GetToolCall() != nil {
			return true
		}
	}
	return false
}

func textEvent(t *consolev1.TranscriptTurn, thinking bool, text string) *consolev1.RunActivityEvent {
	n := strconv.Itoa(len(t.Run.Events))
	if thinking {
		return &consolev1.RunActivityEvent{Id: t.GetId() + "-thinking-" + n, Event: &consolev1.RunActivityEvent_Thinking{Thinking: text}}
	}
	return &consolev1.RunActivityEvent{Id: t.GetId() + "-text-" + n, Event: &consolev1.RunActivityEvent_Text{Text: text}}
}

// summarizeResult keeps small bodies and artifacts, drops large bodies, and
// always reports the original size. Small result bodies are flattened once at
// the response boundary inside content (except readFile, whose line numbers
// clients need). Large artifact payloads (visual specs and HTML snapshots) are
// trimmed too: a transcript page should scale with visible text, not with
// screenshots or rendered previews captured during a run.
// omitted is the size of a body that was not even read, else 0.
func summarizeResult(res *consolev1.ToolResult, omitted uint32) (*consolev1.ToolResult, uint32) {
	out, size := summarizeResultBody(res, omitted)
	// A view's input and result can run to hundreds of KB; clients opening
	// the card send the result's ids and the server reads them from storage.
	if app := out.GetMcpApp(); app != nil && len(app.GetToolInput())+len(app.GetToolResult()) > InlineResultLimit {
		if out == res {
			out = proto.Clone(res).(*consolev1.ToolResult)
		}
		out.McpApp = &consolev1.McpAppPart{
			ServerId: app.GetServerId(), ToolName: app.GetToolName(), ResourceUri: app.GetResourceUri(),
		}
	}
	return out, size
}

// withoutBody copies a result, leaving out its content.
func withoutBody(res *consolev1.ToolResult) *consolev1.ToolResult {
	return &consolev1.ToolResult{
		ToolCallId: res.GetToolCallId(),
		ToolName:   res.ToolName,
		IsError:    res.IsError,
		Visual:     res.Visual,
		Html:       res.Html,
		McpApp:     res.McpApp,
		Calls:      res.Calls,
	}
}

func summarizeResultBody(res *consolev1.ToolResult, omitted uint32) (*consolev1.ToolResult, uint32) {
	size := max(uint32(len(res.GetContent())), omitted)
	if size > InlineResultLimit {
		out := withoutBody(res)
		if out.Visual != nil && len(out.Visual.Spec) > InlineResultLimit {
			out.Visual = &consolev1.VisualPart{Version: out.Visual.Version}
		}
		if out.Html != nil && len(out.Html.Snapshot) > InlineResultLimit {
			out.Html = &consolev1.HtmlPart{
				Path: out.Html.Path, Title: out.Html.Title, Height: out.Html.Height,
			}
		}
		return out, size
	}
	out := res
	name := tools.CanonicalName(res.GetToolName())
	if name != "" && name != "readFile" {
		flattened, err := json.Marshal(tools.ToolResultDisplayText(res.GetContent()))
		if err == nil && len(flattened) <= len(res.GetContent()) {
			out = proto.Clone(res).(*consolev1.ToolResult)
			out.Content = flattened
		}
	}
	return out, size
}

// resolveUserDisplay attaches server-resolved display text and mention
// ranges to a user message: file-comment blocks are stripped into chips
// and context-file labels are matched once here, so clients render the
// result verbatim. Settled history always includes @-needles (mobile-sent
// prompts keep @path in their text).
func resolveUserDisplay(m *consolev1.AgentMessage) {
	u := m.GetUser()
	if u == nil || u.GetSynthetic() {
		return
	}
	body, comments := splitFileComments(u.GetContent())
	display, mentions := ResolveMentions(body, u.GetContextFiles(), true)
	u.DisplayText = &display
	for _, c := range comments {
		c.Start = 0
		c.End = 0
		c.Label = ""
		mentions = append(mentions, c)
	}
	u.Mentions = mentions
}

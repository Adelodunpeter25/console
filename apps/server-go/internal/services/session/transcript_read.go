// Reading messages for a transcript page. Rows decode straight into the wire
// type, and a tool result too big for the page is never read, only measured.
package session

import (
	"database/sql"
	"fmt"
	"strconv"
	"strings"

	"github.com/MoeForge/moego/base64"
	"github.com/MoeForge/moego/json"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/msgparts"
)

// plainMeta is how the meta of nearly every part is stored.
const plainMeta = `{"enc":"base64"}`

// readTranscript decodes stored rows for a page. A row that cannot be decoded
// directly goes through materialize, which rebuilds it in full or logs why it
// cannot be shown.
func (s *Service) readTranscript(sessionID, projectID string, conn *sql.DB, rows []storedRow) ([]RowMessage, error) {
	ids := make([]string, 0, len(rows))
	for _, r := range rows {
		if r.state == splitDone && r.skeleton.Valid {
			ids = append(ids, r.id)
		}
	}
	parts, sizes, err := loadTranscriptParts(conn, ids)
	if err != nil {
		return nil, err
	}
	out := make([]RowMessage, 0, len(rows))
	for _, r := range rows {
		row := RowMessage{Rowid: r.rowid}
		if r.state == splitDone && r.skeleton.Valid {
			row.Msg, row.Omitted, err = decodeTranscriptRow(r.skeleton.String, parts[r.id], sizes[r.id])
		}
		if row.Msg == nil || err != nil {
			body := s.materialize(sessionID, projectID, conn, []storedRow{r}, false)[0]
			var m consolev1.AgentMessage
			if body == "" || rowUnmarshal.Unmarshal([]byte(body), &m) != nil {
				continue
			}
			row.Msg, row.Omitted = &m, nil
		}
		row.Msg.CreatedAt = &r.createdAt
		if r.id != "" {
			row.Msg.Id = &r.id
		}
		stripInlineImages(row.Msg)
		if u := row.Msg.GetUser(); u != nil {
			u.PromptUpdate = nil // written for the model; no client shows it
		}
		out = append(out, row)
	}
	return out, nil
}

// loadTranscriptParts is loadParts without the bodies of tool results over
// InlineResultLimit. sizes has their length by message and slot.
func loadTranscriptParts(conn *sql.DB, ids []string) (parts map[string][]msgparts.Part, sizes map[string]map[int]uint32, err error) {
	parts, sizes = make(map[string][]msgparts.Part, len(ids)), map[string]map[int]uint32{}
	for start := 0; start < len(ids); start += partsQueryChunk {
		chunk := ids[start:min(start+partsQueryChunk, len(ids))]
		args := make([]any, 0, len(chunk)+2)
		args = append(args, msgparts.KindToolResult, InlineResultLimit)
		for _, id := range chunk {
			args = append(args, id)
		}
		rows, err := conn.Query(
			`SELECT message_id, slot, kind, meta, CASE WHEN kind = ? AND length(body) > ? THEN NULL ELSE body END, COALESCE(length(body), 0)
			 FROM message_parts WHERE message_id IN (`+strings.TrimSuffix(strings.Repeat("?,", len(chunk)), ",")+
				") ORDER BY message_id, slot", args...)
		if err != nil {
			return nil, nil, err
		}
		for rows.Next() {
			var id, meta string
			var size int64
			var p msgparts.Part
			if err := rows.Scan(&id, &p.Slot, &p.Kind, &meta, &p.Body, &size); err != nil {
				rows.Close()
				return nil, nil, err
			}
			if meta == plainMeta {
				p.Meta.Encoding = "base64"
			} else if err := json.Unmarshal([]byte(meta), &p.Meta); err != nil {
				rows.Close()
				return nil, nil, err
			}
			if p.Kind == msgparts.KindToolResult && size > InlineResultLimit {
				if sizes[id] == nil {
					sizes[id] = map[int]uint32{}
				}
				sizes[id][p.Slot] = uint32(size)
			}
			parts[id] = append(parts[id], p)
		}
		err = rows.Err()
		rows.Close()
		if err != nil {
			return nil, nil, err
		}
	}
	return parts, sizes, nil
}

const partMarkerOpen = `{"$part":`

func partToken(slot string) string { return "\x00part:" + slot }

// markSlots replaces each part marker in a skeleton with a string that decodes
// in place and names its slot. The marker cannot be mistaken for message text,
// where its quotes would be escaped.
func markSlots(skeleton string) (string, int) {
	var b strings.Builder
	n := 0
	for {
		before, rest, found := strings.Cut(skeleton, partMarkerOpen)
		b.WriteString(before)
		if !found {
			return b.String(), n
		}
		slot, after, _ := strings.Cut(rest, "}")
		b.WriteString(`"` + base64.StdEncoding.EncodeToString([]byte(partToken(slot))) + `"`)
		skeleton = after
		n++
	}
}

func decodeTranscriptRow(skeleton string, parts []msgparts.Part, sizes map[int]uint32) (*consolev1.AgentMessage, map[*consolev1.ToolResult]uint32, error) {
	marked, markers := markSlots(skeleton)
	if markers != len(parts) {
		return nil, nil, fmt.Errorf("skeleton names %d of %d parts", markers, len(parts))
	}
	m := &consolev1.AgentMessage{}
	if err := rowUnmarshal.Unmarshal([]byte(marked), m); err != nil {
		return nil, nil, err
	}
	if markers == 0 {
		return m, nil, nil
	}
	byToken := make(map[string]msgparts.Part, len(parts))
	for _, p := range parts {
		byToken[partToken(strconv.Itoa(p.Slot))] = p
	}
	filled := 0
	fillBytes := func(field *[]byte) (msgparts.Part, bool) {
		p, ok := byToken[string(*field)]
		if !ok || p.Meta.Encoding != "base64" {
			return p, false
		}
		*field = p.Body
		filled++
		return p, true
	}
	fillText := func(field *string) {
		raw, err := base64.StdEncoding.DecodeString(*field)
		if err != nil {
			return
		}
		p, ok := byToken[string(raw)]
		if !ok {
			return
		}
		if *field = string(p.Body); p.Meta.Encoding == "base64" {
			*field = base64.StdEncoding.EncodeToString(p.Body)
		}
		filled++
	}

	var omitted map[*consolev1.ToolResult]uint32
	for _, c := range m.GetAssistant().GetContent() {
		if call := c.GetToolCall(); call != nil {
			fillBytes(&call.Arguments)
		}
	}
	for _, res := range m.GetToolResult().GetResults() {
		if p, ok := fillBytes(&res.Content); ok && sizes[p.Slot] > 0 {
			if omitted == nil {
				omitted = map[*consolev1.ToolResult]uint32{}
			}
			omitted[res] = sizes[p.Slot]
		}
	}
	if u := m.GetUser(); u != nil {
		refOnlyImages(parts)
		for i, p := range parts {
			byToken[partToken(strconv.Itoa(p.Slot))] = parts[i]
		}
		for _, a := range u.GetAttachments() {
			fillText(&a.Data)
		}
		for _, a := range u.GetAnnotations() {
			if a.ScreenshotBase64 != nil {
				fillText(a.ScreenshotBase64)
			}
		}
	}
	if filled != len(parts) {
		return nil, nil, fmt.Errorf("message used %d of %d parts", filled, len(parts))
	}
	return m, omitted, nil
}

// TurnBodyLimit is how much of one turn's tool results, and separately of its
// scripts, a page carries. A long agent turn has hundreds of them, and clients
// load what was left out when a row is opened.
const TurnBodyLimit = 32 << 10

// minOmitted is the size below which leaving a body out saves too little.
const minOmitted = 256

// limitTurn leaves out tool results beyond TurnBodyLimit, keeping the newest,
// and does the same for scripts when the client can load those (lazyScripts).
func limitTurn(turn *consolev1.TranscriptTurn, lazyScripts bool) {
	results, scripts := 0, 0
	events := turn.GetRun().GetEvents()
	for i := len(events) - 1; i >= 0; i-- {
		tc := events[i].GetToolCall()
		if tc == nil {
			continue
		}
		if n := len(tc.GetResult().GetContent()); n > minOmitted && tc.ResultMessageId != "" {
			if results+n > TurnBodyLimit {
				tc.Result = withoutBody(tc.Result)
			} else {
				results += n
			}
		}
		n := len(tc.GetCall().GetArguments())
		if lazyScripts && n > minOmitted && tc.CallMessageId != "" && tc.Call.GetName() == "code" &&
			(n > InlineResultLimit || scripts+n > TurnBodyLimit) {
			tc.ArgumentsSize = uint32(n)
			tc.Call.Arguments = nil
			continue
		}
		scripts += n
		tc.CallMessageId = ""
	}
}

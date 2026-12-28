package browser

import (
	"encoding/json"
	"fmt"
	"strings"
	"sync"
	"time"

	"github.com/chromedp/cdproto/network"
	"github.com/chromedp/cdproto/runtime"
)

// Per-tab caps for the network/console ring buffers. Tabs can live for
// hours, so the buffers must stay bounded: entries older than the cap are
// dropped, and a read whose cursor fell behind the retained window reports
// a gap instead of silently pretending nothing was missed.
const (
	maxNetEntries     = 500
	maxConsoleEntries = 200
	maxNetURLLen      = 512
	maxHeaderLen      = 512
	maxConsoleTextLen = 1000
	maxExceptionLen   = 1000
	maxBodyLen        = 8000
)

// Sensitive headers never reach the model: they carry credentials, and
// this browser runs the user's real profile.
var sensitiveHeaders = map[string]bool{
	"authorization":       true,
	"cookie":              true,
	"set-cookie":          true,
	"proxy-authorization": true,
}

type netEntry struct {
	Seq             int64             `json:"seq"`
	Kind            string            `json:"kind"`
	Method          string            `json:"method,omitempty"`
	URL             string            `json:"url,omitempty"`
	Status          int               `json:"status,omitempty"`
	StatusText      string            `json:"statusText,omitempty"`
	Type            string            `json:"type,omitempty"`
	DurationMs      int64             `json:"durationMs,omitempty"`
	Headers         map[string]string `json:"headers,omitempty"`
	RequestHeaders  map[string]string `json:"requestHeaders,omitempty"`
	ResponseHeaders map[string]string `json:"responseHeaders,omitempty"`
	Failed          bool              `json:"failed,omitempty"`
	Error           string            `json:"error,omitempty"`
	RequestID       string            `json:"requestId,omitempty"`
	At              string            `json:"at,omitempty"`
	monoStart       float64
}

type consoleEntry struct {
	Seq   int64  `json:"seq"`
	Level string `json:"level"`
	Text  string `json:"text"`
	At    string `json:"at,omitempty"`
}

// debugLog is one tab's bounded network/console history. mu guards every
// field; onEvent appends under it and reads copy out under it.
type debugLog struct {
	mu             sync.Mutex
	netSeq         int64
	consoleSeq     int64
	net            []netEntry
	console        []consoleEntry
	inflight       map[string]*netEntry
	netDropped     int64
	consoleDropped int64
}

func newDebugLog() *debugLog {
	return &debugLog{inflight: map[string]*netEntry{}}
}

func clip(s string, limit int) string {
	if len(s) <= limit {
		return s
	}
	return s[:limit] + "...[truncated]"
}

func clipURL(s string) string {
	if len(s) <= maxNetURLLen {
		return s
	}
	return s[:maxNetURLLen]
}

// safeHeaders copies headers minus credentials. Values are clipped.
// anyHeaders adapts CDP header maps (network.Headers is map[string]any)
// for safeHeaders. Kept tiny so call sites stay readable.
func anyHeaders(h map[string]any) map[string]any { return h }

func safeHeaders(h map[string]any) map[string]string {
	if len(h) == 0 {
		return nil
	}
	out := make(map[string]string, len(h))
	for k, v := range h {
		if sensitiveHeaders[strings.ToLower(k)] {
			continue
		}
		out[k] = clip(fmt.Sprint(v), maxHeaderLen)
	}
	if len(out) == 0 {
		return nil
	}
	return out
}

// remoteText renders one console argument without ever blocking: only
// what the event already carries (primitive value, description, preview).
func remoteText(o *runtime.RemoteObject) string {
	if o == nil {
		return ""
	}
	if o.UnserializableValue != "" {
		return o.UnserializableValue.String()
	}
	if len(o.Value) > 0 {
		raw := string(o.Value)
		if len(raw) > 0 && raw[0] == '"' {
			var s string
			if err := json.Unmarshal([]byte(raw), &s); err == nil {
				return clip(s, maxConsoleTextLen)
			}
		}
		return clip(raw, maxConsoleTextLen)
	}
	if o.Description != "" {
		return clip(o.Description, maxConsoleTextLen)
	}
	if o.Preview != nil && len(o.Preview.Properties) > 0 {
		parts := make([]string, 0, len(o.Preview.Properties))
		for _, p := range o.Preview.Properties {
			parts = append(parts, p.Name+": "+clip(p.Value, 120))
			if len(parts) >= 8 {
				break
			}
		}
		return "{" + strings.Join(parts, ", ") + "}"
	}
	if o.ClassName != "" {
		return "[" + o.ClassName + "]"
	}
	return fmt.Sprint(o.Type)
}

func levelRank(level string) int {
	switch strings.ToLower(level) {
	case "error", "exception":
		return 4
	case "warning", "warn":
		return 3
	case "info":
		return 2
	case "log", "debug", "trace":
		return 1
	default:
		return 0
	}
}

func statusMatches(want, got int) bool {
	if want == 0 {
		return true
	}
	if want >= 100 && want < 600 && want%100 == 0 {
		return got >= want && got < want+100
	}
	return want == got
}

func (d *debugLog) appendNet(e netEntry) {
	d.mu.Lock()
	d.netSeq++
	e.Seq = d.netSeq
	d.net = append(d.net, e)
	if len(d.net) > maxNetEntries {
		drop := len(d.net) - maxNetEntries
		d.net = append([]netEntry(nil), d.net[drop:]...)
		d.netDropped += int64(drop)
	}
	if e.RequestID != "" {
		delete(d.inflight, e.RequestID)
	}
	d.mu.Unlock()
}

// onNetwork* run on the tab message loop via onEvent. They only mutate
// the buffer under d.mu; nothing here may call back into CDP. An entry
// is appended only when a request finishes or fails, so a network read
// is a list of completed requests, not a half-built stream. Redirects
// stay in-flight (same request id) until their final response.

func (d *debugLog) onRequestWillBeSent(ev *network.EventRequestWillBeSent) {
	if ev.Request == nil {
		return
	}
	entry := &netEntry{
		Kind:           "request",
		RequestHeaders: safeHeaders(anyHeaders(ev.Request.Headers)),
		Method:         ev.Request.Method,
		URL:            clipURL(ev.Request.URL),
		Type:           string(ev.Type),
		RequestID:      string(ev.RequestID),
		monoStart:      ev.Timestamp.Float64(),
	}
	if ev.RedirectResponse != nil {
		entry.Kind = "redirect"
		entry.Status = int(ev.RedirectResponse.Status)
		entry.StatusText = ev.RedirectResponse.StatusText
		entry.Headers = safeHeaders(ev.RedirectResponse.Headers)
	}
	d.mu.Lock()
	if cur, ok := d.inflight[entry.RequestID]; ok && entry.RequestID != "" {
		*cur = *entry
	} else {
		d.inflight[entry.RequestID] = entry
	}
	d.mu.Unlock()
}

func (d *debugLog) onResponseReceived(ev *network.EventResponseReceived) {
	if ev.Response == nil {
		return
	}
	resp := ev.Response
	d.mu.Lock()
	entry, ok := d.inflight[string(ev.RequestID)]
	if !ok {
		entry = &netEntry{Kind: "response", RequestID: string(ev.RequestID)}
		d.inflight[string(ev.RequestID)] = entry
	}
	entry.Kind = "response"
	entry.URL = clipURL(resp.URL)
	entry.Status = int(resp.Status)
	entry.StatusText = resp.StatusText
	entry.Type = string(ev.Type)
	entry.Headers = safeHeaders(resp.Headers)
	entry.ResponseHeaders = entry.Headers
	if entry.Method == "" {
		entry.Method = "GET"
	}
	// HTTP error statuses are completed requests, not transport failures:
	// failed stays reserved for loadingFailed (no response at all).
	entry.Failed = false
	d.mu.Unlock()
}

func (d *debugLog) takeInflight(id string) *netEntry {
	d.mu.Lock()
	defer d.mu.Unlock()
	entry, ok := d.inflight[id]
	delete(d.inflight, id)
	if !ok {
		return nil
	}
	return entry
}

func (d *debugLog) onLoadingFinished(ev *network.EventLoadingFinished, now time.Time) {
	entry := d.takeInflight(string(ev.RequestID))
	if entry == nil {
		return
	}
	entry.Kind = "finished"
	if entry.monoStart > 0 {
		entry.DurationMs = int64((ev.Timestamp.Float64() - entry.monoStart) * 1000)
	}
	entry.At = now.Format(time.RFC3339)
	d.appendNet(*entry)
}

func (d *debugLog) onLoadingFailed(ev *network.EventLoadingFailed, now time.Time) {
	entry := d.takeInflight(string(ev.RequestID))
	if entry == nil {
		entry = &netEntry{Kind: "failed", RequestID: string(ev.RequestID)}
	}
	entry.Kind = "failed"
	entry.Failed = true
	entry.Error = ev.ErrorText
	entry.Type = string(ev.Type)
	entry.At = now.Format(time.RFC3339)
	d.appendNet(*entry)
}

func (d *debugLog) onWebSocketCreated(ev *network.EventWebSocketCreated, now time.Time) {
	d.appendNet(netEntry{Kind: "websocket", Method: "WS", URL: clipURL(ev.URL), Type: "WebSocket", RequestID: string(ev.RequestID), At: now.Format(time.RFC3339)})
}

func (d *debugLog) onWebSocketClosed(ev *network.EventWebSocketClosed, now time.Time) {
	_ = d.takeInflight(string(ev.RequestID))
	d.appendNet(netEntry{Kind: "websocket-closed", Type: "WebSocket", RequestID: string(ev.RequestID), At: now.Format(time.RFC3339)})
}

func (d *debugLog) pushConsole(level, text string, now time.Time) {
	d.mu.Lock()
	d.consoleSeq++
	e := consoleEntry{Seq: d.consoleSeq, Level: level, Text: clip(text, maxConsoleTextLen), At: now.Format(time.RFC3339)}
	d.console = append(d.console, e)
	if len(d.console) > maxConsoleEntries {
		drop := len(d.console) - maxConsoleEntries
		d.console = append([]consoleEntry(nil), d.console[drop:]...)
		d.consoleDropped += int64(drop)
	}
	d.mu.Unlock()
}

func (d *debugLog) onConsoleCalled(ev *runtime.EventConsoleAPICalled, now time.Time) {
	parts := make([]string, 0, len(ev.Args))
	for _, a := range ev.Args {
		parts = append(parts, remoteText(a))
	}
	d.pushConsole(string(ev.Type), strings.Join(parts, " "), now)
}

func (d *debugLog) onException(ev *runtime.EventExceptionThrown, now time.Time) {
	text := "Uncaught exception"
	if ev.ExceptionDetails != nil {
		if ev.ExceptionDetails.Text != "" {
			text = ev.ExceptionDetails.Text
		}
		if ev.ExceptionDetails.Exception != nil {
			desc := remoteText(ev.ExceptionDetails.Exception)
			if desc != "" {
				text += ": " + desc
			}
		}
	}
	d.pushConsole("exception", clip(text, maxExceptionLen), now)
}

func (d *debugLog) netSince(since int64, urlContains string, status, limit int) ([]netEntry, int64, int64, bool) {
	d.mu.Lock()
	defer d.mu.Unlock()
	var out []netEntry
	var cursor int64
	for _, e := range d.net {
		if e.Seq <= since {
			continue
		}
		if urlContains != "" && !strings.Contains(e.URL, urlContains) {
			continue
		}
		if !statusMatches(status, e.Status) {
			continue
		}
		out = append(out, e)
		cursor = e.Seq
		if limit > 0 && len(out) >= limit {
			break
		}
	}
	if cursor == 0 {
		cursor = d.netSeq
	}
	gap := since > 0 && len(d.net) > 0 && d.net[0].Seq > since+1
	return out, cursor, d.netDropped, gap
}

func (d *debugLog) consoleSince(since int64, level string, limit int) ([]consoleEntry, int64, int64, bool) {
	d.mu.Lock()
	defer d.mu.Unlock()
	var out []consoleEntry
	var cursor int64
	for _, e := range d.console {
		if e.Seq <= since {
			continue
		}
		if level != "" && levelRank(e.Level) < levelRank(level) {
			continue
		}
		if !statusMatches(0, 0) {
			continue
		}
		out = append(out, e)
		cursor = e.Seq
		if limit > 0 && len(out) >= limit {
			break
		}
	}
	if cursor == 0 {
		cursor = d.consoleSeq
	}
	gap := since > 0 && len(d.console) > 0 && d.console[0].Seq > since+1
	return out, cursor, d.consoleDropped, gap
}

// netFailuresSince returns one-line notes for noteworthy entries after
// since: transport failures (failed:true) and HTTP error statuses.
// It does not advance any cursor.
func (d *debugLog) netFailuresSince(since int64) []string {
	d.mu.Lock()
	defer d.mu.Unlock()
	var notes []string
	for _, e := range d.net {
		if e.Seq <= since || (!e.Failed && e.Status < 400) {
			continue
		}
		line := ""
		if e.Failed && e.Error != "" {
			line = fmt.Sprintf("network: failed %s %s (%s)", e.Method, e.URL, e.Error)
		} else if e.Status >= 400 {
			line = fmt.Sprintf("network: HTTP %d %s %s %s", e.Status, e.Method, e.URL, e.StatusText)
		}
		if line != "" {
			notes = append(notes, clip(line, 300))
		}
		if len(notes) >= 5 {
			break
		}
	}
	return notes
}

// consoleErrorsSince returns one-line notes for error/exception entries
// after since, for surfacing after an action.
func (d *debugLog) consoleErrorsSince(since int64) []string {
	d.mu.Lock()
	defer d.mu.Unlock()
	var notes []string
	for _, e := range d.console {
		if e.Seq <= since || levelRank(e.Level) < levelRank("error") {
			continue
		}
		notes = append(notes, clip("page error: "+e.Text, 300))
		if len(notes) >= 5 {
			break
		}
	}
	return notes
}

func (d *debugLog) seqs() (net, console int64) {
	d.mu.Lock()
	defer d.mu.Unlock()
	return d.netSeq, d.consoleSeq
}

// inflightSnapshot lists requests still in flight (started, not
// finished/failed) whose URL contains urlContains when set. WebSocket
// handshakes complete as ordinary requests, so open sockets never
// appear here: idle means no pending HTTP, not no open sockets.
func (d *debugLog) inflightSnapshot(urlContains string) []netEntry {
	d.mu.Lock()
	defer d.mu.Unlock()
	var out []netEntry
	for _, e := range d.inflight {
		if urlContains != "" && !strings.Contains(e.URL, urlContains) {
			continue
		}
		out = append(out, *e)
	}
	return out
}

// responseSince returns the first completed entry after since whose URL
// contains urlContains, if that request is still in the retained window.
func (d *debugLog) responseSince(since int64, urlContains string) (netEntry, bool) {
	d.mu.Lock()
	defer d.mu.Unlock()
	for _, e := range d.net {
		if e.Seq <= since {
			continue
		}
		if urlContains != "" && !strings.Contains(e.URL, urlContains) {
			continue
		}
		return e, true
	}
	return netEntry{}, false
}

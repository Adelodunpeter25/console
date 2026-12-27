// Handoff: a viewer of a session's browser can take control of it. While one
// does, the agent's browser actions wait.
package browser

import (
	"context"
	"errors"
	"time"

	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/input"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/chromedp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

const (
	inputTimeout   = 5 * time.Second
	reconnectGrace = 10 * time.Second
)

// ErrNotInControl rejects input from a viewer that has not taken control.
var ErrNotInControl = errors.New("take control before sending input")

type control struct {
	// holder is the id of the viewer in control; empty means the agent has it.
	holder string
	// used records input the agent has not been told about yet.
	used bool
	// open counts each viewer's live connections.
	open map[string]int
	// changed is closed and replaced whenever holder changes.
	changed chan struct{}
}

func (m *Manager) controlLocked(sessionID string) *control {
	if m.controls == nil {
		m.controls = map[string]*control{}
	}
	c := m.controls[sessionID]
	if c == nil {
		c = &control{open: map[string]int{}, changed: make(chan struct{})}
		m.controls[sessionID] = c
	}
	return c
}

func (c *control) set(holder string) {
	c.holder = holder
	close(c.changed)
	c.changed = make(chan struct{})
}

// TakeControl gives viewer the session's browser. The first one keeps it until
// it releases, so two devices never drive at once.
func (m *Manager) TakeControl(sessionID, viewer string) bool {
	m.mu.Lock()
	defer m.mu.Unlock()
	c := m.controlLocked(sessionID)
	if c.holder == "" {
		c.set(viewer)
	}
	return c.holder == viewer
}

// HandBack gives the browser back to the agent and tells it the user is done.
func (m *Manager) HandBack(sessionID, viewer string) {
	m.mu.Lock()
	c := m.controls[sessionID]
	held := c != nil && c.holder == viewer
	if held {
		c.set("")
	}
	handBack := m.OnHandBack
	m.mu.Unlock()
	if held && handBack != nil {
		handBack(sessionID)
	}
}

// ReleaseControl hands the browser back if viewer holds it; an empty viewer
// releases whoever does.
func (m *Manager) ReleaseControl(sessionID, viewer string) {
	m.mu.Lock()
	defer m.mu.Unlock()
	if c := m.controls[sessionID]; c != nil && c.holder != "" && (viewer == "" || c.holder == viewer) {
		c.set("")
	}
}

// ConnectViewer registers a live connection. Call the returned func when it
// ends: a viewer in control who does not come back soon loses it. The wait is
// for reconnects, such as following a popup to its tab.
func (m *Manager) ConnectViewer(sessionID, viewer string) func() {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.controlLocked(sessionID).open[viewer]++
	return func() {
		m.mu.Lock()
		defer m.mu.Unlock()
		c := m.controls[sessionID]
		if c == nil {
			return
		}
		if c.open[viewer]--; c.open[viewer] > 0 {
			return
		}
		delete(c.open, viewer)
		time.AfterFunc(reconnectGrace, func() {
			m.mu.Lock()
			defer m.mu.Unlock()
			if c := m.controls[sessionID]; c != nil && c.holder == viewer && c.open[viewer] == 0 {
				c.set("")
			}
		})
	}
}

// ControlState is "you", "other" or "none" for viewer, with a channel closed at
// the next change.
func (m *Manager) ControlState(sessionID, viewer string) (string, <-chan struct{}) {
	m.mu.Lock()
	defer m.mu.Unlock()
	c := m.controlLocked(sessionID)
	switch c.holder {
	case "":
		return "none", c.changed
	case viewer:
		return "you", c.changed
	}
	return "other", c.changed
}

// waitForAgentControl blocks while a viewer is in control.
func (m *Manager) waitForAgentControl(ctx context.Context, sessionID string) error {
	for {
		state, changed := m.ControlState(sessionID, "")
		if state == "none" {
			return nil
		}
		select {
		case <-changed:
		case <-ctx.Done():
			return errors.New("the user is in control of the browser and has not handed it back yet")
		}
	}
}

const userUsedNote = "The user took control of the browser and used it, so the page may have changed. Look at it again before acting on anything seen earlier."

// takeUserNote reports, once, that the user used the browser.
func (m *Manager) takeUserNote(sessionID string) []string {
	m.mu.Lock()
	defer m.mu.Unlock()
	c := m.controls[sessionID]
	if c == nil || !c.used {
		return nil
	}
	c.used = false
	return []string{userUsedNote}
}

// Input is one mouse, wheel, key or text event from the viewer in control.
// X and Y are fractions of the picture, so viewers of any size agree.
type Input struct {
	Type      string  `json:"type"`
	Kind      string  `json:"kind"`
	X         float64 `json:"x"`
	Y         float64 `json:"y"`
	DX        float64 `json:"dx"`
	DY        float64 `json:"dy"`
	Button    string  `json:"button"`
	Clicks    int     `json:"clicks"`
	Modifiers int     `json:"modifiers"` // alt 1, ctrl 2, meta 4, shift 8
	Key       string  `json:"key"`
	Code      string  `json:"code"`
	KeyCode   int     `json:"keyCode"`
	Text      string  `json:"text"`
}

// SendInput applies in to the tab the viewer is watching. Nothing about it is
// logged: it may be a password.
func (m *Manager) SendInput(sessionID, tabID, viewer string, in Input) error {
	if state, _ := m.ControlState(sessionID, viewer); state != "you" {
		return ErrNotInControl
	}
	entry, err := m.watchedTab(sessionID, tabID)
	if err != nil {
		return err
	}
	width, height := entry.viewSize()
	x, y := clamp(in.X)*width, clamp(in.Y)*height
	// The idle time restarts from the last input, not from the agent's last
	// action.
	m.markUsed(sessionID)
	ctx, cancel := context.WithTimeout(entry.ctx, inputTimeout)
	defer cancel()
	err = chromedp.Do(ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
		switch in.Type {
		case "mouse":
			return mouseInput(c, t, in, x, y)
		case "wheel":
			_, err := cdp.Call(c, t, input.DispatchMouseEvent, input.DispatchMouseEventParams{
				Type: input.DispatchMouseEventTypeMouseWheel, X: x, Y: y, DeltaX: nonZero(in.DX), DeltaY: nonZero(in.DY),
			})
			return err
		case "key":
			return keyInput(c, t, in)
		case "nav":
			return navigate(c, t, in)
		case "text":
			_, err := cdp.Call(c, t, input.InsertText, input.InsertTextParams{Text: in.Text})
			return err
		}
		return errors.New("unknown input type")
	}))
	// Moving the pointer changes nothing the agent needs to hear about.
	if err == nil && !(in.Type == "mouse" && in.Kind == "move") {
		m.mu.Lock()
		m.controlLocked(sessionID).used = true
		m.mu.Unlock()
	}
	// A click, Enter or a navigation can open a tab or move to another page.
	if err == nil && (in.Type == "nav" || (in.Type == "mouse" && in.Kind == "up") || (in.Type == "key" && in.Key == "Enter" && in.Kind == "up")) {
		go func() {
			defer crashreport.Recover()
			syncCtx, done := context.WithTimeout(context.Background(), inputTimeout)
			defer done()
			time.Sleep(500 * time.Millisecond)
			m.syncTabs(syncCtx, sessionID)
			m.notifyTabsChanged(sessionID)
		}()
	}
	return err
}

// navigate is the viewer's back, forward, reload and address bar. Kind says
// which; Text is the address for "go".
func navigate(c context.Context, t *chromedp.Target, in Input) error {
	switch in.Kind {
	case "reload":
		_, err := cdp.Call(c, t, page.Reload, page.ReloadParams{})
		return err
	case "back", "forward":
		history, err := cdp.Call(c, t, page.GetNavigationHistory, cdp.Empty{})
		if err != nil {
			return err
		}
		next := int(history.CurrentIndex) + 1
		if in.Kind == "back" {
			next = int(history.CurrentIndex) - 1
		}
		if next < 0 || next >= len(history.Entries) {
			return errors.New("there is no page to go to")
		}
		_, err = cdp.Call(c, t, page.NavigateToHistoryEntry, page.NavigateToHistoryEntryParams{EntryID: history.Entries[next].ID})
		return err
	case "go":
		address, err := navigableURL(in.Text)
		if err != nil {
			return err
		}
		res, err := cdp.Call(c, t, page.Navigate, page.NavigateParams{URL: address})
		if err == nil && res.ErrorText != "" {
			err = errors.New(res.ErrorText)
		}
		return err
	}
	return errors.New("unknown navigation")
}

func clamp(v float64) float64 { return min(max(v, 0), 1) }

// Chrome requires both wheel deltas, and the encoder drops an exact zero.
func nonZero(v float64) float64 {
	if v == 0 {
		return 0.001
	}
	return v
}

func mouseInput(c context.Context, t *chromedp.Target, in Input, x, y float64) error {
	params := input.DispatchMouseEventParams{X: x, Y: y, Modifiers: int64(in.Modifiers)}
	button := input.MouseButton(in.Button)
	if button == "" {
		button = input.MouseButtonLeft
	}
	switch in.Kind {
	case "move":
		params.Type = input.DispatchMouseEventTypeMouseMoved
		// Buttons held during a move make it a drag.
		if in.Button != "" {
			params.Button, params.Buttons = button, 1
		}
	case "down":
		params.Type, params.Button, params.ClickCount = input.DispatchMouseEventTypeMousePressed, button, int64(max(in.Clicks, 1))
	case "up":
		params.Type, params.Button, params.ClickCount = input.DispatchMouseEventTypeMouseReleased, button, int64(max(in.Clicks, 1))
	default:
		return errors.New("unknown mouse event")
	}
	_, err := cdp.Call(c, t, input.DispatchMouseEvent, params)
	return err
}

func keyInput(c context.Context, t *chromedp.Target, in Input) error {
	params := input.DispatchKeyEventParams{
		Key: in.Key, Code: in.Code, Modifiers: int64(in.Modifiers),
		WindowsVirtualKeyCode: int64(in.KeyCode), NativeVirtualKeyCode: int64(in.KeyCode),
	}
	text := in.Text
	// Enter submits a form only when it carries its character.
	if in.Key == "Enter" && text == "" {
		text = "\r"
	}
	switch {
	case in.Kind == "up":
		params.Type = input.DispatchKeyEventTypeKeyUp
	case in.Kind != "down":
		return errors.New("unknown key event")
	case text == "" || in.Modifiers&(2|4) != 0:
		params.Type = input.DispatchKeyEventTypeRawKeyDown
	default:
		params.Type, params.Text = input.DispatchKeyEventTypeKeyDown, text
	}
	_, err := cdp.Call(c, t, input.DispatchKeyEvent, params)
	return err
}

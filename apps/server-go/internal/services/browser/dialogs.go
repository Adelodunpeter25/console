package browser

import (
	"context"
	"fmt"
	"time"

	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/chromedp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

// answerDialogs answers the tab's JavaScript dialogs as they open. An open
// dialog blocks the page, so every later action would hang on it. Alerts have
// one answer and beforeunload must not trap navigation; confirm and prompt
// are dismissed because agreeing could commit the user to something.
func (e *tabEntry) answerDialogs() error {
	return chromedp.Listen(e.ctx, func(ev any) {
		dialog, ok := ev.(*page.EventJavascriptDialogOpening)
		if !ok {
			return
		}
		accept := dialog.Type == page.DialogTypeAlert || dialog.Type == page.DialogTypeBeforeunload
		answer := "dismissed"
		if accept {
			answer = "accepted"
		}
		e.dialogMu.Lock()
		e.dialogNotes = append(e.dialogNotes, fmt.Sprintf("Dialog (%s) opened by the page: %q. It was %s automatically.", dialog.Type, dialog.Message, answer))
		e.dialogMu.Unlock()
		// Listen forbids running commands inside the callback.
		go func() {
			defer crashreport.Recover()
			ctx, cancel := context.WithTimeout(e.ctx, 5*time.Second)
			defer cancel()
			// agent-browser may answer an alert first; that error is harmless.
			_ = chromedp.Do(ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
				_, err := cdp.Call(c, t, page.HandleJavaScriptDialog, page.HandleJavaScriptDialogParams{Accept: accept})
				return err
			}))
		}()
	})
}

// takeDialogNotes drains the dialogs answered in a session since last asked.
func (m *Manager) takeDialogNotes(sessionID string) []string {
	m.mu.Lock()
	var entries []*tabEntry
	if st := m.sessions[sessionID]; st != nil {
		for _, id := range st.order {
			if e, ok := st.tabs[id]; ok {
				entries = append(entries, e)
			}
		}
	}
	m.mu.Unlock()
	var notes []string
	for _, e := range entries {
		e.dialogMu.Lock()
		notes = append(notes, e.dialogNotes...)
		e.dialogNotes = nil
		e.dialogMu.Unlock()
	}
	return notes
}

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

// dialogGrace is how long an action that accepts a dialog waits for it, since
// a page may only ask after a short delay.
const dialogGrace = time.Second

// answerDialog answers a JavaScript dialog as it opens. An open dialog blocks
// the page, so every later action would hang on it. Alerts have one answer and
// beforeunload must not trap navigation; confirm and prompt are dismissed
// unless the running action asked to accept one, because agreeing could commit
// the user to something.
func (e *tabEntry) answerDialog(dialog *page.EventJavascriptDialogOpening) {
	accept := dialog.Type == page.DialogTypeAlert || dialog.Type == page.DialogTypeBeforeunload
	answer := "dismissed automatically"
	e.dialogMu.Lock()
	switch {
	case accept:
		answer = "accepted automatically"
	case e.acceptNext:
		accept, e.acceptNext = true, false
		answer = "accepted as requested"
	}
	e.dialogNotes = append(e.dialogNotes, fmt.Sprintf("Dialog (%s) opened by the page: %q. It was %s.", dialog.Type, dialog.Message, answer))
	e.dialogMu.Unlock()
	params := page.HandleJavaScriptDialogParams{Accept: accept}
	if accept {
		params.PromptText = dialog.DefaultPrompt
	}
	// The event listener must not run commands itself.
	go func() {
		defer crashreport.Recover()
		ctx, cancel := context.WithTimeout(e.ctx, 5*time.Second)
		defer cancel()
		// agent-browser may answer an alert first; that error is harmless.
		_ = chromedp.Do(ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
			_, err := cdp.Call(c, t, page.HandleJavaScriptDialog, params)
			return err
		}))
	}()
}

// acceptNextDialog makes the next confirm or prompt be accepted. The returned
// func ends that: it waits briefly for a dialog still to come, and notes when
// none did, so the permission never leaks into a later action.
func (e *tabEntry) acceptNextDialog() func(ctx context.Context) {
	e.dialogMu.Lock()
	e.acceptNext = true
	e.dialogMu.Unlock()
	return func(ctx context.Context) {
		deadline := time.Now().Add(dialogGrace)
		for {
			e.dialogMu.Lock()
			waiting := e.acceptNext
			if waiting && (time.Now().After(deadline) || ctx.Err() != nil) {
				e.acceptNext = false
				e.dialogNotes = append(e.dialogNotes, "No confirm or prompt dialog appeared, so there was nothing to accept.")
				waiting = false
			}
			e.dialogMu.Unlock()
			if !waiting {
				return
			}
			time.Sleep(50 * time.Millisecond)
		}
	}
}

// takeNotes drains what a session's tabs reported since last asked.
func (m *Manager) takeNotes(sessionID string) []string {
	m.mu.Lock()
	var notes []string
	var entries []*tabEntry
	if st := m.sessions[sessionID]; st != nil {
		notes, st.notes = st.notes, nil
		for _, id := range st.order {
			if e, ok := st.tabs[id]; ok {
				entries = append(entries, e)
			}
		}
	}
	m.mu.Unlock()
	for _, e := range entries {
		e.dialogMu.Lock()
		notes = append(notes, e.dialogNotes...)
		e.dialogNotes = nil
		e.dialogMu.Unlock()
	}
	return notes
}

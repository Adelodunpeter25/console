package routes

import (
	"context"
	"errors"
	"strings"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/browser"
)

const (
	// inputTurn is how long one input holds up the next. It is ample for the
	// browser to have been given the first, which keeps them in order, while a
	// busy page may take seconds to answer.
	inputTurn = 20 * time.Millisecond
	// maxInputsWaiting bounds the inputs a page has not answered yet.
	maxInputsWaiting = 64
)

// browserInput applies one viewer's messages in the order they came.
type browserInput struct {
	mgr                      *browser.Manager
	sessionID, tabID, viewer string
	ctx                      context.Context
	// replies go out on the viewer's socket, which only one goroutine writes.
	replies chan<- any
	slots   chan struct{}
	// moving is open while the last pointer move or scroll is unanswered.
	// Those that come meanwhile are merged into next.
	moving <-chan struct{}
	next   *browser.Input
}

func viewerError(err error) map[string]any {
	return map[string]any{"type": "error", "message": err.Error()}
}

func (b *browserInput) reply(msg any) {
	select {
	case b.replies <- msg:
	case <-b.ctx.Done():
	}
}

// run ends when inbox closes. What the viewer said about control still counts
// after its connection is gone; input does not.
func (b *browserInput) run(inbox <-chan browser.Input) {
	for {
		select {
		case <-b.moving:
			b.moving = nil
			b.flush()
		case in, ok := <-inbox:
			if !ok {
				return
			}
			b.take(in)
		}
	}
}

func (b *browserInput) take(in browser.Input) {
	if in.Type == "wheel" || (in.Type == "mouse" && in.Kind == "move") {
		if b.next != nil && mergeable(*b.next, in) {
			in = mergeInput(*b.next, in)
		} else {
			b.flush()
		}
		b.next = &in
		if b.moving == nil {
			b.flush()
		}
		return
	}
	b.flush()
	switch in.Type {
	case "take":
		if !b.mgr.TakeControl(b.sessionID, b.viewer) {
			b.reply(viewerError(errors.New("another device is in control")))
		}
	case "release":
		b.mgr.ReleaseControl(b.sessionID, b.viewer)
	case "handback":
		b.mgr.HandBack(b.sessionID, b.viewer)
	case "hold":
		b.mgr.HoldControl(b.sessionID, b.viewer)
	case "nav":
		// A site can take long to answer; the page stays usable meanwhile.
		go b.send(in, make(chan struct{}))
	default:
		answered := b.start(in)
		if isCopy(in) {
			// It reads the selection first, so its key goes out late.
			<-answered
		}
	}
}

// flush sends the merged move or scroll, if there is one.
func (b *browserInput) flush() {
	if b.next == nil {
		return
	}
	in := *b.next
	b.next = nil
	b.moving = b.start(in)
}

// start sends in and waits its turn. The returned channel closes when the page
// has answered.
func (b *browserInput) start(in browser.Input) <-chan struct{} {
	answered := make(chan struct{})
	select {
	case b.slots <- struct{}{}:
	case <-b.ctx.Done():
		close(answered)
		return answered
	}
	go func() {
		defer func() { <-b.slots }()
		b.send(in, answered)
	}()
	turn := time.NewTimer(inputTurn)
	defer turn.Stop()
	select {
	case <-answered:
	case <-turn.C:
	}
	return answered
}

func (b *browserInput) send(in browser.Input, answered chan struct{}) {
	defer crashreport.Recover()
	defer close(answered)
	if b.ctx.Err() != nil {
		return
	}
	copied := ""
	if isCopy(in) {
		// Before the key, since cutting takes the selection away.
		copied, _ = b.mgr.SelectedText(b.sessionID, b.tabID, b.viewer)
	}
	if err := b.mgr.SendInput(b.sessionID, b.tabID, b.viewer, in); err != nil {
		// Input may follow a take that was refused, which the viewer heard of.
		if !errors.Is(err, browser.ErrNotInControl) {
			b.reply(viewerError(err))
		}
		return
	}
	if copied != "" {
		b.reply(map[string]any{"type": "clipboard", "text": copied})
	}
	if in.Tap {
		if editable, err := b.mgr.EditableFocused(b.sessionID, b.tabID, b.viewer); err == nil {
			b.reply(map[string]any{"type": "focus", "editable": editable})
		}
	}
}

func isCopy(in browser.Input) bool {
	key := strings.ToLower(in.Key)
	return in.Type == "key" && in.Kind == "down" && in.Modifiers&(2|4) != 0 && (key == "c" || key == "x")
}

// mergeable reports whether next can replace or join in: a newer pointer
// position makes an older one pointless, and scrolls add up.
func mergeable(in, next browser.Input) bool {
	return in.Type == next.Type && ((in.Type == "mouse" && in.Kind == "move" && next.Kind == "move" && in.Button == next.Button) || in.Type == "wheel")
}

func mergeInput(in, next browser.Input) browser.Input {
	if in.Type == "wheel" {
		next.DX += in.DX
		next.DY += in.DY
	}
	return next
}

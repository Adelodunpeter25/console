package browser

import (
	"context"
	"errors"
	"fmt"
	"strings"
	"time"

	"github.com/MoeForge/moego/json"
	"github.com/chromedp/cdproto/cdp"
	"github.com/chromedp/cdproto/input"
	"github.com/chromedp/cdproto/page"
	"github.com/chromedp/chromedp"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
)

const dragSteps = 10

type keySpec struct {
	code string
	vk   int64
}

var namedKeys = map[string]keySpec{
	"Enter": {"Enter", 13}, "Tab": {"Tab", 9}, "Escape": {"Escape", 27}, "Backspace": {"Backspace", 8},
	"Delete": {"Delete", 46}, "Space": {"Space", 32}, " ": {"Space", 32},
	"ArrowLeft": {"ArrowLeft", 37}, "ArrowUp": {"ArrowUp", 38}, "ArrowRight": {"ArrowRight", 39}, "ArrowDown": {"ArrowDown", 40},
	"Home": {"Home", 36}, "End": {"End", 35}, "PageUp": {"PageUp", 33}, "PageDown": {"PageDown", 34},
}

var modifierKeys = map[string]struct {
	bit int64
	key keySpec
}{
	"alt": {1, keySpec{"AltLeft", 18}}, "control": {2, keySpec{"ControlLeft", 17}}, "ctrl": {2, keySpec{"ControlLeft", 17}},
	"meta": {4, keySpec{"MetaLeft", 91}}, "cmd": {4, keySpec{"MetaLeft", 91}}, "shift": {8, keySpec{"ShiftLeft", 16}},
}

// Editing commands Chrome runs for a shortcut; a bare key event does not
// trigger them.
var shortcutCommands = map[string]string{"a": "selectAll", "c": "copy", "x": "cut", "v": "paste", "z": "undo", "y": "redo"}

type keyStroke struct {
	mods     []string
	modOrder []string
	bits     int64
	key      string
}

func parseKeyCombo(combo string) (keyStroke, error) {
	var ks keyStroke
	parts := strings.Split(combo, "+")
	if combo == "+" {
		parts = []string{"+"}
	}
	for i, p := range parts {
		if i == len(parts)-1 {
			ks.key = p
			continue
		}
		mod, ok := modifierKeys[strings.ToLower(p)]
		if !ok {
			return ks, fmt.Errorf("unknown modifier %q in %q (use Shift, Control, Alt or Meta)", p, combo)
		}
		ks.bits |= mod.bit
		ks.modOrder = append(ks.modOrder, strings.ToLower(p))
	}
	if ks.key == "" {
		return ks, errors.New("press needs a key such as \"Tab\" or \"Shift+Tab\"")
	}
	return ks, nil
}

func (ks keyStroke) spec() (spec keySpec, text string, err error) {
	if named, ok := namedKeys[ks.key]; ok {
		spec = named
		switch ks.key {
		case "Enter":
			text = "\r"
		case "Space", " ":
			text = " "
		}
		return spec, text, nil
	}
	r := []rune(ks.key)
	if len(r) != 1 {
		return spec, "", fmt.Errorf("unknown key %q", ks.key)
	}
	c := string(r)
	lower := strings.ToLower(c)
	switch {
	case lower >= "a" && lower <= "z":
		spec = keySpec{"Key" + strings.ToUpper(c), int64(strings.ToUpper(c)[0])}
	case c >= "0" && c <= "9":
		spec = keySpec{"Digit" + c, int64(c[0])}
	default:
		spec = keySpec{"", 0}
	}
	text = c
	if ks.bits&8 != 0 && lower != c || ks.bits&8 != 0 && lower >= "a" && lower <= "z" {
		text = strings.ToUpper(c)
	}
	return spec, text, nil
}

func pressKeys(c context.Context, t *chromedp.Target, ks keyStroke) error {
	spec, text, err := ks.spec()
	if err != nil {
		return err
	}
	send := func(p input.DispatchKeyEventParams) error {
		_, err := cdp.Call(c, t, input.DispatchKeyEvent, p)
		return err
	}
	var held int64
	for _, name := range ks.modOrder {
		mod := modifierKeys[name]
		held |= mod.bit
		if err := send(input.DispatchKeyEventParams{Type: input.DispatchKeyEventTypeRawKeyDown, Key: modName(name), Code: mod.key.code, Modifiers: held, WindowsVirtualKeyCode: mod.key.vk, NativeVirtualKeyCode: mod.key.vk}); err != nil {
			return err
		}
	}
	down := input.DispatchKeyEventParams{
		Type: input.DispatchKeyEventTypeRawKeyDown, Key: ks.key, Code: spec.code, Modifiers: ks.bits,
		WindowsVirtualKeyCode: spec.vk, NativeVirtualKeyCode: spec.vk,
	}
	if ks.bits&(1|2|4) == 0 && text != "" {
		down.Type, down.Text = input.DispatchKeyEventTypeKeyDown, text
	}
	if ks.bits&(2|4) != 0 {
		if cmd, ok := shortcutCommands[strings.ToLower(ks.key)]; ok {
			if cmd == "undo" && ks.bits&8 != 0 {
				cmd = "redo"
			}
			down.Commands = []string{cmd}
		}
	}
	if err := send(down); err != nil {
		return err
	}
	up := down
	up.Type, up.Text, up.Commands = input.DispatchKeyEventTypeKeyUp, "", nil
	if err := send(up); err != nil {
		return err
	}
	for i := len(ks.modOrder) - 1; i >= 0; i-- {
		mod := modifierKeys[ks.modOrder[i]]
		held &^= mod.bit
		if err := send(input.DispatchKeyEventParams{Type: input.DispatchKeyEventTypeKeyUp, Key: modName(ks.modOrder[i]), Code: mod.key.code, Modifiers: held, WindowsVirtualKeyCode: mod.key.vk, NativeVirtualKeyCode: mod.key.vk}); err != nil {
			return err
		}
	}
	return nil
}

func modName(n string) string {
	switch n {
	case "ctrl", "control":
		return "Control"
	case "cmd", "meta":
		return "Meta"
	case "alt":
		return "Alt"
	}
	return "Shift"
}

type resolvedPoint struct {
	Label string  `json:"label"`
	X     float64 `json:"x"`
	Y     float64 `json:"y"`
}

// endpoint is the viewport point of a ref/selector target (scrolled into
// view by the driver) or the given pixel coordinates.
func (m *Manager) endpoint(ctx context.Context, entry *tabEntry, ref, selector string, x, y *float64) (resolvedPoint, error) {
	if x != nil && y != nil {
		return resolvedPoint{Label: fmt.Sprintf("(%.0f, %.0f)", *x, *y), X: *x, Y: *y}, nil
	}
	if strings.TrimSpace(ref) == "" && strings.TrimSpace(selector) == "" {
		return resolvedPoint{}, errors.New("needs a ref, a selector or x/y coordinates")
	}
	out, err := m.callDriver(ctx, entry, map[string]any{"op": "hover", "ref": strings.TrimSpace(ref), "selector": strings.TrimSpace(selector), "point": true})
	if err != nil {
		return resolvedPoint{}, fmt.Errorf("%v%s", err, mayHaveActed)
	}
	if !out.OK {
		return resolvedPoint{}, errors.New(out.Error)
	}
	var pt resolvedPoint
	if err := json.Unmarshal([]byte(out.Value), &pt); err != nil {
		return resolvedPoint{}, fmt.Errorf("could not read the element position: %v", err)
	}
	return pt, nil
}

func (m *Manager) pointerResult(entry *tabEntry, msg string) tools.BrowserActionResult {
	u, t := m.refreshTabMeta(entry)
	return tools.BrowserActionResult{Result: formatTabHeader(entry.id, t, u) + "\n\n" + msg + "\n(Take a new snapshot if the page changed.)"}
}

func (m *Manager) handleRightClick(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	entry, err := m.pickTab(sessionID, req.TabID)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	pt, err := m.endpoint(ctx, entry, req.Ref, req.Selector, req.X, req.Y)
	if err != nil {
		return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] rightClick %v", entry.id, err)}, nil
	}
	err = chromedp.Do(entry.ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
		for _, kind := range []string{"move", "down", "up"} {
			if err := mouseInput(c, t, Input{Kind: kind, Button: "right", Clicks: 1}, pt.X, pt.Y); err != nil {
				return err
			}
		}
		return nil
	}))
	if err != nil {
		return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] right-click failed: %v", entry.id, err)}, nil
	}
	return m.pointerResult(entry, "Right-clicked "+pt.Label+"."), nil
}

func (m *Manager) handleDrag(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	entry, err := m.pickTab(sessionID, req.TabID)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	to, err := m.endpoint(ctx, entry, req.ToRef, req.ToSelector, req.ToX, req.ToY)
	if err != nil {
		return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] drag destination %v", entry.id, err)}, nil
	}
	// The source resolves last: the page ends up scrolled to it, which is
	// where the press happens.
	from, err := m.endpoint(ctx, entry, req.Ref, req.Selector, req.X, req.Y)
	if err != nil {
		return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] drag source %v", entry.id, err)}, nil
	}
	err = chromedp.Do(entry.ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
		if err := mouseInput(c, t, Input{Kind: "move"}, from.X, from.Y); err != nil {
			return err
		}
		if err := mouseInput(c, t, Input{Kind: "down", Button: "left", Clicks: 1}, from.X, from.Y); err != nil {
			return err
		}
		for i := 1; i <= dragSteps; i++ {
			f := float64(i) / dragSteps
			x, y := from.X+(to.X-from.X)*f, from.Y+(to.Y-from.Y)*f
			if err := mouseInput(c, t, Input{Kind: "move", Button: "left"}, x, y); err != nil {
				return err
			}
			time.Sleep(10 * time.Millisecond)
		}
		return mouseInput(c, t, Input{Kind: "up", Button: "left", Clicks: 1}, to.X, to.Y)
	}))
	if err != nil {
		return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] drag failed: %v", entry.id, err)}, nil
	}
	return m.pointerResult(entry, fmt.Sprintf("Dragged from %s to %s.", from.Label, to.Label)), nil
}

func (m *Manager) handlePress(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	entry, err := m.pickTab(sessionID, req.TabID)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	ks, err := parseKeyCombo(strings.TrimSpace(req.Key))
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	if _, _, err := ks.spec(); err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	err = chromedp.Do(entry.ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error { return pressKeys(c, t, ks) }))
	if err != nil {
		return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] press failed: %v", entry.id, err)}, nil
	}
	return m.pointerResult(entry, "Pressed "+req.Key+"."), nil
}

// handlePaste fires a paste event carrying text at the focused element, as
// a real paste would. If the page does not cancel it the text is inserted.
func (m *Manager) handlePaste(ctx context.Context, sessionID string, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	entry, err := m.pickTab(sessionID, req.TabID)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	lit, err := json.Marshal(req.Text)
	if err != nil {
		return tools.BrowserActionResult{Error: err.Error()}, nil
	}
	script := "(() => { const el = document.activeElement || document.body; const dt = new DataTransfer(); dt.setData('text/plain', " + string(lit) + "); const ev = new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true, composed: true }); el.dispatchEvent(ev); return ev.defaultPrevented; })()"
	prevented := false
	err = runWithTimeout(ctx, func() error {
		var err error
		prevented, err = chromedp.Run(entry.ctx, chromedp.Evaluate[bool](script))
		if err == nil && !prevented {
			err = chromedp.Do(entry.ctx, chromedp.Func(func(c context.Context, t *chromedp.Target) error {
				_, err := cdp.Call(c, t, input.InsertText, input.InsertTextParams{Text: req.Text})
				return err
			}))
		}
		return err
	})
	if err != nil {
		return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] paste failed: %v", entry.id, err)}, nil
	}
	if prevented {
		return m.pointerResult(entry, "Pasted; the page handled the paste itself."), nil
	}
	return m.pointerResult(entry, "Pasted into the focused element."), nil
}

func clipScreenshot(c context.Context, t *chromedp.Target, clip *tools.BrowserClip) ([]byte, error) {
	res, err := cdp.Call(c, t, page.CaptureScreenshot, page.CaptureScreenshotParams{
		Clip: &page.Viewport{X: clip.X, Y: clip.Y, Width: clip.Width, Height: clip.Height, Scale: 1},
	})
	if err != nil {
		return nil, err
	}
	return res.Data, nil
}

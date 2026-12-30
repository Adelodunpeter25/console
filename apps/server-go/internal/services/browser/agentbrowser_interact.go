package browser

// Agent Browser pointer, keyboard, and form actions: hover, right-click,
// drag, press, paste, select/check/uncheck, and file upload.

import (
	"context"
	"fmt"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/MoeForge/moego/json"
	"strconv"
	"strings"
)

func (m *Manager) abHover(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	args := abFindArgs("hover", req.Selector)
	if args == nil {
		if req.Ref == "" && req.Selector == "" {
			return tools.BrowserActionResult{Error: "[tab " + e.id + "] hover needs a ref from a snapshot or a selector"}, nil
		}
		args = []string{"hover", abTarget(req.Ref, req.Selector)}
	}
	out, err := m.abAct(ctx, e, args)
	if err != nil {
		return abFailResult(e, err), nil
	}
	return m.abActionResult(e, out), nil
}

func (m *Manager) abRightClick(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return abFailResult(e, err), nil
	}
	px := func(v float64) string { return strconv.Itoa(int(v + 0.5)) }
	cx, cy, err := m.pointOf(ctx, e, req.Ref, req.Selector, req.X, req.Y)
	if err != nil {
		return abFailResult(e, err), nil
	}
	for _, a := range [][]string{{"mouse", "move", px(cx), px(cy)}, {"mouse", "down", "right"}, {"mouse", "up", "right"}} {
		if _, err := m.abDo(ctx, e, a...); err != nil {
			return abFailResult(e, err), nil
		}
	}
	return m.abActionResult(e, fmt.Sprintf("Right-clicked (%s, %s).", px(cx), px(cy))), nil
}

func (m *Manager) abDrag(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if err := m.abEnsureBound(ctx, e); err != nil {
		return abFailResult(e, err), nil
	}
	fx, fy, err := m.pointOf(ctx, e, req.Ref, req.Selector, req.X, req.Y)
	if err != nil {
		return abFailResult(e, err), nil
	}
	tx, ty, err := m.pointOf(ctx, e, req.ToRef, req.ToSelector, req.ToX, req.ToY)
	if err != nil {
		return abFailResult(e, err), nil
	}
	return m.abDragPixels(ctx, e, fx, fy, tx, ty)
}

func (m *Manager) abDragPixels(ctx context.Context, e *tabEntry, fx, fy, tx, ty float64) (tools.BrowserActionResult, error) {
	px := func(v float64) string { return strconv.Itoa(int(v + 0.5)) }
	seq := [][]string{{"mouse", "move", px(fx), px(fy)}, {"mouse", "down"}}
	for i := 1; i < 10; i++ {
		f := float64(i) / 10
		seq = append(seq, []string{"mouse", "move", px(fx + (tx-fx)*f), px(fy + (ty-fy)*f)})
	}
	seq = append(seq, []string{"mouse", "move", px(tx), px(ty)}, []string{"mouse", "up"})
	for _, a := range seq {
		if _, err := m.abDo(ctx, e, a...); err != nil {
			return abFailResult(e, err), nil
		}
	}
	return m.abActionResult(e, fmt.Sprintf("Dragged from (%s, %s) to (%s, %s).", px(fx), px(fy), px(tx), px(ty))), nil
}

func (m *Manager) abPress(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	key := strings.TrimSpace(req.Key)
	if key == "" {
		return tools.BrowserActionResult{Error: "[tab " + e.id + "] press needs a key"}, nil
	}
	out, err := m.abAct(ctx, e, []string{"press", key})
	if err != nil {
		return abFailResult(e, err), nil
	}
	return m.abActionResult(e, out), nil
}

// abPaste dispatches a real paste event so page handlers run, then native
// inserttext when the page did not handle it. (clipboard writeText is
// unavailable on insecure contexts; the event path is the reliable one.)

func (m *Manager) abPaste(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	lit, _ := json.Marshal(req.Text)
	script := "(() => { const el = document.activeElement || document.body; const dt = new DataTransfer(); dt.setData('text/plain', " + string(lit) + "); const ev = new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true, composed: true }); el.dispatchEvent(ev); return ev.defaultPrevented ? 'handled' : 'open'; })()"
	res, err := m.abEval(ctx, e, script)
	if err != nil {
		return abFailResult(e, err), nil
	}
	if strings.TrimSpace(res) == "handled" {
		return m.abActionResult(e, "Pasted; the page handled the paste itself."), nil
	}
	if _, err := m.abDo(ctx, e, "keyboard", "inserttext", req.Text); err != nil {
		return abFailResult(e, err), nil
	}
	return m.abActionResult(e, "Pasted into the focused element."), nil
}

// abSelectCheck runs select/check/uncheck. Semantic locators resolve via a
// stamped target because find has no uncheck/select actions.

func (m *Manager) abSelectCheck(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	verb := req.Action
	target := abTarget(req.Ref, req.Selector)
	if req.Ref == "" && (strings.HasPrefix(req.Selector, "text=") || strings.HasPrefix(req.Selector, "role=")) {
		stamped, _, _, found, err := m.stampedTarget(ctx, e, req.Selector)
		defer m.clearStamp(ctx, e)
		if err != nil {
			return abFailResult(e, err), nil
		}
		if !found {
			return tools.BrowserActionResult{Error: fmt.Sprintf("[tab %s] no element matches %s", e.id, req.Selector)}, nil
		}
		target = stamped
	}
	args := []string{verb, target}
	if verb == "select" {
		args = append(args, req.Text)
	}
	out, err := m.abAct(ctx, e, args)
	if err != nil {
		return abFailResult(e, err), nil
	}
	return m.abActionResult(e, out), nil
}

// abWaitFor runs native waits for selector/text/url/networkidle and the
// captured-log waits for stable/response (no native equivalents).

func (m *Manager) abUpload(ctx context.Context, e *tabEntry, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	if len(req.Files) == 0 {
		return tools.BrowserActionResult{Error: "[tab " + e.id + "] upload needs at least one file path"}, nil
	}
	target := abTarget(req.Ref, req.Selector)
	args := append([]string{"upload", target}, req.Files...)
	out, err := m.abDo(ctx, e, args...)
	if err != nil {
		return abFailResult(e, err), nil
	}
	return m.abActionResult(e, out), nil
}

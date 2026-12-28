package browser

import (
	"context"
	_ "embed"
	"fmt"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/MoeForge/moego/json"
	"github.com/chromedp/chromedp"
)

//go:embed driver.js
var driverJS string

const driverShimJS = `
(() => {
  if (window.__consoleDriverCall) return;
  const pending = new Map();
  const prevIpc = window.ipc;
  window.ipc = {
    postMessage: (raw) => {
      try {
        const msg = JSON.parse(raw);
        if (msg && msg.requestId && pending.has(msg.requestId)) {
          const resolve = pending.get(msg.requestId);
          pending.delete(msg.requestId);
          resolve(msg);
          return;
        }
      } catch (_) {}
      if (prevIpc && typeof prevIpc.postMessage === 'function') {
        prevIpc.postMessage(raw);
      }
    }
  };
  let seq = 0;
  window.__consoleDriverCall = (req) => new Promise((resolve) => {
    const id = 'srv-' + (++seq);
    pending.set(id, resolve);
    window.__consoleDriverApi.run(id, req);
  });
})();
`

// typedMarkJS remembers that a page was typed into, so it is kept longer when
// its chat goes unused.
const typedMarkJS = `addEventListener("input", () => { window.__consoleTyped = true; }, true);`

// perfInitJS buffers Web Vitals from the first script, before any page
// code runs, into window.__consolePerf. Without it LCP/CLS/INP are
// lost for the initial load (they cannot be reconstructed later).
// Entries are capped; a page that never loads long enough simply
// leaves the buffers short.
const perfInitJS = `(() => {
  const buf = { lcp: null, cls: [], inp: [], longtasks: [], errors: [] };
  window.__consolePerf = buf;
  const capList = (list, item) => { if (list.length < 50) list.push(item); };
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        buf.lcp = { value: Math.round(e.startTime), size: e.size || 0, element: e.element ? (e.element.tagName || "") : "" };
      }
    }).observe({ type: "largest-contentful-paint", buffered: true });
  } catch (_) { buf.errors.push("lcp unavailable"); }
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        if (!e.hadRecentInput) capList(buf.cls, { value: +e.value.toFixed(4), start: Math.round(e.startTime) });
      }
    }).observe({ type: "layout-shift", buffered: true });
  } catch (_) { buf.errors.push("cls unavailable"); }
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        capList(buf.inp, { value: Math.round(e.duration), start: Math.round(e.startTime), name: e.name || "" });
      }
    }).observe({ type: "event", buffered: true, durationThreshold: 40 });
  } catch (_) { buf.errors.push("inp unavailable"); }
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        capList(buf.longtasks, { duration: Math.round(e.duration), start: Math.round(e.startTime) });
      }
    }).observe({ type: "longtask", buffered: true });
  } catch (_) { buf.errors.push("longtask unavailable"); }
})();`

var driverInitScript = stealthInitScript + ";\n" + perfInitJS + "\n" + typedMarkJS + "\n" + driverJS + ";\n" + driverShimJS

// stealthInitScript hides the one automation marker most bot checks read.
// It runs in the page world before any page script, so navigator.webdriver
// reads false from the first line of the document onwards.
const stealthInitScript = `Object.defineProperty(Navigator.prototype, "webdriver", { get: () => false, configurable: true });`

const defaultActionTimeout = 30 * time.Second

type driverOutcome struct {
	Type      string `json:"type"`
	RequestID string `json:"requestId"`
	OK        bool   `json:"ok"`
	Value     string `json:"value"`
	Error     string `json:"error"`
	URL       string `json:"url"`
	Title     string `json:"title"`
}

func runWithTimeout(ctx context.Context, fn func() error) error {
	if ctx == nil {
		ctx = context.Background()
	}
	ctx, cancel := context.WithTimeout(ctx, defaultActionTimeout)
	defer cancel()
	done := make(chan error, 1)
	go func() {
		defer crashreport.Recover()
		done <- fn()
	}()
	select {
	case err := <-done:
		return err
	case <-ctx.Done():
		return ctx.Err()
	}
}

func (m *Manager) ensureDriver(ctx context.Context, e *tabEntry) error {
	return runWithTimeout(ctx, func() error {
		installed, err := chromedp.Run(e.ctx, chromedp.Evaluate[bool]("Boolean(window.__consoleDriverCall)"))
		if err != nil {
			return err
		}
		if installed {
			return nil
		}
		_, err = chromedp.Run(e.ctx, chromedp.Evaluate[chromedp.Void](driverInitScript))
		return err
	})
}

func (m *Manager) callDriver(ctx context.Context, e *tabEntry, req map[string]any) (driverOutcome, error) {
	if err := m.ensureDriver(ctx, e); err != nil {
		return driverOutcome{}, err
	}
	payload, err := json.Marshal(req)
	if err != nil {
		return driverOutcome{}, err
	}
	expr := fmt.Sprintf("window.__consoleDriverCall(%s)", string(payload))
	var out driverOutcome
	err = runWithTimeout(ctx, func() error {
		var err error
		out, err = chromedp.Run(e.ctx, chromedp.Evaluate[driverOutcome](expr, chromedp.EvalAwaitPromise))
		return err
	})
	if err != nil {
		return driverOutcome{}, err
	}
	m.mu.Lock()
	if out.URL != "" {
		e.url = out.URL
	}
	if out.Title != "" {
		e.title = out.Title
	}
	m.mu.Unlock()
	return out, nil
}

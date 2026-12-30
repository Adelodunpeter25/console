package browser

import (
	"context"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

// The pre-load init script (stealth + vitals buffer + typed mark) is
// registered per document in tabs.go; page actions themselves run
// through Agent Browser. There is no in-page driver anymore.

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

var pageInitScript = stealthInitScript + ";\n" + perfInitJS + "\n" + typedMarkJS

// stealthInitScript hides the one automation marker most bot checks read.
// It runs in the page world before any page script, so navigator.webdriver
// reads false from the first line of the document onwards.
const stealthInitScript = `Object.defineProperty(Navigator.prototype, "webdriver", { get: () => false, configurable: true });`

const defaultActionTimeout = 30 * time.Second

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

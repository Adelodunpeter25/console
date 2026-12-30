// The browser-use JavaScript runtime: one persistent interpreter per chat
// session with a preinstalled `browser` object.
//
// The shape is the console kernel's: plain results (a call returns its data
// directly), one object argument per method, unknown members named in the
// error, and the API documented once in the /browser-use skill instead of as
// schema on every turn. Methods block on the desktop client answering the
// underlying low-level action.
//
// The desktop stays the source of truth for tabs, URLs and titles; this
// runtime tracks only what the desktop cannot know: which tabs the kernel
// opened (ownership), which one actions target by default (active), the
// per-evaluation action budget, and the trace.
package browseruse

import (
	"context"
	"errors"
	"fmt"
	"github.com/MoeForge/moego/base64"
	"github.com/MoeForge/moego/json"
	"github.com/MoeForge/moego/regexp"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/tools"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/jskernel"
	imageutil "github.com/Adelodunpeter25/console/apps/server-go/internal/utils/image"
)

// Limits for one evaluation.
const (
	// maxActionsPerEval bounds host round-trips per browser call,
	// counting the identity lookups alongside the visible actions.
	maxActionsPerEval = 100
	// maxTraceEntries caps the returned trace; the newest entries win.
	maxTraceEntries = 100
	// Default and maximum wait_for budget, matching the low-level tool.
	defaultWaitTimeoutMs = 10000
	maxWaitTimeoutMs     = 60000
	// maxHandles caps the live locator handles browser.find may keep. A
	// handle nobody uses again is dropped only by reset, so the cap keeps
	// the map bounded.
	maxHandles = 32
	// Pagination caps: how many pages one browser.paginate call may fetch,
	// how many items and bytes it may accumulate.
	maxPaginatePages = 20
	maxPaginateItems = 500
	// maxPaginateBytes bounds the accumulated item payload.
	maxPaginateBytes = 200000
	// Default and hard-cap page budget for browser.paginate.
	defaultPaginatePages = 5
	// Per-page extract budget inside paginate, and how long the driver may
	// wait for a clicked "next" to change the page.
	paginatePerPageLimit = 200
	paginateWaitMs       = 8000
	// minScreenshotEdge is the smallest side a screenshot may have before it
	// is flagged: a correct capture is never this small, so a tiny result
	// almost always means a hidden or template target was captured.
	minScreenshotEdge = 50
)

// errOwnedTabCap is thrown when browser.open would exceed the tab cap.
const errOwnedTabCap = "this kernel already owns 5 tabs; close one with browser.close({tabId}) or clear them all with the reset tool before opening another"

// traceEntry records one host action for the result.
type traceEntry struct {
	Action string `json:"action"`
	Target string `json:"target,omitempty"`
	Status string `json:"status"`
	Ms     int64  `json:"ms"`
}

// tabRow is one tab as the desktop's tabs_json action reports it.
type tabRow struct {
	ID     string `json:"id"`
	URL    string `json:"url"`
	Title  string `json:"title"`
	Active bool   `json:"active"`
	// Opener is the tab whose page opened this one.
	Opener string `json:"opener"`
	Status int    `json:"status"`
}

// JSRuntime is one session's kernel. Exported so tests can drive it without a
// chat session; the agent path goes through Manager and the tools.
type JSRuntime struct {
	kernel  *jskernel.Runtime
	manager *Manager
	session string
	handler tools.BrowserHandler

	// Guarded by mu: reset runs on the tool's goroutine while the rest is
	// touched from the evaluation goroutine inside method calls.
	mu      sync.Mutex
	trace   []traceEntry
	actions int
	active  string
	// handles are re-resolvable locator handles from browser.find. A handle
	// stores the locator plus the tab identity it was found on; using it
	// re-runs the find, so it survives re-renders but not navigation.
	handles    map[string]handleRec
	nextHandle int
	// notes collects what the actions of this evaluation reported unasked.
	notes []string
	// popups are the page-opened tabs already reported; newTabs those the
	// current action has not returned yet.
	popups  map[string]bool
	newTabs []string
	// traceOptIn records the caller's {trace:true} request for this evaluation.
	traceOptIn bool
}

// handleRec is one browser.find result: the encoded locator Agent
// Browser re-resolves, the tab it was found on, and that tab's URL at find time — the
// generation check. A navigation changes the URL, which makes every handle
// stale on purpose: silent remapping can act on the wrong element.
type handleRec struct {
	selector string
	tabID    string
	url      string
	target   string
}

// NewJSRuntime builds a runtime with the `browser` object installed.
func NewJSRuntime(manager *Manager, sessionID string, handler tools.BrowserHandler) (*JSRuntime, error) {
	r := &JSRuntime{manager: manager, session: sessionID, handler: handler}
	kernel, err := jskernel.New(jskernel.Options{
		Root:             "browser",
		PlainResults:     true,
		InterruptMessage: "execution stopped; a browser action in flight may already have taken effect. Inspect fresh state before retrying.",
	}, r.methods())
	if err != nil {
		return nil, err
	}
	r.kernel = kernel
	return r, nil
}

// browserArgSpec documents one argument a browser method accepts. It is
// the single source for validation, help and describe.
type browserArgSpec struct {
	typeName string
	doc      string
}

// browserMethodDef is one browser.* method: what the model sees and the
// handler that serves it. The catalog drives kernel registration, argument
// validation, help and describe, so those cannot drift apart.
type browserMethodDef struct {
	name        string
	description string
	args        map[string]browserArgSpec
	handler     func(*JSRuntime, context.Context, map[string]any) (any, error)
	// sample is the example's argument object, for methods whose required
	// arguments alone do not make a valid call.
	sample string
}

func arg(typeName, doc string) browserArgSpec {
	return browserArgSpec{typeName: typeName, doc: doc}
}

// argNames lists accepted arguments with required ones first. The special
// trace key is universal and is never listed in a method's contract.
func (d browserMethodDef) argNames() []string {
	names := make([]string, 0, len(d.args))
	for name := range d.args {
		names = append(names, name)
	}
	sort.Slice(names, func(i, j int) bool {
		ri := strings.HasSuffix(d.args[names[i]].doc, "|required")
		rj := strings.HasSuffix(d.args[names[j]].doc, "|required")
		if ri != rj {
			return ri
		}
		return names[i] < names[j]
	})
	return names
}

func (d browserMethodDef) argSummary() string {
	parts := make([]string, 0, len(d.args))
	for _, name := range d.argNames() {
		doc := d.args[name].doc
		if strings.HasSuffix(doc, "|required") {
			parts = append(parts, name+"*")
		} else {
			parts = append(parts, name+"?")
		}
	}
	return strings.Join(parts, ", ")
}

func (d browserMethodDef) requiredArgs() []string {
	var out []string
	for _, name := range d.argNames() {
		if strings.HasSuffix(d.args[name].doc, "|required") {
			out = append(out, name)
		}
	}
	return out
}

func (d browserMethodDef) example() string {
	if d.sample != "" {
		return "browser." + d.name + "(" + d.sample + ")"
	}
	var b strings.Builder
	b.WriteString("browser.")
	b.WriteString(d.name)
	b.WriteString("({")
	for i, name := range d.requiredArgs() {
		if i > 0 {
			b.WriteString(", ")
		}
		b.WriteString(name)
		b.WriteString(": ")
		switch d.args[name].typeName {
		case "integer":
			b.WriteString("0")
		case "boolean":
			b.WriteString("true")
		case "object":
			b.WriteString("{}")
		case "array":
			b.WriteString("[]")
		default:
			b.WriteString("\"…\"")
		}
	}
	b.WriteString("})")
	return b.String()
}

// browserCatalog is every method the browser object exposes. Descriptions
// say when to use a method; argument docs carry the detail help and describe
// return on demand, so the skill stays short.
//
// A doc ending in "|required" marks a required argument. The marker is
// stripped before the doc reaches the model.
func browserCatalog() []browserMethodDef {
	return []browserMethodDef{
		{
			name: "open", description: "Open a fresh tab, make it the target, and return its id, url, title, HTTP status and whether it redirected. Check status: a 404 page still opens.",
			args:    map[string]browserArgSpec{"url": arg("string", "page URL|required")},
			handler: (*JSRuntime).open,
			sample:  `{url: "https://example.com"}`,
		},
		{
			name: "page", description: "Attach to an existing tab without owning it, or return the active tab when tabId is omitted.",
			args:    map[string]browserArgSpec{"tabId": arg("string", "tab id from browser.tabs or browser.open")},
			handler: (*JSRuntime).page,
		},
		{
			name: "tabs", description: "List visible tabs with ids, urls, titles, active and owned flags.",
			handler: (*JSRuntime).tabs,
		},
		{
			name: "goto", description: "Navigate the active tab, or open a new owned tab when none exists. Returns the HTTP status like open.",
			args: map[string]browserArgSpec{
				"url":   arg("string", "page URL|required"),
				"tabId": arg("string", "target tab id"),
			},
			handler: (*JSRuntime).gotoTab,
			sample:  `{url: "https://example.com"}`,
		},
		{
			name: "snapshot", description: "Read the accessibility tree as compact text with refs like e12 for precise clicks. Scope with {selector}/{depth} to keep it small; {urls: true} adds link hrefs; {delta: true} returns only changes since the last snapshot.",
			args: map[string]browserArgSpec{
				"selector": arg("string", "CSS selector to scope the tree"),
				"urls":     arg("boolean", "include link URLs in the tree (default false)"),
				"depth":    arg("integer", "limit tree depth; omit for unlimited"),
				"delta":    arg("boolean", "return only the delta since the last snapshot (full state first time)"),
				"full":     arg("boolean", "with delta: force the full tree and reset the baseline"),
				"tabId":    arg("string", "target tab id"),
			},
			handler: (*JSRuntime).snapshot,
		},
		{
			name: "content", description: "Read page text, or the text of one CSS selector.",
			args: map[string]browserArgSpec{
				"selector": arg("string", "CSS selector; omit for the whole page"),
				"tabId":    arg("string", "target tab id"),
			},
			handler: (*JSRuntime).content,
		},
		{
			name: "query", description: "Extract up to 30 visible matches for a CSS selector as {count, items} with text and attributes.",
			args: map[string]browserArgSpec{
				"selector": arg("string", "CSS selector|required"),
				"tabId":    arg("string", "target tab id"),
			},
			handler: (*JSRuntime).query,
			sample:  `{selector: ".result"}`,
		},
		{
			name: "click", description: "Click one element. Use a fresh snapshot ref or a handle; a click on a page that may change state needs fresh verification before retrying.",
			args: map[string]browserArgSpec{
				"ref":          arg("string", "ref from the latest browser.snapshot"),
				"selector":     arg("string", "CSS selector, first visible match"),
				"text":         arg("string", "exact visible text, falling back to substring"),
				"acceptDialog": arg("boolean", "answer OK to the one confirm or prompt this click opens; default is Cancel"),
				"role":         arg("string", "ARIA role such as button, link or textbox"),
				"name":         arg("string", "accessible name to go with role"),
				"handle":       arg("string", "handle from browser.find"),
				"tabId":        arg("string", "target tab id"),
			},
			handler: (*JSRuntime).click,
			sample:  `{role: "button", name: "Log in"}`,
		},
		{
			name: "hover", description: "Move the real pointer over one element so CSS :hover styles, menus and tooltips appear; snapshot or screenshot afterwards to see what opened.",
			args: map[string]browserArgSpec{
				"ref":      arg("string", "ref from the latest browser.snapshot"),
				"selector": arg("string", "CSS selector, first visible match"),
				"text":     arg("string", "exact visible text, falling back to substring"),
				"role":     arg("string", "ARIA role such as button, link or textbox"),
				"name":     arg("string", "accessible name to go with role"),
				"handle":   arg("string", "handle from browser.find"),
				"tabId":    arg("string", "target tab id"),
			},
			handler: (*JSRuntime).hover,
			sample:  `{role: "button", name: "Account"}`,
		},
		{
			name: "rightClick", description: "Real right-click on an element or at x/y pixels; opens the page's context menu and fires contextmenu.",
			args: map[string]browserArgSpec{
				"ref":      arg("string", "ref from the latest browser.snapshot"),
				"selector": arg("string", "CSS selector, first visible match"),
				"text":     arg("string", "exact visible text, falling back to substring"),
				"role":     arg("string", "ARIA role such as button, link or textbox"),
				"name":     arg("string", "accessible name to go with role"),
				"handle":   arg("string", "handle from browser.find"),
				"x":        arg("integer", "viewport pixel x, instead of a locator"),
				"y":        arg("integer", "viewport pixel y, instead of a locator"),
				"tabId":    arg("string", "target tab id"),
			},
			handler: (*JSRuntime).rightClick,
			sample:  `{selector: ".row"}`,
		},
		{
			name: "drag", description: "Press at a point or element, move the real pointer to a destination and release; use it to select text or drag and drop.",
			args: map[string]browserArgSpec{
				"ref":        arg("string", "ref from the latest browser.snapshot"),
				"selector":   arg("string", "CSS selector, first visible match"),
				"text":       arg("string", "exact visible text, falling back to substring"),
				"role":       arg("string", "ARIA role such as button, link or textbox"),
				"name":       arg("string", "accessible name to go with role"),
				"handle":     arg("string", "handle from browser.find"),
				"x":          arg("integer", "viewport pixel x, instead of a locator"),
				"y":          arg("integer", "viewport pixel y, instead of a locator"),
				"toSelector": arg("string", "CSS selector of the destination"),
				"toRef":      arg("string", "snapshot ref of the destination"),
				"toX":        arg("integer", "destination viewport pixel x"),
				"toY":        arg("integer", "destination viewport pixel y"),
				"tabId":      arg("string", "target tab id"),
			},
			handler: (*JSRuntime).drag,
			sample:  `{selector: "#start", toSelector: "#end"}`,
		},
		{
			name: "press", description: "Press a real key or shortcut on the focused element, such as Enter, Tab, Shift+Tab or Control+A. Modifiers are Shift, Control, Alt, Meta.",
			args: map[string]browserArgSpec{
				"key":   arg("string", "key or combo, e.g. Shift+Tab|required"),
				"tabId": arg("string", "target tab id"),
			},
			handler: (*JSRuntime).press,
			sample:  `{key: "Shift+Tab"}`,
		},
		{
			name: "paste", description: "Paste text into the focused element through a real paste event, so page paste handlers run; the text is inserted unless the page handles it.",
			args: map[string]browserArgSpec{
				"text":  arg("string", "text to paste|required"),
				"tabId": arg("string", "target tab id"),
			},
			handler: (*JSRuntime).paste,
			sample:  `{text: "line one\\nline two"}`,
		},
		{
			name: "type", description: "Clear and fill a text field; submit: true presses Enter. {text} here is the content to type (unlike click, where {text} locates the target).",
			args: map[string]browserArgSpec{
				"text":         arg("string", "text to type|required"),
				"ref":          arg("string", "ref from the latest browser.snapshot"),
				"selector":     arg("string", "CSS selector"),
				"role":         arg("string", "ARIA role such as textbox"),
				"name":         arg("string", "accessible name to go with role"),
				"handle":       arg("string", "handle from browser.find"),
				"submit":       arg("boolean", "press Enter after filling"),
				"acceptDialog": arg("boolean", "answer OK to the one confirm or prompt this submit opens; default is Cancel"),
				"tabId":        arg("string", "target tab id"),
			},
			handler: (*JSRuntime).typeText,
			sample:  `{role: "textbox", name: "Search", text: "pixel", submit: true}`,
		},
		{
			name: "waitFor", description: "Wait until a CSS selector, visible text or URL substring appears (all given conditions must hold). networkIdle: requests settle. stable: DOM stops changing for half a second (use after clicks instead of sleeps). response: a request whose URL contains the value, arriving after the wait starts. Replaces fixed sleeps. Returns {ok, url, title}.",
			args: map[string]browserArgSpec{
				"selector":    arg("string", "CSS selector to wait for"),
				"text":        arg("string", "visible page text to wait for"),
				"url":         arg("string", "URL substring to wait for"),
				"networkIdle": arg("boolean", "wait until no requests are in flight for a short quiet window"),
				"stable":      arg("boolean", "wait until the page markup and URL stop changing for half a second; use after a click instead of a fixed sleep"),
				"response":    arg("string", "wait for a completed request whose URL contains this (must arrive after the wait starts)"),
				"timeoutMs":   arg("integer", "wait budget, default 10000, max 60000"),
				"tabId":       arg("string", "target tab id"),
			},
			handler: (*JSRuntime).waitFor,
			sample:  `{selector: ".result", timeoutMs: 10000}`,
		},
		{
			name: "extract", description: "Pull named fields out of a list in one call; without items the scope itself is one row. Missing fields are null.",
			args: map[string]browserArgSpec{
				"scope":      arg("string", "CSS selector for the container; alternatives separated by commas"),
				"items":      arg("string", "CSS selector for rows inside scope"),
				"fields":     arg("object", "field name to selector string, or {selector, attribute, all, optional, trim} object|required"),
				"limit":      arg("integer", "maximum rows, default 30"),
				"waitForNew": arg("boolean", "wait for rows that were not on the page before"),
				"waitMs":     arg("integer", "wait budget for waitForNew"),
				"tabId":      arg("string", "target tab id"),
			},
			handler: (*JSRuntime).extract,
			sample:  `{items: ".result", fields: {title: "h2", href: {selector: "a", attribute: "href"}}}`,
		},
		{
			name: "scroll", description: "Scroll the page and return the new position and whether it is at an end.",
			args: map[string]browserArgSpec{
				"direction": arg("string", "up, down, top or bottom|required"),
				"amount":    arg("integer", "pixels; defaults to most of a viewport"),
				"tabId":     arg("string", "target tab id"),
			},
			handler: (*JSRuntime).scroll,
			sample:  `{direction: "down"}`,
		},
		{
			name: "evaluate", description: "Run JavaScript in the page and return its result as text (capped). Escape hatch for reading page state when the other methods cannot express it; prefer them when they can.",
			args: map[string]browserArgSpec{
				"script": arg("string", "JavaScript expression or function to run in the page|required"),
				"tabId":  arg("string", "target tab id"),
			},
			handler: (*JSRuntime).evaluate,
			sample:  `{script: "document.title"}`,
		},
		{
			name: "network", description: "Read completed requests captured since page load: method, url, status, headers (credentials redacted), timing. failed:true means a transport failure (no response); HTTP errors have status>=400 with failed absent. Pass next from a previous read as since to poll incrementally; results are {tabId, items, next, dropped, gap?}.",
			args: map[string]browserArgSpec{
				"since":       arg("integer", "cursor from a previous read (its next); omit to read from the start"),
				"urlContains": arg("string", "only requests whose URL contains this"),
				"status":      arg("integer", "exact status (404) or hundred class (400 for 400-499)"),
				"limit":       arg("integer", "maximum entries, default 100, max 500"),
				"tabId":       arg("string", "target tab id"),
			},
			handler: (*JSRuntime).network,
			sample:  `{status: 404}`,
		},
		{
			name: "console", description: "Read console output and uncaught page errors captured since page load, oldest first. Pass next from a previous read as since to poll incrementally. Returns {tabId, items: [{seq, level, text}], next, dropped, gap?}. Failed actions also surface page errors automatically as Notes.",
			args: map[string]browserArgSpec{
				"since": arg("integer", "cursor from a previous read (its next); omit to read from the start"),
				"level": arg("string", "minimum level: log, info, warning, error"),
				"limit": arg("integer", "maximum entries, default 100, max 500"),
				"tabId": arg("string", "target tab id"),
			},
			handler: (*JSRuntime).consoleLog,
			sample:  `{level: "error"}`,
		},
		{
			name: "performance", description: "Read navigation timing, Web Vitals (LCP/CLS/INP/long tasks, buffered from page load) and resources sorted slowest-first. Returns {timing, vitals, resources, bufferErrors}.",
			args: map[string]browserArgSpec{
				"urlContains": arg("string", "only resources whose URL contains this"),
				"minStatus":   arg("integer", "only resources with status at least this (404 shows failures; 0 = any)"),
				"limit":       arg("integer", "maximum resources, default 100, max 500"),
				"tabId":       arg("string", "target tab id"),
			},
			handler: (*JSRuntime).performance,
			sample:  `{minStatus: 404}`,
		},
		{
			name: "screenshot", description: "Capture the target tab as an image and return one object {tabId, url, title, width, height, clip?, image} where image is {type:\"image\", data, mimeType}. A locator captures just that element; {fullPage} the whole page; {annotate} overlays numbered labels matching snapshot refs; {ifChanged} returns {unchanged: true} with no image when nothing changed. Make it the final expression so the picture reaches you. To show it to the user, call showMedia(result.image) yourself.",
			args: map[string]browserArgSpec{
				"fullPage":  arg("boolean", "capture the full page height, not just the viewport; exclusive with clip and locators"),
				"clip":      arg("object", "region {x, y, width, height} in viewport CSS pixels; exclusive with locators and fullPage"),
				"ref":       arg("string", "ref from the latest browser.snapshot; capture that element"),
				"selector":  arg("string", "CSS selector, first visible match; capture that element"),
				"text":      arg("string", "exact visible text, falling back to substring; capture that element"),
				"role":      arg("string", "ARIA role such as button, link or img; capture that element"),
				"name":      arg("string", "accessible name to go with role"),
				"handle":    arg("string", "handle from browser.find; capture that element"),
				"annotate":  arg("boolean", "overlay numbered labels matching snapshot refs, with a legend"),
				"ifChanged": arg("boolean", "skip the image when unchanged since the last capture"),
				"tabId":     arg("string", "target tab id"),
			},
			handler: (*JSRuntime).screenshot,
		},
		{
			name: "paginate", description: "Extract rows, click next and repeat with deduplication; returns {items, pages, truncated, warnings}.",
			args: map[string]browserArgSpec{
				"itemSelector": arg("string", "CSS selector for one row|required"),
				"next":         arg("object", "next control: {text}, {selector} or {role, name}|required"),
				"maxPages":     arg("integer", "page budget, default 5, max 20"),
				"extract":      arg("object", "field name to selector, as in browser.extract"),
				"scope":        arg("string", "CSS selector to scope each page"),
				"tabId":        arg("string", "target tab id"),
			},
			handler: (*JSRuntime).paginate,
			sample:  `{itemSelector: ".result", next: {text: "Next"}, extract: {title: "h2"}, maxPages: 3}`,
		},
		{
			name: "select", description: "Choose an option in a dropdown select by {value} (option value or visible label). Note: here {text} locates the select element, {value} picks the option. Use a snapshot ref, selector, text, {role, name} or handle as the target.",
			args: map[string]browserArgSpec{
				"value":    arg("string", "option value or visible label|required"),
				"ref":      arg("string", "ref from the latest browser.snapshot"),
				"selector": arg("string", "CSS selector, first visible match"),
				"text":     arg("string", "exact visible text of the select, falling back to substring"),
				"role":     arg("string", "ARIA role such as combobox"),
				"name":     arg("string", "accessible name to go with role"),
				"handle":   arg("string", "handle from browser.find"),
				"tabId":    arg("string", "target tab id"),
			},
			handler: (*JSRuntime).selectEl,
			sample:  `{selector: "#country", value: "US"}`,
		},
		{
			name: "check", description: "Check a checkbox or radio. Use a snapshot ref, selector, text, {role, name} or handle.",
			args: map[string]browserArgSpec{
				"ref":      arg("string", "ref from the latest browser.snapshot"),
				"selector": arg("string", "CSS selector, first visible match"),
				"text":     arg("string", "exact visible text, falling back to substring"),
				"role":     arg("string", "ARIA role such as checkbox"),
				"name":     arg("string", "accessible name to go with role"),
				"handle":   arg("string", "handle from browser.find"),
				"tabId":    arg("string", "target tab id"),
			},
			handler: (*JSRuntime).checkEl,
			sample:  `{role: "checkbox", name: "Agree"}`,
		},
		{
			name: "uncheck", description: "Uncheck a checkbox. Use a snapshot ref, selector, text, {role, name} or handle.",
			args: map[string]browserArgSpec{
				"ref":      arg("string", "ref from the latest browser.snapshot"),
				"selector": arg("string", "CSS selector, first visible match"),
				"text":     arg("string", "exact visible text, falling back to substring"),
				"role":     arg("string", "ARIA role such as checkbox"),
				"name":     arg("string", "accessible name to go with role"),
				"handle":   arg("string", "handle from browser.find"),
				"tabId":    arg("string", "target tab id"),
			},
			handler: (*JSRuntime).uncheckEl,
			sample:  `{selector: "#agree"}`,
		},
		{
			name: "emulate", description: "Emulate a viewport, device, color scheme/motion, geolocation, offline mode, extra headers or HTTP basic-auth credentials for the tab. Sends only the fields given; credentials are never echoed back. Device names: iPhone 15, iPhone 16, iPhone 16 Pro, iPhone 17, iPad, iPad Pro, Pixel 9, Galaxy S25.",
			args: map[string]browserArgSpec{
				"viewport":    arg("object", "{width, height, scale} viewport size in CSS pixels (scale defaults 1)"),
				"device":      arg("string", "device name to emulate (viewport, UA, touch)"),
				"media":       arg("string", "dark, light and/or reduced-motion"),
				"geo":         arg("object", "{lat, lng} geolocation coordinates"),
				"offline":     arg("boolean", "true disables networking for the tab session"),
				"headers":     arg("object", "extra HTTP headers as a JSON object"),
				"credentials": arg("object", "{username, password} for HTTP basic auth; never echoed"),
				"tabId":       arg("string", "target tab id"),
			},
			handler: (*JSRuntime).emulate,
			sample:  `{viewport: {width: 390, height: 844}, media: "dark"}`,
		},
		{
			name: "pdf", description: "Save the current page as a PDF and return it like a screenshot (image.data base64, image.mimeType application/pdf). Make it the final expression so the file reaches you; show it with showMedia(image).",
			args: map[string]browserArgSpec{
				"tabId": arg("string", "target tab id"),
			},
			handler: (*JSRuntime).pdf,
		},
		{
			name: "upload", description: "Upload server-local files into a file input. Paths are files on the server running the browser, not attachments in this chat.",
			args: map[string]browserArgSpec{
				"ref":      arg("string", "ref from the latest browser.snapshot"),
				"selector": arg("string", "CSS selector of the file input"),
				"text":     arg("string", "exact visible text, falling back to substring"),
				"role":     arg("string", "ARIA role such as button"),
				"name":     arg("string", "accessible name to go with role"),
				"handle":   arg("string", "handle from browser.find"),
				"files":    arg("array", "file paths on the server|required"),
				"tabId":    arg("string", "target tab id"),
			},
			handler: (*JSRuntime).upload,
			sample:  `{selector: "input[type=file]", files: ["/tmp/report.pdf"]}`,
		},
		{
			name: "back", description: "Go back in the tab history. Returns the new tab identity.",
			args:    map[string]browserArgSpec{"tabId": arg("string", "target tab id")},
			handler: (*JSRuntime).back,
		},
		{
			name: "forward", description: "Go forward in the tab history. Returns the new tab identity.",
			args:    map[string]browserArgSpec{"tabId": arg("string", "target tab id")},
			handler: (*JSRuntime).forward,
		},
		{
			name: "reload", description: "Reload the current page. Returns the new tab identity.",
			args:    map[string]browserArgSpec{"tabId": arg("string", "target tab id")},
			handler: (*JSRuntime).reload,
		},
		{
			name: "read", description: "Read the rendered page as clean markdown text. Pass {outline: true} for a heading outline, or {filter: \"text\"} to keep matching sections.",
			args: map[string]browserArgSpec{
				"outline": arg("boolean", "return a heading outline instead of full text"),
				"filter":  arg("string", "keep only sections matching this text"),
				"tabId":   arg("string", "target tab id"),
			},
			handler: (*JSRuntime).readPage,
		},
		{
			name: "diff", description: "Compare the current accessibility snapshot against the last snapshot on this tab and return a unified diff; errors if no baseline exists yet (take a browser.snapshot first). Cheapest verify-after-action check.",
			args:    map[string]browserArgSpec{"tabId": arg("string", "target tab id")},
			handler: (*JSRuntime).diffPage,
		},
		{
			name: "find", description: "Resolve one element now into a reusable handle that survives re-renders but not navigation.",
			args: map[string]browserArgSpec{
				"text":     arg("string", "exact visible text, falling back to substring"),
				"selector": arg("string", "CSS selector"),
				"role":     arg("string", "ARIA role such as button"),
				"name":     arg("string", "accessible name to go with role"),
				"tabId":    arg("string", "target tab id"),
			},
			handler: (*JSRuntime).find,
			sample:  `{role: "button", name: "Save"}`,
		},
		{
			name: "close", description: "Close one kernel-owned tab; refuses tabs the kernel did not open.",
			args:    map[string]browserArgSpec{"tabId": arg("string", "owned tab id|required")},
			handler: (*JSRuntime).close,
			sample:  `{tabId: "tab-1"}`,
		},
		{
			name: "closeAll", description: "Close every kernel-owned tab in this session.",
			handler: (*JSRuntime).closeAll,
		},
		{
			name: "help", description: "List browser methods or search them by keyword; returns {matches: [{name, description, args}]}.",
			args: map[string]browserArgSpec{
				"query": arg("string", "keywords to search names, descriptions and argument docs"),
			},
			handler: (*JSRuntime).help,
		},
		{
			name: "describe", description: "Full contract for one method: description, argument docs and a ready-to-adapt example.",
			args: map[string]browserArgSpec{
				"name": arg("string", "method name, e.g. click or browser.click|required"),
			},
			handler: (*JSRuntime).describe,
			sample:  `{name: "click"}`,
		},
	}
}

// MethodSignatures lists the methods exposed on the browser object, for the
// capability's tool metadata. Help and describe carry the detail on demand.
func MethodSignatures() []string {
	catalog := browserCatalog()
	out := make([]string, 0, len(catalog))
	for _, def := range catalog {
		out = append(out, "browser."+def.name+"("+def.argSummary()+")")
	}
	return out
}

// methods builds the kernel methods from the catalog. Every call strips the
// universal trace opt-in, then refuses other unknown keys so a typo fails
// with the accepted names instead of being ignored.
func (r *JSRuntime) methods() []jskernel.Method {
	catalog := browserCatalog()
	methods := make([]jskernel.Method, 0, len(catalog))
	for _, def := range catalog {
		def := def
		allowed := def.argNames()
		handler := def.handler
		methods = append(methods, jskernel.Method{
			Name: def.name,
			Call: func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
				cleaned := make(map[string]any, len(args))
				for key, value := range args {
					if key == "trace" {
						if enabled, ok := value.(bool); ok && enabled {
							r.mu.Lock()
							r.traceOptIn = true
							r.mu.Unlock()
						}
						continue
					}
					cleaned[key] = value
				}
				if err := jskernel.OnlyArgs(cleaned, allowed...); err != nil {
					return nil, err
				}
				return r.method(func(ctx context.Context, args map[string]any) (any, error) {
					return handler(r, ctx, args)
				})(ctx, cleaned)
			},
		})
	}
	return methods
}

func findBrowserMethod(name string) (browserMethodDef, bool) {
	name = strings.TrimPrefix(strings.TrimSpace(name), "browser.")
	for _, def := range browserCatalog() {
		if def.name == name {
			return def, true
		}
	}
	return browserMethodDef{}, false
}

// help lists every browser method for a bare call, or the best keyword
// matches for {query}. Name hits rank above description and argument hits.
func (r *JSRuntime) help(_ context.Context, args map[string]any) (any, error) {
	query, _ := args["query"].(string)
	var matches []browserMethodDef
	for _, def := range browserCatalog() {
		if query == "" || browserScore(def, query) > 0 {
			matches = append(matches, def)
		}
	}
	sort.SliceStable(matches, func(i, j int) bool {
		return browserScore(matches[i], query) > browserScore(matches[j], query)
	})
	if query != "" && len(matches) > 15 {
		matches = matches[:15]
	}
	out := make([]map[string]any, 0, len(matches))
	for _, def := range matches {
		entry := map[string]any{"name": "browser." + def.name, "description": def.description}
		if summary := def.argSummary(); summary != "" {
			entry["args"] = summary
		}
		out = append(out, entry)
	}
	if len(out) == 0 {
		return map[string]any{"matches": out, "note": "no methods matched; try browser.help() to list everything"}, nil
	}
	return map[string]any{"matches": out}, nil
}

func browserScore(def browserMethodDef, query string) int {
	words := strings.Fields(strings.ToLower(query))
	if len(words) == 0 {
		return 1
	}
	name := strings.ToLower(def.name)
	desc := strings.ToLower(def.description)
	var argText strings.Builder
	for key, spec := range def.args {
		argText.WriteString(strings.ToLower(key))
		argText.WriteString(" ")
		argText.WriteString(strings.ToLower(spec.doc))
		argText.WriteString(" ")
	}
	args := argText.String()
	score := 0
	for _, word := range words {
		switch {
		case strings.Contains(name, word):
			score += 3
		case strings.Contains(desc, word) || strings.Contains(args, word):
			score++
		}
	}
	return score
}

// describe returns one method's full contract, including typed argument
// docs and an example call with required arguments filled in.
func (r *JSRuntime) describe(_ context.Context, args map[string]any) (any, error) {
	name, _ := args["name"].(string)
	def, ok := findBrowserMethod(name)
	if !ok {
		return nil, jskernel.Errorf("unknown browser method %q; call browser.help({query: %q}) to find it", name, strings.TrimPrefix(name, "browser."))
	}
	argList := make([]map[string]any, 0, len(def.args))
	for _, argName := range def.argNames() {
		spec := def.args[argName]
		doc := spec.doc
		required := strings.HasSuffix(doc, "|required")
		if required {
			doc = strings.TrimSuffix(doc, "|required")
		}
		argList = append(argList, map[string]any{
			"name": argName, "type": spec.typeName, "required": required, "doc": doc,
		})
	}
	return map[string]any{
		"name":        "browser." + def.name,
		"description": def.description,
		"args":        argList,
		"example":     def.example(),
	}, nil
}

// method adapts one API function to the kernel's method signature and counts
// it in the trace.
func (r *JSRuntime) method(fn func(ctx context.Context, args map[string]any) (any, error)) func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
	return func(ctx context.Context, args map[string]any) (*jskernel.Result, error) {
		out, err := fn(ctx, args)
		if err != nil {
			return nil, err
		}
		raw, marshalErr := json.Marshal(out)
		if marshalErr != nil {
			return nil, jskernel.Errorf("browser method result could not be serialized: %v", marshalErr)
		}
		return &jskernel.Result{StructuredContent: raw}, nil
	}
}

// Eval runs code in the session's kernel, resetting the per-evaluation budget
// and trace. A kernel error carries the trace so far, since an uncaught
// failure otherwise hides what already ran.
func (r *JSRuntime) Eval(ctx context.Context, code string, timeout time.Duration) (any, error) {
	r.mu.Lock()
	r.actions = 0
	r.trace = nil
	r.notes = nil
	r.traceOptIn = false
	r.mu.Unlock()
	out, err := r.kernel.Eval(ctx, code, timeout)
	if err != nil {
		var kernelErr *jskernel.Error
		if errors.As(err, &kernelErr) {
			return nil, &jskernel.Error{Msg: strings.TrimRight(kernelErr.Report()+"\n"+r.traceText()+"\n"+r.notesText(), "\n")}
		}
		return nil, err
	}
	if notes := r.notesText(); notes != "" {
		if parts, ok := out.([]map[string]any); ok {
			out = append(parts, map[string]any{"type": "text", "text": notes})
		}
	}
	// Traces are opt-in ({trace:true} on any browser call). A successful run
	// stays quiet; failures still carry the trace so an uncaught browser error
	// shows what already ran.
	r.mu.Lock()
	showTrace := r.traceOptIn
	r.mu.Unlock()
	if showTrace {
		if trace := r.traceText(); trace != "" {
			if value, ok := out.(jskernel.RawValue); ok {
				raw, err := json.Marshal(value.Value)
				if err != nil {
					return nil, jskernel.Errorf("browser result could not be serialized: %v", err)
				}
				out = []map[string]any{{"type": "text", "text": string(raw)}}
			}
			if parts, ok := out.([]map[string]any); ok {
				out = append(parts, map[string]any{"type": "text", "text": trace})
			}
		}
	}
	return out, nil
}

// TraceText returns the trace as one JSON text line, for the tool result.
func (r *JSRuntime) traceText() string {
	r.mu.Lock()
	defer r.mu.Unlock()
	if len(r.trace) == 0 {
		return ""
	}
	raw, err := json.Marshal(r.trace)
	if err != nil {
		return ""
	}
	return "Trace: " + string(raw)
}

func (r *JSRuntime) notesText() string {
	r.mu.Lock()
	defer r.mu.Unlock()
	if len(r.notes) == 0 {
		return ""
	}
	return "Note: " + strings.Join(r.notes, "\nNote: ")
}

// setHandler rebinds the desktop bridge. Called when a later run fetches an
// existing runtime, so its actions ride that run's connection.
func (r *JSRuntime) setHandler(handler tools.BrowserHandler) {
	r.mu.Lock()
	r.handler = handler
	r.mu.Unlock()
}

// callAction performs one low-level browser action against the desktop
// client, counting it against the evaluation budget and the trace. Desktop
// failures throw as JavaScript errors so the model reads the client's own
// message and can react.
func (r *JSRuntime) callAction(ctx context.Context, req tools.BrowserActionRequest) (tools.BrowserActionResult, error) {
	r.mu.Lock()
	if r.actions >= maxActionsPerEval {
		r.mu.Unlock()
		return tools.BrowserActionResult{}, jskernel.Errorf("browser action limit reached (%d per call); split the work across browser calls", maxActionsPerEval)
	}
	r.actions++
	handler := r.handler
	r.mu.Unlock()

	start := time.Now()
	res, err := handler(ctx, req)
	ms := time.Since(start).Milliseconds()

	entry := traceEntry{Action: req.Action, Target: traceTarget(req), Ms: ms}
	switch {
	case err != nil:
		entry.Status = "error"
	case res.Error != "":
		entry.Status = "error"
	default:
		entry.Status = "success"
	}
	r.mu.Lock()
	r.trace = append(r.trace, entry)
	r.notes = append(r.notes, res.Notes...)
	if len(r.trace) > maxTraceEntries {
		r.trace = r.trace[len(r.trace)-maxTraceEntries:]
	}
	r.mu.Unlock()

	if err != nil {
		return tools.BrowserActionResult{}, jskernel.Errorf("browser.%s failed: %v", req.Action, err)
	}
	if res.Error != "" {
		return tools.BrowserActionResult{}, jskernel.Errorf("browser.%s failed: %s", req.Action, res.Error)
	}
	return res, nil
}

// traceTarget names what an action aimed at, for the trace only.
func traceTarget(req tools.BrowserActionRequest) string {
	switch req.Action {
	case "navigate":
		return req.URL
	case "click", "hover", "rightClick", "drag", "type", "snapshot", "get_content", "query", "wait_for", "locate":
		if req.Ref != "" {
			return req.Ref
		}
		return req.Selector
	case "screenshot":
		return req.TabID
	case "close_tab", "switch_tab":
		return req.TabID
	}
	return ""
}

// --- tab identity ---------------------------------------------------------

// tabsJSON lists this chat's tabs as structured rows.
func (r *JSRuntime) tabsJSON(ctx context.Context) ([]tabRow, error) {
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "tabs_json"})
	if err != nil {
		return nil, err
	}
	var rows []tabRow
	if err := json.Unmarshal([]byte(res.Result), &rows); err != nil {
		return nil, jskernel.Errorf("browser could not read the tab list: %v", err)
	}
	r.trackTabs(rows)
	return rows, nil
}

// trackTabs keeps ownership in step with tabs that pages open and close. A tab
// opened by an owned tab is owned too, so cleanup closes it; the ownership cap
// is for browser.open and does not apply.
func (r *JSRuntime) trackTabs(rows []tabRow) {
	open := make(map[string]bool, len(rows))
	for _, row := range rows {
		open[row.ID] = true
		if row.Opener == "" {
			continue
		}
		r.mu.Lock()
		seen := r.popups[row.ID]
		if !seen {
			if r.popups == nil {
				r.popups = map[string]bool{}
			}
			r.popups[row.ID] = true
			r.newTabs = append(r.newTabs, row.ID)
		}
		r.mu.Unlock()
		if !seen && r.manager.isOwned(r.session, row.Opener) {
			r.manager.adoptTab(r.session, row.ID)
		}
	}
	for _, id := range r.manager.ownedTabs(r.session) {
		if !open[id] {
			r.manager.forgetTab(r.session, id)
		}
	}
}

func (r *JSRuntime) takeNewTabs() []string {
	r.mu.Lock()
	defer r.mu.Unlock()
	out := r.newTabs
	r.newTabs = nil
	return out
}

// withStatus adds the page's HTTP status when there is one.
func withStatus(out map[string]any, status int) map[string]any {
	if status != 0 {
		out["status"] = status
	}
	return out
}

// resolveTarget returns the row for the tab an action should hit: the
// requested tabId, else the kernel's active tab, else the chat's current
// agent target — and errors with the tab list when nothing applies.
func (r *JSRuntime) resolveTarget(ctx context.Context, tabID string) (tabRow, error) {
	rows, err := r.tabsJSON(ctx)
	if err != nil {
		return tabRow{}, err
	}
	if tabID != "" {
		for _, row := range rows {
			if row.ID == tabID {
				return row, nil
			}
		}
		return tabRow{}, jskernel.Errorf("no tab %q in this chat. Open tabs: %s", tabID, rowSummary(rows))
	}
	r.mu.Lock()
	active := r.active
	r.mu.Unlock()
	if active != "" {
		for _, row := range rows {
			if row.ID == active {
				return row, nil
			}
		}
		// The active tab is gone (closed or navigated away from the set);
		// fall through to the chat's current target.
	}
	for _, row := range rows {
		if row.Active {
			return row, nil
		}
	}
	return tabRow{}, jskernel.Errorf("no browser tab to act on. Open one with browser.open({url}). Open tabs: %s", rowSummary(rows))
}

// rowSummary renders a tab list for an error message.
func rowSummary(rows []tabRow) string {
	if len(rows) == 0 {
		return "(none)"
	}
	parts := make([]string, 0, len(rows))
	for _, row := range rows {
		parts = append(parts, fmt.Sprintf("%s (%s)", row.ID, row.URL))
	}
	return strings.Join(parts, ", ")
}

// dropClosedTabs forgets locator handles and the active pointer for tabs
// closed outside this runtime (settle cleanup, browser_reset full drop).
func (r *JSRuntime) dropClosedTabs(closed map[string]bool) {
	r.mu.Lock()
	defer r.mu.Unlock()
	for id, rec := range r.handles {
		if closed[rec.tabID] {
			delete(r.handles, id)
		}
	}
	if closed[r.active] {
		r.active = ""
	}
}

// setActive records the tab subsequent actions target by default.
func (r *JSRuntime) setActive(tabID string) {
	r.mu.Lock()
	r.active = tabID
	r.mu.Unlock()
}

// activeTabID returns the kernel's active tab, if any.
func (r *JSRuntime) activeTabID() string {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.active
}

// --- the browser object ----------------------------------------------------

func (r *JSRuntime) open(ctx context.Context, args map[string]any) (any, error) {
	url, err := argString(args, "url")
	if err != nil {
		return nil, jskernel.Errorf("browser.open needs {url: \"https://...\"}")
	}
	// A forced new tab is what makes ownership work: without it the desktop
	// may reuse a tab already on this URL, and reset would close a user tab.
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "navigate", URL: url, NewTab: true})
	if err != nil {
		return nil, err
	}
	tabID, title, liveURL := parseHeader(res.Result)
	if tabID == "" {
		return nil, jskernel.Errorf("browser.open could not tell which tab it opened. Open tabs: use browser.tabs() to inspect")
	}
	if err := r.manager.ownTab(r.session, tabID); err != nil {
		// Over the cap: close the tab just opened so a failed call leaves
		// nothing behind.
		_, _ = r.callAction(ctx, tools.BrowserActionRequest{Action: "close_tab", TabID: tabID})
		return nil, err
	}
	r.setActive(tabID)
	if liveURL == "" {
		liveURL = url
	}
	return withStatus(map[string]any{
		"tabId":        tabID,
		"url":          liveURL,
		"title":        title,
		"requestedUrl": url,
		"redirected":   liveURL != url,
	}, res.Status), nil
}

func (r *JSRuntime) page(ctx context.Context, args map[string]any) (any, error) {
	tabID := argStringOr(args, "tabId", "")
	row, err := r.resolveTarget(ctx, tabID)
	if err != nil {
		return nil, err
	}
	r.setActive(row.ID)
	return map[string]any{
		"tabId": row.ID, "url": row.URL, "title": row.Title,
		"active": row.Active, "owned": r.manager.isOwned(r.session, row.ID),
	}, nil
}

func (r *JSRuntime) tabs(ctx context.Context, args map[string]any) (any, error) {
	rows, err := r.tabsJSON(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]map[string]any, 0, len(rows))
	for _, row := range rows {
		out = append(out, map[string]any{
			"tabId": row.ID, "url": row.URL, "title": row.Title,
			"active": row.Active, "owned": r.manager.isOwned(r.session, row.ID),
		})
	}
	return out, nil
}

func (r *JSRuntime) gotoTab(ctx context.Context, args map[string]any) (any, error) {
	url, err := argString(args, "url")
	if err != nil {
		return nil, jskernel.Errorf("browser.goto needs {url: \"https://...\"} and optionally {tabId}")
	}
	tabID := argStringOr(args, "tabId", "")
	// No explicit target and no tab to act on: make goto behave like open so
	// the first navigation in a fresh session does not fail on tab state.
	if tabID == "" {
		if rows, listErr := r.tabsJSON(ctx); listErr == nil && len(rows) == 0 {
			return r.open(ctx, map[string]any{"url": url})
		}
	}
	row, err := r.resolveTarget(ctx, tabID)
	if err != nil {
		return nil, err
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "navigate", URL: url, TabID: row.ID})
	if err != nil {
		return nil, err
	}
	r.setActive(row.ID)
	_, title, liveURL := parseHeader(res.Result)
	if liveURL == "" {
		liveURL = url
	}
	return withStatus(map[string]any{
		"tabId":        row.ID,
		"url":          liveURL,
		"title":        title,
		"requestedUrl": url,
		"redirected":   liveURL != url,
	}, res.Status), nil
}

func (r *JSRuntime) snapshot(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{
		Action: "snapshot", TabID: row.ID, Selector: argStringOr(args, "selector", ""),
		URLs: argBoolOr(args, "urls", false), Depth: int(argIntOr(args, "depth", 0)),
		Delta: argBoolOr(args, "delta", false), Full: argBoolOr(args, "full", false),
	})
	if err != nil {
		return nil, err
	}
	return res.Result, nil
}

func (r *JSRuntime) content(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{
		Action: "get_content", TabID: row.ID, Selector: argStringOr(args, "selector", ""),
	})
	if err != nil {
		return nil, err
	}
	return res.Result, nil
}

func (r *JSRuntime) query(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	selector := argStringOr(args, "selector", "")
	if selector == "" {
		return nil, jskernel.Errorf("browser.query needs {selector}")
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "query", TabID: row.ID, Selector: selector})
	if err != nil {
		return nil, err
	}
	// A match returns JSON ({selector, count, items, ...}); anything else is
	// the driver's no-match or invalid-selector message.
	if !strings.HasPrefix(strings.TrimSpace(res.Result), "{") {
		return nil, jskernel.Errorf("browser.query: %s", res.Result)
	}
	var decoded any
	if err := json.Unmarshal([]byte(res.Result), &decoded); err != nil {
		return nil, jskernel.Errorf("browser.query could not read its result: %v", err)
	}
	return decoded, nil
}

// screenshot captures the target tab as an image and returns it as one
// object: {tabId, url, title, width, height, clip?, image:{type, data,
// mimeType}}. With a locator (ref, selector, text, role+name or handle) it
// captures just that element, scrolling it into view first; with clip it
// captures a viewport region; fullPage captures beyond the viewport. The
// three modes are mutually exclusive. jskernel promotes the image shape to a
// provider image part when the result is the final expression, so the model
// receives the picture, not base64 text.
func (r *JSRuntime) screenshot(ctx context.Context, args map[string]any) (any, error) {
	tabID := argStringOr(args, "tabId", "")
	fullPage := argBoolOr(args, "fullPage", false)
	_, hasClip := args["clip"]
	locatorGiven := false
	for _, key := range []string{"ref", "selector", "text", "role", "handle"} {
		if _, ok := args[key]; ok {
			locatorGiven = true
			break
		}
	}
	if fullPage && (hasClip || locatorGiven) {
		return nil, jskernel.Errorf("browser.screenshot {fullPage} cannot be combined with {clip} or a locator ({selector}, {ref}, {text}, {role, name}, {handle}); pick one")
	}
	if hasClip && locatorGiven {
		return nil, jskernel.Errorf("browser.screenshot {clip} cannot be combined with a locator ({selector}, {ref}, {text}, {role, name}, {handle}); pick one")
	}

	var clip *tools.BrowserClip
	clamped := false
	var elLabel string
	var shotSelector string
	if locatorGiven {
		selector, ref, resolvedTab, err := r.actionTarget(ctx, "screenshot", args)
		if err != nil {
			return nil, err
		}
		if resolvedTab != "" {
			tabID = resolvedTab
		}
		if ref != "" {
			shotSelector = "@" + strings.TrimPrefix(ref, "@")
		} else if strings.HasPrefix(selector, "text=") {
			// text=/role= element shots resolve through a pixel clip
			// measured by locate (Agent Browser element capture needs
			// a concrete selector or ref).
			row0, err := r.resolveTarget(ctx, tabID)
			if err != nil {
				return nil, err
			}
			found, err := r.locateEl(ctx, row0.ID, selector, ref)
			if err != nil {
				return nil, err
			}
			if found.Rect == nil {
				return nil, jskernel.Errorf("browser.screenshot could not measure %s in the viewport", found.Label)
			}
			clip = &tools.BrowserClip{X: found.Rect.X, Y: found.Rect.Y, Width: found.Rect.Width, Height: found.Rect.Height}
			clamped = found.Clamped
			elLabel = found.Label
			tabID = row0.ID
		} else if strings.HasPrefix(selector, "role=") {
			row0, err := r.resolveTarget(ctx, tabID)
			if err != nil {
				return nil, err
			}
			found, err := r.locateEl(ctx, row0.ID, selector, ref)
			if err != nil {
				return nil, err
			}
			if found.Rect == nil {
				return nil, jskernel.Errorf("browser.screenshot could not measure %s in the viewport", found.Label)
			}
			clip = &tools.BrowserClip{X: found.Rect.X, Y: found.Rect.Y, Width: found.Rect.Width, Height: found.Rect.Height}
			clamped = found.Clamped
			elLabel = found.Label
			tabID = row0.ID
		} else {
			shotSelector = selector
		}
	} else {
		row, err := r.resolveTarget(ctx, tabID)
		if err != nil {
			return nil, err
		}
		tabID = row.ID
		if raw, ok := args["clip"]; ok {
			m, _ := raw.(map[string]any)
			x, y, w, h := argFloatPtr(m, "x"), argFloatPtr(m, "y"), argFloatPtr(m, "width"), argFloatPtr(m, "height")
			if x == nil || y == nil || w == nil || h == nil || *w <= 0 || *h <= 0 {
				return nil, jskernel.Errorf("browser.screenshot {clip} needs numeric x, y, width and height, with positive width and height")
			}
			clip = &tools.BrowserClip{X: *x, Y: *y, Width: *w, Height: *h}
		}
	}

	row, err := r.resolveTarget(ctx, tabID)
	if err != nil {
		return nil, err
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "screenshot", TabID: row.ID, FullPage: fullPage, Clip: clip, ShotSelector: shotSelector, Annotate: argBoolOr(args, "annotate", false), IfChanged: argBoolOr(args, "ifChanged", false)})
	if err != nil {
		return nil, err
	}
	if res.ImageBase64 == "" {
		if strings.Contains(res.Result, "unchanged") {
			return map[string]any{"tabId": row.ID, "unchanged": true, "note": "screenshot unchanged since the last capture; no image returned"}, nil
		}
		return nil, jskernel.Errorf("browser.screenshot returned no image data")
	}
	_, title, liveURL := parseHeader(res.Result)
	if liveURL == "" {
		liveURL = row.URL
	}
	if title == "" {
		title = row.Title
	}

	// Measure what actually came back: a tiny result almost always means a
	// hidden or template target was captured, so say so instead of handing
	// back a plausible-looking sliver.
	w, h := 0, 0
	if raw, decErr := base64.StdEncoding.DecodeString(res.ImageBase64); decErr == nil {
		if payload, fitErr := imageutil.Fit(raw, res.ImageMime); fitErr == nil {
			w, h = payload.Width, payload.Height
		}
	}
	var warnings []string
	if w > 0 && h > 0 && (w < minScreenshotEdge || h < minScreenshotEdge) {
		warnings = append(warnings, fmt.Sprintf("captured image is only %dx%d; the target may be a hidden or template element — try a visible selector, ref or handle", w, h))
	}
	if clamped {
		what := "the element"
		if elLabel != "" {
			what = elLabel
		}
		warnings = append(warnings, fmt.Sprintf("%s extends beyond the viewport; the capture was clamped to what is visible", what))
	}
	out := map[string]any{
		"tabId":  row.ID,
		"url":    liveURL,
		"title":  title,
		"width":  w,
		"height": h,
		"image": map[string]any{
			"type":     "image",
			"data":     res.ImageBase64,
			"mimeType": res.ImageMime,
		},
	}
	if clip != nil {
		out["clip"] = map[string]any{"x": clip.X, "y": clip.Y, "width": clip.Width, "height": clip.Height}
	}
	if len(warnings) > 0 {
		warning := strings.Join(warnings, "; ")
		out["warning"] = warning
		r.mu.Lock()
		r.notes = append(r.notes, warning)
		r.mu.Unlock()
	}
	return out, nil
}

// network reads completed requests from the tab buffer. Args are validated
// here; the buffer logic lives in the browser manager.
func (r *JSRuntime) network(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{
		Action: "network", TabID: row.ID,
		Since:       argIntOr(args, "since", 0),
		URLContains: argStringOr(args, "urlContains", ""),
		Status:      int(argIntOr(args, "status", 0)),
		Limit:       int(argIntOr(args, "limit", 0)),
	})
	if err != nil {
		return nil, err
	}
	return parseDebugJSON(res.Result)
}

// consoleLog reads console output and uncaught page errors from the tab buffer.
func (r *JSRuntime) consoleLog(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	level, err := argStringStrict(args, "level", "")
	if err != nil {
		return nil, jskernel.Errorf("browser.console %v", err)
	}
	switch strings.ToLower(strings.TrimSpace(level)) {
	case "", "log", "debug", "trace", "info", "warning", "warn", "error", "exception":
	default:
		return nil, jskernel.Errorf("browser.console {level} must be one of log, info, warning, error; got %q", level)
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{
		Action: "console", TabID: row.ID,
		Since: argIntOr(args, "since", 0),
		Level: level,
		Limit: int(argIntOr(args, "limit", 0)),
	})
	if err != nil {
		return nil, err
	}
	return parseDebugJSON(res.Result)
}

// parseDebugJSON decodes a network/console payload. On bad JSON it returns
// the raw text so the model still sees something useful.
// performance reads timing/vitals/resources via the manager, which
// filters resources itself so raw entries never cross evaluate.
func (r *JSRuntime) performance(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{
		Action: "performance", TabID: row.ID,
		URLContains: argStringOr(args, "urlContains", ""),
		Status:      int(argIntOr(args, "minStatus", 0)),
		Limit:       int(argIntOr(args, "limit", 0)),
	})
	if err != nil {
		return nil, err
	}
	return parseDebugJSON(res.Result)
}

func parseDebugJSON(raw string) (any, error) {
	var out map[string]any
	if err := json.Unmarshal([]byte(raw), &out); err != nil {
		return raw, nil
	}
	return out, nil
}

// evaluate runs JavaScript in the target page through the low-level
// run_js action (Agent Browser) and
// returns its stringified result. A throwing script surfaces as an error
// the model can catch and continue from.
func (r *JSRuntime) evaluate(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	script := argStringOr(args, "script", "")
	if script == "" {
		return nil, jskernel.Errorf("browser.evaluate needs {script}")
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "run_js", TabID: row.ID, Script: script})
	if err != nil {
		// callAction wraps as "browser.run_js failed: ..."; the page message
		// is already cleaned manager-side, so unwrap it and drop any host
		// remnant that survived (agent-browser glyph, eval frames).
		msg := strings.TrimPrefix(err.Error(), "browser.run_js failed: ")
		msg = cleanEvalMessage(msg)
		return nil, jskernel.Errorf("%s", msg)
	}
	return res.Result, nil
}

func (r *JSRuntime) click(ctx context.Context, args map[string]any) (any, error) {
	return r.act(ctx, "click", args)
}

func (r *JSRuntime) hover(ctx context.Context, args map[string]any) (any, error) {
	return r.act(ctx, "hover", args)
}

func argFloatPtr(args map[string]any, key string) *float64 {
	switch n := args[key].(type) {
	case float64:
		return &n
	case int64:
		f := float64(n)
		return &f
	case int:
		f := float64(n)
		return &f
	}
	return nil
}

// pointerAction runs a pointer action aimed at a locator or at x/y pixels.
func (r *JSRuntime) pointerAction(ctx context.Context, name, action string, args map[string]any, extra func(*tools.BrowserActionRequest) error) (any, error) {
	req := tools.BrowserActionRequest{Action: action, X: argFloatPtr(args, "x"), Y: argFloatPtr(args, "y")}
	if (req.X == nil) != (req.Y == nil) {
		return nil, jskernel.Errorf("browser.%s needs both x and y", name)
	}
	tabID := argStringOr(args, "tabId", "")
	if req.X == nil {
		selector, ref, resolvedTab, err := r.actionTarget(ctx, name, args)
		if err != nil {
			return nil, err
		}
		req.Selector, req.Ref = selector, ref
		if resolvedTab != "" {
			tabID = resolvedTab
		}
	}
	row, err := r.resolveTarget(ctx, tabID)
	if err != nil {
		return nil, err
	}
	req.TabID = row.ID
	if extra != nil {
		if err := extra(&req); err != nil {
			return nil, err
		}
	}
	r.takeNewTabs()
	if _, err := r.callAction(ctx, req); err != nil {
		return nil, err
	}
	return map[string]any{"tabId": row.ID, "ok": true}, nil
}

func (r *JSRuntime) rightClick(ctx context.Context, args map[string]any) (any, error) {
	return r.pointerAction(ctx, "rightClick", "right_click", args, nil)
}

func (r *JSRuntime) drag(ctx context.Context, args map[string]any) (any, error) {
	return r.pointerAction(ctx, "drag", "drag", args, func(req *tools.BrowserActionRequest) error {
		req.ToX, req.ToY = argFloatPtr(args, "toX"), argFloatPtr(args, "toY")
		req.ToRef, req.ToSelector = argStringOr(args, "toRef", ""), argStringOr(args, "toSelector", "")
		if (req.ToX == nil) != (req.ToY == nil) {
			return jskernel.Errorf("browser.drag needs both toX and toY")
		}
		if req.ToX == nil && strings.TrimSpace(req.ToRef) == "" && strings.TrimSpace(req.ToSelector) == "" {
			return jskernel.Errorf("browser.drag needs a destination: {toSelector}, {toRef} or {toX, toY}")
		}
		return nil
	})
}

func (r *JSRuntime) press(ctx context.Context, args map[string]any) (any, error) {
	key, err := argString(args, "key")
	if err != nil {
		return nil, jskernel.Errorf("browser.press needs {key} such as \"Tab\" or \"Shift+Tab\"")
	}
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	if _, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "press", TabID: row.ID, Key: key}); err != nil {
		return nil, err
	}
	return map[string]any{"tabId": row.ID, "ok": true}, nil
}

func (r *JSRuntime) paste(ctx context.Context, args map[string]any) (any, error) {
	text, ok := args["text"].(string)
	if !ok {
		return nil, jskernel.Errorf("browser.paste needs {text}")
	}
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "paste", TabID: row.ID, Text: text})
	if err != nil {
		return nil, err
	}
	return map[string]any{"tabId": row.ID, "ok": true, "note": lastLine(res.Result)}, nil
}

func lastLine(s string) string {
	lines := strings.Split(strings.TrimSpace(s), "\n")
	for i := len(lines) - 1; i >= 0; i-- {
		if l := strings.TrimSpace(lines[i]); l != "" && !strings.HasPrefix(l, "(Take a new") {
			return l
		}
	}
	return ""
}

func (r *JSRuntime) typeText(ctx context.Context, args map[string]any) (any, error) {
	if _, ok := args["text"]; !ok {
		return nil, jskernel.Errorf("browser.type needs {text} and a target: {ref}, {selector}, {role, name} or {handle}")
	}
	return r.act(ctx, "type", args)
}

// actionTarget resolves what a click/type aims at and which tab it runs on.
// Exactly one target form may be given: a snapshot {ref}, a CSS {selector},
// a {text} locator (click only — type's text is the content), a
// {role, name} locator, or a {handle} from browser.find. Text and role
// locators ride the selector wire field with a text=/role= prefix the driver
// parses.
func (r *JSRuntime) actionTarget(ctx context.Context, action string, args map[string]any) (selector, ref, tabID string, err error) {
	given := make([]string, 0, 5)
	for _, key := range []string{"ref", "selector", "handle", "role"} {
		if _, ok := args[key]; ok {
			given = append(given, key)
		}
	}
	if action == "click" || action == "hover" || action == "rightClick" || action == "drag" || action == "select" || action == "check" || action == "uncheck" || action == "upload" {
		if _, ok := args["text"]; ok {
			given = append(given, "text")
		}
	}
	if len(given) > 1 {
		return "", "", "", jskernel.Errorf("browser.%s takes one target; got %s. Use {ref} from browser.snapshot(), {selector}, {text}, {role, name} or {handle} from browser.find()", action, strings.Join(given, ", "))
	}
	if len(given) == 0 {
		return "", "", "", jskernel.Errorf("browser.%s needs a target: {ref} from browser.snapshot(), {selector}, {text}, {role, name} or {handle} from browser.find()", action)
	}

	switch given[0] {
	case "ref":
		ref = argStringOr(args, "ref", "")
		if strings.TrimSpace(ref) == "" {
			return "", "", "", jskernel.Errorf("browser.%s {ref} must be a non-empty string", action)
		}
	case "selector":
		selector = argStringOr(args, "selector", "")
		if strings.TrimSpace(selector) == "" {
			return "", "", "", jskernel.Errorf("browser.%s {selector} must be a non-empty string", action)
		}
	case "text":
		text := argStringOr(args, "text", "")
		if strings.TrimSpace(text) == "" {
			return "", "", "", jskernel.Errorf("browser.%s {text} must be a non-empty string", action)
		}
		selector = encodeTextLocator(text)
	case "role":
		role := argStringOr(args, "role", "")
		selector, err = encodeRoleLocator(role, argStringOr(args, "name", ""))
		if err != nil {
			return "", "", "", err
		}
	case "handle":
		selector, tabID, err = r.resolveHandle(ctx, argStringOr(args, "handle", ""))
		if err != nil {
			return "", "", "", err
		}
	}
	if tabID == "" {
		tabID = argStringOr(args, "tabId", "")
	}
	return selector, ref, tabID, nil
}

// encodeTextLocator encodes a find-by-text target for the driver.
func encodeTextLocator(text string) string {
	return "text=" + text
}

// roleRe constrains the ARIA role name in a role= locator; anything else
// would be a typo the driver could never match.
var roleRe = regexp.MustCompile(`^[A-Za-z]+$`)

// encodeRoleLocator encodes a find-by-role target for the driver. The name is
// JSON-quoted so quotes, brackets and newlines survive the round trip.
func encodeRoleLocator(role, name string) (string, error) {
	if !roleRe.MatchString(strings.TrimSpace(role)) {
		return "", jskernel.Errorf("{role} must be an ARIA role name like \"button\" or \"link\", got %q", role)
	}
	enc := "role=" + strings.TrimSpace(role)
	if name != "" {
		quoted, marshalErr := json.Marshal(name)
		if marshalErr != nil {
			return "", jskernel.Errorf("{name} could not be encoded: %v", marshalErr)
		}
		enc += "[name=" + string(quoted) + "]"
	}
	return enc, nil
}

// resolveHandle validates a handle id and returns its stored locator and tab.
// The handle is only usable while its tab still shows the URL it was found
// on; a navigation makes it stale so a changed page can never be acted on
// through an old reference.
func (r *JSRuntime) resolveHandle(ctx context.Context, handle string) (selector, tabID string, err error) {
	r.mu.Lock()
	rec, ok := r.handles[handle]
	r.mu.Unlock()
	if !ok {
		return "", "", jskernel.Errorf("unknown handle %q; handles come from browser.find() and are dropped on reset", handle)
	}
	row, rowErr := r.resolveTarget(ctx, rec.tabID)
	if rowErr != nil {
		return "", "", jskernel.Errorf("handle %s is stale: its tab is gone (%v)", handle, rowErr)
	}
	if row.URL != rec.url {
		return "", "", jskernel.Errorf("handle %s is stale: the page navigated from %s to %s. Call browser.find() again", handle, rec.url, row.URL)
	}
	return rec.selector, rec.tabID, nil
}

// actText picks the wire Text: for select it is the {value} (never the {text}
// locator); otherwise the {text} argument.
func actText(action string, args map[string]any, selector string) string {
	if action == "select" {
		return argStringOr(args, "value", "")
	}
	return argStringOr(args, "text", "")
}

// act is click and type: a locator target, an optional submit for type, and
// the tab identity read back fresh from the desktop afterwards.
func (r *JSRuntime) act(ctx context.Context, action string, args map[string]any) (any, error) {
	selector, ref, tabID, err := r.actionTarget(ctx, action, args)
	if err != nil {
		return nil, err
	}
	row, err := r.resolveTarget(ctx, tabID)
	if err != nil {
		return nil, err
	}
	req := tools.BrowserActionRequest{
		Action: action, TabID: row.ID, Ref: ref, Selector: selector,
		Text: actText(action, args, selector), Submit: argBoolOr(args, "submit", false),
		AcceptDialog: argBoolOr(args, "acceptDialog", false),
	}
	r.takeNewTabs()
	clicking := action == "click"
	before := ""
	if clicking {
		before = r.domSig(ctx, row.ID)
	}
	if _, err := r.callAction(ctx, req); err != nil {
		return nil, err
	}
	// The action may have navigated; read the live identity rather than
	// trusting the tab's pre-action URL.
	if fresh, err := r.tabsJSON(ctx); err == nil {
		for _, candidate := range fresh {
			if candidate.ID == row.ID {
				row = candidate
				break
			}
		}
	}
	out := withStatus(map[string]any{"tabId": row.ID, "url": row.URL, "title": row.Title}, row.Status)
	opened := r.takeNewTabs()
	if len(opened) > 0 {
		out["newTabs"] = opened
	}
	if clicking && before != "" {
		changed := before != r.domSig(ctx, row.ID)
		out["pageChanged"] = changed
		if !changed && len(opened) == 0 {
			r.addNote("the click did not change the page (no markup, URL or new tab change yet); it may be async, so try browser.waitFor({stable: true}) before concluding nothing happened")
		}
	}
	return out, nil
}

var mutatingCall = regexp.MustCompile(`\.(click|type|press|paste|drag|rightClick|hover|evaluate|paginate|scroll|select|check|uncheck|emulate|upload|back|forward|reload|goto|open)\s*\(`)

// ReadOnlyCode reports whether a browser call's code only observes pages, so
// it is safe to run before the agent has read the skill.
func ReadOnlyCode(arguments json.RawMessage) bool {
	var in browserInput
	if err := json.Unmarshal(arguments, &in); err != nil || strings.TrimSpace(in.Code) == "" {
		return false
	}
	return !mutatingCall.MatchString(in.Code)
}

// domSig is a cheap fingerprint of the page, "" when it cannot be read.
func (r *JSRuntime) domSig(ctx context.Context, tabID string) string {
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "domsig", TabID: tabID})
	if err != nil {
		return ""
	}
	return res.Result
}

func (r *JSRuntime) addNote(note string) {
	r.mu.Lock()
	r.notes = append(r.notes, note)
	r.mu.Unlock()
}

func (r *JSRuntime) waitFor(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	selector := argStringOr(args, "selector", "")
	text := argStringOr(args, "text", "")
	url := argStringOr(args, "url", "")
	networkIdle, err := argBoolStrict(args, "networkIdle", false)
	if err != nil {
		return nil, jskernel.Errorf("browser.waitFor %v", err)
	}
	stable, err := argBoolStrict(args, "stable", false)
	if err != nil {
		return nil, jskernel.Errorf("browser.waitFor %v", err)
	}
	response, err := argStringStrict(args, "response", "")
	if err != nil {
		return nil, jskernel.Errorf("browser.waitFor %v", err)
	}
	if selector == "" && text == "" && url == "" && !networkIdle && !stable && response == "" {
		return nil, jskernel.Errorf("browser.waitFor needs at least one of {selector}, {text}, {url}, {networkIdle}, {stable} or {response}")
	}
	timeoutMs := int(argIntOr(args, "timeoutMs", defaultWaitTimeoutMs))
	if timeoutMs <= 0 {
		timeoutMs = defaultWaitTimeoutMs
	}
	if timeoutMs > maxWaitTimeoutMs {
		timeoutMs = maxWaitTimeoutMs
	}
	if _, err := r.callAction(ctx, tools.BrowserActionRequest{
		Action: "wait_for", TabID: row.ID, Selector: selector, Text: text,
		URLContains: url, TimeoutMs: timeoutMs, WaitNetworkIdle: networkIdle, WaitStable: stable, WaitResponse: response,
	}); err != nil {
		return nil, err
	}
	// The condition may coincide with a navigation; report live identity.
	if fresh, err := r.tabsJSON(ctx); err == nil {
		for _, candidate := range fresh {
			if candidate.ID == row.ID {
				row = candidate
				break
			}
		}
	}
	return map[string]any{"ok": true, "tabId": row.ID, "url": row.URL, "title": row.Title}, nil
}

// extract runs one scoped structured extraction on the tab: items matching
// `items` inside `scope`, each reduced to `fields`. One host call per page —
// the engine does the element work in-page, so extracting 30 offers does not
// cost 30 round-trips.
func (r *JSRuntime) extract(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	spec, err := extractSpec(args)
	if err != nil {
		return nil, err
	}
	return r.extractOn(ctx, row.ID, spec)
}

// extractSpec validates the extract arguments into the JSON spec the driver
// runs. Shape errors name the offending key; the driver only sees valid specs.
func extractSpec(args map[string]any) ([]byte, error) {
	spec := map[string]any{}
	if scope := argStringOr(args, "scope", ""); scope != "" {
		spec["scope"] = scope
	}
	if items := argStringOr(args, "items", ""); items != "" {
		spec["items"] = items
	}
	if raw, ok := args["fields"]; ok {
		fields, err := validateFields(raw)
		if err != nil {
			return nil, err
		}
		spec["fields"] = fields
	}
	if limit := argIntOr(args, "limit", 0); limit > 0 {
		if limit > maxExtractItems {
			limit = maxExtractItems
		}
		spec["limit"] = limit
	}
	if argBoolOr(args, "waitForNew", false) {
		spec["waitForNew"] = true
		if waitMs := argIntOr(args, "waitMs", 0); waitMs > 0 {
			if waitMs > maxExtractWaitMs {
				waitMs = maxExtractWaitMs
			}
			spec["waitMs"] = waitMs
		}
	}
	raw, err := json.Marshal(spec)
	if err != nil {
		return nil, jskernel.Errorf("browser.extract spec could not be encoded: %v", err)
	}
	return raw, nil
}

// extract field-spec limits: how many fields one extract may define, and how
// long the driver may wait for a page's items to change (waitForNew).
const (
	maxExtractItems  = 200
	maxExtractFields = 16
	maxExtractWaitMs = 15000
)

// fieldSpecKeys are the keys a field spec object may take.
var fieldSpecKeys = []string{"selector", "attribute", "all", "optional", "trim"}

// validateFields checks the `fields` map: every value is a CSS selector
// string or an object with `selector` (required) plus `attribute`, `all`,
// `optional`, `trim`. Unknown keys inside a field spec are refused, like
// method arguments are.
func validateFields(raw any) (map[string]any, error) {
	fields, ok := raw.(map[string]any)
	if !ok {
		return nil, jskernel.Errorf("browser.extract {fields} must be an object of {name: selector or {selector, attribute, all, optional, trim}}")
	}
	if len(fields) > maxExtractFields {
		return nil, jskernel.Errorf("browser.extract takes at most %d fields, got %d", maxExtractFields, len(fields))
	}
	for name, value := range fields {
		if text, isString := value.(string); isString {
			if strings.TrimSpace(text) == "" {
				return nil, jskernel.Errorf("field %q has an empty selector", name)
			}
			continue
		}
		spec, isMap := value.(map[string]any)
		if !isMap {
			return nil, jskernel.Errorf("field %q must be a selector string or an object", name)
		}
		for key := range spec {
			known := false
			for _, allowed := range fieldSpecKeys {
				if key == allowed {
					known = true
					break
				}
			}
			if !known {
				return nil, jskernel.Errorf("field %q takes: %s", name, strings.Join(fieldSpecKeys, ", "))
			}
		}
		selector, hasSelector := spec["selector"].(string)
		if !hasSelector || strings.TrimSpace(selector) == "" {
			return nil, jskernel.Errorf("field %q needs a {selector}", name)
		}
	}
	return fields, nil
}

// extractOn sends one extract action and decodes the driver's JSON result.
// A non-JSON reply is the driver's plain-text failure (no scope match, an
// invalid selector) and throws with that message.
func (r *JSRuntime) extractOn(ctx context.Context, tabID string, spec []byte) (map[string]any, error) {
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "extract", TabID: tabID, Script: string(spec)})
	if err != nil {
		return nil, err
	}
	if !strings.HasPrefix(strings.TrimSpace(res.Result), "{") {
		return nil, jskernel.Errorf("browser.extract: %s", res.Result)
	}
	var decoded map[string]any
	if err := json.Unmarshal([]byte(res.Result), &decoded); err != nil {
		return nil, jskernel.Errorf("browser.extract could not read its result: %v", err)
	}
	return decoded, nil
}

// scroll scrolls the page. Direction is up, down, top or bottom; amount is
// the pixel distance for up/down (default: most of a viewport).
func (r *JSRuntime) scroll(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	direction := argStringOr(args, "direction", "down")
	switch direction {
	case "up", "down", "top", "bottom":
	default:
		return nil, jskernel.Errorf("browser.scroll {direction} must be up, down, top or bottom, got %q", direction)
	}
	spec := map[string]any{"direction": direction}
	if amount := argIntOr(args, "amount", 0); amount > 0 {
		if amount > 20000 {
			amount = 20000
		}
		spec["amount"] = amount
	}
	raw, err := json.Marshal(spec)
	if err != nil {
		return nil, jskernel.Errorf("browser.scroll spec could not be encoded: %v", err)
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "scroll", TabID: row.ID, Script: string(raw)})
	if err != nil {
		return nil, err
	}
	if !strings.HasPrefix(strings.TrimSpace(res.Result), "{") {
		return nil, jskernel.Errorf("browser.scroll: %s", res.Result)
	}
	var decoded map[string]any
	if err := json.Unmarshal([]byte(res.Result), &decoded); err != nil {
		return nil, jskernel.Errorf("browser.scroll could not read its result: %v", err)
	}
	decoded["tabId"] = row.ID
	return decoded, nil
}

// paginate walks a paginated list: extract each page, click the next
// control, repeat. Stops on the page budget, a missing/disabled next
// control, a page that never changes after the click, or the item/byte caps.
// Items are deduplicated by href when a field of that name exists, else by
// their full content.
func (r *JSRuntime) paginate(ctx context.Context, args map[string]any) (any, error) {
	itemSelector := argStringOr(args, "itemSelector", "")
	if strings.TrimSpace(itemSelector) == "" {
		return nil, jskernel.Errorf("browser.paginate needs {itemSelector, next, extract}; next is the next-page control ({text}, {selector} or {role, name}) and extract the per-item fields")
	}
	next, ok := args["next"].(map[string]any)
	if !ok {
		return nil, jskernel.Errorf("browser.paginate needs {next}: the next-page control as {text}, {selector} or {role, name}")
	}
	rawFields, hasFields := args["extract"]
	if !hasFields {
		return nil, jskernel.Errorf("browser.paginate needs {extract}: the per-item fields, same shape as browser.extract's {fields}")
	}
	fields, err := validateFields(rawFields)
	if err != nil {
		return nil, err
	}
	for key := range next {
		switch key {
		case "text", "selector", "role", "name":
		default:
			return nil, jskernel.Errorf("browser.paginate {next} takes: text, selector, role, name")
		}
	}
	maxPages := int(argIntOr(args, "maxPages", defaultPaginatePages))
	if maxPages < 1 {
		maxPages = 1
	}
	if maxPages > maxPaginatePages {
		maxPages = maxPaginatePages
	}
	scope := argStringOr(args, "scope", "")

	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}

	var (
		all       = []any{}
		seen      = map[string]bool{}
		warnings  []string
		pages     int
		truncated bool
		partial   bool
		totalSize int
	)
	for page := 1; page <= maxPages && !truncated; page++ {
		specArgs := map[string]any{"items": itemSelector, "fields": fields, "limit": int64(paginatePerPageLimit)}
		if scope != "" {
			specArgs["scope"] = scope
		}
		if page > 1 {
			// After the click: give the new page up to the wait budget to
			// appear instead of polling with host calls.
			specArgs["waitForNew"] = true
			specArgs["waitMs"] = int64(paginateWaitMs)
		}
		spec, specErr := extractSpec(specArgs)
		if specErr != nil {
			return nil, specErr
		}
		result, extractErr := r.extractOn(ctx, row.ID, spec)
		if extractErr != nil {
			if page == 1 {
				return nil, extractErr
			}
			warnings = append(warnings, fmt.Sprintf("stopped on page %d: %v", page, extractErr))
			break
		}
		if unchanged, _ := result["unchanged"].(bool); unchanged {
			warnings = append(warnings, fmt.Sprintf("page %d did not change after clicking next; stopped", page))
			break
		}
		items, _ := result["items"].([]any)
		if page == 1 && len(items) == 0 {
			return nil, jskernel.Errorf("browser.paginate: no visible match for {itemSelector} %s", itemSelector)
		}
		if cut, _ := result["truncated"].(bool); cut || len(items) >= paginatePerPageLimit {
			partial = true
			warnings = append(warnings, fmt.Sprintf("page %d may have more rows than the %d returned", page, len(items)))
		}
		fresh := 0
		for _, item := range items {
			key := dedupeKey(item)
			if seen[key] {
				continue
			}
			seen[key] = true
			itemJSON, marshalErr := json.Marshal(item)
			if marshalErr != nil {
				continue
			}
			if len(all) >= maxPaginateItems || totalSize+len(itemJSON) > maxPaginateBytes {
				truncated = true
				break
			}
			all = append(all, item)
			totalSize += len(itemJSON)
			fresh++
		}
		pages++
		if truncated {
			warnings = append(warnings, fmt.Sprintf("stopped at %d items or %d bytes", maxPaginateItems, maxPaginateBytes))
			break
		}
		if page == maxPages {
			if r.hasNextPage(ctx, row.ID, next) {
				truncated = true
				warnings = append(warnings, fmt.Sprintf("stopped at maxPages (%d); more pages may follow", maxPages))
			}
			break
		}
		if fresh == 0 {
			// This page repeated the last one exactly: further clicks would
			// only loop the same content.
			warnings = append(warnings, fmt.Sprintf("page %d repeated the previous page; stopped", page))
			break
		}
		clickArgs := map[string]any{"tabId": row.ID}
		for _, key := range []string{"text", "selector", "role", "name"} {
			if value, ok := next[key]; ok {
				clickArgs[key] = value
			}
		}
		if _, clickErr := r.act(ctx, "click", clickArgs); clickErr != nil {
			warnings = append(warnings, fmt.Sprintf("no next control after page %d: %v", page, clickErr))
			break
		}
	}
	out := map[string]any{"items": all, "pages": pages, "truncated": truncated || partial}
	if len(warnings) > 0 {
		out["warnings"] = warnings
	}
	return out, nil
}

// hasNextPage reports whether the next control is still usable. Only a clear
// "not there" or "disabled" counts as the end; any other failure leaves the
// question open, and claiming the list is complete would hide missing rows.
func (r *JSRuntime) hasNextPage(ctx context.Context, tabID string, next map[string]any) bool {
	selector, err := findLocator(next)
	if err != nil {
		return true
	}
	disabled, err := r.locate(ctx, tabID, selector)
	if err != nil {
		return !strings.Contains(err.Error(), "No visible match")
	}
	return !disabled
}

// dedupeKey prefers an href field (the same product on two pages is one
// item), falling back to the item's full content.
func dedupeKey(item any) string {
	if obj, ok := item.(map[string]any); ok {
		if href, ok := obj["href"].(string); ok && href != "" {
			return "href:" + href
		}
	}
	raw, err := json.Marshal(item)
	if err != nil {
		return fmt.Sprintf("%v", item)
	}
	return string(raw)
}

// find resolves a locator now and returns a handle that can be re-resolved
// on later calls ({handle: "h1"} in click/type). The handle survives
// re-renders (the driver re-runs the find) but not navigation: the tab must
// still show the URL it was found on.
func (r *JSRuntime) find(ctx context.Context, args map[string]any) (any, error) {
	selector, err := findLocator(args)
	if err != nil {
		return nil, err
	}
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	if _, err := r.locate(ctx, row.ID, selector); err != nil {
		return nil, err
	}
	target := describeLocator(args, selector)

	r.mu.Lock()
	if len(r.handles) >= maxHandles {
		r.mu.Unlock()
		return nil, jskernel.Errorf("too many live handles (%d); they are dropped on reset", maxHandles)
	}
	if r.handles == nil {
		r.handles = map[string]handleRec{}
	}
	r.nextHandle++
	id := fmt.Sprintf("h%d", r.nextHandle)
	r.handles[id] = handleRec{selector: selector, tabID: row.ID, url: row.URL, target: target}
	r.mu.Unlock()
	return map[string]any{"handle": id, "tabId": row.ID, "url": row.URL, "target": target}, nil
}

// locatedElement is what the driver reports for a locate: the element label,
// whether it is disabled, its viewport box (when measured), and whether that
// box had to be clamped to what the viewport shows.
type locatedElement struct {
	Label    string             `json:"label"`
	Disabled bool               `json:"disabled"`
	Rect     *tools.BrowserClip `json:"rect,omitempty"`
	Clamped  bool               `json:"clamped,omitempty"`
}

// locateEl resolves a locator (selector xor ref) to its element, reporting
// the viewport box the driver measured after scrolling it into view.
func (r *JSRuntime) locateEl(ctx context.Context, tabID, selector, ref string) (locatedElement, error) {
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "locate", TabID: tabID, Selector: selector, Ref: ref})
	if err != nil {
		return locatedElement{}, err
	}
	var found locatedElement
	if err := json.Unmarshal([]byte(res.Result), &found); err != nil {
		return locatedElement{}, jskernel.Errorf("browser could not read the located element: %v", err)
	}
	return found, nil
}

// locate checks that a locator matches a visible element, without acting on
// it, and reports whether that element is disabled.
func (r *JSRuntime) locate(ctx context.Context, tabID, selector string) (disabled bool, err error) {
	found, err := r.locateEl(ctx, tabID, selector, "")
	if err != nil {
		return false, err
	}
	return found.Disabled, nil
}

// findLocator encodes a browser.find target: one of {text}, {selector} or
// {role, name}. Refs are deliberately not findable — they already identify
// one element, but die at navigation, which is what find exists to fix.
func findLocator(args map[string]any) (string, error) {
	text, hasText := args["text"]
	selector, hasSelector := args["selector"]
	role, hasRole := args["role"]
	given := 0
	for _, ok := range []bool{hasText, hasSelector, hasRole} {
		if ok {
			given++
		}
	}
	if given > 1 {
		return "", jskernel.Errorf("browser.find takes one target: {text}, {selector} or {role, name}")
	}
	if hasText {
		value, isString := text.(string)
		if !isString || strings.TrimSpace(value) == "" {
			return "", jskernel.Errorf("browser.find {text} must be a non-empty string")
		}
		return encodeTextLocator(value), nil
	}
	if hasSelector {
		value, isString := selector.(string)
		if !isString || strings.TrimSpace(value) == "" {
			return "", jskernel.Errorf("browser.find {selector} must be a non-empty string")
		}
		return value, nil
	}
	if hasRole {
		value, isString := role.(string)
		if !isString {
			return "", jskernel.Errorf("browser.find {role} must be an ARIA role name")
		}
		return encodeRoleLocator(value, argStringOr(args, "name", ""))
	}
	return "", jskernel.Errorf("browser.find needs a target: {text}, {selector} or {role, name}")
}

// describeLocator renders what a handle points at, for the find result.
func describeLocator(args map[string]any, selector string) string {
	if text, ok := args["text"].(string); ok && text != "" {
		return fmt.Sprintf("text %q", text)
	}
	if role, ok := args["role"].(string); ok && role != "" {
		name, _ := args["name"].(string)
		return fmt.Sprintf("%s %q", role, name)
	}
	return "selector " + selector
}

// close closes one kernel-owned tab. A tab the kernel did not open is an
// error: closing user tabs is what the low-level browser tool is for.
// selectEl/checkEl/uncheckEl/upload share act() plumbing; select carries
// its value in Text (see actText).
func (r *JSRuntime) selectEl(ctx context.Context, args map[string]any) (any, error) {
	if _, err := argString(args, "value"); err != nil {
		return nil, jskernel.Errorf("browser.select needs {value} and a target: {ref}, {selector}, {text}, {role, name} or {handle}")
	}
	return r.act(ctx, "select", args)
}

func (r *JSRuntime) checkEl(ctx context.Context, args map[string]any) (any, error) {
	return r.act(ctx, "check", args)
}

func (r *JSRuntime) uncheckEl(ctx context.Context, args map[string]any) (any, error) {
	return r.act(ctx, "uncheck", args)
}

func (r *JSRuntime) upload(ctx context.Context, args map[string]any) (any, error) {
	raw, ok := args["files"].([]any)
	if !ok || len(raw) == 0 {
		return nil, jskernel.Errorf("browser.upload needs {files: [path, ...]} (server-local paths) and a target: {ref}, {selector}, {text}, {role, name} or {handle}")
	}
	files := make([]string, 0, len(raw))
	for _, item := range raw {
		s, isString := item.(string)
		if !isString || strings.TrimSpace(s) == "" {
			return nil, jskernel.Errorf("browser.upload {files} must be non-empty path strings")
		}
		files = append(files, s)
	}
	selector, ref, tabID, err := r.actionTarget(ctx, "upload", args)
	if err != nil {
		return nil, err
	}
	row, err := r.resolveTarget(ctx, tabID)
	if err != nil {
		return nil, err
	}
	if _, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "upload", TabID: row.ID, Ref: ref, Selector: selector, Files: files}); err != nil {
		return nil, err
	}
	return map[string]any{"tabId": row.ID, "ok": true, "files": len(files)}, nil
}

func (r *JSRuntime) historyNav(ctx context.Context, action string, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	if _, err := r.callAction(ctx, tools.BrowserActionRequest{Action: action, TabID: row.ID}); err != nil {
		return nil, err
	}
	if fresh, err := r.tabsJSON(ctx); err == nil {
		for _, candidate := range fresh {
			if candidate.ID == row.ID {
				row = candidate
				break
			}
		}
	}
	return withStatus(map[string]any{"tabId": row.ID, "url": row.URL, "title": row.Title}, row.Status), nil
}

func (r *JSRuntime) back(ctx context.Context, args map[string]any) (any, error) {
	return r.historyNav(ctx, "back", args)
}

func (r *JSRuntime) forward(ctx context.Context, args map[string]any) (any, error) {
	return r.historyNav(ctx, "forward", args)
}

func (r *JSRuntime) reload(ctx context.Context, args map[string]any) (any, error) {
	return r.historyNav(ctx, "reload", args)
}

func (r *JSRuntime) readPage(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	selector := ""
	if argBoolOr(args, "outline", false) {
		selector = "outline"
	} else {
		selector = argStringOr(args, "filter", "")
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "read", TabID: row.ID, Selector: selector})
	if err != nil {
		return nil, err
	}
	return res.Result, nil
}

func (r *JSRuntime) diffPage(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "diff", TabID: row.ID})
	if err != nil {
		return nil, err
	}
	return res.Result, nil
}

func (r *JSRuntime) pdf(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	res, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "pdf", TabID: row.ID})
	if err != nil {
		return nil, err
	}
	if res.ImageBase64 == "" {
		return nil, jskernel.Errorf("browser.pdf returned no document data")
	}
	_, title, liveURL := parseHeader(res.Result)
	if liveURL == "" {
		liveURL = row.URL
	}
	if title == "" {
		title = row.Title
	}
	return map[string]any{
		"tabId": row.ID, "url": liveURL, "title": title,
		"image": map[string]any{"type": "image", "data": res.ImageBase64, "mimeType": "application/pdf"},
	}, nil
}

func (r *JSRuntime) emulate(ctx context.Context, args map[string]any) (any, error) {
	row, err := r.resolveTarget(ctx, argStringOr(args, "tabId", ""))
	if err != nil {
		return nil, err
	}
	req := tools.BrowserActionRequest{Action: "emulate", TabID: row.ID}
	applied := false
	if raw, ok := args["viewport"]; ok {
		m, _ := raw.(map[string]any)
		w, h := argFloatPtr(m, "width"), argFloatPtr(m, "height")
		if w == nil || h == nil || *w <= 0 || *h <= 0 {
			return nil, jskernel.Errorf("browser.emulate {viewport} needs positive numeric width and height")
		}
		req.ViewportW, req.ViewportH = int(*w), int(*h)
		if s := argFloatPtr(m, "scale"); s != nil {
			req.ViewportScale = *s
		}
		applied = true
	}
	if d := strings.TrimSpace(argStringOr(args, "device", "")); d != "" {
		req.Device = d
		applied = true
	}
	if media := strings.TrimSpace(argStringOr(args, "media", "")); media != "" {
		req.Media = media
		applied = true
	}
	if raw, ok := args["geo"]; ok {
		m, _ := raw.(map[string]any)
		lat, lng := argFloatPtr(m, "lat"), argFloatPtr(m, "lng")
		if lat == nil || lng == nil {
			return nil, jskernel.Errorf("browser.emulate {geo} needs numeric lat and lng")
		}
		req.GeoLat, req.GeoLng, req.HasGeo = *lat, *lng, true
		applied = true
	}
	if _, ok := args["offline"]; ok {
		off, err := argBoolStrict(args, "offline", false)
		if err != nil {
			return nil, jskernel.Errorf("browser.emulate %v", err)
		}
		req.Offline = &off
		applied = true
	}
	if raw, ok := args["headers"]; ok {
		headersRaw, err := json.Marshal(raw)
		if err != nil {
			return nil, jskernel.Errorf("browser.emulate {headers} could not be encoded: %v", err)
		}
		req.Headers = string(headersRaw)
		applied = true
	}
	if raw, ok := args["credentials"]; ok {
		m, _ := raw.(map[string]any)
		user := argStringOr(m, "username", "")
		pass := argStringOr(m, "password", "")
		if user == "" && pass == "" {
			return nil, jskernel.Errorf("browser.emulate {credentials} needs {username, password}")
		}
		req.CredsUser, req.CredsPass = user, pass
		applied = true
	}
	if !applied {
		return nil, jskernel.Errorf("browser.emulate needs at least one of {viewport}, {device}, {media}, {geo}, {offline}, {headers} or {credentials}")
	}
	res, err := r.callAction(ctx, req)
	if err != nil {
		return nil, err
	}
	return map[string]any{"tabId": row.ID, "ok": true, "note": lastLine(res.Result)}, nil
}

func (r *JSRuntime) close(ctx context.Context, args map[string]any) (any, error) {
	tabID := argStringOr(args, "tabId", "")
	if tabID == "" {
		tabID = r.activeTabID()
	}
	if tabID == "" {
		return nil, jskernel.Errorf("browser.close needs {tabId} when no tab is active; open tabs are listed by browser.tabs()")
	}
	if !r.manager.isOwned(r.session, tabID) {
		return nil, jskernel.Errorf("tab %s was not opened by this kernel; only tabs from browser.open() can be closed here", tabID)
	}
	if _, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "close_tab", TabID: tabID}); err != nil {
		return nil, err
	}
	r.manager.forgetTab(r.session, tabID)
	r.mu.Lock()
	for id, rec := range r.handles {
		if rec.tabID == tabID {
			delete(r.handles, id)
		}
	}
	r.mu.Unlock()
	if r.activeTabID() == tabID {
		r.setActive("")
	}
	return map[string]any{"closed": 1, "tabId": tabID}, nil
}

// closeAll closes every kernel-owned tab and keeps the runtime: variables
// survive, page references (handles included) do not.
func (r *JSRuntime) closeAll(ctx context.Context, args map[string]any) (any, error) {
	owned := r.manager.ownedTabs(r.session)
	var warnings []string
	closed := 0
	for _, tabID := range owned {
		if _, err := r.callAction(ctx, tools.BrowserActionRequest{Action: "close_tab", TabID: tabID}); err != nil {
			warnings = append(warnings, err.Error())
			continue
		}
		r.manager.forgetTab(r.session, tabID)
		closed++
	}
	r.mu.Lock()
	r.handles = nil
	r.mu.Unlock()
	if r.activeTabID() != "" && !r.manager.isOwned(r.session, r.activeTabID()) {
		r.setActive("")
	}
	out := map[string]any{"closed": closed}
	if len(warnings) > 0 {
		out["warnings"] = warnings
	}
	return out, nil
}

// --- argument helpers -------------------------------------------------------

func argString(args map[string]any, key string) (string, error) {
	value, ok := args[key]
	if !ok {
		return "", fmt.Errorf("missing %q", key)
	}
	text, ok := value.(string)
	if !ok || strings.TrimSpace(text) == "" {
		return "", fmt.Errorf("%q must be a non-empty string", key)
	}
	return text, nil
}

func argStringOr(args map[string]any, key, fallback string) string {
	if value, ok := args[key]; ok {
		if text, ok := value.(string); ok {
			return text
		}
	}
	return fallback
}

// cleanEvalMessage reduces an evaluate failure to its first meaningful
// line: host prefixes and stack frames stripped, page text kept.
func cleanEvalMessage(msg string) string {
	for _, line := range strings.Split(msg, "\n") {
		line = strings.TrimSpace(line)
		if line == "" {
			continue
		}
		if strings.HasPrefix(line, "at ") && (strings.Contains(line, "eval") || strings.Contains(line, "init") || strings.Contains(line, ".js") || strings.Contains(line, "<anonymous>")) {
			continue
		}
		for {
			stripped := false
			for _, p := range []string{"✗ Evaluation error: ", "Evaluation error: ", "✗ ", "Error: ", "SyntaxError: ", "TypeError: ", "ReferenceError: "} {
				if strings.HasPrefix(line, p) {
					line = strings.TrimSpace(strings.TrimPrefix(line, p))
					stripped = true
				}
			}
			if !stripped {
				break
			}
		}
		if line != "" {
			if len(line) > 500 {
				line = line[:500]
			}
			return line
		}
	}
	msg = strings.TrimSpace(msg)
	if len(msg) > 500 {
		msg = msg[:500]
	}
	return msg
}

// argBoolStrict requires a real boolean when the key is present, so a
// mistyped value ("yes", 1) names the argument instead of silently
// degrading to the fallback.
func argBoolStrict(args map[string]any, key string, fallback bool) (bool, error) {
	value, ok := args[key]
	if !ok {
		return fallback, nil
	}
	b, ok := value.(bool)
	if !ok {
		return false, fmt.Errorf("%q must be a boolean", key)
	}
	return b, nil
}

// argStringStrict requires a string when the key is present.
func argStringStrict(args map[string]any, key string, fallback string) (string, error) {
	value, ok := args[key]
	if !ok {
		return fallback, nil
	}
	s, ok := value.(string)
	if !ok {
		return "", fmt.Errorf("%q must be a string", key)
	}
	return s, nil
}

func argBoolOr(args map[string]any, key string, fallback bool) bool {
	if value, ok := args[key]; ok {
		if b, ok := value.(bool); ok {
			return b
		}
	}
	return fallback
}

func argIntOr(args map[string]any, key string, fallback int64) int64 {
	if value, ok := args[key]; ok {
		switch n := value.(type) {
		case int64:
			return n
		case float64:
			return int64(n)
		case int:
			return int64(n)
		}
	}
	return fallback
}

// parseHeader reads the desktop's "Tab: <id>\nTitle: <t>\nURL: <u>" action
// header. Parsing our own wire text is the one place the kernel leans on the
// desktop's result format; the navigate result has no structured alternative.
func parseHeader(text string) (tabID, title, url string) {
	inTitle := false
	var titleParts []string
	for _, line := range strings.Split(text, "\n") {
		switch {
		case strings.HasPrefix(line, "Tab: "):
			tabID = strings.TrimSpace(strings.TrimPrefix(line, "Tab: "))
		case strings.HasPrefix(line, "Title: "):
			titleParts = append(titleParts, strings.TrimPrefix(line, "Title: "))
			inTitle = true
		case strings.HasPrefix(line, "URL: "):
			url = strings.TrimSpace(strings.TrimPrefix(line, "URL: "))
			inTitle = false
		case inTitle:
			titleParts = append(titleParts, line)
		}
	}
	return tabID, strings.Join(titleParts, "\n"), url
}

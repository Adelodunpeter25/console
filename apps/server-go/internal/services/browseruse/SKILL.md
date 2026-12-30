# Browser use

You drive the app's built-in browser (Agent Browser engine) through the `browser` object.
One `browser` tool call can navigate, wait, extract, and loop; variables
persist between calls until reset. Use it for research, extraction,
navigation, search, filtering, bounded pagination — and for one-off page
actions too, since every low-level operation is a method here.

## Calling

- Methods wait for their result, and modern JavaScript features such as
  `async`, `await`, and Promises are supported.
- The **final expression is the result**. No top-level `return`; `print()`
  narrates intermediate values.
- Every method takes **one object**: `browser.open({url: "..."})`, never
  positional values. Unknown keys are refused with the accepted list, so a
  typo fails loudly. A failure throws; catch it only when a fallback makes
  sense.
- `browser.evaluate({script})` runs JavaScript in the page and returns
  its stringified result (capped at 30k chars). Scripts may use top-level
  `return` and `await`; they are wrapped automatically. Use it to read page
  state no method above can express; prefer the methods above when they can.
- Forms: `browser.select({selector, value})` picks a dropdown option by value
  or visible label; `browser.check(...)` / `browser.uncheck(...)` toggle
  checkboxes. Same target forms as click.
- Emulation: `browser.emulate({viewport: {width, height, scale}, device, media, geo, offline, headers, credentials})`
  applies only the fields given to the tab (responsive/dark-mode testing).
  `media` takes `"dark"`, `"light"` and/or `"reduced-motion"`; `credentials`
  is `{username, password}` for HTTP basic auth and is never echoed back.
- `browser.back()`, `browser.forward()`, `browser.reload()` move through
  history. `browser.read({outline: true})` reads the rendered page as
  markdown; `{filter: "text"}` keeps matching sections. `browser.diff()`
  diffs the accessibility tree against the last snapshot.
- `browser.pdf()` saves the page as a PDF (image object with mimeType
  `application/pdf`). `browser.upload({selector, files: [path]})` uploads
  files that live on this server (not chat attachments) into a file input.
- Snapshots accept `{urls: true}` (link hrefs), `{depth: n}`, and
  `{delta: true}` (only what changed since the last snapshot; add
  `{full: true}` to force a fresh full tree). Screenshots accept
  `{annotate: true}` (numbered labels matching snapshot refs, with a
  legend) and `{ifChanged: true}` (skip an unchanged capture).
- `browser.hover({role, name})` (or ref, selector, text, handle) moves the real
  pointer over an element, so CSS `:hover` styles and hover menus show.
  Snapshot or screenshot afterwards to see what appeared.
- Real input: `rightClick`, `drag` (text selection or drag and drop, from a
  locator or `x`/`y` pixels to `toSelector`/`toX`/`toY`), `press({key: "Shift+Tab"})`
  for keys and shortcuts, and `paste({text})` for a real paste event into the
  focused element. `screenshot({clip: {x, y, width, height}})` captures a region;
  `screenshot({selector})` (or `{ref}`, `{text}`, `{role, name}`, `{handle}`) captures
  just that element, scrolling it into view first. The capture modes (locator,
  `clip`, `fullPage`) are mutually exclusive.
- After a click, `browser.waitFor({stable: true})` waits for the page markup to stop changing; use it instead of fixed sleeps. `click` reports `pageChanged` and notes when nothing changed yet.
- `browser.waitFor({networkIdle: true})` waits for in-flight requests to
  settle; `{response: "/api/"}` waits for a matching request to complete.
  Both combine with the selector/text/url conditions (all must hold), and
  timeouts name what was still pending.
- Page dialogs are answered for you and reported as a `Note`: alerts are
  accepted, `confirm` and `prompt` are dismissed. Pass
  `acceptDialog: true` to the click that opens one to answer OK, and only when
  the user asked for exactly what the dialog confirms; otherwise ask first.
- `open` and `goto` return the HTTP `status`. A missing page still opens, so
  check for 404 or 500 before trusting what it says.
- To measure load time, call `browser.performance()` rather than timing with `evaluate`; it reads timing, Web Vitals and slowest resources;
  `browser.screenshot({fullPage: true})` captures beyond the viewport.
  A screenshot returns ONE object `{tabId, url, title, width, height, clip?, image}`
  where `image` is `{type: "image", data, mimeType}` — make the call the final
  expression so the picture reaches you, and keep the object in a variable when you
  need it again: `var shot = browser.screenshot({selector: ".card"})`, then
  `shot.image`. To show a screenshot to the user, call `showMedia(shot.image)`
  yourself (add `{title}` as a second argument if you want one); screenshots never
  display on their own. A `warning` field (and a matching `Note`) means the capture
  came back tiny or clamped — likely a hidden/template target; retry with a visible
  selector, ref or handle instead of trusting the picture.
- `browser.network()` and `browser.console()` read requests and console
  output/errors captured since page load; pass a previous read's `next`
  as `since` to poll incrementally. Failed requests and page errors during
  an action are also surfaced automatically as `Note`s. Headers are
  credential-redacted and bodies are not included.
- Only `http` and `https` pages open; local files are refused.
- Traces are off by default: successful calls are quiet. Add `trace: true` to
  any browser call to include the action trace; failed calls include it automatically.
- **Never** complete a purchase, send a message or email, change
  account/security settings, download or install anything, delete data, or
  accept terms/consent. If a click would do one of these, stop and ask the
  user instead. Research, reading, form filling that the user asked for, and
  navigation are fine.

## Handing over to the user

When a page needs something only the user can do (signing in, a two-factor
code, a captcha, a consent screen), open the page, then tell the user what to
do and end your turn. They use Take control on the browser view, do it
themselves, and press Hand back, which wakes you. Look at the page again before
carrying on. Never ask for a password in chat.

## Discovering methods

The API has many methods; do not guess their names or arguments. Look them up:

- `browser.help()` — list every method with a one-line description and argument names
- `browser.help({query: "wait for text"})` — search names, descriptions and argument docs
- `browser.describe({name: "click"})` — full argument docs and a ready-to-adapt example

Start with `browser.help()` when you are unsure what exists, then
`browser.describe` for the methods you plan to call.

## Tabs and cleanup

Tabs you open with `browser.open` are **kernel-owned**: only `browser_reset`,
`browser.close`, and `browser.closeAll` close them — nothing else. They
**persist between runs**: a tab left open stays open, on its page, for the
user's next message, and settling or deleting the chat closes what is left.

After hours without use a page is put away to save memory. Its tab keeps its id
and opens its address again when you next use it, and a `Note` says so. Do not
count on text left in a form until then.

That persistence is the point, so **do not close tabs just because your own
work is done**. Close a tab only when the task is finished and nothing points
to it being needed again — the user asked you to close it, the workflow is
clearly over (a superseded search, a dead end, a page you only opened to
check one fact), or keeping it open would leave clutter in front of the user.
When in doubt, leave it open and say where it is; the user can see it and
ask for it later. A full `browser_reset` also forgets your variables, so
prefer `browser.close` for one tab.

A click that opens a new tab returns its id in `newTabs`. You stay on the
original tab: pass `{tabId}` to act on the new one, or `browser.page({tabId})`
to move to it.

`browser.page({tabId?})` attaches to an existing tab without owning it.
`browser.close` refuses to close tabs the kernel did not open — to close
one of those, ask the user, since you have no tool that closes user tabs.

## Example

```js
browser.open({url: "https://example.com/search?q=pixel"});
browser.waitFor({selector: ".result"});
var rows = browser.query({selector: ".result"});
print("results: " + rows.count);
rows.items.map(function (r) { return r.text; });
```

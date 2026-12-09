# Browser use

You drive the app's built-in desktop browser through the `browser` object.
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
- Traces are off by default: successful calls are quiet. Add `trace: true` to
  any browser call to include the action trace; failed calls include it automatically.
- **Never** complete a purchase, send a message or email, change
  account/security settings, download or install anything, delete data, or
  accept terms/consent. If a click would do one of these, stop and ask the
  user instead. Research, reading, form filling that the user asked for, and
  navigation are fine.

## Discovering methods

The API has many methods; do not guess their names or arguments. Look them up:

- `browser.help()` — list every method with a one-line description and argument names
- `browser.help({query: "wait for text"})` — search names, descriptions and argument docs
- `browser.describe({name: "click"})` — full argument docs and a ready-to-adapt example

Start with `browser.help()` when you are unsure what exists, then
`browser.describe` for the methods you plan to call.

## Tabs and cleanup

Tabs you open with `browser.open` are **kernel-owned**: `browser_reset`
closes them and nothing else. `browser.page({tabId?})` attaches to an
existing tab without owning it. `browser.close` refuses to close tabs the
kernel did not open — to close one of those, ask the user, since you have no
tool that closes user tabs. Call `browser_reset` when a browser workflow is
done; the kernel also closes owned tabs automatically when the run ends.

## Example

```js
browser.open({url: "https://example.com/search?q=pixel"});
browser.waitFor({selector: ".result"});
var rows = browser.query({selector: ".result"});
print("results: " + rows.count);
rows.items.map(function (r) { return r.text; });
```

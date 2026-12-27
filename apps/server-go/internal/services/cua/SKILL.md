# Computer use

Computer use is on for this session, either because the user typed
`/computer-use <task>` or because you read this skill. Reading this skill turns
the tools on for your next step, not the current script. If there is no task
yet, ask what to drive before acting.

Drive the computer running Console. The `computer` tool runs synchronous
JavaScript with a preinstalled `cua` object. `computerReset` clears the session.

## Calling

From the code tool, call the computer tool with a `code` string:

```js
const r = await tools.computer({code: 'var apps = cua.list_apps(); print(apps.content[0].text);'});
```

`cua` exists only inside that script. Variables persist between `computer` calls
until `computerReset` is called.

Discover methods once per session with `cua.list_tools()`, and keep the result.
Find methods by keyword with `cua.help({query: "click"})`, and get one method's contract
with `cua.describe({name: "get_desktop_state"})`. Both return `structuredContent` with
`name`, `description`, and `args` (`name`, `type`, `required`, `doc`), the same shape as
`console.describe` and `browser.describe`. Use `cua.tool_schema` only for the raw JSON Schema.
The top-level `describe` is a different builtin and does not describe Cua methods.

Each method returns `{content, structuredContent, isError}`. Read fields from
`structuredContent`, not `.text`, for `describe` and `help`. If `isError` is true,
read the refusal before deciding what to do next.

## Seeing a screenshot

Images only reach the model when the `computer` call is the final expression of
your code call. Do not assign it to a variable or log it:

```js
tools.computer({code: 'var d = cua.get_desktop_state({}); d.content.find(function (c) { return c.type === \'image\'; })'})
```

## Observe, act, verify

1. Discover with `list_apps()` and `list_windows({pid})`.
2. Read the target with `get_window_state({pid, window_id})`, or `get_desktop_state({})`.
3. Act with the same `{pid, window_id}`, passing `element_token` and `ui_tree_revision` from the read where the method takes them. A `stale_revision` refusal means re-read before acting.
4. Verify with `verify_state`, `diff_captures()`, or a fresh read. An accepted action is not proof the UI changed.

Pixel actions (`click`, `double_click`, `right_click`, `drag`, `move_cursor`, and `scroll` with `x`/`y`) must pass `capture_id` from the newest capture. Capture again after every action.

## Rules

- Select the exact target on every action; do not rely on the focused window.
- Prefer background delivery. Never retry a foreground action automatically.
- An interrupted action may have completed: inspect fresh state, never replay blindly.
- Launching or killing apps has side effects; do only what the user asked.
- For web pages, use the built-in `browser` tool, not computer use: it has its own tabs, user handoff for logins and captchas, and no effect on the user's desktop. Use computer use's `get_browser_state` → `browser_cdp` workflow only for a page already open in the user's own Chromium browser. If it refuses with `browser_requires_setup` or `browser_consent_required`, follow `refusal.detail.next_call` to `browser_prepare`, then read again. That needs the user to have turned on remote debugging (chrome://inspect/#remote-debugging) and allowed the connection; never change that for them. Never launch a separate browser through `browser_prepare`; open the page with `browser` instead.
- Batch a known sequence of actions with `run_steps` (up to 64, stops at the first failure) instead of one call per action, and end it with `observe: {}` to get the window diff.
- A full-size `get_desktop_state` screenshot is costly. Pass `max_image_dimension` to cap its long edge, or `metadata_only: "display"` or `"pointer"` when you only need the screen size or pointer position. Check `cua.describe({name: "get_desktop_state"})` for the JPEG options.
- Keep one controller for a shared desktop.
- Do not change driver configuration, permissions, or browser profiles as hidden setup.
- On Linux the driver drives X11 and, on verified compositors (sway, Hyprland, KWin), native Wayland. If a window's accessibility tree comes back empty, fall back to `get_desktop_state` and pixel actions with `capture_id`. The driver refuses input to polkit and password prompts; tell the user to handle those themselves.
- If no display is reachable, say what is missing (a desktop session or the Xvfb package). Do not start X servers or edit `~/.console/env`.

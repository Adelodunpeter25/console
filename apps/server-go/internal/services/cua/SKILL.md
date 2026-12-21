# Computer use

Computer use is on for this session, either because the user typed
`/computer-use <task>` or because you read this skill. Reading this skill turns the
tools on for your next step, not the current script. If there is no task
yet, ask what to drive before acting.

Drive the computer running Console. The `computer` tool runs synchronous
JavaScript with a preinstalled `cua` object; `computer_reset` clears the
session. Methods are supplied by the installed Cua Driver, so check the live
inventory when using a newer capability. Call `cua.list_tools()` to see every
method, or `cua.tool_schema({name: "get_desktop_state"})` for one method's
exact arguments; their result is in `.structuredContent`.

## Calling

Call the tool as `computer` with a `code` string, for example from the code tool:

```js
const r = await tools.computer({code: 'var apps = cua.list_apps(); print(apps.content[0].text);'});
```

`cua` exists only inside that script; referencing it from the code tool itself
fails with `cua is not defined`. Variables persist between `computer` calls until
`computerReset` is called. To clear the session, call the `computerReset` tool with no arguments; it is a separate tool, not a method on `cua`. It returns "Computer-use session cleared" on success.

Discover methods with `cua.list_tools()`, not `tools.listTools()` or `help()`, which
are not part of this API:

```js
var t = cua.list_tools(); print(t.content[0].text);
```

Call `list_tools()` once per session and keep the result; do not repeat it to re-check.

### Result shapes

- `cua.list_apps()` → `structuredContent.apps` (each has `name`, `pid`, `running`, `windows`, `bundle_id`, `launch_path`, `kind`, `active`, `last_used`) and `structuredContent.processes`.
- `cua.get_desktop_state({})` → `content` is `[image, text, text]`; `structuredContent` has `capture_id`, `screen_width`, `screen_height`, `screenshot_width`, `screenshot_height`, `display`, and `windows`.

Read fields by these names; do not assume other keys exist.

Every method waits for its result. Arguments are one object; methods without arguments take none. Results have
`{content, structuredContent, isError}`. Successful action results include a
confirmation when the driver can identify the target. If `isError` is true, read the
structured refusal or message before deciding what to do next. Keep native
window IDs intact.

### Returning a screenshot

An image you only read, `print`, or `log` is never shown: you get its size and capture ID but not the picture. End the script with the image part itself so it is returned:

To see a screenshot, make the `computer` call the final expression of your code call. Do not assign it to a variable or log it, or the image is dropped:

```js
tools.computer({code: 'var d = cua.get_desktop_state({}); d.content.find(function (c) { return c.type === \'image\'; })'})
```

Desktop screenshot, ending with the image part:

```js
var d = cua.get_desktop_state({}); d.content.find(function (c) { return c.type === 'image'; })
```

Window screenshot, ending with the image part:

```js
var s = cua.get_window_state({pid: 123, window_id: 456}); s.content.find(function (c) { return c.type === 'image'; })
```

Confirm an image was returned by checking that the result contains a `{type: "image"}` part. A note reports any captured image that was not returned.

Every method waits for its result. Arguments are one object; methods without arguments take none. Results have
`{content, structuredContent, isError}`. Successful action results include a
confirmation when the driver can identify the target. If `isError` is true, read the
structured refusal or message before deciding what to do next. Keep native
window IDs intact. Images are returned as `{type: "image"}` content parts; keep
the image in the final expression so it is shown. An image you only read,
`print`, or `log` is never seen: you get its size and capture ID but not the
picture. End the script with the result (or its image part), for example
`var s = cua.get_window_state({...}); s`. A note reports any captured image
that was not returned.

## Safe observe → act → verify loop

1. Discover with `list_apps()` and `list_windows({pid})`.
2. Read the exact target with `get_window_state({pid, window_id, query?, max_elements?, max_depth?})`. Both `get_desktop_state({})` and `get_window_state({...})` return a screenshot; `get_desktop_state` accepts `max_image_dimension` and `screenshot_out_file` when you need to resize or save it.
3. Prefer the returned `element_id` or fresh `element_token`; never invent row indices. A
   `get_window_state` read also returns `ui_tree_revision` in `structuredContent`: pass it back
   as `ui_tree_revision` alongside `element_token` on `click`, `double_click`, `right_click`,
   `drag`, `type_text`, `set_value`, `press_key`, `hotkey`, and `scroll`, and the driver refuses
   the action (`stale_revision`) if the tree changed since that read. Console fills it in for
   you on `element_id` calls and on tokens from reads in the same session; a value you pass
   explicitly always wins.
4. Act with the same exact `{pid, window_id}` and a fresh target.
5. Verify meaningful changes with `verify_state({pid, window_id, expect: [...]})` or a fresh state read. Predicates may use `label_contains` and `value_equals`; an `unknown` verdict means the assertion did not hold or the target was transient, so read state directly instead of retrying.

Element tokens expire when a newer snapshot replaces them, and a `stale_revision` refusal
means the tree changed since the `ui_tree_revision` you passed (or the driver has no revision
for that window): re-read the window and plan again from the fresh read, because acting anyway
would be guessing. The revision only covers changes a read has observed; the driver does not
watch the window between reads. A successful action
only means the driver accepted the call; it is not proof that the intended UI
state was reached. An interrupted or unknown action may have completed: inspect
fresh state before retrying, never replay blindly.

Prefer background delivery when available. Foreground delivery can move the
pointer, take focus, or disrupt the user's active application and must not be
used as an automatic retry.

### Coordinates require a capture

Every pixel-addressed action — `click`, `double_click`, `right_click`, `drag`,
`move_cursor`, `scroll` with `x`/`y` — must pass `capture_id`, the id that
`get_window_state` or `get_desktop_state` returned with the screenshot you
measured from. The call is refused when the id is missing, was never issued, or
is not the newest capture: acting on an older screenshot means acting on where
things used to be. So the loop is capture, act, capture again.

Do not derive coordinates from window geometry, a previous session, or a
resized image, and do not add a window origin. The capture is already in the
window's own coordinates.

### Confirming an action changed something

Calling `diff_captures({before, after})` — or `diff_captures()` to compare the
last two captures — returns `changedPixels`, `changedPercent`, `identical`,
and `changedBox` in pixels. Use it instead of comparing file sizes, eyeballing,
or writing your own image decoder. `identical: true` means the action had no
visible effect; report that, do not claim success. A `changedBox` tells you
where to look or click next.

An accepted action only means the driver took the call. The screen changing is
the evidence.

## Core methods

Observe: `list_apps`, `list_windows`, `get_window_state`, `get_desktop_state`,
`get_screen_size`, `get_cursor_position`, `get_accessibility_tree`,
`verify_state`, `zoom`, and `clipboard_read`.

Act: `click`, `double_click`, `right_click`, `drag`, `type_text`, `set_value`,
`press_key`, `hotkey`, `scroll`, `invoke_menu`, `move_cursor`, and
`clipboard_write`.

Windows/apps: `launch_app`, `bring_to_front`, `set_window_frame`, and
`kill_app` where supported. Launching or terminating applications may have
side effects; only perform what the user requested.

## Browser pages

For Chromium-family page content, use the typed browser workflow rather than
pixel guessing:

```text
get_browser_state({session, pid, window_id})
→ if refused, follow the returned browser_prepare next_call
→ browser_navigate / browser_click / browser_type / browser_pointer
→ get_browser_state again to verify
```

Other browser methods include `browser_dialog`, `browser_set_input_files`, and
`browser_download`. Browser refs and tab IDs are session-scoped and expire;
never guess a tab. Browser setup and existing-profile attachment require
explicit approval. Browser chrome, permission prompts, downloads, and native
file pickers remain native-window tasks.

## Visual perception

If `parse_visual_regions` is advertised, it can describe text and icon regions
from a current driver capture. Use only the same current capture ID for one
pixel action, then capture again after any action, resize, scroll, navigation,
or target change. Never click from an old screenshot. The optional perception
extension is separate from the default driver and may have additional license
requirements.

## Sessions, diagnostics, and recording

Use `start_session` / `end_session` for explicit multi-call workflows when the
driver advertises them. `health_report` and `check_permissions` are read-only
diagnostics. For an explicitly requested trajectory, use
`start_recording` → actions → `stop_recording`; verify the artifacts. Do not
change driver configuration or permissions as hidden setup.

## Linux

Console finds a reachable X display itself: the `DISPLAY` already set, else a
running desktop session, else a private headless Xvfb it starts and stops. If
the tools report that no display is reachable, tell the user what is missing
(a desktop session, or the Xvfb package). Do not edit `~/.console/env`, start
X servers, or restart the daemon yourself.

## Rules

- Select the exact target on every action; do not rely on the focused window.
- Keep one controller for a shared desktop; sessions do not isolate UI state.
- User/system permission prompts belong to the user or trusted host.
- Do not alter browser profiles or security settings as hidden setup.
- Refusals are information: follow their suggested next call, and do not
  escalate delivery mode merely because a background route is unavailable.

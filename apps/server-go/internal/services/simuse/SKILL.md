# Sim

Use this tool for every simulator or emulator task. Do not shell out to `adb`,
`emulator`, `xcrun simctl` or `idb`; `sim` covers boot, input, screenshots and
apps, and keeps the user's live device view in sync.

You can drive iOS simulators and Android emulators through the `sim` tool: a
persistent JavaScript kernel with a preinstalled `sim` object. Variables
persist between calls until `simReset` clears them. iOS needs macOS with
Xcode; Android needs the SDK (adb, emulator). Call `sim.doctor()` first when
unsure what this machine can run.

## Calling

Every method takes one object: `sim.tap({ref: "@e3"})`, never `sim.tap("@e3")`.
Unknown keys are refused, and a failure throws with a reason, so read it before
retrying. `print()` narrates; the final value is returned to you.

## Discovering methods

- `sim.help()` lists every method; `sim.help({query: "scroll"})` searches
- `sim.describe({name: "tap"})` gives full argument docs

## The loop: observe, act, re-observe

1. `sim.devices()`, then `sim.boot({platform, id})` if nothing is booted. Boot
   waits up to 10 seconds. If the device is not ready by then it keeps booting
   in the background (Android can take minutes) and you get `background: true`:
   end your turn or do other work, and the session is woken when it is ready.
   Do not poll `sim.devices()` in a loop. On success boot returns the live
   `id` (serial, e.g. emulator-5554), `name`, `platform` and `slim`.
   Boot is slim by default (disables ~45 bloat packages incl. Chrome/Play
   Store); pass `slim: false` to boot with everything enabled. Android boot
   env overrides go in `env` (strings only), e.g.
   `env: {SIM_GO_ANDROID_GPU: "host"}` to force the host GPU, or
   `SIM_GO_ANDROID_COLD: "1"` for a cold boot. Allowed keys:
   SIM_GO_ANDROID_GPU, SIM_GO_ANDROID_RAM_MB (default 6144), SIM_GO_ANDROID_COLD,
   SIM_GO_ANDROID_BOOT_TIMEOUT, ANDROID_HOME. If the device is already
   booted, `env` is ignored (shutdown first to re-boot with new settings).
   After any
   verb, `id` also accepts the device name; an exact ID wins.
2. `sim.snapshot()` returns the accessibility tree as text, one element per
   line: `@e3 [button] "Login"`. Interactive elements come first.
3. Act on a ref: `sim.tap({ref: "@e3"})`, `sim.fill({ref: "@e5", text: "me@x.com"})`,
   `sim.press({button: "back"})`. Each action returns the new screen, so you
   usually do not need another snapshot. `settle` (default true) waits until the screen stops changing, up to
   `timeout_ms` (default 5000), and returns `settled`, the screen and a `diff`
   (`added`/`changed` lines carry fresh refs; `removed` lines are informational,
   their refs are dead; after a large change `diff` only counts them).
   `settled: false` means it timed out and the screen is the last capture. Pass `settle: false` to skip it. On Android settle takes one capture: the dump itself waits for an idle UI.

Rules that matter:

- Refs expire after every action. Use refs from the latest screen only; a
  stale ref throws. Raw `swipe`, `type` and `key` also expire them: snapshot again.
- Prefer refs, then selectors (`id=submit`, `text=Login,role=button`; must
  match exactly one element), then normalized points `{x, y}` in 0..1.
- Gestures: `sim.scroll({direction: "down"})` (direction is the content revealed;
  add `ref`/`selector` to scroll one list), `sim.swipe_to({direction})` (finger
  direction), `sim.long_press({ref})`, `sim.back()`, and
  `sim.scroll_to({selector: "text=Settings"})` to scroll until found. All expire refs.
- Dialogs: `sim.alert()` reads the title and buttons (throws if none);
  `sim.handle_alert({choice: "accept"|"dismiss"|"<button label>"})` answers it.
  iOS dialog detection is unverified.
- `sim.fill` REPLACES the field's contents. Check `fill.status` in the result:
  `verified`, `reformatted` (same letters/digits, different punctuation or
  case), `mismatch` (the field shows something else; `fill.got` says what) or
  `unverified` (masked or not found). A mismatch is a report, not an error, so
  read it. Masked values are never returned.
- Logs: `sim.logs({app?, since?: "10m", lines?, crashes_only?})` instead of
  `adb logcat`. Defaults to 5m and 200 lines; the newest lines are kept, so a
  small `lines` can cut the exception message off the top of a crash trace.
- Launch options: `sim.launch({app, extras: {key: "v", flag: true, n: 3}})`
  instead of `am start` with extras (iOS passes them as `-key value` args).
  `fresh: true` WIPES the app's data (logins, databases) before launching, like
  `pm clear`. It is destructive: never set it unless the user asked for a
  clean state. Android only; iOS rejects it.
- Errors from snapshot/find after an emulator crash include the exit status and
  log tail; read them rather than retrying blindly.
- Use `sim.wait({selector})` for loading screens instead of sleeping.
- `quality` other than `full` means the tree is incomplete (games, webviews,
  custom canvases). Call `sim.screenshot()` and tap by normalized point.
- `sim.screenshot()` returns an image. End the script with its result, for
  example `var shot = sim.screenshot(); shot`, or you will not see it. It may
  be scaled down; the result then says the real size.
- With one booted device, `platform` and `id` can be omitted. With several, name it.
- Devices are shared with the user's live view; do not shut one down unless
  asked.

## Platform notes

- iOS `press` supports home, lock, power, side and siri. back, menu, volume and
  app-switcher are Android only.
- `sim.apps()` is iOS only. On Android, launch by package name.
- Devices boot slimmed (`slim: true` by default): Siri, iCloud, Maps, Photos
  analysis and similar background services are disabled, so apps depending on
  them may not work. On Android slim also disables ~45 packages incl. Chrome
  and the Play Store. If `sim.launch()` or `sim.open_url()` fails because a
  package is disabled, call `sim.restore()` to re-enable them, or reboot
  with `slim: false`.
- `sim.open_url({url})` opens deep links on both platforms.
- `swipe` takes device pixels (iOS: points); use it to scroll, then snapshot.

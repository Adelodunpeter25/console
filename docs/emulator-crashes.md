# Android emulator crashes (investigated 2026-12-22)

## Finding
The host process `qemu-system-x86_64-headless` segfaults. No evidence that the Console app crashes.
Root cause is **unknown**: no backtrace of a real crash has been captured yet.

## Latest incident
| Time (UTC) | Event |
|---|---|
| 10:12:35 | Emulator started from snapshot `default_boot` (pid 121817) |
| 10:16:44 | Sign in tapped |
| 10:16:47 | `/var/log/apport.log`: pid 121817, signal 11 |
| 10:16:49 | `device 'emulator-5554' not found` |
| 10:17:27 | New emulator booted (pid 127772) |

## History
- 48 qemu segfaults in `/var/log/apport.log*` since 2026-12-14.
- 31 of the 39 since session records begin (12-17) came within 90 s of a device action. Testing is near continuous, so this is not proof of a trigger.
- Seen with `-gpu swiftshader_indirect`, `host`, `swangle_indirect`; with and without snapshots; 3, 4 and 6 GB.

## Ruled out or unlikely
- Out of memory: 19 GB available just after the crash, no OOM kills seen.
- Killed by the launcher: `sim-go` kills only when boot fails.
- Bluetooth aborts (`hci_layer.cc`, code 0x42): the 00:04:08 and 10:17:39 entries are one event (snapshot clock), logged after the new boot. Likely a snapshot-restore side effect; Android restarts Bluetooth.

## Why there was no dump
Core limit is 0, apport ignores binaries outside packages, and the emulator deletes its own crash report without consent.

## Recorder
`.tools/crash/record.sh` (local, not committed) attaches gdb to each new emulator and saves its logcat.
- Output: `.tools/crash/gdb-<pid>.log` (backtrace after `=== STOPPED ===`) and `logcat-<pid>.log`.
- Start: `cd .tools/crash && setsid nohup ./record.sh > record.log 2>&1 &`
- Stop: `pkill -f record.sh; sudo pkill -INT -f 'crash/root/usr/bin/gdb'`, then stop the matching `adb logcat`.
- Does not survive a host reboot.
- Self-tested by segfaulting a `sleep` process: the backtrace was captured.

## Reproduction attempt
About 13 force-stop, fill, Sign in rounds against the preview control plane: **no crash**.
Sign-in then hit "Too many sign-in attempts" because of the wrong-password rounds.

Also seen, not investigated: text entry by automation sometimes garbles the password (`ahrness-...`), and `sim.fill` appended to a revealed password instead of replacing it.

## Captured backtrace (gdb pid 3606061, 2026-12-27 20:18:39 host clock)
Seen while the app was signed in on the emulator and being driven by automation.

- `SIGSEGV` in a host thread named `RenderThread`, i.e. the emulator's graphics side, not the guest app.
- Faulting instruction `0x5a5ea71b145f`, a SIMD load (`movdqu 0x18550(%rax,%rcx,1),%xmm2`). gdb could not name the function or library, and the stack above it is unreadable.
- Loaded at the time: `libgfxstream_backend.so`, the SwiftShader GLES libraries and `libvk_swiftshader.so`.

This points at software graphics rendering, but does not identify the faulty library. Full log: `.tools/crash/gdb-3606061.log` (local, not committed).

Status: parked. Android changes are tested on a real phone with the dev APK.

## Next steps
1. Wait for a crash and read the backtrace.
2. Change one variable accordingly: `-feature -Vulkan`, another emulator version, fewer vCPUs.
3. In `sim-go` `internal/android/devices.go`, log the emulator's exit signal after a successful boot.

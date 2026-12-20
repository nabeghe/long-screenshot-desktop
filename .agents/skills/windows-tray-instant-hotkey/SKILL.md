---
name: windows-tray-instant-hotkey
description: Implement reliable, sub-5ms global hotkeys on Windows using a System Tray daemon, RegisterHotKey with WH_KEYBOARD_LL fallback, and foreground-lock-safe Esc handling.
---

# Windows System Tray & Instant Global Hotkey Pattern

Never rely on Windows Start Menu `.lnk` shortcut hotkeys (`IShellLinkW::SetHotkey`): Explorer adds ~1s launch lag and retains orphaned registrations (`ERROR_HOTKEY_ALREADY_REGISTERED` / `1409`) when shortcuts are moved or modified.

## 1. Tray Daemon (`src/tray.rs`)

- **Single-instance guard**: `CreateMutexW(NULL, FALSE, "Local\\LongScreenshotDaemonMutex")`.
- **Hidden message window + Tray icon**: `CreateWindowExW` + `Shell_NotifyIconW` (`NIM_ADD` / `NIM_MODIFY` / `NIM_DELETE`) and handle `RegisterWindowMessageW("TaskbarCreated")` so Explorer restarts automatically restore the icon and hotkey.
- **Primary hotkey (`RegisterHotKey`)**: Try `RegisterHotKey(hwnd, id, fs_mods | MOD_NOREPEAT, vk)` first (0% CPU, kernel-dispatched `WM_HOTKEY`).
- **Guaranteed fallback (`WH_KEYBOARD_LL`)**: If `RegisterHotKey` fails (e.g. `1409` because Explorer or another app holds a stale registration), install `SetWindowsHookExW(WH_KEYBOARD_LL, ll_keyboard_proc, hinstance, 0)` on the same message-loop thread:
  - Handle both `WM_KEYDOWN` and `WM_SYSKEYDOWN` (required when `Alt` is held).
  - Ignore injected keys `(kb.flags & 0x10) != 0`.
  - Match `vkCode` and `GetAsyncKeyState(VK_CONTROL / VK_SHIFT / VK_MENU)` with a ~350 ms debounce, post a custom `WM_APP` trigger message to `hwnd`, and return `1` to swallow the keystroke.
  - Cleanly `UnhookWindowsHookEx` on reload and exit.

## 2. Launching Capture (`--capture`) Without Focus Bugs

- Guard `--capture` with `Local\LongScreenshotCaptureMutex` so rapid double-presses never spawn overlapping overlays.
- Because a background daemon lacks foreground lock permission, a newly spawned `--capture` overlay may not receive `WM_KEYDOWN` via `SetForegroundWindow` alone:
  - Temporarily attach to the foreground window's thread via `AttachThreadInput(fg_tid, cur_tid, TRUE)` before `SetForegroundWindow` + `SetFocus`.
  - Also run a lightweight 25 ms `SetTimer` polling `GetAsyncKeyState(VK_ESCAPE)` so `Esc` always cancels even over elevated windows.

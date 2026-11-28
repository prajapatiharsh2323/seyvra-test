# Seyvra — Desktop Experience Phase 1

A Windows-only proof of concept: two local images rendered as a mouse-responsive
wallpaper **behind the desktop icons**, with very low idle cost.

This is deliberately a minimal prototype. There is no settings UI, library,
account system, cloud sync, video, AI depth estimation, installer, or
multi-monitor configuration UI.

## Requirements

- Windows 10 or 11 (tested against the current Wallopino API, not an old one)
- Rust stable, edition 2024
- Native OpenGL-capable GPU/driver (Macroquad/Miniquad requirement)
- Assets next to the executable (see below)

## Running

From the project root:

```powershell
cargo run --release
```

Optional asset overrides (background first, foreground second):

```powershell
cargo run --release -- path\to\background.jpg path\to\foreground.png
```

Default assets are `assets/background.jpg` and `assets/foreground.png`.

**Exit:** press **Esc**. Esc is polled globally with `GetAsyncKeyState`
(no keyboard hook), because the wallpaper window has no keyboard focus when it
is behind the icons. Closing the process from Task Manager also tears down via
the RAII guard, but Esc is the supported path.

When desktop attachment fails, the app logs a warning and continues as a
plain borderless window, still with full parallax.

## Architecture

```
src/
  main.rs          composition root, 60 Hz frame driver, shutdown
  config.rs        asset paths and tuning constants, optional CLI overrides
  animation.rs     pure math: smoothing, offsets, tilt, settle detection
  input/mod.rs     platform-neutral cursor/exit sampling API
  input/windows.rs GetCursorPos + monitor normalization + wake-up scheduler
  renderer.rs      Macroquad textures, cover composition, tilt shader
  desktop_host.rs  all Win32/Wallopino attachment code, fallback, cleanup
```

`animation.rs` has no Win32 or Macroquad dependency. `desktop_host.rs` is the
only module that knows about the desktop hierarchy. Input uses polling only:
**no `SetWindowsHookEx`, no `EventForwarder`, no input interception**. Mouse
clicks and keystrokes remain fully available to the rest of the desktop.

### Desktop attachment

Wallopino 0.1.1's real API is used:

- `AttachWindow::initialize()`
- `AttachWindow::enumerate_monitors()` — we take a returned `MonitorInfo` value
  and overwrite its fields with the real primary-monitor rectangle obtained
  from `GetMonitorInfoW`. `MonitorInfo` is not publicly nameable, and
  `auto_attach` targets a virtual desktop rectangle pinned at `(0,0)`, which is
  wrong for monitors placed at negative coordinates.
- `configure_wallpaper_window(hwnd, &monitor, true)`
- `start_watcher(Duration::from_millis(100))` for Explorer/z-order changes
- `stop_watcher()` + `cleanup()` on shutdown

`static_edge_mode` is `true`, matching Wallopino's own Macroquad example: it
prevents some windows from detaching when clicked; Wallopino zooms the window
slightly to hide the resulting border.

### Rendering

- Each layer is drawn with a cover-style crop: aspect ratio is preserved and
  the image is scaled to fill the viewport.
- A 12% overscan gives enough margin for translation and tilt without exposing
  monitor edges.
- Cover geometry is recomputed only when the viewport size changes.
- Foreground X/Y tilt uses a small custom Macroquad material (vertex shader
  with a cheap perspective divide). UVs are untouched, so cropping stays
  correct. If the shader fails to compile, the foreground is drawn flat.
- Invalid/missing images produce a clear error message and a solid-color
  placeholder instead of a panic. JPEG support is enabled by unifying the
  `image` crate's features (Macroquad enables only PNG/TGA by default).

### Parallax

- Cursor position is normalized to `[-1, 1]` around the primary monitor center.
- Exponential smoothing: rate 8/s while tracking, 3/s while returning.
- Foreground translates up to 1.8% of the smaller viewport dimension and tilts
  up to 5° on X/Y; background translates oppositely by 0.8%.
- After 1.5 s without movement, or when the cursor leaves the primary monitor,
  the target becomes `(0, 0)` and the scene returns to center.
- `dt` is clamped to 1/30 s so a long idle gap cannot cause a jump.
- `frame_time`-independent math lives entirely in `animation.rs`.

### Idle scheduling (the honest version)

Macroquad 0.4.16 / Miniquad 0.4.11 support `blocking_event_loop`: when no update
is requested, the event loop blocks in `GetMessageW` and **no frame is drawn**.
We enable it and set `update_on: None`, then a small 60 Hz poller thread wakes
the loop only when:

- the pointer target changed,
- the scene is still interpolating, or
- Esc was pressed.

`PostMessageW(WM_APP + 1)` is sent alongside `schedule_update()` because on
Windows Miniquad's channel request alone may not wake a thread blocked in
`GetMessageW`. This is a documented workaround, not a library guarantee.

While settled, there is **no rendering and no GPU work**, but the lightweight
60 Hz cursor-polling thread still exists. We do not claim literal zero CPU
usage; we claim no continuous rendering.

## Building and checking

```bash
rustup default stable
rustup target add x86_64-pc-windows-gnu
sudo apt-get install -y mingw-w64   # only needed for linking on Linux

cargo fmt
cargo check --target x86_64-pc-windows-gnu
cargo clippy --target x86_64-pc-windows-gnu --all-targets
cargo build --target x86_64-pc-windows-gnu
cargo test                           # pure animation math + host stubs
```

On Windows itself, `cargo run --release` is enough.

## Windows test checklist

1. Launch and confirm the image appears behind desktop icons.
2. Click an icon and open the Start menu / taskbar — both must work normally.
3. Move the mouse: foreground translates/tilts, background moves oppositely.
4. Stop moving for ~1.5 s: scene eases back to center.
5. Move the cursor to another monitor (if applicable): scene returns to center.
6. Press Esc: app exits and the normal desktop looks unchanged.
7. Check Task Manager: idle CPU is near zero and GPU usage is idle.
8. Force-destroy the wallpaper window / restart Explorer: Wallopino's watcher
   should restore z-order; restart the app if the desktop does not recover.
9. Deliberately point to a missing/corrupt image: clear error, app still runs.
10. Simulate attachment failure (e.g., unsupported Windows build): borderless
    normal-window fallback still shows working parallax.
11. Change display resolution while running: rendering should not crash; a full
    reattachment after restart is the supported recovery path.

## Known limitations

- **Primary monitor only.** Multi-monitor spanning and per-monitor config are
  out of scope for Phase 1.
- Wallopino's `cleanup()` re-applies the current wallpaper path with
  `SPI_SETDESKWALLPAPER`. On slideshow/Spotlight setups this may not perfectly
  restore the original dynamic wallpaper mode; verify with checklist item 6
  and avoid testing on a machine with a slideshow you care about.
- Windows 24H2 and pre-24H2 use different attachment paths inside Wallopino;
  z-order behavior can vary.
- The X/Y tilt is a shader approximation, not a full 3D perspective pipeline.
- Display-change reattachment is not automatic; restart the app for a clean
  re-layout after a monitor topology change.
- The blocking-event-loop wake-up uses a private `WM_APP` message; this is
  specific to Miniquad's Windows implementation and should be re-verified if
  Miniquad is upgraded.

## Dependencies

- `macroquad` 0.4.16 — rendering (default features; audio disabled)
- `wallopino` 0.1.1 — desktop attachment (Windows only)
- `windows` 0.61 — Win32 APIs (Windows only)
- `image` 0.24 — enables JPEG decoding alongside Macroquad's PNG/TGA support

//! Global mouse position tracking.
//!
//! The cursor is polled with `GetCursorPos`; no hooks are installed and no
//! mouse/keyboard messages are intercepted. A small scheduler thread wakes the
//! macroquad event loop only while the scene is animating or the pointer moved.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread::JoinHandle;

use crate::animation::Vec2;

#[cfg(target_os = "windows")]
pub const POLL_HZ: u32 = 60;

#[derive(Debug, Clone, Copy)]
pub struct CursorSample {
    /// Normalized to `[-1, 1]` around the center of the target monitor.
    pub normalized: Vec2,
    /// True when idle or outside the target monitor: animate back to center.
    pub returning: bool,
    /// Monotonic change counter; useful for tests and diagnostics.
    pub sequence: u64,
}

impl Default for CursorSample {
    fn default() -> Self {
        Self {
            normalized: Vec2::new(0.0, 0.0),
            returning: true,
            sequence: 0,
        }
    }
}

struct Shared {
    x_bits: AtomicU32,
    y_bits: AtomicU32,
    returning: AtomicBool,
    animating: AtomicBool,
    stop: AtomicBool,
    exit: AtomicBool,
    sequence: AtomicU64,
}

impl Shared {
    fn new() -> Self {
        Self {
            x_bits: AtomicU32::new(0.0f32.to_bits()),
            y_bits: AtomicU32::new(0.0f32.to_bits()),
            returning: AtomicBool::new(true),
            animating: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            exit: AtomicBool::new(false),
            sequence: AtomicU64::new(0),
        }
    }

    #[cfg(target_os = "windows")]
    fn publish(&self, x: f32, y: f32, returning: bool) {
        self.x_bits.store(x.to_bits(), Ordering::Relaxed);
        self.y_bits.store(y.to_bits(), Ordering::Relaxed);
        self.returning.store(returning, Ordering::Relaxed);
        self.sequence.fetch_add(1, Ordering::Relaxed);
    }
}

pub struct InputDriver {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl InputDriver {
    fn new(shared: Arc<Shared>, worker: Option<JoinHandle<()>>) -> Self {
        Self { shared, worker }
    }

    /// A driver that reports a centered pointer and never schedules frames.
    pub fn disabled() -> Self {
        Self::new(Arc::new(Shared::new()), None)
    }

    pub fn sample(&self) -> CursorSample {
        CursorSample {
            normalized: Vec2::new(
                f32::from_bits(self.shared.x_bits.load(Ordering::Relaxed)),
                f32::from_bits(self.shared.y_bits.load(Ordering::Relaxed)),
            ),
            returning: self.shared.returning.load(Ordering::Relaxed),
            sequence: self.shared.sequence.load(Ordering::Relaxed),
        }
    }

    /// The render loop reports whether another frame is required.
    pub fn set_animating(&self, animating: bool) {
        self.shared.animating.store(animating, Ordering::Relaxed);
    }

    /// Polled global exit key (works even when the wallpaper window has no focus).
    pub fn exit_requested(&self) -> bool {
        self.shared.exit.load(Ordering::Relaxed)
    }

    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(worker: &mut Option<JoinHandle<()>>) {
        if let Some(handle) = worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for InputDriver {
    fn drop(&mut self) {
        self.stop();
        Self::stopped(&mut self.worker);
    }
}

#[cfg(target_os = "windows")]
pub use self::windows_impl::start;

#[cfg(not(target_os = "windows"))]
pub fn start(_hwnd: usize, _idle_return_secs: f32) -> Result<InputDriver, String> {
    // Host-side checks only: the app stays runnable with a static center scene.
    Ok(InputDriver::new(Arc::new(Shared::new()), None))
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
        MonitorFromPoint, MonitorFromWindow,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, PostMessageW};

    use macroquad::window::miniquad::window::schedule_update;

    use super::{InputDriver, POLL_HZ, Shared};

    /// Harmless private message used to wake miniquad's blocking `GetMessageW`
    /// loop. `schedule_update()` only queues a request; on Windows the UI thread
    /// must also receive a message before it drains that queue.
    const WM_WAKE: u32 = 0x8000 + 1; // WM_APP + 1

    pub fn start(hwnd: usize, idle_return_secs: f32) -> Result<InputDriver, String> {
        if hwnd == 0 {
            return Err("no window handle available for cursor monitoring".to_string());
        }
        let shared = Arc::new(Shared::new());
        let worker_shared = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name("seyvra-input".to_string())
            .spawn(move || run(worker_shared, hwnd, idle_return_secs))
            .map_err(|error| format!("failed to start input thread: {error}"))?;
        Ok(InputDriver::new(shared, Some(worker)))
    }

    fn run(shared: Arc<Shared>, hwnd: usize, idle_return_secs: f32) {
        let period = Duration::from_nanos(1_000_000_000 / u64::from(POLL_HZ));
        let mut next_tick = Instant::now();
        let mut last_pointer_move = Instant::now();
        let mut last_x = 0.0f32;
        let mut last_y = 0.0f32;
        let mut published_x = 0.0f32;
        let mut published_y = 0.0f32;
        let mut last_returning = true;
        let mut have_sample = false;

        while !shared.stop.load(std::sync::atomic::Ordering::Relaxed) {
            next_tick += period;
            let now = Instant::now();
            if next_tick > now {
                std::thread::sleep(next_tick - now);
            } else {
                // We fell behind; avoid a catch-up burst.
                next_tick = now + period;
            }

            // Global Esc poll: the wallpaper window has no keyboard focus, so
            // normal window messages cannot deliver an exit key.
            if unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } != 0 {
                shared
                    .exit
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }

            let (raw_x, raw_y, on_target) = read_cursor(hwnd);
            if (raw_x - last_x).abs() > 1e-4 || (raw_y - last_y).abs() > 1e-4 {
                last_pointer_move = Instant::now();
                last_x = raw_x;
                last_y = raw_y;
            } else if !on_target && have_sample {
                last_pointer_move = Instant::now();
            }

            let returning =
                !on_target || last_pointer_move.elapsed().as_secs_f32() >= idle_return_secs;
            let (target_x, target_y) = if returning {
                (0.0, 0.0)
            } else {
                (raw_x, raw_y)
            };

            let changed = !have_sample
                || returning != last_returning
                || (target_x - published_x).abs() > 1e-4
                || (target_y - published_y).abs() > 1e-4;

            if changed {
                shared.publish(target_x, target_y, returning);
                published_x = target_x;
                published_y = target_y;
                last_returning = returning;
                have_sample = true;
            }

            let need_frame = changed
                || shared.animating.load(std::sync::atomic::Ordering::Relaxed)
                || shared.exit.load(std::sync::atomic::Ordering::Relaxed);
            if need_frame {
                schedule_update();
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(hwnd as *mut core::ffi::c_void)),
                        WM_WAKE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        }
    }

    /// Returns pointer coordinates normalized to the primary monitor, plus
    /// whether the cursor is currently over that monitor.
    fn read_cursor(hwnd: usize) -> (f32, f32, bool) {
        let mut point = POINT { x: 0, y: 0 };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT::default(),
            rcWork: RECT::default(),
            dwFlags: 0,
        };

        let (x, y, on_target) = unsafe {
            if GetCursorPos(&mut point).is_err() {
                (0.0, 0.0, false)
            } else {
                let cursor_monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONULL);
                let target_monitor = MonitorFromWindow(
                    HWND(hwnd as *mut core::ffi::c_void),
                    MONITOR_DEFAULTTOPRIMARY,
                );
                if cursor_monitor.0.is_null()
                    || cursor_monitor != target_monitor
                    || !GetMonitorInfoW(cursor_monitor, &mut info).as_bool()
                {
                    (0.0, 0.0, false)
                } else {
                    let cx = (info.rcMonitor.left + info.rcMonitor.right) as f32 * 0.5;
                    let cy = (info.rcMonitor.top + info.rcMonitor.bottom) as f32 * 0.5;
                    let half_w =
                        ((info.rcMonitor.right - info.rcMonitor.left) as f32 * 0.5).max(1.0);
                    let half_h =
                        ((info.rcMonitor.bottom - info.rcMonitor.top) as f32 * 0.5).max(1.0);
                    (
                        ((point.x as f32 - cx) / half_w).clamp(-1.0, 1.0),
                        ((point.y as f32 - cy) / half_h).clamp(-1.0, 1.0),
                        true,
                    )
                }
            }
        };
        (x, y, on_target)
    }
}

//! Windows desktop attachment. All Win32/Wallopino code lives in this module.

pub type MonitorRect = (i32, i32, i32, i32); // x, y, width, height

/// Owning guard for the desktop attachment. Dropping it stops the watcher.
pub struct DesktopHost {
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    hwnd: usize,
    #[cfg(target_os = "windows")]
    attach: Option<wallopino::AttachWindow>,
    attached: bool,
}

impl DesktopHost {
    pub fn new(hwnd: usize) -> Self {
        Self {
            hwnd,
            #[cfg(target_os = "windows")]
            attach: None,
            attached: false,
        }
    }

    pub fn is_attached(&self) -> bool {
        self.attached
    }

    #[cfg(target_os = "windows")]
    pub fn try_attach(&mut self, static_edge_mode: bool) -> Result<(), String> {
        use std::time::Duration;

        use wallopino::AttachWindow;

        let mut platform = AttachWindow::initialize()
            .map_err(|error| format!("Wallopino initialize failed: {error}"))?;

        // `MonitorInfo` lives in a private module, so obtain a value from the
        // public API and overwrite it with the real primary-monitor rectangle.
        // `AttachWindow::auto_attach` uses a virtual-desktop rect at (0,0),
        // which is wrong for monitors placed at negative coordinates.
        let monitors = platform
            .enumerate_monitors()
            .map_err(|error| format!("monitor enumeration failed: {error}"))?;
        let Some(mut monitor) = monitors.first().cloned() else {
            return Err("no monitors reported by Windows".to_string());
        };
        let (x, y, width, height) = self.primary_monitor_rect()?;
        monitor.x = x;
        monitor.y = y;
        monitor.width = width;
        monitor.height = height;

        platform
            .configure_wallpaper_window(self.hwnd as isize, &monitor, static_edge_mode)
            .map_err(|error| format!("desktop attachment failed: {error}"))?;
        platform
            .start_watcher(Duration::from_millis(100))
            .map_err(|error| format!("z-order watcher failed: {error}"))?;

        self.attach = Some(platform);
        self.attached = true;
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    pub fn try_attach(&mut self, _static_edge_mode: bool) -> Result<(), String> {
        Err("desktop attachment is Windows-only".to_string())
    }

    /// Safe fallback: a plain borderless window on top of the desktop.
    #[cfg(target_os = "windows")]
    pub fn fallback_normal_window(&self, rect: MonitorRect) -> Result<(), String> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_STYLE, GetWindowLongPtrW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
            SetWindowLongPtrW, SetWindowPos, WS_OVERLAPPEDWINDOW, WS_POPUP,
        };

        unsafe {
            let hwnd = HWND(self.hwnd as *mut core::ffi::c_void);
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let borderless = (style & !(WS_OVERLAPPEDWINDOW.0 as isize)) | WS_POPUP.0 as isize;
            SetWindowLongPtrW(hwnd, GWL_STYLE, borderless);
            let (x, y, width, height) = rect;
            let _ = SetWindowPos(
                hwnd,
                None,
                x,
                y,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    pub fn fallback_normal_window(&self, _rect: MonitorRect) -> Result<(), String> {
        Ok(())
    }

    /// Stop the watcher and reapply the original wallpaper. Errors are logged
    /// by the caller; teardown must not panic.
    pub fn shutdown(&mut self) -> Result<(), String> {
        #[cfg(target_os = "windows")]
        if let Some(mut platform) = self.attach.take() {
            self.attached = false;
            let mut result = Ok(());
            if let Err(error) = platform.stop_watcher() {
                result = Err(format!("failed to stop z-order watcher: {error}"));
            }
            if let Err(error) = platform.cleanup() {
                let message = format!("failed to restore desktop wallpaper: {error}");
                result = result.err().map_or(Err(message.clone()), |first| {
                    Err(format!("{first}; {message}"))
                });
            }
            return result;
        }
        self.attached = false;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    fn primary_monitor_rect(&self) -> Result<MonitorRect, String> {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
        };

        unsafe {
            let monitor = MonitorFromWindow(
                HWND(self.hwnd as *mut core::ffi::c_void),
                MONITOR_DEFAULTTOPRIMARY,
            );
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                rcMonitor: RECT::default(),
                rcWork: RECT::default(),
                dwFlags: 0,
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return Err("GetMonitorInfoW failed".to_string());
            }
            Ok((
                info.rcMonitor.left,
                info.rcMonitor.top,
                info.rcMonitor.right - info.rcMonitor.left,
                info.rcMonitor.bottom - info.rcMonitor.top,
            ))
        }
    }
}

impl Drop for DesktopHost {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Locate our own window by its unique title.
#[cfg(target_os = "windows")]
pub fn find_window(title: &str) -> Option<usize> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    use windows::core::PCWSTR;

    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { FindWindowW(None, PCWSTR::from_raw(wide.as_ptr())).ok() }
        .map(|handle| handle.0 as usize)
}

#[cfg(not(target_os = "windows"))]
pub fn find_window(_title: &str) -> Option<usize> {
    None
}

/// Primary monitor rectangle used by the non-attached fallback.
#[cfg(target_os = "windows")]
pub fn primary_monitor_rect() -> MonitorRect {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
    };

    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT::default(),
            rcWork: RECT::default(),
            dwFlags: 0,
        };
        if GetMonitorInfoW(
            MonitorFromWindow(HWND(std::ptr::null_mut()), MONITOR_DEFAULTTOPRIMARY),
            &mut info,
        )
        .as_bool()
        {
            (
                info.rcMonitor.left,
                info.rcMonitor.top,
                info.rcMonitor.right - info.rcMonitor.left,
                info.rcMonitor.bottom - info.rcMonitor.top,
            )
        } else {
            (0, 0, 1920, 1080)
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn primary_monitor_rect() -> MonitorRect {
    (0, 0, 1280, 720)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_starts_unattached() {
        let host = DesktopHost::new(0);
        assert!(!host.is_attached());
    }
}

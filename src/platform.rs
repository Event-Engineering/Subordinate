//! OS helpers: monitor list, console attach, error-dialog suppression, keep-awake.

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub primary: bool,
}

impl MonitorInfo {
    /// Short name for people: "Built-in", "External" or "Display 2" (the stored `name` keeps the
    /// IDs that let us find the same screen again after a reconnect).
    pub fn friendly(&self) -> String {
        if self.name.starts_with("Built-in") {
            "Built-in".into()
        } else if self.name.starts_with("External") {
            "External".into()
        } else {
            format!("Display {}", self.index + 1)
        }
    }

    pub fn label(&self) -> String {
        format!("{}: {} {}x{} @ {},{}{}", self.index, self.name, self.w, self.h, self.x, self.y, if self.primary { " (primary)" } else { "" })
    }
}

#[cfg(windows)]
mod imp {
    use super::MonitorInfo;
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    use windows_sys::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX};
    use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
    use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

    unsafe extern "system" fn cb(hm: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let list = &mut *(data as *mut Vec<MonitorInfo>);
        let mut mi: MONITORINFOEXW = std::mem::zeroed();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hm, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO) != 0 {
            let r = mi.monitorInfo.rcMonitor;
            let end = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
            list.push(MonitorInfo {
                index: list.len(),
                name: String::from_utf16_lossy(&mi.szDevice[..end]),
                x: r.left,
                y: r.top,
                w: r.right - r.left,
                h: r.bottom - r.top,
                primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        1
    }

    /// Same enumeration order winit uses for `available_monitors()`.
    pub fn monitors() -> Vec<MonitorInfo> {
        let mut list: Vec<MonitorInfo> = Vec::new();
        unsafe {
            EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(cb), &mut list as *mut _ as LPARAM);
        }
        list
    }

    pub fn attach_parent_console() {
        unsafe {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }

    pub fn suppress_error_dialogs() {
        unsafe {
            SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        }
    }

    pub fn keep_awake(on: bool) {
        unsafe {
            if on {
                SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
            } else {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::MonitorInfo;
    use std::sync::Mutex;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        w: f64,
        h: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> CGRect;
        fn CGMainDisplayID() -> u32;
        fn CGDisplayIsBuiltin(display: u32) -> u32;
        fn CGDisplayVendorNumber(display: u32) -> u32;
        fn CGDisplayModelNumber(display: u32) -> u32;
        fn CGDisplaySerialNumber(display: u32) -> u32;
        fn CGDisplayPixelsWide(display: u32) -> usize;
        fn CGDisplayPixelsHigh(display: u32) -> usize;
    }

    /// Same enumeration order winit uses (CGGetActiveDisplayList).
    pub fn monitors() -> Vec<MonitorInfo> {
        let mut ids = [0u32; 16];
        let mut n = 0u32;
        let mut out = Vec::new();
        unsafe {
            if CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) != 0 {
                return out;
            }
            let main = CGMainDisplayID();
            for (i, &id) in ids[..n as usize].iter().enumerate() {
                let b = CGDisplayBounds(id);
                // vendor/model/serial is stable across reconnects, unlike the display ID
                let kind = if CGDisplayIsBuiltin(id) != 0 { "Built-in" } else { "External" };
                out.push(MonitorInfo {
                    index: i,
                    name: format!("{kind} {:04x}:{:04x}:{}", CGDisplayVendorNumber(id), CGDisplayModelNumber(id), CGDisplaySerialNumber(id)),
                    x: b.origin.x as i32,
                    y: b.origin.y as i32,
                    w: CGDisplayPixelsWide(id) as i32,
                    h: CGDisplayPixelsHigh(id) as i32,
                    primary: id == main,
                });
            }
        }
        out
    }

    pub fn attach_parent_console() {}
    pub fn suppress_error_dialogs() {}

    static CAFFEINATE: Mutex<Option<std::process::Child>> = Mutex::new(None);

    /// Hold off display/system sleep for the life of this process.
    pub fn keep_awake(on: bool) {
        let mut g = CAFFEINATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut c) = g.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if on {
            let pid = std::process::id().to_string();
            match std::process::Command::new("/usr/bin/caffeinate").args(["-dimsu", "-w", &pid]).spawn() {
                Ok(c) => *g = Some(c),
                Err(e) => tracing::warn!("caffeinate failed: {e}"),
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::MonitorInfo;
    pub fn monitors() -> Vec<MonitorInfo> {
        vec![MonitorInfo { index: 0, name: "Display 0".into(), x: 0, y: 0, w: 1920, h: 1080, primary: true }]
    }
    pub fn attach_parent_console() {}
    pub fn suppress_error_dialogs() {}
    pub fn keep_awake(_on: bool) {}
}

pub use imp::*;

/// Show a file in Finder / Explorer (best effort).
pub fn reveal(path: &std::path::Path) {
    let r = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg("-R").arg(path).spawn()
    } else if cfg!(windows) {
        std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn()
    };
    if let Err(e) = r {
        tracing::warn!("couldn't reveal {}: {e}", path.display());
    }
}

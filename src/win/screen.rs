//! Monitor geometry for placing the quick panel, in physical pixels.

use windows::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::{
        GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        MonitorFromRect,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::GetCursorPos,
    },
};

use crate::placement::Rect;

impl From<RECT> for Rect {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Screen {
    pub monitor: Rect,
    pub work: Rect,
    /// 1.0 at 96 DPI.
    pub scale: f32,
}

/// The screen showing `anchor`, or the one with the mouse pointer.
pub fn find(anchor: Option<Rect>) -> Option<Screen> {
    // SAFETY: every pointer refers to a local variable of the documented type.
    unsafe {
        let monitor: HMONITOR = match anchor {
            Some(a) => {
                let r = RECT {
                    left: a.left,
                    top: a.top,
                    right: a.right,
                    bottom: a.bottom,
                };
                MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST)
            }
            None => {
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)
            }
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        Some(Screen {
            monitor: info.rcMonitor.into(),
            work: info.rcWork.into(),
            scale: x as f32 / 96.0,
        })
    }
}

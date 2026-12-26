//! Windows Settings shortcuts and the user's colours.

use windows::{
    UI::{
        Color,
        ViewManagement::{UIColorType, UISettings},
    },
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM},
        Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        System::{
            Com::{COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE},
            Threading::{CreateMutexW, GetCurrentThreadId},
        },
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                EnumThreadWindows, GetWindowTextW, MB_ICONERROR, MB_OK, MessageBoxW, SW_SHOWNORMAL,
            },
        },
    },
    core::{BOOL, HSTRING, PCWSTR, w},
};

use super::ComGuard;
use crate::destinations::{Destination, FALLBACK_URI};

/// Opens one allowlisted page, or the Settings home page if that fails.
pub fn open_settings(destination: Destination) -> Result<(), String> {
    let _com = ComGuard::new(COINIT(
        COINIT_APARTMENTTHREADED.0 | COINIT_DISABLE_OLE1DDE.0,
    ));
    open(destination.uri()).or_else(|_| open(FALLBACK_URI))
}

fn open(uri: &'static str) -> Result<(), String> {
    // SAFETY: all strings are NUL-terminated and outlive the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(uri),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Documented contract: values above 32 mean success.
    match result.0 as isize {
        33.. => Ok(()),
        code => Err(format!("shell error {code}")),
    }
}

/// The accent colour in the shades Windows uses for light and dark surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accent {
    pub on_light: [u8; 3],
    pub on_dark: [u8; 3],
}

impl Default for Accent {
    fn default() -> Self {
        Self {
            on_light: [0, 95, 184],
            on_dark: [96, 205, 255],
        }
    }
}

pub fn accent() -> Accent {
    let rgb = |c: Color| [c.R, c.G, c.B];
    let read = || -> windows::core::Result<Accent> {
        let ui = UISettings::new()?;
        Ok(Accent {
            on_light: rgb(ui.GetColorValue(UIColorType::AccentDark1)?),
            on_dark: rgb(ui.GetColorValue(UIColorType::AccentLight2)?),
        })
    };
    read().unwrap_or_default()
}

/// Held for the life of the process so only one QuickDeck runs per sign-in.
pub struct SingleInstance(HANDLE);

impl SingleInstance {
    pub fn acquire() -> Option<Self> {
        // SAFETY: a named mutex with default security; the handle is closed in Drop.
        unsafe {
            let handle = CreateMutexW(None, false, w!("Local\\QuickDeck.SingleInstance")).ok()?;
            let guard = Self(handle);
            (GetLastError() != ERROR_ALREADY_EXISTS).then_some(guard)
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: closes the handle opened in `acquire`.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub fn show_error(text: &str) {
    // SAFETY: strings outlive the modal call.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("QuickDeck"),
            MB_OK | MB_ICONERROR,
        )
    };
}

/// Finds a top-level window of the calling thread by its title.
pub fn own_window(title: &str) -> Option<isize> {
    struct Search {
        title: Vec<u16>,
        found: Option<isize>,
    }
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` points to the Search below for the whole enumeration.
        let search = unsafe { &mut *(data.0 as *mut Search) };
        let mut text = [0u16; 64];
        // SAFETY: a window of this process and a buffer that carries its length.
        let length = unsafe { GetWindowTextW(window, &mut text) } as usize;
        if text[..length] == search.title[..] {
            search.found = Some(window.0 as isize);
        }
        BOOL::from(search.found.is_none())
    }
    let mut search = Search {
        title: title.encode_utf16().collect(),
        found: None,
    };
    // SAFETY: the callback only runs during this call.
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(visit),
            LPARAM(&raw mut search as isize),
        );
    }
    search.found
}

/// Matches a window's title bar to the app theme, which may differ from Windows'.
pub fn set_dark_title_bar(window: isize, dark: bool) {
    let value = BOOL::from(dark);
    // SAFETY: a documented attribute with a pointer to a BOOL of the stated size.
    // An outdated handle or older Windows version only returns an error.
    let _ = unsafe {
        DwmSetWindowAttribute(
            HWND(window as *mut _),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const value).cast(),
            size_of::<BOOL>() as u32,
        )
    };
}

//! Opt-in launch at sign-in, as an ordinary shortcut in the user's Startup folder.
//! It is visible in Task Manager and can be removed there or in Explorer.

use std::{fs, path::PathBuf};

use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoTaskMemFree,
            IPersistFile,
        },
        UI::Shell::{
            FOLDERID_Startup, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
        },
    },
    core::{HSTRING, Interface, w},
};

use super::ComGuard;

/// Starts QuickDeck in the tray without showing the panel.
pub const BACKGROUND_FLAG: &str = "--background";

fn shortcut() -> Result<PathBuf, String> {
    // SAFETY: the returned string is copied, then freed as documented.
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DEFAULT, None)
            .map_err(|e| super::describe(&e))?;
        let path = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast_const().cast()));
        path.map(|p| PathBuf::from(p).join("QuickDeck.lnk"))
            .map_err(|e| e.to_string())
    }
}

pub fn is_enabled() -> bool {
    shortcut().is_ok_and(|p| p.exists())
}

pub fn set_enabled(on: bool) -> Result<(), String> {
    let link = shortcut()?;
    if !on {
        return match fs::remove_file(&link) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let create = || -> windows::core::Result<()> {
        let _com = ComGuard::new(COINIT_APARTMENTTHREADED);
        // SAFETY: COM is initialized on this thread and every string outlives its call.
        unsafe {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shell.SetPath(&HSTRING::from(exe.as_path()))?;
            shell.SetArguments(&HSTRING::from(BACKGROUND_FLAG))?;
            shell.SetDescription(w!("QuickDeck tray panel"))?;
            if let Some(dir) = exe.parent() {
                shell.SetWorkingDirectory(&HSTRING::from(dir))?;
            }
            shell
                .cast::<IPersistFile>()?
                .Save(&HSTRING::from(link.as_path()), true)
        }
    };
    create().map_err(|e| super::describe(&e))
}

//! The tray icon, global shortcuts and system notifications, on one hidden window.

use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc,
    },
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{
                HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
                UnregisterHotKey,
            },
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

use crate::{
    engine::{Engine, UiEvent},
    hotkey::Hotkey,
    icon,
    placement::Rect,
    prefs::{HotkeySlot, PRESET_COUNT},
};

const CLASS: PCWSTR = w!("QuickDeckShellWindow");
const WM_TRAY: u32 = WM_APP + 1;
/// Something changed: check hotkeys and tooltip again.
const WM_SYNC: u32 = WM_APP + 2;
const WM_STOP: u32 = WM_APP + 3;
/// Sent by a second copy of QuickDeck before it exits.
const WM_SHOW_PANEL: u32 = WM_APP + 4;

const TIMER_DEVICES: usize = 1;
const TIMER_RESUME: usize = 2;
const DEVICE_DEBOUNCE_MS: u32 = 700;
const RESUME_DELAY_MS: u32 = 2000;

const MENU_DASHBOARD: usize = 1;
const MENU_PREFERENCES: usize = 2;
const MENU_QUIT: usize = 3;

const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// Window handle of the tray thread, so other threads can post to it.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Shortcuts are released while the user is recording a new one.
static HOTKEYS_PAUSED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

struct Tray {
    engine: Arc<Engine>,
    window: HWND,
    icon: HICON,
    tooltip: String,
    registered: HashMap<HotkeySlot, Hotkey>,
    /// Shortcuts Windows refused, so the same failure is not retried on every change.
    refused: HashMap<HotkeySlot, Hotkey>,
    taskbar_created: u32,
}

fn post(message: u32) {
    let window = WINDOW.load(Ordering::Acquire);
    if window != 0 {
        // SAFETY: posting to a window that no longer exists fails harmlessly.
        let _ =
            unsafe { PostMessageW(Some(HWND(window as *mut _)), message, WPARAM(0), LPARAM(0)) };
    }
}

pub fn pause_hotkeys(paused: bool) {
    if HOTKEYS_PAUSED.swap(paused, Ordering::AcqRel) != paused {
        post(WM_SYNC);
    }
}

/// Asks an already running QuickDeck to show its panel.
pub fn show_existing() -> bool {
    // SAFETY: a window lookup by class name and a posted message without pointers.
    unsafe {
        FindWindowW(CLASS, PCWSTR::null())
            .and_then(|w| {
                let mut pid = 0;
                GetWindowThreadProcessId(w, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                PostMessageW(Some(w), WM_SHOW_PANEL, WPARAM(0), LPARAM(0))
            })
            .is_ok()
    }
}

/// Starts the tray thread and returns once the icon is in place or has failed.
pub fn start(engine: &Arc<Engine>) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let for_thread = engine.clone();
    let thread = std::thread::Builder::new()
        .name("quickdeck-tray".into())
        .spawn(move || {
            let created = create(for_thread);
            let ok = created.is_ok();
            let _ = tx.send(created);
            if ok {
                message_loop();
            }
        })
        .map_err(|e| e.to_string())?;
    engine.own_thread(thread);
    let result = rx.recv().map_err(|e| e.to_string())?;
    engine.on_tray_change(|| post(WM_SYNC));
    post(WM_SYNC);
    result
}

/// Removes the icon and shortcuts and ends the tray thread.
pub fn stop() {
    post(WM_STOP);
}

fn create(engine: Arc<Engine>) -> Result<(), String> {
    // SAFETY: standard window creation. The class name and procedure are static.
    unsafe {
        let module = GetModuleHandleW(None).map_err(|e| super::describe(&e))?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        // A hidden top-level window: message-only windows miss the broadcasts we need.
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            w!("QuickDeck tray"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        )
        .map_err(|e| super::describe(&e))?;
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let tray = Tray {
            engine,
            window,
            icon: make_icon(size).map_err(|e| super::describe(&e))?,
            tooltip: "QuickDeck".into(),
            registered: HashMap::new(),
            refused: HashMap::new(),
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        let added = tray.add_icon();
        TRAY.with_borrow_mut(|t| *t = Some(tray));
        WINDOW.store(window.0 as isize, Ordering::Release);
        added
    }
}

fn message_loop() {
    let mut msg = MSG::default();
    // SAFETY: the usual message loop; GetMessageW returns 0 on WM_QUIT and -1 on error.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn make_icon(size: i32) -> windows::core::Result<HICON> {
    let mut bgra = icon::render(size as u32);
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    // One mask bit per pixel, rows padded to 16 bits. Alpha decides, so all zero.
    let mask = vec![0u8; ((size as usize).div_ceil(16) * 2) * size as usize];
    // SAFETY: both buffers have the size implied by `size` and 32 bits per pixel.
    unsafe { CreateIcon(None, size, size, 1, 32, mask.as_ptr(), bgra.as_ptr()) }
}

impl Tray {
    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        let tip: Vec<u16> = self
            .tooltip
            .encode_utf16()
            .take(data.szTip.len() - 1)
            .collect();
        data.szTip[..tip.len()].copy_from_slice(&tip);
        data
    }

    fn add_icon(&self) -> Result<(), String> {
        let mut data = self.data();
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // SAFETY: `data` is fully initialized and declares its size.
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                return Err("Windows did not accept the tray icon.".into());
            }
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
        Ok(())
    }

    fn icon_rect(&self) -> Option<Rect> {
        let id = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.window,
            uID: 1,
            ..Default::default()
        };
        // SAFETY: `id` declares its size and names our own icon.
        unsafe { Shell_NotifyIconGetRect(&id) }.ok().map(Into::into)
    }

    fn sync(&mut self) {
        let tooltip = self.engine.tooltip();
        if tooltip != self.tooltip {
            self.tooltip = tooltip;
            // SAFETY: updates our own icon.
            let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data()) };
        }
        self.sync_hotkeys();
    }

    fn sync_hotkeys(&mut self) {
        let prefs = self.engine.prefs();
        let paused = HOTKEYS_PAUSED.load(Ordering::Acquire);
        let slots =
            || std::iter::once(HotkeySlot::Panel).chain((0..PRESET_COUNT).map(HotkeySlot::Preset));
        let wanted = |slot| if paused { None } else { prefs.hotkey(slot) };
        // Release everything first so two actions can swap shortcuts.
        for slot in slots() {
            if self.registered.get(&slot).copied() != wanted(slot)
                && self.registered.remove(&slot).is_some()
            {
                // SAFETY: unregisters an ID this window registered.
                let _ = unsafe { UnregisterHotKey(Some(self.window), hotkey_id(slot)) };
            }
        }
        if paused {
            self.refused.clear();
            return;
        }
        for slot in slots() {
            let Some(key) = wanted(slot) else {
                self.refused.remove(&slot);
                self.engine.state().hotkey_errors.remove(&slot);
                continue;
            };
            if self.registered.contains_key(&slot) || self.refused.get(&slot) == Some(&key) {
                continue;
            }
            // SAFETY: registers for our own window. It fails if another program has the key.
            match unsafe {
                RegisterHotKey(
                    Some(self.window),
                    hotkey_id(slot),
                    modifiers(key),
                    u32::from(key.vk),
                )
            } {
                Ok(()) => {
                    self.registered.insert(slot, key);
                    self.refused.remove(&slot);
                    if self.engine.state().hotkey_errors.remove(&slot).is_some() {
                        self.engine.repaint();
                    }
                }
                Err(_) => {
                    self.refused.insert(slot, key);
                    let text = format!(
                        "{key} is already used by another program. Choose a different shortcut."
                    );
                    self.engine.state().hotkey_errors.insert(slot, text);
                    self.engine.repaint();
                }
            }
        }
    }

    fn on_hotkey(&self, id: usize) {
        match id {
            1 => self.engine.send_ui(UiEvent::TogglePanel { anchor: None }),
            n => self.engine.apply_preset(n - 2),
        }
    }

    fn release(self) {
        // SAFETY: removes only what this window created, on the thread that created it.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
            for slot in self.registered.keys() {
                let _ = UnregisterHotKey(Some(self.window), hotkey_id(*slot));
            }
            let _ = DestroyIcon(self.icon);
            WINDOW.store(0, Ordering::Release);
            let _ = DestroyWindow(self.window);
            PostQuitMessage(0);
        }
    }
}

fn hotkey_id(slot: HotkeySlot) -> i32 {
    match slot {
        HotkeySlot::Panel => 1,
        HotkeySlot::Preset(i) => i as i32 + 2,
    }
}

fn modifiers(key: Hotkey) -> HOT_KEY_MODIFIERS {
    let mut m = MOD_NOREPEAT;
    for (on, flag) in [
        (key.ctrl, MOD_CONTROL),
        (key.alt, MOD_ALT),
        (key.shift, MOD_SHIFT),
    ] {
        if on {
            m |= flag;
        }
    }
    m
}

/// Shows the right-click menu and returns the chosen command, or 0.
fn show_menu(window: HWND, at: POINT) -> usize {
    // SAFETY: the menu is created, used and destroyed here. Making the hidden window
    // foreground first is the documented way to let the menu close on an outside click.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        let _ = AppendMenuW(menu, MF_STRING, MENU_DASHBOARD, w!("Open dashboard"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_PREFERENCES, w!("Preferences"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));
        let _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        chosen.0 as usize
    }
}

fn on_tray_event(window: HWND, w: WPARAM, l: LPARAM) {
    // Version 4 layout: the event is in the low word of lParam, coordinates in wParam.
    match l.0 as u32 & 0xFFFF {
        NIN_SELECT | NIN_KEYSELECT => with(|t| {
            let anchor = t.icon_rect();
            t.engine.send_ui(UiEvent::TogglePanel { anchor });
        }),
        WM_CONTEXTMENU => {
            let at = POINT {
                x: i32::from(w.0 as i16),
                y: i32::from((w.0 >> 16) as i16),
            };
            // The menu runs its own message loop, so nothing may stay borrowed here.
            let event = match show_menu(window, at) {
                MENU_DASHBOARD => UiEvent::OpenDashboard { preferences: false },
                MENU_PREFERENCES => UiEvent::OpenDashboard { preferences: true },
                MENU_QUIT => UiEvent::Quit,
                _ => return,
            };
            with(|t| t.engine.send_ui(event));
        }
        _ => {}
    }
}

fn with(f: impl FnOnce(&mut Tray)) {
    TRAY.with(|t| {
        if let Ok(mut t) = t.try_borrow_mut()
            && let Some(t) = t.as_mut()
        {
            f(t);
        }
    });
}

fn timer(window: HWND, id: usize, delay: u32) {
    // SAFETY: setting an existing timer ID restarts it, which is the debounce we want.
    unsafe { SetTimer(Some(window), id, delay, None) };
}

extern "system" fn window_proc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => on_tray_event(window, w, l),
        WM_SYNC => with(Tray::sync),
        WM_HOTKEY => with(|t| t.on_hotkey(w.0)),
        WM_SHOW_PANEL => with(|t| t.engine.send_ui(UiEvent::ShowPanel)),
        WM_STOP => {
            if let Some(tray) = TRAY.with(|t| t.try_borrow_mut().ok().and_then(|mut t| t.take())) {
                tray.release();
            }
        }
        WM_DEVICECHANGE if w.0 as u32 == DBT_DEVNODES_CHANGED => {
            timer(window, TIMER_DEVICES, DEVICE_DEBOUNCE_MS);
        }
        WM_DISPLAYCHANGE => with(|t| t.engine.refresh_displays()),
        WM_POWERBROADCAST if w.0 as u32 == PBT_APMRESUMEAUTOMATIC => {
            timer(window, TIMER_RESUME, RESUME_DELAY_MS);
        }
        WM_TIMER => {
            // SAFETY: stops a timer this window started, making it one-shot.
            let _ = unsafe { KillTimer(Some(window), w.0) };
            with(|t| {
                if w.0 == TIMER_RESUME {
                    t.engine.refresh_controls();
                } else {
                    t.engine.refresh_displays();
                }
                t.engine.refresh_devices();
            });
        }
        // Mouse, keyboard or theme settings changed somewhere, possibly by us.
        WM_SETTINGCHANGE => with(|t| {
            t.engine.refresh_input();
            t.engine.notify();
        }),
        _ if msg >= 0xC000 => with(|t| {
            if msg == t.taskbar_created {
                let _ = t.add_icon(); // Explorer restarted and forgot every icon
            }
        }),
        _ => {
            // SAFETY: forwards the unmodified arguments we were given.
            return unsafe { DefWindowProcW(window, msg, w, l) };
        }
    }
    if msg == WM_POWERBROADCAST {
        LRESULT(1)
    } else {
        LRESULT(0)
    }
}

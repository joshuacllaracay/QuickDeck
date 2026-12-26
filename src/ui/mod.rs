//! The user interface: one quick panel window and one dashboard window.

pub mod access;
pub mod dashboard;
pub mod panel;
pub mod rows;
pub mod theme;
pub mod widgets;

use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Key, ThemePreference, ViewportBuilder, ViewportCommand, ViewportId, vec2,
};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    window::Window,
};

use crate::{
    engine::{Engine, UiEvent},
    icon,
    model::{ControlId, PinTarget},
    placement::{Rect, place_panel},
    prefs::ThemeChoice,
    win::{screen, shell, system},
};
use dashboard::{DashboardState, Page};
use panel::{Ask, PanelState};
use rows::{Cx, Place};

const DASHBOARD_TITLE: &str = "QuickDeck dashboard";
const MARGIN: f32 = 12.0;
/// Clicking the tray icon first takes focus away, which closes the panel. A click
/// arriving this soon afterwards meant "close", not "open again".
const REOPEN_GUARD: Duration = Duration::from_millis(400);

fn dashboard_id() -> ViewportId {
    ViewportId::from_hash_of("dashboard")
}

fn window_icon() -> egui::IconData {
    egui::IconData {
        rgba: icon::render(64),
        width: 64,
        height: 64,
    }
}

/// Window options for the quick panel. It stays hidden until the app places it.
pub fn native_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("QuickDeck")
            .with_icon(window_icon())
            .with_inner_size(vec2(panel::WIDTH, 480.0))
            // The toolkit reveals a window after its first frame, wherever that is.
            .with_position(egui::pos2(-20000.0, -20000.0))
            .with_visible(false)
            .with_active(false)
            .with_decorations(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_always_on_top(),
        ..Default::default()
    }
}

/// Shared with the dashboard window, which is drawn independently of the panel.
#[derive(Default)]
struct Dashboard {
    open: AtomicBool,
    /// Set once the window has painted and may be shown.
    shown: AtomicBool,
    state: Mutex<DashboardState>,
}

pub struct App {
    engine: Arc<Engine>,
    window: Option<Arc<Window>>,
    panel: PanelState,
    dashboard: Arc<Dashboard>,
    visible: bool,
    /// The panel closes on losing focus only after it had focus.
    had_focus: bool,
    hidden_at: Option<Instant>,
    anchor: Option<Rect>,
    /// Natural height of the panel in points.
    height: f32,
    applied_theme: Option<(ThemeChoice, system::Accent)>,
    focus_speed: bool,
    quitting: bool,
    connect_access: Box<dyn Fn(isize)>,
    access_ready: bool,
    /// Theme last given to the dashboard's title bar.
    dark_title: Option<bool>,
    first_frame: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Arc<Engine>, show: bool) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        // The panel is sized for the display scale; toolkit zoom would break that.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let window = cc.winit_window().cloned();
        if let Some(window) = &window {
            round_corners(window);
        }
        let dashboard = Arc::new(Dashboard::default());
        let (ctx, shared) = (cc.egui_ctx.clone(), dashboard.clone());
        engine.on_repaint(move || {
            ctx.request_repaint_of(ViewportId::ROOT);
            if shared.open.load(Ordering::Relaxed) {
                ctx.request_repaint_of(dashboard_id());
            }
        });
        if show {
            engine.send_ui(UiEvent::ShowPanel);
        }
        Self {
            engine,
            window,
            panel: PanelState::default(),
            dashboard,
            visible: false,
            had_focus: false,
            hidden_at: None,
            anchor: None,
            height: 480.0,
            applied_theme: None,
            focus_speed: false,
            quitting: false,
            connect_access: Box::new(access::DashboardAccess::install(
                &cc.egui_ctx,
                dashboard_id(),
            )),
            access_ready: false,
            dark_title: None,
            first_frame: true,
        }
    }

    fn place(&self) {
        let (Some(window), Some(s)) = (&self.window, screen::find(self.anchor)) else {
            return;
        };
        // Without a tray icon position, use the corner where Windows keeps it.
        let corner = Rect {
            left: s.work.right,
            top: s.work.bottom,
            right: s.work.right,
            bottom: s.work.bottom,
        };
        let px = |points: f32| (points * s.scale).round() as i32;
        let size = (px(panel::WIDTH), px(self.height));
        let r = place_panel(
            self.anchor.unwrap_or(corner),
            s.monitor,
            s.work,
            size,
            px(MARGIN),
        );
        let at = PhysicalPosition::new(r.left, r.top);
        // Moving to a monitor with another scale makes Windows resize the window,
        // so the position is set again after the size.
        window.set_outer_position(at);
        let _ = window.request_inner_size(PhysicalSize::new(r.width() as u32, r.height() as u32));
        window.set_outer_position(at);
    }

    fn max_height(&self) -> f32 {
        screen::find(self.anchor).map_or(600.0, |s| s.work.height() as f32 / s.scale - 2.0 * MARGIN)
    }

    fn show_panel(&mut self, ctx: &egui::Context, anchor: Option<Rect>, by_keyboard: bool) {
        self.anchor = anchor;
        self.place();
        if let Some(window) = &self.window {
            window.set_visible(true);
            window.focus_window();
        }
        self.visible = true;
        self.had_focus = false;
        self.focus_speed = by_keyboard;
        widgets::set_keyboard_mode(ctx, by_keyboard);
        self.engine.refresh_controls();
        if self
            .engine
            .prefs()
            .pins
            .iter()
            .any(|p| matches!(p.target, PinTarget::Device(_)))
        {
            self.engine.refresh_devices();
        }
        ctx.request_repaint();
    }

    fn hide_panel(&mut self, ctx: &egui::Context) {
        if !self.visible {
            return;
        }
        self.engine.finish_gesture();
        egui::Popup::close_all(ctx);
        if let Some(window) = &self.window {
            window.set_visible(false);
        }
        self.visible = false;
        self.hidden_at = Some(Instant::now());
    }

    fn open_dashboard(&mut self, ctx: &egui::Context, page: Option<Page>) {
        if let Some(page) = page {
            self.dashboard
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .page = page;
        }
        if self.dashboard.open.swap(true, Ordering::Relaxed) {
            ctx.send_viewport_cmd_to(dashboard_id(), ViewportCommand::Visible(true));
            ctx.send_viewport_cmd_to(dashboard_id(), ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd_to(dashboard_id(), ViewportCommand::Focus);
        }
        self.hide_panel(ctx);
        self.engine.refresh_devices();
        // Creating the window takes one pass of this one, even while it is hidden.
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_of(ViewportId::ROOT);
        ctx.request_repaint_of(dashboard_id());
    }

    fn handle(&mut self, ctx: &egui::Context, event: UiEvent) {
        match event {
            UiEvent::TogglePanel { anchor } => {
                let just_closed =
                    anchor.is_some() && self.hidden_at.is_some_and(|t| t.elapsed() < REOPEN_GUARD);
                if self.visible {
                    self.hide_panel(ctx);
                } else if !just_closed {
                    self.show_panel(ctx, anchor, anchor.is_none());
                }
            }
            UiEvent::ShowPanel => self.show_panel(ctx, None, false),
            UiEvent::OpenDashboard { preferences } => {
                self.open_dashboard(ctx, preferences.then_some(Page::Preferences));
            }
            UiEvent::Quit => {
                self.engine.finish_gesture();
                self.quitting = true;
                ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
            }
        }
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let wanted = (self.engine.prefs().theme, system::accent());
        if self.applied_theme != Some(wanted) {
            self.applied_theme = Some(wanted);
            theme::apply(ctx, wanted.1);
            ctx.set_theme(match wanted.0 {
                ThemeChoice::System => ThemePreference::System,
                ThemeChoice::Light => ThemePreference::Light,
                ThemeChoice::Dark => ThemePreference::Dark,
            });
        }
    }

    /// Prepares a newly created dashboard window for screen readers, then lets it paint.
    fn finish_dashboard_window(&mut self, ctx: &egui::Context) {
        if !self.dashboard.open.load(Ordering::Relaxed) {
            if std::mem::take(&mut self.access_ready) {
                access::detach();
                self.dark_title = None;
            }
        } else if !self.access_ready
            && let Some(window) = system::own_window(DASHBOARD_TITLE)
        {
            (self.connect_access)(window);
            self.access_ready = true;
            // The previous window may have drawn once more while closing and set this again.
            self.dashboard.shown.store(false, Ordering::Relaxed);
            self.sync_title_bar(ctx); // before the window is first shown
            ctx.send_viewport_cmd_to(dashboard_id(), ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint_of(dashboard_id());
        }
    }

    fn sync_title_bar(&mut self, ctx: &egui::Context) {
        let dark = ctx.theme() == egui::Theme::Dark;
        if self.access_ready
            && self.dark_title != Some(dark)
            && let Some(window) = system::own_window(DASHBOARD_TITLE)
        {
            system::set_dark_title_bar(window, dark);
            self.dark_title = Some(dark);
        }
    }

    fn show_dashboard(&self, ctx: &egui::Context) {
        if !self.dashboard.open.load(Ordering::Relaxed) {
            return;
        }
        let builder = ViewportBuilder::default()
            .with_title(DASHBOARD_TITLE)
            .with_visible(false) // shown after its first frame
            .with_icon(window_icon())
            .with_inner_size(vec2(900.0, 640.0))
            .with_min_inner_size(vec2(640.0, 420.0));
        let (engine, shared) = (self.engine.clone(), self.dashboard.clone());
        ctx.show_viewport_deferred(dashboard_id(), builder, move |ui, _| {
            widgets::track_input_mode(ui);
            let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
            let (view, prefs) = (engine.view(), engine.prefs());
            dashboard::show(
                ui,
                Cx {
                    engine: &engine,
                    view: &view,
                    prefs: &prefs,
                    place: Place::Dashboard,
                },
                &mut state,
            );
            if !shared.shown.swap(true, Ordering::Relaxed) {
                ui.ctx().send_viewport_cmd(ViewportCommand::Visible(true));
                ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
            }
            if ui.input(|i| i.viewport().close_requested()) {
                state.close();
                shared.open.store(false, Ordering::Relaxed);
                ui.ctx().request_repaint_of(ViewportId::ROOT);
            }
        });
    }
}

impl eframe::App for App {
    /// Runs even while both windows are hidden, so the tray can reach the app.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        for event in self.engine.take_ui_events() {
            self.handle(ctx, event);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            // Alt+F4 closes the panel; only Quit ends QuickDeck.
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_panel(ctx);
        }
        self.finish_dashboard_window(ctx);
        if !self.visible
            && let Some(window) = &self.window
            && window.is_visible() == Some(true)
        {
            window.set_visible(false);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.apply_theme(&ctx);
        self.show_dashboard(&ctx);
        self.sync_title_bar(&ctx);
        if !self.visible {
            // The toolkit reveals the window after its very first frame; undo that.
            // A new dashboard window also needs one more turn to be finished.
            let dashboard = self.dashboard.open.load(Ordering::Relaxed) != self.access_ready;
            let revealed = self
                .window
                .as_ref()
                .is_some_and(|w| w.is_visible() == Some(true));
            if self.first_frame || dashboard || revealed {
                self.first_frame = false;
                ctx.request_repaint_after(Duration::from_millis(15));
            }
            return;
        }
        widgets::track_input_mode(ui);
        if std::mem::take(&mut self.focus_speed) {
            let speed = rows::slider_id(Place::Core, &ControlId::PointerSpeed);
            ctx.memory_mut(|m| m.request_focus(speed));
        }
        let (view, prefs) = (self.engine.view(), self.engine.prefs());
        let cx = Cx {
            engine: &self.engine,
            view: &view,
            prefs: &prefs,
            place: Place::Core,
        };
        let max = self.max_height();
        let (height, ask) = panel::show(ui, cx, &mut self.panel, max);
        let height = height.min(max);
        if (height - self.height).abs() > 0.5 {
            self.height = height;
            self.place();
            ctx.request_repaint();
        }
        match ask {
            Some(Ask::Dashboard) => self.open_dashboard(&ctx, Some(Page::Devices)),
            Some(Ask::Preferences) => self.open_dashboard(&ctx, Some(Page::Preferences)),
            None => {}
        }

        let focused = ui.input(|i| i.viewport().focused).unwrap_or(false);
        let popup = egui::Popup::is_any_open(&ctx);
        let escape = !popup && !ctx.text_edit_focused() && ui.input(|i| i.key_pressed(Key::Escape));
        if escape || (self.had_focus && !focused) {
            self.hide_panel(&ctx);
        }
        self.had_focus |= focused;
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        shell::stop();
    }
}

/// Windows 11 flyouts have rounded corners; borderless windows must ask for them.
fn round_corners(window: &Window) {
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = window.window_handle() else {
        return;
    };
    if let RawWindowHandle::Win32(h) = handle.as_raw() {
        let preference = DWMWCP_ROUND;
        // SAFETY: a live window handle and a pointer to a value of the stated size.
        // Windows 10 does not know the attribute and returns an error, which is fine.
        let _ = unsafe {
            DwmSetWindowAttribute(
                HWND(h.hwnd.get() as *mut _),
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const preference).cast(),
                size_of_val(&preference) as u32,
            )
        };
    }
}

//! Screen reader support for the dashboard window.
//!
//! eframe connects AccessKit to the main window only. This attaches a second
//! adapter to the dashboard and moves tree updates and requests across.

use std::{
    cell::RefCell,
    sync::{Arc, Mutex, PoisonError},
};

use accesskit_windows::{HWND, SubclassingAdapter};
use eframe::egui::{
    self, Event, FullOutput, Plugin, RawInput, ViewportId,
    accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate},
};

thread_local! {
    /// Lives on the UI thread, which owns the window.
    static ADAPTER: RefCell<Option<SubclassingAdapter>> = const { RefCell::new(None) };
}

type Requests = Arc<Mutex<Vec<ActionRequest>>>;

/// Wakes the dashboard when assistive technology asks for something.
struct Bridge {
    ctx: egui::Context,
    viewport: ViewportId,
    requests: Requests,
}

impl ActivationHandler for Bridge {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.ctx.enable_accesskit();
        self.ctx.request_repaint_of(self.viewport);
        None // the next frame delivers the full tree
    }
}

impl ActionHandler for Bridge {
    fn do_action(&mut self, request: ActionRequest) {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(request);
        self.ctx.request_repaint_of(self.viewport);
    }
}

/// Connects the adapter to the frames of one viewport.
pub struct DashboardAccess {
    viewport: ViewportId,
    requests: Requests,
    current: ViewportId,
}

impl DashboardAccess {
    pub fn install(ctx: &egui::Context, viewport: ViewportId) -> impl Fn(isize) + use<> {
        let requests = Requests::default();
        ctx.add_plugin(Self {
            viewport,
            requests: requests.clone(),
            current: ViewportId::ROOT,
        });
        let ctx = ctx.clone();
        // Must run before the window is shown for the first time.
        move |window| {
            let bridge = || Bridge {
                ctx: ctx.clone(),
                viewport,
                requests: requests.clone(),
            };
            let adapter = SubclassingAdapter::new(HWND(window as *mut _), bridge(), bridge());
            ADAPTER.set(Some(adapter));
        }
    }
}

/// Call after the window is gone.
pub fn detach() {
    ADAPTER.set(None);
}

impl Plugin for DashboardAccess {
    fn debug_name(&self) -> &'static str {
        "dashboard accessibility"
    }

    fn input_hook(&mut self, _: &egui::Context, input: &mut RawInput) {
        self.current = input.viewport_id;
        if self.current == self.viewport {
            let requests =
                std::mem::take(&mut *self.requests.lock().unwrap_or_else(PoisonError::into_inner));
            input
                .events
                .extend(requests.into_iter().map(Event::AccessKitActionRequest));
        }
    }

    fn output_hook(&mut self, _: &egui::Context, output: &mut FullOutput) {
        if self.current != self.viewport {
            return;
        }
        let Some(update) = output.platform_output.accesskit_update.take() else {
            return;
        };
        let events =
            ADAPTER.with_borrow_mut(|a| a.as_mut().and_then(|a| a.update_if_active(|| update)));
        if let Some(events) = events {
            events.raise();
        }
    }
}

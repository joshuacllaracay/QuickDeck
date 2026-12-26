#![windows_subsystem = "windows"]

use std::process::ExitCode;

use quickdeck::{
    engine::Engine,
    prefs::Store,
    ui::{self, App},
    win::{self, shell, startup::BACKGROUND_FLAG, system},
};

fn main() -> ExitCode {
    let background = std::env::args().any(|a| a == BACKGROUND_FLAG);
    let Some(_only_one) = system::SingleInstance::acquire() else {
        if !background {
            shell::show_existing();
        }
        return ExitCode::SUCCESS;
    };

    let (engine, receivers) = Engine::new(Store::default_location());
    win::start_workers(&engine, receivers);
    let tray = shell::start(&engine);
    if let Err(e) = &tray {
        engine.state().notice = Some(format!("The tray icon is unavailable: {e}"));
    }

    // Show the panel on first launch, and whenever there would be no other way in.
    let show = !background || tray.is_err() || !engine.prefs().launched;
    engine.update_prefs(|p| p.launched = true);
    let for_app = engine.clone();
    let result = eframe::run_native(
        "QuickDeck",
        ui::native_options(),
        Box::new(move |cc| Ok(Box::new(App::new(cc, for_app, show)))),
    );

    shell::stop();
    engine.shutdown();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            system::show_error(&format!(
                "QuickDeck could not open its window. It needs a graphics driver with OpenGL support.\n\n{e}"
            ));
            ExitCode::FAILURE
        }
    }
}

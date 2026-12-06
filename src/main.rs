mod app;
mod board;
mod document;

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    if let Err(error) = app::desktop::register() {
        eprintln!("NotesGraph : impossible d’associer l’icône au lanceur. {error}");
    }

    let (storage, document) = match document::storage::Storage::open() {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("NotesGraph : impossible d’ouvrir le tableau. {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([790.0, 480.0])
            .with_app_id(app::desktop::APP_ID)
            .with_icon(app::desktop::window_icon()),
        ..Default::default()
    };
    let result = eframe::run_native(
        "NotesGraph",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::NotesGraph::new(
                &cc.egui_ctx,
                storage,
                document,
            )))
        }),
    );
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("NotesGraph : {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

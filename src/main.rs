mod platform_host;

pub use notesgraph_application::document;

fn main() -> std::process::ExitCode {
    let pdf = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    if let Some(path) = &pdf
        && !notesgraph_application::is_pdf(path)
    {
        eprintln!("NotesGraph : choisissez un fichier PDF à importer.");
        return std::process::ExitCode::FAILURE;
    }
    #[cfg(target_os = "linux")]
    if let Err(error) = notesgraph_platform::desktop::register() {
        eprintln!("NotesGraph : impossible d’associer l’icône au lanceur. {error}");
    }

    let startup_failed = std::cell::Cell::new(false);
    let failed = &startup_failed;
    let options = eframe::NativeOptions {
        stencil_buffer: 8,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([790.0, 480.0])
            .with_app_id(notesgraph_platform::desktop::APP_ID)
            .with_icon(notesgraph_platform::desktop::window_icon()),
        ..Default::default()
    };
    let result = eframe::run_native(
        "NotesGraph",
        options,
        Box::new(move |cc| {
            let host = std::sync::Arc::new(platform_host::PlatformHost::new(cc));
            let Some(path) = pdf else {
                return Ok(Box::new(notesgraph_application::Startup::new(
                    &cc.egui_ctx,
                    failed,
                    host,
                )?));
            };
            let (storage, document) = document::storage::Storage::open_import(&path)?;
            let mut app = notesgraph_application::NotesGraph::new_with_host(
                &cc.egui_ctx,
                storage,
                document,
                host,
            );
            app.import_pdf(&cc.egui_ctx, path)?;
            Ok(Box::new(app))
        }),
    );
    match result {
        Ok(()) if startup_failed.get() => std::process::ExitCode::FAILURE,
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("NotesGraph : {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

mod app;
mod board;
mod document;

fn main() -> std::process::ExitCode {
    let pdf = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    if let Some(path) = &pdf
        && !app::is_pdf(path)
    {
        eprintln!("NotesGraph : choisissez un fichier PDF à importer.");
        return std::process::ExitCode::FAILURE;
    }
    #[cfg(target_os = "linux")]
    if let Err(error) = app::desktop::register() {
        eprintln!("NotesGraph : impossible d’associer l’icône au lanceur. {error}");
    }

    let opened = match &pdf {
        Some(path) => document::storage::Storage::open_import(path),
        None => document::storage::Storage::open(),
    };
    let (storage, document) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("NotesGraph : impossible d’ouvrir le tableau. {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let options = eframe::NativeOptions {
        stencil_buffer: 8,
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
            let mut app = app::NotesGraph::new(&cc.egui_ctx, storage, document);
            #[cfg(target_os = "linux")]
            app.connect_wayland_tablet(cc);
            if let Some(path) = pdf {
                app.import_pdf(&cc.egui_ctx, path)?;
            }
            Ok(Box::new(app))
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

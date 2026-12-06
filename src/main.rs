mod app;
mod canvas;
mod clipboard;
mod document;
mod editor;
mod formula;
mod history;
mod items;
mod links;
mod selection;
mod storage;
mod waypoints;

fn main() -> std::process::ExitCode {
    let (storage, document) = match storage::Storage::open() {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("NotesGraph : impossible d’ouvrir le tableau. {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([790.0, 480.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "NotesGraph",
        options,
        Box::new(move |cc| Ok(Box::new(app::NotesGraph::new(cc, storage, document)))),
    );
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("NotesGraph : {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

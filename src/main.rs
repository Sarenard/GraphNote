mod app;
mod canvas;
mod clipboard;
mod document;
mod editor;
mod file_picker;
mod formula;
mod history;
mod items;
mod links;
mod ocr;
mod selection;
mod storage;
mod waypoints;
mod world;

fn window_icon() -> eframe::egui::IconData {
    use resvg::{tiny_skia, usvg};

    let tree = usvg::Tree::from_str(include_str!("../assets/pen.svg"), &usvg::Options::default())
        .expect("icône SVG intégrée valide");
    let size = tree.size().to_int_size();
    let mut image = tiny_skia::Pixmap::new(size.width(), size.height())
        .expect("dimensions de l’icône intégrée valides");
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut image.as_mut());
    let rgba = image
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let pixel = pixel.demultiply();
            [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
        })
        .collect();
    eframe::egui::IconData {
        rgba,
        width: size.width(),
        height: size.height(),
    }
}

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
            .with_min_inner_size([790.0, 480.0])
            .with_icon(window_icon()),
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

mod app;
mod canvas;
mod editor;
mod formula;
mod items;
mod selection;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([790.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "NotesGraph",
        options,
        Box::new(|_| Ok(Box::new(app::NotesGraph::default()))),
    )
}

mod app;
mod canvas;
mod editor;
mod formula;
mod items;
mod selection;
mod waypoints;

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
        Box::new(|cc| Ok(Box::new(app::NotesGraph::new(cc)))),
    )
}

use egui::{Pos2, RawInput, pos2};
use notesgraph_board::board::coordinates::WorldPoint;
use notesgraph_document::Document;
use notesgraph_platform::wayland_tablet::{BTN_STYLUS, PenFrame, WaylandTablet};
use notesgraph_storage::Storage;
use notesgraph_ui_components::{theme::Palette, tool::Tool};
use wayland_client::WEnum;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_tool_v2::ButtonState;

use super::NotesGraph;

#[test]
fn dragging_with_a_side_button_pans_the_canvas_in_pen_mode() {
    let directory = tempfile::tempdir().unwrap();
    let document = Document::default();
    let storage =
        Storage::save_as(directory.path().join("Test.notesgraph"), &document, false).unwrap();
    let ctx = egui::Context::default();
    let mut app = NotesGraph::new(&ctx, storage, document);
    app.tool = Tool::Pen;
    let (send, events) = std::sync::mpsc::channel();
    let tablet = WaylandTablet::from_event_receiver(events);
    let screen = egui::Rect::from_min_max(Pos2::ZERO, pos2(500.0, 500.0));
    let world_origin = WorldPoint::from_units(0.0, 0.0);
    let mut render = |events| {
        send.send(events).unwrap();
        let mut input = RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        tablet.append_events(ctx.zoom_factor(), &mut input);
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.show_canvas(ui, Palette::new(false), false);
            });
        });
        let board = app.document.active();
        (
            board.camera.to_screen(&world_origin, app.viewport),
            board.items().len(),
        )
    };

    let (origin, _) = render(Vec::new());
    let start = screen.center();
    let delta = egui::vec2(65.0, 30.0);
    let mut pen = PenFrame {
        motion: Some(start),
        ..Default::default()
    };
    let mut events = Vec::new();
    pen.side_button(BTN_STYLUS, WEnum::Value(ButtonState::Pressed), &mut events);
    assert_eq!(render(std::mem::take(&mut events)), (origin, 0));
    pen.motion = Some(start + delta);
    pen.finish(&mut events);
    assert_eq!(render(std::mem::take(&mut events)), (origin + delta, 0));
    pen.side_button(BTN_STYLUS, WEnum::Value(ButtonState::Released), &mut events);
    render(std::mem::take(&mut events));
    pen.motion = Some(start);
    pen.finish(&mut events);
    assert_eq!(render(events), (origin + delta, 0));
}

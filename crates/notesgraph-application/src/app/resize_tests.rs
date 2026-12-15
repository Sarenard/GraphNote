use egui::{Context, Event, Key, Modifiers, PointerButton, RawInput, Rect, pos2, vec2};
use notesgraph_board::board::{
    coordinates::WorldPoint,
    items::{Item, NoteKind, TextNote},
};
use notesgraph_document::Document;
use notesgraph_storage::Storage;
use notesgraph_ui_components::theme::Palette;
use std::f64::consts::FRAC_PI_2;

use super::NotesGraph;

#[test]
fn dragging_a_selected_notes_handle_reflows_text_and_can_be_undone() {
    let ctx = Context::default();
    let directory = tempfile::tempdir().unwrap();
    let document = Document::default();
    let storage =
        Storage::save_as(directory.path().join("Test.notesgraph"), &document, false).unwrap();
    let mut app = NotesGraph::new(&ctx, storage, document);
    let anchor = WorldPoint::from_units(-125.0, -85.0);
    let source = "Un texte assez long pour revenir à la ligne.";
    let note = Item::Note(TextNote::new(
        anchor.clone(),
        source.to_owned(),
        NoteKind::Text,
    ));
    let note = note.transformed(&anchor, FRAC_PI_2, 1.25).unwrap();
    app.edits.put_item(&mut app.document, None, note);
    app.selection.select(0..1);
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 900.0));
    let run = |app: &mut NotesGraph, events| {
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..RawInput::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| app.show_canvas(ui, Palette::new(false), false));
            },
        );
    };
    let frame = |app: &NotesGraph| {
        let board = app.document.active();
        board.items()[0]
            .resize_frame(&board.camera, app.viewport)
            .unwrap()
    };
    let click = |at, pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    run(&mut app, vec![]);
    let original = frame(&app);
    let right = original.edge_points[1];
    let narrower = right + vec2(0.0, (110.0 - original.size[0]) as f32 * 1.25);
    run(
        &mut app,
        vec![Event::PointerMoved(right), click(right, true)],
    );
    run(&mut app, vec![Event::PointerMoved(narrower)]);
    assert!(app.selection.is_moving());
    run(&mut app, vec![click(narrower, false)]);
    let resized = frame(&app);
    assert!((resized.size[0] - 110.0).abs() < 0.1);
    assert!(resized.size[1] > original.size[1]);

    let corner = resized.edge_points[0];
    run(
        &mut app,
        vec![Event::PointerMoved(corner), click(corner, true)],
    );
    run(
        &mut app,
        vec![Event::PointerMoved(corner + vec2(-100.0, 80.0))],
    );
    assert!(app.selection.is_moving());
    run(
        &mut app,
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert_eq!(frame(&app).size, resized.size);
    assert!(app.edits.undo(&mut app.document));
    run(&mut app, vec![]);
    assert_eq!(frame(&app).size, original.size);
    assert!(app.edits.redo(&mut app.document));
    run(&mut app, vec![]);
    assert_eq!(frame(&app).size, resized.size);
    let item = &app.document.active().items()[0];
    assert_eq!(item.anchor(), &anchor);
    assert!(matches!(item.content(), Item::Note(note) if note.source == source));

    let diagonal = corner
        - app
            .document
            .active()
            .camera
            .to_screen(&resized.pivot, app.viewport);
    run(
        &mut app,
        vec![Event::PointerMoved(corner), click(corner, true)],
    );
    run(&mut app, vec![Event::PointerMoved(corner + diagonal)]);
    run(&mut app, vec![click(corner + diagonal, false)]);
    let scaled = frame(&app);
    assert_eq!(scaled.size, resized.size);
    assert_eq!(scaled.pivot, resized.pivot);
    assert!((scaled.screen_unit / resized.screen_unit - 2.0).abs() < 0.001);
    assert!(app.edits.undo(&mut app.document));
    run(&mut app, vec![]);
    assert_eq!(frame(&app).screen_unit, resized.screen_unit);
}

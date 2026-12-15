use eframe::egui::{Pos2, Rect, Vec2};
use notesgraph_board::board::{
    coordinates::WorldPoint,
    items::{Item, NoteKind, TextNote},
};
use notesgraph_document::{Document, history::EditHistory};

#[test]
fn locked_grid_level_is_saved_with_the_board() {
    let mut document = Document::default();
    let old = serde_json::to_vec(&document).unwrap();
    let level = document.active().camera.dot_level(None);
    document.active_mut().locked_dot_level = Some(level);
    let saved = serde_json::to_vec(&document).unwrap();
    assert_eq!(
        Document::read(saved.as_slice())
            .unwrap()
            .active()
            .locked_dot_level,
        Some(level)
    );
    assert_eq!(
        Document::read(old.as_slice())
            .unwrap()
            .active()
            .locked_dot_level,
        None
    );
}

#[test]
fn extreme_zoom_keeps_the_anchor_and_distinct_points_after_saving() {
    let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
    let anchor = Pos2::new(530.0, 170.0);
    let mut document = Document::default();
    let camera = &mut document.active_mut().camera;
    camera.center = WorldPoint::from_units(1_000_000_000_000.0, -42.0);
    let anchored = camera.to_world(anchor, viewport);

    for _ in 0..1200 {
        camera.zoom_at(2.0, anchor, viewport);
    }
    assert_eq!(camera.to_screen(&anchored, viewport), anchor);
    let nearby = anchor + Vec2::new(22.0, 3.0);
    let point = camera.to_world(nearby, viewport);
    assert_ne!(point, anchored);
    assert_eq!(camera.to_screen(&point, viewport), nearby);

    let mut note = TextNote::new(point.clone(), "Note profonde".into(), NoteKind::Text);
    note.scale = camera.zoom;
    EditHistory::default().put_item(&mut document, None, Item::Note(note));
    let bytes = serde_json::to_vec(&document).unwrap();
    let read = Document::read(bytes.as_slice()).unwrap();
    assert_eq!(read.active().camera, document.active().camera);
    let Item::Note(note) = &read.active().items()[0] else {
        panic!("note attendue");
    };
    assert_eq!(note.position, point);
    let camera = &read.active().camera;
    assert_eq!(camera.zoom.text_scale(note.scale), Some(1.0));
    assert_eq!(
        camera
            .card_bounds(&note.position, Vec2::splat(56.0), note.scale, viewport)
            .size(),
        Vec2::splat(56.0)
    );
}

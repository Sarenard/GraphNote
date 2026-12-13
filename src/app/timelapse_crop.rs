use egui::{
    Color32, CursorIcon, PointerButton, Pos2, Rect, Response, Stroke, StrokeKind, Ui,
    emath::RectTransform, pos2,
};

use super::theme::ACCENT;

pub(super) const UNIT_RECT: Rect = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));

pub(super) struct CropEditor {
    pub area: Option<Rect>,
    drag: Option<(Pos2, Rect)>,
}

impl CropEditor {
    pub fn new(area: Option<Rect>) -> Self {
        Self { area, drag: None }
    }

    pub fn show(&mut self, ui: &Ui, response: &Response) {
        let image = response.rect;
        if response.drag_started_by(PointerButton::Primary)
            && let Some(origin) = ui.input(|input| input.pointer.press_origin())
        {
            let origin = RectTransform::from_to(image, UNIT_RECT).transform_pos_clamped(origin);
            self.drag = Some((origin, Rect::from_min_max(origin, origin)));
        }
        if let Some((origin, area)) = &mut self.drag
            && let Some(position) = response.interact_pointer_pos()
        {
            let position = RectTransform::from_to(image, UNIT_RECT).transform_pos_clamped(position);
            *area = Rect::from_two_pos(*origin, position);
        }
        if response.drag_stopped_by(PointerButton::Primary)
            && let Some((_, area)) = self.drag.take()
            && (area.size() * image.size()).min_elem() >= 4.0
        {
            self.area = Some(area);
        }
        response.clone().on_hover_cursor(CursorIcon::Crosshair);

        if let Some(area) = self.drag.map(|(_, area)| area).or(self.area) {
            let crop = RectTransform::from_to(UNIT_RECT, image).transform_rect(area);
            let painter = ui.painter().with_clip_rect(image);
            let shade = Color32::from_black_alpha(150);
            for outside in [
                Rect::from_min_max(image.min, pos2(image.right(), crop.top())),
                Rect::from_min_max(pos2(image.left(), crop.bottom()), image.max),
                Rect::from_min_max(pos2(image.left(), crop.top()), crop.left_bottom()),
                Rect::from_min_max(crop.right_top(), pos2(image.right(), crop.bottom())),
            ] {
                if outside.is_positive() {
                    painter.rect_filled(outside, 0.0, shade);
                }
            }
            painter.rect_stroke(crop, 0.0, Stroke::new(1.5_f32, ACCENT), StrokeKind::Inside);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, Event, Modifiers, RawInput, Sense, vec2};

    #[test]
    fn a_backwards_drag_from_the_preview_clamps_at_its_edges() {
        let ctx = Context::default();
        let mut editor = CropEditor::new(None);
        let mut frame = |events| {
            let mut image = Rect::NOTHING;
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(200.0, 100.0), Sense::drag());
                        image = rect;
                        editor.show(ui, &response);
                    });
                },
            );
            image
        };
        let image = frame(vec![]);
        let from = image.center() + vec2(50.0, 25.0);
        let to = image.left_top() - vec2(20.0, 10.0);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(from), button(from, true)]);
        frame(vec![Event::PointerMoved(to)]);
        frame(vec![button(to, false)]);
        assert_eq!(
            editor.area,
            Some(Rect::from_min_max(Pos2::ZERO, pos2(0.75, 0.75)))
        );
    }
}

use std::ops::RangeInclusive;

use egui::Ui;

pub(super) const POSITIVE_SIZE: RangeInclusive<f32> = f32::from_bits(1)..=f32::MAX;
const SPEED: f64 = 0.02;

pub(super) fn scale_size(size: f32, logarithmic_delta: f64) -> f32 {
    (f64::from(size).ln() + logarithmic_delta)
        .clamp(
            f64::from(*POSITIVE_SIZE.start()).ln(),
            f64::from(f32::MAX).ln(),
        )
        .exp() as f32
}

pub(super) fn size_control(
    ui: &mut Ui,
    size: &mut f32,
    range: RangeInclusive<f32>,
    prefix: &str,
    suffix: &str,
) -> egui::Response {
    let allows_zero = *range.start() == 0.0;
    let min = f64::from(range.start().max(*POSITIVE_SIZE.start())).ln();
    let max = f64::from(*range.end()).ln();
    // An automatic dimension starts at zero. Use one unit as the reference
    // for the first drag, while keeping zero available through text entry.
    let original = if *size == 0.0 {
        min - 1.0
    } else {
        f64::from(*size).ln()
    };
    let lower_bound = if allows_zero { min - 1.0 } else { min };
    let mut logarithm = original;
    let response = ui.add(
        egui::DragValue::new(&mut logarithm)
            .range(lower_bound..=max)
            .prefix(prefix)
            .suffix(suffix)
            .speed(SPEED)
            .fixed_decimals(12)
            .custom_formatter(move |value, _| {
                let size = if value < min { 0.0 } else { value.exp() as f32 };
                if size == 0.0 {
                    return "0".into();
                }
                if (0.01..1_000_000.0).contains(&size) {
                    size.to_string()
                } else {
                    format!("{size:e}")
                }
            })
            .custom_parser(move |text| {
                let size: f64 = text.trim().parse().ok()?;
                if allows_zero && size == 0.0 {
                    Some(lower_bound)
                } else {
                    (size.is_finite() && size > 0.0).then(|| size.ln().max(min))
                }
            }),
    );
    if response.dragged() {
        // Use the movement directly to avoid DragValue snapping to rounded logarithms.
        let mut delta = response.drag_motion();
        if delta == egui::Vec2::ZERO {
            delta = response.drag_delta();
        }
        let speed = if ui.input(|input| input.modifiers.shift_only()) {
            SPEED / 10.0
        } else {
            SPEED
        };
        let motion = f64::from(delta.x) - f64::from(delta.y);
        logarithm = if motion == 0.0 || (original < min && motion < 0.0) {
            original
        } else {
            (original.max(if *size == 0.0 { 0.0 } else { min }) + motion * speed).clamp(min, max)
        };
    }
    if logarithm != original {
        *size = if logarithm < min {
            0.0
        } else {
            (logarithm.exp() as f32).clamp(range.start().max(*POSITIVE_SIZE.start()), *range.end())
        };
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers};

    #[test]
    fn text_size_scales_with_relative_motion_and_can_go_below_eight() {
        let ctx = Context::default();
        let mut size = 17.0;
        let mut frame = |events| {
            let mut center = egui::Pos2::ZERO;
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        center = size_control(ui, &mut size, POSITIVE_SIZE, "", "")
                            .rect
                            .center();
                    });
                },
            );
            (center, size)
        };
        let (start, original) = frame(vec![]);
        frame(vec![
            Event::PointerMoved(start),
            Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ]);
        let movement = egui::vec2(50.0, 0.0);
        let (_, first) = frame(vec![
            Event::PointerMoved(start + movement),
            Event::MouseMoved(movement),
        ]);
        let (_, second) = frame(vec![Event::MouseMoved(movement)]);
        assert!((first / original - second / first).abs() < 0.00001);

        let (_, smaller) = frame(vec![Event::MouseMoved(-3.0 * movement)]);
        assert!(smaller < 8.0);
        let (_, restored) = frame(vec![Event::MouseMoved(movement)]);
        assert!((restored - original).abs() < 0.00001);
    }
}

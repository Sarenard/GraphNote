use std::f32::consts::{PI, TAU};

use egui::{Color32, Mesh, Pos2, Vec2};

pub(super) fn suitable(physical_width: f32, ink: Color32) -> bool {
    ink.is_opaque() && physical_width <= 128.0
}

pub(super) fn build<'a>(
    runs: impl IntoIterator<Item = &'a [Pos2]>,
    width: f32,
    pixels_per_point: f32,
    ink: Color32,
) -> Mesh {
    let mut mesh = Mesh::default();
    append(&mut mesh, runs, width, pixels_per_point, ink);
    mesh
}

pub(super) fn append<'a>(
    mesh: &mut Mesh,
    runs: impl IntoIterator<Item = &'a [Pos2]>,
    width: f32,
    pixels_per_point: f32,
    ink: Color32,
) {
    let pixel = pixels_per_point.recip();
    let radius = width * 0.5;
    let outer = radius + pixel * 0.5;
    let mut stroke = StrokeMesh {
        mesh,
        inner: (radius - pixel * 0.5).max(0.0),
        outer,
        color: ink.gamma_multiply((width / outer).min(1.0)),
        miter_limit: outer / (outer + 0.125 * pixel),
        arc_density: (outer / pixel).sqrt(),
    };
    for run in runs {
        stroke.run(run);
    }
}

struct StrokeMesh<'a> {
    mesh: &'a mut Mesh,
    inner: f32,
    outer: f32,
    color: Color32,
    miter_limit: f32,
    arc_density: f32,
}

impl StrokeMesh<'_> {
    fn run(&mut self, run: &[Pos2]) {
        let Some(&first) = run.first() else {
            return;
        };
        let mut previous = first;
        let mut last_length = 0.0_f32;
        let mut section = 0;
        let mut tangent: Option<Vec2> = None;
        for &point in &run[1..] {
            if point == previous {
                continue;
            }
            let delta = point - previous;
            let length = delta.length();
            let direction = delta / length;
            if let Some(incoming) = tangent {
                let dot = incoming.dot(direction).clamp(-1.0, 1.0);
                let miter = (0.5 * (1.0 + dot)).sqrt();
                let overhang = self.outer * (1.0 - miter * miter).max(0.0).sqrt();
                if miter >= self.miter_limit && overhang <= 0.5 * miter * length.min(last_length) {
                    let normal = (incoming + direction).rot90() / (1.0 + dot);
                    let join = self.section(previous, normal);
                    self.connect(section, join);
                    section = join;
                } else {
                    let incoming_end = self.section(previous, incoming.rot90());
                    self.connect(section, incoming_end);
                    let turn = (-incoming.rot90()).dot(direction).atan2(dot);
                    self.arc(previous, turn.signum() * incoming.rot90(), turn);
                    section = self.section(previous, direction.rot90());
                }
            } else {
                self.arc(previous, -direction.rot90(), PI);
                section = self.section(previous, direction.rot90());
            }
            previous = point;
            last_length = length;
            tangent = Some(direction);
        }

        if let Some(direction) = tangent {
            let end = self.section(previous, direction.rot90());
            self.connect(section, end);
            self.arc(previous, direction.rot90(), PI);
        } else {
            self.arc(first, Vec2::X, TAU);
        }
    }

    fn section(&mut self, point: Pos2, normal: Vec2) -> u32 {
        let start = self.mesh.vertices.len() as u32;
        for (offset, color) in [
            (-self.outer, Color32::TRANSPARENT),
            (-self.inner, self.color),
            (self.inner, self.color),
            (self.outer, Color32::TRANSPARENT),
        ] {
            self.mesh.colored_vertex(point + offset * normal, color);
        }
        start
    }

    fn connect(&mut self, from: u32, to: u32) {
        for offset in 0..3 {
            self.quad(
                from + offset,
                to + offset,
                to + offset + 1,
                from + offset + 1,
            );
        }
    }

    fn arc(&mut self, center: Pos2, start_normal: Vec2, sweep: f32) {
        // The chord error at the outside of the antialiasing fringe stays below 1/8 pixel.
        let steps = (sweep.abs() * self.arc_density.max(1.5)).ceil() as u32;
        let center_index = self.mesh.vertices.len() as u32;
        self.mesh.colored_vertex(center, self.color);
        for index in 0..=steps {
            let angle = sweep * index as f32 / steps as f32;
            let (sin, cos) = angle.sin_cos();
            let normal = cos * start_normal - sin * start_normal.rot90();
            self.mesh
                .colored_vertex(center + self.inner * normal, self.color);
            self.mesh
                .colored_vertex(center + self.outer * normal, Color32::TRANSPARENT);
        }
        for step in 0..steps {
            let edge = center_index + 1 + 2 * step;
            self.mesh.add_triangle(center_index, edge, edge + 2);
            self.quad(edge, edge + 1, edge + 3, edge + 2);
        }
    }

    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.mesh.add_triangle(a, b, c);
        self.mesh.add_triangle(a, c, d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn round_caps_and_reversals_cover_their_outer_edges() {
        let run = [pos2(5.0, 5.0), pos2(20.0, 5.0), pos2(10.0, 5.0)];
        let mesh = build([run.as_slice()], 8.0, 1.0, Color32::BLACK);
        let covers = |point: Pos2| {
            mesh.triangles().any(|ids| {
                let [a, b, c] = ids.map(|id| mesh.vertices[id as usize].pos);
                let side = |from: Pos2, to: Pos2| (to - from).rot90().dot(point - from);
                let edges = [side(a, b), side(b, c), side(c, a)];
                (b - a).rot90().dot(c - a).abs() > 0.001
                    && (edges.iter().all(|&edge| edge >= 0.0)
                        || edges.iter().all(|&edge| edge <= 0.0))
            })
        };
        assert!(covers(pos2(2.0, 5.0)));
        assert!(covers(pos2(23.0, 5.0)));
        assert!(!covers(pos2(24.8, 5.0)));
        assert!(!covers(pos2(15.0, 9.8)));
    }
}

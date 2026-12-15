use std::ops::Range;

use egui::{Color32, ColorImage, Mesh, Painter, Rect, Shape};
use num_rational::BigRational;
use num_traits::{ToPrimitive, Zero};

use crate::board::{
    camera::Camera,
    coordinates::{Coordinate, WorldPoint},
};

use super::image::projected_polygon;

pub(super) fn paint(
    painter: &Painter,
    camera: &Camera,
    viewport: Rect,
    corners: &[WorldPoint; 4],
    image: &ColorImage,
) {
    let origin = &corners[0];
    let horizontal = corners[1].difference(origin);
    let vertical = corners[3].difference(origin);
    let cross = |a: &WorldPoint, b: &WorldPoint| &(&a.x * &b.y) - &(&a.y * &b.x);
    let area = cross(&horizontal, &vertical).rational();
    if area.is_zero() {
        return;
    }
    let local = [
        viewport.left_top(),
        viewport.right_top(),
        viewport.left_bottom(),
        viewport.right_bottom(),
    ]
    .map(|at| {
        let point = camera.to_world(at, viewport).difference(origin);
        [
            cross(&point, &vertical).rational() / &area,
            cross(&horizontal, &point).rational() / &area,
        ]
    });
    let pixels = |axis: usize, size: usize| {
        let scale = BigRational::from_integer(size.into());
        let positions = local.iter().map(|point| &point[axis] * &scale);
        visible_pixels(positions, size)
    };
    let [width, height] = image.size;
    let columns = pixels(0, width);
    let rows = pixels(1, height);
    let world = |x, y| {
        let u = Coordinate::from_float(x as f64 / width as f64);
        let v = Coordinate::from_float(y as f64 / height as f64);
        origin.offset(&WorldPoint {
            x: &(&horizontal.x * &u) + &(&vertical.x * &v),
            y: &(&horizontal.y * &u) + &(&vertical.y * &v),
        })
    };

    let mut mesh = Mesh::default();
    for y in rows {
        for x in columns.clone() {
            let color = image[(x, y)];
            if color == Color32::TRANSPARENT {
                continue;
            }
            let pixel = [
                world(x, y),
                world(x + 1, y),
                world(x + 1, y + 1),
                world(x, y + 1),
            ];
            let polygon = projected_polygon(&pixel, camera, viewport);
            if polygon.len() < 3 {
                continue;
            }
            let first = mesh.vertices.len() as u32;
            for vertex in &polygon {
                mesh.colored_vertex(vertex.pos, color);
            }
            for i in 1..polygon.len() as u32 - 1 {
                mesh.add_triangle(first, first + i, first + i + 1);
            }
        }
    }
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

fn visible_pixels(positions: impl Iterator<Item = BigRational>, size: usize) -> Range<usize> {
    let mut min = size;
    let mut max = 0;
    let zero = BigRational::zero();
    let limit = BigRational::from_integer(size.into());
    for position in positions {
        // Clamp before integer conversion to cover views far outside the tile.
        if position <= zero {
            min = 0;
        } else if position >= limit {
            max = size;
        } else {
            min = min.min(position.floor().to_integer().to_usize().unwrap());
            max = max.max(position.ceil().to_integer().to_usize().unwrap());
        }
    }
    min..max
}

#[cfg(test)]
mod tests {
    use egui::{Context, LayerId, Pos2, RawInput, vec2};

    use super::*;

    #[test]
    fn original_pixel_border_remains_visible_at_extreme_zoom() {
        let context = Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
        let corners = [[-1.0, -0.5], [1.0, -0.5], [1.0, 0.5], [-1.0, 0.5]]
            .map(|[x, y]| WorldPoint::from_units(x, y));
        let colors = [Color32::RED, Color32::GREEN];
        let image = ColorImage::new([2, 1], colors.to_vec());
        let mut camera = Camera::default();
        for _ in 0..1200 {
            camera.zoom_at(2.0, viewport.center(), viewport);
        }
        let offset = vec2(19.0, 0.0);
        camera.center = WorldPoint::ZERO.difference(&camera.zoom.world_delta(offset));

        let output = context.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            paint(&painter, &camera, viewport, &corners, &image);
        });
        let Shape::Mesh(mesh) = &output.shapes[0].shape else {
            panic!("maillage des pixels attendu")
        };
        let edge = viewport.center().x + offset.x;
        let x_for = |color| {
            mesh.vertices
                .iter()
                .filter(move |vertex| vertex.color == color)
                .map(|vertex| vertex.pos.x)
        };
        assert_eq!(x_for(colors[0]).reduce(f32::max), Some(edge));
        assert_eq!(x_for(colors[1]).reduce(f32::min), Some(edge));
        assert_eq!(x_for(colors[0]).reduce(f32::min), Some(viewport.left()));
        assert_eq!(x_for(colors[1]).reduce(f32::max), Some(viewport.right()));
    }
}

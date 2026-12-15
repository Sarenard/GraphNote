pub mod brush;
pub mod camera;
pub mod capture;
pub mod coordinates;
pub mod cut_outline;
pub mod fill;
pub mod formula;
pub mod items_geometry;
pub use items_geometry as geometry;
pub mod link;
pub mod stroke_mesh;
pub mod theme;
pub mod vector;
pub mod vector_clip;
pub mod vector_tiles;

pub type CanvasId = u64;
pub use fill::FilledRegion;
pub use items_geometry::ItemGeometry;

// Compatibility namespace for code/tests that used the original module layout.
pub mod board {
    pub use crate::{CanvasId, camera, coordinates, formula, vector, vector_clip, vector_tiles};
    pub mod items {
        pub use crate::{fill, geometry};
    }
}

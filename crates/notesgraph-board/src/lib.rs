pub mod board;
pub use notesgraph_geometry::theme;

pub mod app {
    pub mod theme {
        pub use crate::theme::{ACCENT, Palette};
    }
}

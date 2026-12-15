pub mod document;

pub use document::{
    Board, CanvasChoice, CanvasId, Document, ErasePreview, PaintMode, ROOT, Waypoint,
};
pub use document::{clipboard, history, timelapse};
pub use notesgraph_board::board;
pub use notesgraph_board::theme;

pub mod app {
    pub mod theme {
        pub use notesgraph_board::theme::{ACCENT, Palette};
    }
}

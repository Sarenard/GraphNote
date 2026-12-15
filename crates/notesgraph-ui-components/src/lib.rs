pub mod canvas_background;
pub mod editor;
pub mod frame_stats;
pub mod link_editor;
pub mod native_clipboard;
pub mod ocr;
pub mod resize;
pub mod selection;
pub mod selection_transform;
pub mod size_control;
pub mod timelapse_crop;
pub mod timelapse_render;
pub mod timelapse_video;
pub mod tool;
pub mod waypoints;

pub mod theme {
    pub use notesgraph_board::theme::{ACCENT, Palette, chrome};
}

pub mod background {
    pub use notesgraph_imports::background::*;
}

pub use notesgraph_board::board;
pub use notesgraph_document as document;

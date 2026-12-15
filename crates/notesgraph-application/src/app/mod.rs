mod application;
pub(crate) use notesgraph_imports::background;
mod bucket;
mod canvas;
mod file_picker;
pub mod host;
pub use file_picker::{Pick, PickerMode};
pub use host::{ApplicationHost, NullHost, PickerJob, PickerPoll};
pub(crate) use notesgraph_ui_components::editor;
mod editing;
mod eraser;
mod file_loading;
pub(crate) use notesgraph_ui_components::frame_stats;
mod files;
mod history_graph;
mod history_panel;
mod image_editor;
mod inline_note;
mod journey_map;
pub(crate) use notesgraph_imports::journey_map_source;
pub(crate) use notesgraph_ui_components::{link_editor, native_clipboard};
mod navigation;
pub(crate) use notesgraph_ui_components::ocr;
mod pdf;
pub(crate) use notesgraph_imports::{pdf_custom, pdf_layout, pdf_source};
mod pen_presets;
pub(crate) use notesgraph_ui_components::selection;
mod selection_menu;
mod settings;
pub(crate) use notesgraph_board::theme;
pub(crate) use notesgraph_ui_components::size_control;
mod timelapse;
pub(crate) use notesgraph_ui_components::timelapse_crop;
pub(crate) use notesgraph_ui_components::{timelapse_video, tool};
pub(crate) use tool::Tool;
mod toolbar;
pub(crate) use notesgraph_ui_components::waypoints;

#[cfg(test)]
mod resize_tests;

#[cfg(all(test, target_os = "linux"))]
mod wayland_tablet_tests;

pub use application::NotesGraph;
pub use file_loading::Startup;
pub use pdf_source::is_pdf;

mod application;
mod bucket;
mod canvas;
pub(crate) mod desktop;
mod editing;
mod editor;
mod eraser;
mod file_loading;
mod file_picker;
mod files;
mod frame_stats;
mod image_editor;
mod inline_note;
mod link_editor;
mod native_clipboard;
#[cfg(target_os = "linux")]
mod native_file_picker;
mod navigation;
mod note_resize;
mod ocr;
mod pdf;
mod pdf_custom;
mod pdf_layout;
mod pdf_source;
mod pen_presets;
mod selection;
mod selection_menu;
mod selection_transform;
pub(crate) mod theme;
mod tool;
mod toolbar;
#[cfg(target_os = "linux")]
mod wayland_tablet;
mod waypoints;

pub use application::NotesGraph;
pub(crate) use file_loading::Startup;
pub(crate) use pdf_source::is_pdf;
use tool::Tool;

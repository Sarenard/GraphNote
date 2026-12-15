pub use notesgraph_assets as asset_store;
pub use notesgraph_board::board;
pub use notesgraph_document::{Document, ROOT, history};

pub mod document {
    pub use notesgraph_document::{ROOT, Waypoint, history};
}

pub mod storage;

pub use storage::{CachedDocument, EXTENSION, Storage};

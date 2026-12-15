use std::{
    io,
    path::{Path, PathBuf},
};

use egui::{Context, RawInput};

use crate::board::items::RasterImage;

use super::file_picker::PickerMode;

pub enum PickerPoll {
    Pending,
    Cancel,
    Selected { path: PathBuf, replace: bool },
}

pub trait PickerJob: Send {
    fn poll(&self) -> io::Result<PickerPoll>;
}

/// Services supplied by the executable for operations that depend on the host environment.
pub trait ApplicationHost: Send + Sync + 'static {
    fn start_file_picker(
        &self,
        ctx: &Context,
        mode: PickerMode,
        directory: &Path,
    ) -> io::Result<Box<dyn PickerJob>>;

    fn config_dir(&self) -> Option<PathBuf>;
    fn home_dir(&self) -> Option<PathBuf>;

    fn read_clipboard_image(&self) -> Result<Option<RasterImage>, String> {
        Ok(None)
    }

    fn append_platform_events(&self, _zoom_factor: f32, _input: &mut RawInput) {}
}

#[derive(Default)]
pub struct NullHost;

impl ApplicationHost for NullHost {
    fn start_file_picker(
        &self,
        _ctx: &Context,
        _mode: PickerMode,
        _directory: &Path,
    ) -> io::Result<Box<dyn PickerJob>> {
        Err(io::Error::other(
            "Aucun sélecteur de fichiers n’est configuré.",
        ))
    }

    fn config_dir(&self) -> Option<PathBuf> {
        None
    }

    fn home_dir(&self) -> Option<PathBuf> {
        None
    }
}

use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use eframe::{
    CreationContext,
    egui::{Context, RawInput},
};
use notesgraph_application::{
    ApplicationHost, PickerJob, PickerMode, PickerPoll, board::items::RasterImage,
};

pub struct PlatformHost {
    #[cfg(target_os = "linux")]
    tablet: Mutex<Option<notesgraph_platform::wayland_tablet::WaylandTablet>>,
}

impl PlatformHost {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        Self {
            #[cfg(target_os = "linux")]
            tablet: Mutex::new(notesgraph_platform::wayland_tablet::WaylandTablet::connect(
                &cc.egui_ctx,
                cc,
            )),
        }
    }
}

struct NativePicker(notesgraph_platform::file_picker::FilePicker);

impl PickerJob for NativePicker {
    fn poll(&self) -> io::Result<PickerPoll> {
        use notesgraph_platform::file_picker::Pick;

        Ok(match self.0.poll()? {
            Pick::Pending => PickerPoll::Pending,
            Pick::Cancel => PickerPoll::Cancel,
            Pick::Ready { path, replace } => PickerPoll::Selected { path, replace },
        })
    }
}

impl ApplicationHost for PlatformHost {
    fn start_file_picker(
        &self,
        ctx: &Context,
        mode: PickerMode,
        directory: &Path,
    ) -> io::Result<Box<dyn PickerJob>> {
        use notesgraph_platform::file_picker::PickerMode as NativeMode;

        let native_mode = match mode {
            PickerMode::New => NativeMode::New,
            PickerMode::Open => NativeMode::Open,
            PickerMode::SaveAs => NativeMode::SaveAs,
            PickerMode::Link => NativeMode::Link,
            PickerMode::Video => NativeMode::Video,
            PickerMode::JourneyMap => NativeMode::JourneyMap,
        };
        Ok(Box::new(NativePicker(
            notesgraph_platform::file_picker::FilePicker::start(ctx, native_mode, directory)?,
        )))
    }

    fn config_dir(&self) -> Option<PathBuf> {
        dirs::config_dir()
    }

    fn home_dir(&self) -> Option<PathBuf> {
        dirs::home_dir()
    }

    fn read_clipboard_image(&self) -> Result<Option<RasterImage>, String> {
        let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
        match clipboard.get_image() {
            Ok(image) => RasterImage::from_rgba(image.width, image.height, &image.bytes)
                .map(Some)
                .map_err(|error| error.to_string()),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(error) => Err(format!("Impossible de coller l’image. {error}")),
        }
    }

    fn append_platform_events(&self, zoom_factor: f32, input: &mut RawInput) {
        #[cfg(target_os = "linux")]
        if let Ok(tablet) = self.tablet.lock()
            && let Some(tablet) = tablet.as_ref()
        {
            tablet.append_events(zoom_factor, input);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = (zoom_factor, input);
    }
}

use std::{
    io,
    path::{Path, PathBuf},
};

use super::file_picker::PickerMode;

#[cfg(target_os = "linux")]
pub(super) fn choose(mode: PickerMode, directory: &Path) -> io::Result<Option<PathBuf>> {
    use ashpd::{Error, desktop::ResponseError};

    match futures_lite::future::block_on(portal_dialog(mode, directory)) {
        Ok(path) => Ok(path),
        // The GTK portal also sends Other when Escape dismisses its chooser.
        Err(Error::Response(ResponseError::Cancelled | ResponseError::Other)) => Ok(None),
        Err(error) => Err(io::Error::other(format!(
            "Impossible d’utiliser le sélecteur de fichiers du bureau. {error}"
        ))),
    }
}

#[cfg(target_os = "linux")]
async fn portal_dialog(
    mode: PickerMode,
    directory: &Path,
) -> Result<Option<PathBuf>, ashpd::Error> {
    use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};

    let (label, extensions) = mode.filter();
    let mut filter = FileFilter::new(label);
    for extension in extensions {
        let mut glob = String::from("*.");
        for letter in extension.chars() {
            glob.extend(['[', letter, letter.to_ascii_uppercase(), ']']);
        }
        filter = filter.glob(&glob);
    }

    let response = if let Some(name) = mode.save_name() {
        SelectedFiles::save_file()
            .title(mode.title())
            .accept_label(mode.label())
            .modal(true)
            .current_folder(directory)?
            .current_name(name)
            .filter(filter)
            .send()
            .await?
            .response()?
    } else {
        let mut request = SelectedFiles::open_file()
            .title(mode.title())
            .accept_label(mode.label())
            .modal(true)
            .current_folder(directory)?;
        if mode == PickerMode::JourneyMap {
            request = request.directory(true);
        } else {
            request = request.filter(filter);
        }
        request.send().await?.response()?
    };

    response
        .uris()
        .first()
        .map(|uri| {
            uri.to_file_path().map_err(|()| {
                ashpd::Error::ParseError("Le sélecteur de fichiers a renvoyé une URI non locale.")
            })
        })
        .transpose()
}

#[cfg(not(target_os = "linux"))]
pub(super) fn choose(mode: PickerMode, directory: &Path) -> io::Result<Option<PathBuf>> {
    let dialog = rfd::FileDialog::new()
        .set_title(mode.title())
        .set_directory(directory);
    if mode == PickerMode::JourneyMap {
        return Ok(dialog.pick_folder());
    }
    let (label, extensions) = mode.filter();
    let dialog = dialog.add_filter(label, extensions);
    Ok(match mode.save_name() {
        Some(name) => dialog.set_file_name(name).save_file(),
        None => dialog.pick_file(),
    })
}

use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use ashpd::{
    Error,
    desktop::{
        ResponseError,
        file_chooser::{FileFilter, OpenFileRequest},
    },
};
use egui::Context;

use super::file_picker::{Pick, PickerMode};

pub(super) struct NativeOpen(Receiver<Result<Option<PathBuf>, Error>>);

impl NativeOpen {
    pub(super) fn start(ctx: &Context, directory: &Path) -> io::Result<Self> {
        let directory = directory.to_path_buf();
        let ctx = ctx.clone();
        let (send, receive) = mpsc::channel();
        thread::Builder::new()
            .name("notesgraph-native-open".into())
            .spawn(move || {
                let result = futures_lite::future::block_on(pick_file(&directory));
                let _ = send.send(result);
                ctx.request_repaint();
            })?;
        Ok(Self(receive))
    }

    /// An unavailable portal falls back to the integrated chooser.
    pub(super) fn poll(&self) -> Option<Pick> {
        match self.0.try_recv() {
            Ok(Ok(Some(path))) => Some(Pick::Ready {
                path,
                replace: false,
            }),
            Ok(Ok(None) | Err(Error::Response(ResponseError::Cancelled))) => Some(Pick::Cancel),
            Err(TryRecvError::Empty) => Some(Pick::Pending),
            Ok(Err(_)) | Err(TryRecvError::Disconnected) => None,
        }
    }
}

async fn pick_file(directory: &Path) -> Result<Option<PathBuf>, Error> {
    let filter = FileFilter::new("Tableaux NotesGraph et PDF")
        .glob("*.[nN][oO][tT][eE][sS][gG][rR][aA][pP][hH]")
        .glob("*.[pP][dD][fF]");
    let request = OpenFileRequest::default()
        .title(PickerMode::Open.title())
        .modal(true)
        .filter(filter)
        .current_folder(directory)?
        .send()
        .await?;
    request
        .response()?
        .uris()
        .first()
        .map(|uri| {
            uri.to_file_path().map_err(|()| {
                Error::ParseError("Le sélecteur de fichiers a renvoyé une URI non locale.")
            })
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_closes_the_picker_and_portal_errors_allow_fallback() {
        let (send, receive) = mpsc::channel();
        let picker = NativeOpen(receive);
        assert!(matches!(picker.poll(), Some(Pick::Pending)));
        send.send(Err(Error::Response(ResponseError::Cancelled)))
            .unwrap();
        assert!(matches!(picker.poll(), Some(Pick::Cancel)));
        send.send(Err(Error::Response(ResponseError::Other)))
            .unwrap();
        assert!(picker.poll().is_none());
    }

    #[test]
    fn local_selections_return_to_the_standard_open_path() {
        let (send, receive) = mpsc::channel();
        let path = PathBuf::from("/tmp/Cours avec espaces.PDF");
        send.send(Ok(Some(path.clone()))).unwrap();
        let pick = NativeOpen(receive).poll();
        assert!(
            matches!(pick, Some(Pick::Ready { path: selected, replace: false }) if selected == path)
        );
    }
}

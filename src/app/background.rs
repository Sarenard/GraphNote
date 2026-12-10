use std::{
    io,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use egui::Context;

pub(super) fn start<T: Send + 'static>(
    ctx: &Context,
    name: &str,
    action: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<Receiver<io::Result<T>>> {
    let (send, receive) = mpsc::channel();
    let ctx = ctx.clone();
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let _ = send.send(action());
            ctx.request_repaint();
        })?;
    Ok(receive)
}

pub(super) fn poll<T>(
    worker: &Receiver<io::Result<T>>,
    interrupted: &'static str,
) -> io::Result<Option<T>> {
    match worker.try_recv() {
        Ok(result) => result.map(Some),
        Err(TryRecvError::Empty) => Ok(None),
        Err(TryRecvError::Disconnected) => Err(io::Error::other(interrupted)),
    }
}

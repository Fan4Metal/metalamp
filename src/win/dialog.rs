//! The file dialogs (metalmpv's), each on a thread of its own: shown on the
//! UI thread, a dialog runs its own message loop inside the frame that
//! opened it, and the picture stood still until it closed (the time, the
//! visualization, the playlist going on to the next track). The program's
//! window is still the dialog's owner, so Windows disables it meanwhile,
//! as for a modal dialog; the app goes on painting. One dialog at a time;
//! the answer is taken in `App::logic` ([`Dialogs::take`]).

use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};

/// What a dialog was opened for, and what the answer needs.
#[derive(Debug)]
pub enum Ask {
    /// Files to play in place of the playlist (Ctrl+O).
    Open,
    /// A folder for the library (Ctrl+Shift+O).
    AddFolder,
    /// The file the playlist is saved to.
    SavePlaylist,
    /// The folder of the view editor's rule at this index.
    ViewFolder(usize),
    /// A picture for the file info's cover.
    Cover,
    /// A text file for the file info's lyrics.
    Lyrics,
    /// The PNG the track's spectrum is saved to.
    Spectrum,
    /// The folder of an album to prepare.
    PrepareFolder,
}

impl Ask {
    /// For the log.
    fn name(&self) -> &'static str {
        match self {
            Ask::Open => "open",
            Ask::AddFolder => "a library folder",
            Ask::SavePlaylist => "the playlist",
            Ask::ViewFolder(_) => "a view's folder",
            Ask::Cover => "a cover",
            Ask::Lyrics => "lyrics",
            Ask::Spectrum => "the spectrum's picture",
            Ask::PrepareFolder => "an album to prepare",
        }
    }
}

/// A dialog's answer: what it was for and the paths chosen (none when it
/// was cancelled).
#[derive(Debug)]
pub struct Answer {
    pub ask: Ask,
    pub paths: Vec<PathBuf>,
}

#[derive(Default)]
pub struct Dialogs {
    pending: Option<Receiver<Answer>>,
}

impl Dialogs {
    /// A dialog is open.
    pub fn open(&self) -> bool {
        self.pending.is_some()
    }

    /// Show the dialog `make` builds, owned by window `owner`, and `run` it
    /// on a thread of its own; `ctx` is woken with the answer. Nothing
    /// while another is open.
    pub fn start(
        &mut self,
        ctx: &egui::Context,
        owner: Option<isize>,
        ask: Ask,
        make: impl FnOnce() -> rfd::FileDialog + Send + 'static,
        run: fn(rfd::FileDialog) -> Vec<PathBuf>,
    ) {
        if self.open() {
            return;
        }
        let (send, receive) = channel();
        let ctx = ctx.clone();
        log::debug!("file dialog for {}", ask.name());
        let spawned = std::thread::Builder::new()
            .name("file dialog".into())
            .spawn(move || {
                let mut dialog = make();
                if let Some(owner) = owner.and_then(NonZeroIsize::new) {
                    dialog = dialog.set_parent(&Owner(owner));
                }
                let paths = run(dialog);
                log::debug!("file dialog closed: {} chosen", paths.len());
                let _ = send.send(Answer { ask, paths });
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.pending = Some(receive),
            Err(e) => log::warn!("cannot show a file dialog: {e}"),
        }
    }

    /// The answer of the dialog, once it is closed.
    pub fn take(&mut self) -> Option<Answer> {
        let answer = match self.pending.as_ref()?.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        self.pending = None;
        answer
    }
}

/// The files chosen in an Open dialog.
pub fn pick_files(dialog: rfd::FileDialog) -> Vec<PathBuf> {
    dialog.pick_files().unwrap_or_default()
}

pub fn pick_file(dialog: rfd::FileDialog) -> Vec<PathBuf> {
    dialog.pick_file().into_iter().collect()
}

pub fn save_file(dialog: rfd::FileDialog) -> Vec<PathBuf> {
    dialog.save_file().into_iter().collect()
}

pub fn pick_folder(dialog: rfd::FileDialog) -> Vec<PathBuf> {
    dialog.pick_folder().into_iter().collect()
}

/// `folder`, or the nearest one above it that is still there: where a
/// dialog starts when the remembered folder was moved or deleted.
pub fn nearest_folder(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|f| f.is_dir())
}

/// The program's window as a dialog's owner, from another thread.
struct Owner(NonZeroIsize);

impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(self.0));
        // The window lives as long as the app, longer than its dialogs.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_is_gone_gives_the_nearest_above_it() {
        let dir = std::env::temp_dir();
        assert_eq!(nearest_folder(&dir), Some(dir.as_path()));
        let gone = dir.join("metalamp-no-such-folder").join("album");
        assert_eq!(
            nearest_folder(&gone).map(|f| f.components().collect::<PathBuf>()),
            Some(dir.components().collect())
        );
        assert_eq!(nearest_folder(Path::new("")), None);
    }
}

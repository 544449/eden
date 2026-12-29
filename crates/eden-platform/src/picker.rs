//! The OS's own folder and file dialogs, for the launcher's
//! `BrowseFolder` / `BrowseGameFiles` requests (`rfd`). Here, beside the
//! clipboard and the window, because
//! this crate is the OS-facing seam; `rfd` is named by no other crate.
//!
//! **Modal and synchronous, on the calling thread** (the event loop's): the
//! launcher has nothing to draw while a dialog is open, and on Windows the
//! dialog runs its own message loop, so the launcher window still repaints
//! underneath (`IFileOpenDialog`'s modal loop; winit buffers the events that arrive while its
//! callback runs). On Linux the dialog is the XDG desktop portal's (no GTK); where no portal
//! answers, there is no dialog and the caller falls back to a typed path.
//!
//! Eden-original; no reference-project provenance.

use std::path::{Path, PathBuf};

/// What the dialog picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickKind {
    /// A folder.
    Folder,
    /// The archive (or the game executable): a file, `.dat` and `.exe` offered first.
    GameFile,
    /// Any file (the Servers screen's key file).
    AnyFile,
    /// A texture pack (`.tpf`, `.zip`, `.dds`).
    TexturePack,
    /// A ZIP archive (the Backup module's restore, `OpenFileDialog(..,
    /// "zip", ..)`).
    Zip,
}

/// The OS's save dialog for a ZIP archive (the Backup module's
/// `SaveFileDialog(.., "zip", default)`), opened in `start` with
/// `file_name` filled in; waits for it. `None`: cancelled or no dialog.
pub fn save_zip(title: &str, start: Option<&Path>, file_name: &str) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(file_name)
        .add_filter("ZIP archives", &["zip"]);
    if let Some(dir) = start.filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog.save_file()
}

/// The OS's save dialog for a settings file (`extension`, e.g. `toml`),
/// `file_name` filled in; waits for it. `None`: cancelled or no dialog.
pub fn save_file(title: &str, file_name: &str, label: &str, extension: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(file_name)
        .add_filter(label, &[extension])
        .save_file()
}

/// The OS's open dialog for a settings file (`extension`, e.g. `toml`);
/// waits for it. `None`: cancelled or no dialog.
pub fn open_file(title: &str, label: &str, extension: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(title)
        .add_filter(label, &[extension])
        .add_filter("All files", &["*"])
        .pick_file()
}

/// Opens the dialog and waits for it. `None` when the user cancelled it or
/// no dialog is available; the caller cannot tell the two apart and offers
/// its typed path either way.
pub fn pick(kind: PickKind, title: &str, start: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(dir) = start.filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    match kind {
        PickKind::Folder => dialog.pick_folder(),
        PickKind::GameFile => dialog
            .add_filter("Game files", &["dat", "exe"])
            .add_filter("All files", &["*"])
            .pick_file(),
        PickKind::AnyFile => dialog.pick_file(),
        PickKind::TexturePack => dialog
            .add_filter("Texture packs", &["tpf", "zip", "dds"])
            .add_filter("All files", &["*"])
            .pick_file(),
        PickKind::Zip => dialog.add_filter("ZIP archives", &["zip"]).pick_file(),
    }
}

/// The OS's error message box with `text` and an OK button; waits for it.
/// For a window that cannot draw its own (no renderer). Android: none.
pub fn error_box(title: &str, text: &str) {
    #[cfg(not(target_os = "android"))]
    {
        let _answer = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(title)
            .set_description(text)
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }
    #[cfg(target_os = "android")]
    let _ = (title, text);
}

/// Android stub: no file dialogs; every pick reads as cancelled.
#[cfg(target_os = "android")]
#[allow(clippy::unused_self, reason = "the stub keeps rfd's API shape")]
mod rfd {
    use std::path::{Path, PathBuf};
    #[derive(Debug)]
    pub(crate) struct FileDialog;
    impl FileDialog {
        pub(crate) fn new() -> Self {
            Self
        }
        pub(crate) fn set_title(self, _: &str) -> Self {
            self
        }
        pub(crate) fn set_file_name(self, _: &str) -> Self {
            self
        }
        pub(crate) fn set_directory(self, _: &Path) -> Self {
            self
        }
        pub(crate) fn add_filter(self, _: &str, _: &[&str]) -> Self {
            self
        }
        pub(crate) fn save_file(self) -> Option<PathBuf> {
            None
        }
        pub(crate) fn pick_file(self) -> Option<PathBuf> {
            None
        }
        pub(crate) fn pick_folder(self) -> Option<PathBuf> {
            None
        }
    }
}

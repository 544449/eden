//! One read of a file, begun on a worker before its reader asks for it: the
//! login screen's tables out of the game program, read while a saved start
//! still waits.
//!
//! The value is given only for the same file as it was when the read began
//! (path, length, time of change); any other is dropped, once its worker has
//! let go of the file: no worker runs that [`EarlyRead::end`] cannot wait for.
//!
//! Eden-original.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::SystemTime;

/// A file as it was at one moment.
#[derive(Debug, PartialEq, Eq)]
pub struct FileState {
    path: PathBuf,
    len: u64,
    changed: Option<SystemTime>,
}

impl FileState {
    /// `None`: no such file.
    pub fn now(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path)
            .ok()
            .filter(std::fs::Metadata::is_file)?;
        Some(Self {
            path: path.to_path_buf(),
            len: meta.len(),
            changed: meta.modified().ok(),
        })
    }
}

/// At most one read, running or done.
pub(super) struct EarlyRead<T>(Mutex<Option<(FileState, JoinHandle<T>)>>);

impl<T: Send + 'static> EarlyRead<T> {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn held(&self) -> MutexGuard<'_, Option<(FileState, JoinHandle<T>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Begins `read` of `path` on a worker, unless that read is held or the
    /// file is missing. Without a thread the reader reads.
    pub(super) fn start(&self, path: &Path, read: fn(&Path) -> T) {
        let Some(state) = FileState::now(path) else {
            return;
        };
        let mut held = self.held();
        if held.as_ref().is_some_and(|(of, _)| *of == state) {
            return;
        }
        if let Some((_, other)) = held.take() {
            drop(other.join());
        }
        let file = path.to_path_buf();
        let worker = std::thread::Builder::new()
            .name("eden-early-read".to_owned())
            .spawn(move || read(&file));
        *held = worker.ok().map(|worker| (state, worker));
    }

    /// The value read from `path`, waited for; `None` when none was begun or
    /// the file is another one by now.
    pub(super) fn take(&self, path: &Path) -> Option<T> {
        let (of, worker) = self.held().take()?;
        let read = worker.join().ok();
        read.filter(|_| FileState::now(path).is_some_and(|now| now == of))
    }

    /// Waits for a running read's end and drops what it read.
    pub(super) fn end(&self) {
        if let Some((_, worker)) = self.held().take() {
            drop(worker.join());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::EarlyRead;
    use std::path::Path;

    fn read(path: &Path) -> Vec<u8> {
        std::fs::read(path).expect("the file")
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("eden-early-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    /// What was read is given for that file alone, once, and not after the
    /// file changed.
    ///
    /// Fails when `take` gives it for any path, or without comparing the file's
    /// state.
    #[test]
    fn a_read_is_given_only_for_the_file_it_read() {
        let dir = folder("same");
        let (one, other) = (dir.join("one"), dir.join("other"));
        std::fs::write(&one, b"1").expect("write");
        std::fs::write(&other, b"2").expect("write");
        let early = EarlyRead::new();
        assert_eq!(early.take(&one), None, "none begun");
        early.start(&one, read);
        assert_eq!(early.take(&one), Some(b"1".to_vec()));
        assert_eq!(early.take(&one), None, "given once");
        early.start(&one, read);
        assert_eq!(early.take(&other), None, "another program");
        early.start(&one, read);
        std::fs::write(&one, b"longer").expect("write");
        assert_eq!(early.take(&one), None, "changed since");
        early.start(&dir.join("missing"), read);
        assert!(early.held().is_none(), "nothing to read");
        drop(std::fs::remove_dir_all(&dir));
    }

    /// [`EarlyRead::end`] returns only when the worker has let go of its
    /// file, and keeps nothing.
    ///
    /// Fails when `end`, `start` or `take` does not join: the slow read still
    /// runs.
    #[test]
    fn the_end_waits_for_the_reader() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static DONE: AtomicBool = AtomicBool::new(false);
        let dir = folder("end");
        let file = dir.join("file");
        std::fs::write(&file, b"1").expect("write");
        let early = EarlyRead::new();
        let slow = |path: &Path| {
            let _open = std::fs::File::open(path).expect("the file");
            std::thread::sleep(std::time::Duration::from_millis(50));
            DONE.store(true, Ordering::SeqCst);
        };
        early.start(&file, slow);
        early.end();
        assert!(DONE.swap(false, Ordering::SeqCst), "still reading");
        assert!(early.held().is_none());
        // Another file's read in its place, and another file's reader.
        let other = dir.join("other");
        std::fs::write(&other, b"2").expect("write");
        early.start(&file, slow);
        early.start(&other, |_| ());
        assert!(
            DONE.swap(false, Ordering::SeqCst),
            "replaced, still reading"
        );
        early.start(&file, slow);
        assert_eq!(early.take(&other), None);
        assert!(
            DONE.swap(false, Ordering::SeqCst),
            "not taken, still reading"
        );
        drop(std::fs::remove_dir_all(&dir));
    }
}

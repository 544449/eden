//! The run marker, `<profile>/logs/running.txt`: how
//! the next start learns that this one did not end in order.
//!
//! # What it records
//!
//! A text file: the header [`HEADER`], then `pid <n>`, `started <unix
//! seconds>` and `step <name>` lines ([`Step`]). It is written when the
//! process starts and rewritten with the step's name before the GPU probe
//! and before device creation; an orderly exit removes it.
//!
//! # Live, or left behind (`EDEN-5115` vs `5108`/`5112`)
//!
//! **The live process holds the file open, exclusively, for its whole
//! life** ([`Held`]), and the OS lets go of that hold when the process dies
//! however it dies. That is `eden_container`'s `LOCK` mechanism
//! (`writer.rs` `open_exclusive`): on Windows an open that does not share
//! write access, on unix `flock` through `File::try_lock`. So a later start
//! ([`previous`]) tells the two apart without trusting the pid:
//!
//! - it cannot take the file → another Eden holds it: [`Previous::Live`],
//!   `EDEN-5115` (a warning);
//! - it can → nobody holds it, the process that wrote it is gone:
//!   [`Previous::Ended`], `EDEN-5112` when its step was a graphics one, else
//!   `EDEN-5108`.
//!
//! **Pids are recycled**, so a marker whose pid belongs to some running
//! process proves nothing; the pid and start time are recorded for the
//! report, never for the verdict. (`LOCK` records the pid alone and leaves the
//! start time absent, `writer.rs` `write_pid`. The hold answers the
//! question the start time was for, with no platform query.)
//!
//! # Hostile input
//!
//! The file is at most [`MAX_MARKER_BYTES`] read; a file that does not
//! decode is still a marker (its writer still ended out of order), with no
//! step.

use std::fs::{File, OpenOptions};
use std::io::{Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};

/// The marker's file name, in the profile's logs folder.
pub const MARKER_FILE: &str = "running.txt";
/// The file's first line.
pub const HEADER: &str = "eden-running 1";
/// The most of a marker file read, in bytes.
pub const MAX_MARKER_BYTES: u64 = 4096;

/// Where the process was when it last wrote the marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Started; nothing graphical yet.
    Start,
    /// About to probe the GPU (the in-process probe).
    GpuProbe,
    /// About to create the device.
    Device,
    /// Away (Android: the window is gone, the app in the background). The
    /// system ends a background app's process as it needs, with no signal
    /// to it: that end is the platform's orderly one, not a crash.
    Away,
}

impl Step {
    const ALL: [Self; 4] = [Self::Start, Self::GpuProbe, Self::Device, Self::Away];

    /// The name written in the file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::GpuProbe => "gpu-probe",
            Self::Device => "device",
            Self::Away => "away",
        }
    }

    /// A graphics step: a death here is `EDEN-5112`, not `5108`.
    pub fn is_graphics(self) -> bool {
        matches!(self, Self::GpuProbe | Self::Device)
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == name)
    }
}

/// What a marker says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkerText {
    /// The writer's process id.
    pub pid: u32,
    /// When the writer started, in Unix seconds.
    pub started: u64,
    /// Its last step.
    pub step: Step,
}

impl MarkerText {
    /// The file's text.
    pub fn encode(&self) -> String {
        format!(
            "{HEADER}\npid {}\nstarted {}\nstep {}\n",
            self.pid,
            self.started,
            self.step.as_str()
        )
    }
}

/// A decoded marker; any field the file did not give is `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Found {
    /// `pid`.
    pub pid: Option<u32>,
    /// `started`.
    pub started: Option<u64>,
    /// `step`.
    pub step: Option<Step>,
}

/// Reads what it can of a marker text; never fails (a damaged marker is
/// still a marker).
pub fn decode(text: &str) -> Found {
    let mut found = Found::default();
    let mut lines = text.lines().map(str::trim);
    if lines.next() != Some(HEADER) {
        return found;
    }
    for line in lines {
        match line.split_once(' ') {
            Some(("pid", v)) => found.pid = v.trim().parse().ok(),
            Some(("started", v)) => found.started = v.trim().parse().ok(),
            Some(("step", v)) => found.step = Step::parse(v.trim()),
            _ => {}
        }
    }
    found
}

/// What the last start left (checked before this one takes the marker).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Previous {
    /// No marker: the last run ended in order (or there was none).
    Clean,
    /// A marker nobody holds: that run ended out of order.
    Ended(Found),
    /// A marker another process holds: another Eden uses this profile.
    Live(Found),
}

impl Previous {
    /// The code: `5108`, `5112` (its step was graphics) or `5115`.
    pub fn code(&self) -> Option<u16> {
        match self {
            Self::Clean => None,
            Self::Ended(found) if found.step.is_some_and(Step::is_graphics) => Some(5112),
            Self::Ended(_) => Some(5108),
            Self::Live(_) => Some(5115),
        }
    }
}

/// The marker at `path`, as the last start left it.
///
/// # Errors
///
/// An I/O error other than "not there" or "held by another process".
pub fn previous(path: &Path) -> std::io::Result<Previous> {
    if !path.exists() {
        return Ok(Previous::Clean);
    }
    let found = read(path)?;
    match open_held(path, false) {
        // Ended while away: the system's end of a background app.
        Ok(_probe) if found.step == Some(Step::Away) => Ok(Previous::Clean),
        Ok(_probe) => Ok(Previous::Ended(found)),
        Err(e) if is_held_elsewhere(&e) => Ok(Previous::Live(found)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Previous::Clean),
        Err(e) => Err(e),
    }
}

/// The marker this process holds open while it runs.
#[derive(Debug)]
pub struct Held {
    file: File,
    path: PathBuf,
    text: MarkerText,
}

/// Why [`Held::acquire`] did not take the marker.
#[derive(Debug, thiserror::Error)]
pub enum AcquireError {
    /// Another process holds it (`EDEN-5115`).
    #[error("{}: held by another Eden", path.display())]
    Live {
        /// The marker.
        path: PathBuf,
    },
    /// The file could not be made or written.
    #[error("{}: {source}", path.display())]
    Io {
        /// The marker.
        path: PathBuf,
        /// The error.
        source: std::io::Error,
    },
}

impl Held {
    /// Makes (or takes over) the marker at `path`, holds it, and writes
    /// `text` in it. The folder is made when missing.
    ///
    /// # Errors
    ///
    /// [`AcquireError`].
    pub fn acquire(path: &Path, text: MarkerText) -> Result<Self, AcquireError> {
        let io = |source| AcquireError::Io {
            path: path.to_path_buf(),
            source,
        };
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let file = open_held(path, true).map_err(|e| {
            if is_held_elsewhere(&e) {
                AcquireError::Live {
                    path: path.to_path_buf(),
                }
            } else {
                io(e)
            }
        })?;
        let mut held = Self {
            file,
            path: path.to_path_buf(),
            text,
        };
        held.rewrite().map_err(io)?;
        Ok(held)
    }

    /// Records `step` before it is taken.
    ///
    /// # Errors
    ///
    /// The write's error; the marker stays held either way.
    pub fn set_step(&mut self, step: Step) -> std::io::Result<()> {
        self.text.step = step;
        self.rewrite()
    }

    /// An orderly exit: lets go of the marker and removes it.
    ///
    /// # Errors
    ///
    /// The removal's error (the hold is gone either way).
    pub fn release(self) -> std::io::Result<()> {
        let Self { file, path, .. } = self;
        drop(file);
        std::fs::remove_file(path)
    }

    fn rewrite(&mut self) -> std::io::Result<()> {
        self.file.set_len(0)?;
        self.file.rewind()?;
        self.file.write_all(self.text.encode().as_bytes())?;
        self.file.sync_all()
    }
}

/// At most [`MAX_MARKER_BYTES`] of the marker, decoded. The read shares
/// write access, so it works while another process holds the file.
fn read(path: &Path) -> std::io::Result<Found> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Found::default()),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    file.take(MAX_MARKER_BYTES).read_to_end(&mut bytes)?;
    Ok(decode(&String::from_utf8_lossy(&bytes)))
}

/// `FILE_SHARE_READ`: others may read the marker while it is held.
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 0x0000_0001;
/// `FILE_SHARE_WRITE`, for a reader that must not block the holder.
#[cfg(windows)]
const FILE_SHARE_WRITE: u32 = 0x0000_0002;

/// Opens the marker for writing without sharing write access (Windows) or
/// with an exclusive `flock` (unix): the hold. `create` makes it when
/// missing (the holder); the probe of [`previous`] does not.
#[cfg(windows)]
fn open_held(path: &Path, create: bool) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

#[cfg(not(windows))]
fn open_held(path: &Path, create: bool) -> std::io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(std::io::ErrorKind::WouldBlock.into()),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

/// The error an open gets when another handle holds the marker: a sharing
/// or lock violation on Windows (32, 33), `WouldBlock` from `flock`.
fn is_held_elsewhere(error: &std::io::Error) -> bool {
    #[cfg(windows)]
    {
        matches!(error.raw_os_error(), Some(32 | 33))
    }
    #[cfg(not(windows))]
    {
        error.kind() == std::io::ErrorKind::WouldBlock
    }
}

#[cfg(test)]
mod tests;

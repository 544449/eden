//! The game program opened once per process: its bytes ([`crate::file::read_exe`]'s shared
//! read), its parsed image and ONE search of it for tables, shared by every table reader.
//!
//! The bytes and the search result live until the process ends: a program is kept for each
//! distinct read of a file (a file changed on disk is read again and gets a new one).
//!
//! Eden-original.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use crate::file::{ReadExeError, read_exe};
use crate::idiom::{
    self, Accessor, ConstTable, FindOptions, IdiomError, SkillTables, find_by_assertion_in,
    find_in, skill_tables_in,
};
use crate::pe::{PeError, PeImage};

/// Why [`open`] did not give a program.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProgramError {
    /// The file did not read.
    #[error(transparent)]
    Read(#[from] ReadExeError),
    /// The file is not a usable image.
    #[error(transparent)]
    Parse(#[from] PeError),
}

/// One read of the game program, parsed and searched.
pub struct Program {
    /// The read the image and the search result borrow (kept, see the module docs).
    bytes: Arc<[u8]>,
    image: PeImage<'static>,
    all: Vec<Accessor<'static>>,
}

impl core::fmt::Debug for Program {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Program")
            .field("bytes", &self.bytes.len())
            .field("accessors", &self.all.len())
            .finish_non_exhaustive()
    }
}

/// The program at `path`: the one already opened for this read of the file, else read, parsed and
/// searched now.
///
/// # Errors
///
/// [`ProgramError`].
pub fn open(path: &Path) -> Result<&'static Program, ProgramError> {
    static OPEN: OnceLock<Mutex<Vec<&'static Program>>> = OnceLock::new();
    let bytes = read_exe(path)?;
    let open = OPEN.get_or_init(Mutex::default);
    let held = open
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|p| Arc::ptr_eq(&p.bytes, &bytes))
        .copied();
    if let Some(program) = held {
        return Ok(program);
    }
    // The read is kept for the process, so the image may borrow it.
    let kept: &'static [u8] = Box::leak(Box::new(Arc::clone(&bytes)));
    let image = PeImage::parse(kept)?;
    let all = idiom::scan_all(&image);
    let program: &'static Program = Box::leak(Box::new(Program { bytes, image, all }));
    open.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(program);
    Ok(program)
}

impl Program {
    /// The parsed image.
    #[must_use]
    pub const fn image(&self) -> &PeImage<'static> {
        &self.image
    }

    /// [`idiom::find`] on this program.
    ///
    /// # Errors
    ///
    /// As [`idiom::find`].
    pub fn find(&self, name: &str) -> Result<ConstTable<'static>, IdiomError> {
        find_in(&self.image, &self.all, name, FindOptions::default())
    }

    /// [`idiom::find_with`] on this program.
    ///
    /// # Errors
    ///
    /// As [`idiom::find`].
    pub fn find_with(
        &self,
        name: &str,
        options: FindOptions,
    ) -> Result<ConstTable<'static>, IdiomError> {
        find_in(&self.image, &self.all, name, options)
    }

    /// [`idiom::find_by_assertion`] on this program.
    ///
    /// # Errors
    ///
    /// As [`idiom::find_by_assertion`].
    pub fn find_by_assertion(
        &self,
        file_suffix: &str,
        expr: &str,
        options: FindOptions,
    ) -> Result<ConstTable<'static>, IdiomError> {
        find_by_assertion_in(&self.image, &self.all, file_suffix, expr, options)
    }

    /// [`idiom::skill_tables`] on this program.
    ///
    /// # Errors
    ///
    /// As [`idiom::skill_tables`].
    pub fn skill_tables(&self) -> Result<SkillTables<'static>, IdiomError> {
        skill_tables_in(&self.image, &self.all)
    }
}

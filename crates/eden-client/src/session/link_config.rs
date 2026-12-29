//! The values the account link needs that the session machine may not invent,
//! and the one function that assembles them live ([`live_link_config_with`]).
//!
//! A child of `session.rs`; the parent re-exports every item, so paths
//! such as `session::LinkConfig` resolve.

use std::fmt;
use std::path::Path;

use eden_account::crypto::{CLIENT_KEY_BLOB_LEN, EntropyError, PrivateExponent};
use eden_account::msg::{ComputerName, MachineId, UserName};
use eden_exedata::file::{ReadExeError, read_exe};
use eden_exedata::idiom::{self, ClientKeyError};
use eden_exedata::pe::{PeError, PeImage};

use super::machine_id::{MachineIdError, load_or_create_machine_id};

// The account crate's blob and the extractor's are one size, or nothing here
// compiles.
const _: () = assert!(CLIENT_KEY_BLOB_LEN == idiom::CLIENT_KEY_BLOB_LEN);

/// The two build-coupled inputs, read out of **one** executable.
///
/// The fields are private and the only constructors read both from the same
/// [`PeImage`], so one build's key blob can never travel with another build's
/// id — `eden_account::crypto::DhParams`' rule (*"construct it per build id …
/// do not cache one across builds"*) made structural. `BuildId` comes from
/// `eden_exedata::idiom::build_id`, the blob from `idiom::client_key`. The one
/// other blob is a custom server's ([`Self::with_custom_key`]).
#[derive(Clone)]
pub struct ExeLinkInputs {
    build_id: u32,
    key_blob: [u8; CLIENT_KEY_BLOB_LEN],
}

impl ExeLinkInputs {
    /// Both inputs from the executable at `path`. Reads the file; no network.
    ///
    /// # Errors
    ///
    /// [`ExeInputsError`] naming the step that failed.
    pub fn from_exe(path: &Path) -> Result<Self, ExeInputsError> {
        let bytes = read_exe(path)?;
        let image = PeImage::parse(&bytes)?;
        Self::from_image(&image)
    }

    /// Both inputs from one parsed image.
    ///
    /// # Errors
    ///
    /// [`ExeInputsError::NoBuildId`] or [`ExeInputsError::Key`].
    pub fn from_image(image: &PeImage<'_>) -> Result<Self, ExeInputsError> {
        let build_id = idiom::build_id(image).ok_or(ExeInputsError::NoBuildId)?;
        let key_blob = idiom::client_key(image)?.into_bytes();
        Ok(Self {
            build_id: build_id.0,
            key_blob,
        })
    }

    /// The executable's build id with a custom server's key (`[servers] key` /
    /// `key_file`); the executable's own blob is dropped.
    /// `crate::servers::Servers::resolve` refuses a custom key unless the auth
    /// host is custom too.
    #[must_use]
    pub const fn with_custom_key(self, key: &crate::servers::CustomKey) -> Self {
        Self {
            build_id: self.build_id,
            key_blob: *key.blob(),
        }
    }

    /// The executable's `BuildId`.
    #[must_use]
    pub const fn build_id(&self) -> u32 {
        self.build_id
    }
}

impl fmt::Debug for ExeLinkInputs {
    /// The build id; the blob as its length.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExeLinkInputs")
            .field("build_id", &self.build_id)
            .field("key_blob_len", &self.key_blob.len())
            .finish()
    }
}

/// Why [`ExeLinkInputs`] could not be read. No variant carries a blob byte.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ExeInputsError {
    /// The executable would not read.
    #[error("the executable could not be read: {0}")]
    Read(#[from] ReadExeError),
    /// The file is not a PE32 image.
    #[error("the executable is not a readable PE32 image: {0}")]
    Pe(#[from] PeError),
    /// `BuildId` was not found exactly once.
    #[error("BuildId() was not found exactly once in the executable")]
    NoBuildId,
    /// The key blob was not found, was ambiguous, or failed its checks.
    #[error("the auth key blob: {0}")]
    Key(#[from] ClientKeyError),
}

/// The values the link needs that this machine may not invent.
///
/// Every field is either build-coupled, secret, or a privacy decision, and
/// **each is here rather than read from the environment for a reason recorded
/// on the field**.
pub struct LinkConfig {
    /// `BuildId`, sent twice — in the plaintext connect header (edge 8) and
    /// again inside the encrypted channel (edge 11).
    ///
    /// **Changes with every live patch**, so only extraction supplies it. If the server
    /// rejects a build id it does not recognise, the failure would be a reset at the version
    /// gate **before** the DH exchange, which could be mistaken for a crypto bug.
    pub build_id: u32,

    /// The client's embedded 136-byte DH key blob — `(version, g, N, B)`.
    ///
    /// **`N` and `B` change per build**, so neither blob may be hard-coded into
    /// Eden. **Extracted**: `eden_exedata::idiom::client_key` finds it, and
    /// [`ExeLinkInputs`] pairs it with the same file's `BuildId`. Set it
    /// through [`LinkConfig::from_exe_inputs`]; the field stays public for the
    /// loopback mocks' synthetic groups.
    pub key_blob: [u8; CLIENT_KEY_BLOB_LEN],

    /// The DH private exponent `r`, 64 bytes.
    ///
    /// `PrivateExponent::random` (in `eden-account`) draws 64 bytes from
    /// `getrandom::fill`.
    ///
    /// **The field is supplied by the caller**: this crate names no entropy
    /// source and does not need to. [`live_link_config_with`] draws the live
    /// exponent, and a test that wants determinism passes
    /// `PrivateExponent::new` with a fixed vector.
    pub exponent: PrivateExponent,

    /// The OS user name for `CtoA 1` (edge 11).
    ///
    /// **Supplied, never read from the OS here**.
    /// Retail sends the OS user account name; Headquarter
    /// substitutes `"Wyatt"`, and the server is assumed not to validate it.
    /// Keeping the value a parameter keeps the privacy choice a one-site lookup
    /// and keeps `eden-account`'s OS-scope redaction row from ever holding a
    /// real value.
    pub user_name: UserName,

    /// The OS computer name for `CtoA 1` (edge 11). See
    /// [`user_name`](Self::user_name); Headquarter substitutes `"Wyatt-PC"`.
    pub computer_name: ComputerName,

    /// The persisted install fingerprint for `CtoA 2` (edge 11).
    ///
    /// Retail reads a 24-byte record with a generation count and a
    /// computer-name hash (the client's system GUID); Eden keeps the same record
    /// in its own data folder, generated on the first live run
    /// ([`live_link_config_with`], `super::machine_id`) — **never in the
    /// container**, which is asset storage, and never the archive entry 2. This
    /// is the crate's most durable correlator: it survives a rename that would
    /// change `computerName`.
    pub machine_id: MachineId,

    /// `CtoA 35`'s value: CRC-32 of the cached MOTD, file id 10 of the local
    /// archive. `0` is what an install with no cache sends. The live driver
    /// sets it from its kept copy (`super::motd::crc32`); the constructors
    /// leave 0.
    pub motd_crc: u32,

    /// The cached text language (`language id`, pref 10) that `CtoA 22
    /// SetLanguage` carries in the `{1, 2}` write, sent **only when non-zero**.
    /// `0` is English, which sends nothing. Not the district language `CtoA 41`
    /// carries (pref 3).
    pub language: u32,

    /// `-character`, which `CtoA 56` names at every login. `None` sends `""`,
    /// as the client does with no switch.
    pub login_character: Option<crate::CharacterName>,
}

impl LinkConfig {
    /// A configuration whose `build_id` and `key_blob` are `exe`'s pair
    /// ([`ExeLinkInputs`]); the rest are the caller's, as the fields document.
    /// The one constructor that cannot pair a blob with another build.
    #[must_use]
    #[allow(
        clippy::needless_pass_by_value,
        reason = "taking the pair by value is the point: it is spent on one configuration"
    )]
    pub fn from_exe_inputs(
        exe: ExeLinkInputs,
        exponent: PrivateExponent,
        user_name: UserName,
        computer_name: ComputerName,
        machine_id: MachineId,
        motd_crc: u32,
        language: u32,
    ) -> Self {
        let ExeLinkInputs { build_id, key_blob } = exe;
        Self {
            build_id,
            key_blob,
            exponent,
            user_name,
            computer_name,
            machine_id,
            motd_crc,
            language,
            login_character: None,
        }
    }

    /// This configuration with `character` (`-character`) as `CtoA 56`'s
    /// name: a copy, so the caller keeps its own for the next login.
    #[must_use]
    pub fn with_login_character(self, character: Option<&crate::CharacterName>) -> Self {
        Self {
            login_character: character.map(crate::CharacterName::duplicate),
            ..self
        }
    }
}

impl fmt::Debug for LinkConfig {
    /// Hand-written: four of the six fields are redacted types that would
    /// print nothing anyway, and the key blob is 136 bytes of noise that
    /// belongs in no log line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkConfig")
            .field("build_id", &self.build_id)
            .finish_non_exhaustive()
    }
}

/// Why a live [`LinkConfig`] could not be assembled.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LinkConfigError {
    /// The OS entropy source refused to produce a private exponent.
    #[error(transparent)]
    Entropy(#[from] EntropyError),

    /// A host name is not one `CtoA 1` can carry as retail would.
    #[error(transparent)]
    HostName(#[from] HostNameError),

    /// The persisted machine id would not read or write.
    #[error(transparent)]
    MachineId(#[from] MachineIdError),

    /// The executable did not yield `BuildId` and the key blob.
    #[error(transparent)]
    Executable(#[from] ExeInputsError),
}

/// `GetComputerNameA`'s buffer is 16 bytes, so a
/// retail computer name is at most 15 characters.
const MAX_COMPUTER_NAME: usize = 15;
/// `CtoA 1`'s `wstr[32]`: fewer than 32 units on the wire.
const MAX_USER_NAME_UNITS: usize = 31;

/// Why a host name was refused. Never carries the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HostNameError {
    /// The user name is empty or longer than `CtoA 1` carries.
    #[error("the user name is empty or longer than 31 UTF-16 units")]
    UserName,
    /// The computer name is not a `NetBIOS` name `GetComputerNameA` returns:
    /// 1 to 15 ASCII characters, no lower case.
    #[error("the computer name is not 1 to 15 ASCII characters without lower case")]
    ComputerName,
}

/// Where a live [`LinkConfig`] is read from on this machine: the client
/// executable, Eden's system-`Guid` record, and the two OS names `CtoA 1`
/// sends (`GetUserNameA` / `GetComputerNameA` in retail). The composition
/// root resolves them (`eden-cli`'s `ui_flow::live`); this crate reads no
/// environment.
#[derive(Clone)]
pub struct LiveSources {
    /// The game executable whose `BuildId` and key blob are sent.
    pub exe: std::path::PathBuf,
    /// Eden's 24-byte system-`Guid` record ([`load_or_create_machine_id`]).
    pub system_guid_record: std::path::PathBuf,
    /// The OS user name.
    pub user_name: String,
    /// The OS computer name.
    pub computer_name: String,
}

impl fmt::Debug for LiveSources {
    /// Nothing: the paths hold the Windows user name, and the names are
    /// `CtoA 1`'s correlating values.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LiveSources { .. }")
    }
}

/// The live [`LinkConfig`]: `BuildId` and the key blob from
/// `sources.exe` ([`ExeLinkInputs`]), the two names checked against what
/// retail can send, a fresh exponent, and the machine id from Eden's record
/// (created on the first run). A custom server's `key` (`crate::servers`)
/// replaces the executable's blob; the build id is still the executable's.
/// `motd_crc` is `0` until the caller sets it from its kept copy; `language`
/// is `0` until the flow sets it (`Flow::set_language`).
///
/// Reads two local files and may write one; no network.
///
/// # Errors
///
/// [`LinkConfigError::Executable`], [`LinkConfigError::HostName`],
/// [`LinkConfigError::Entropy`] or [`LinkConfigError::MachineId`], in that
/// order.
pub fn live_link_config_with(
    sources: &LiveSources,
    key: Option<&crate::servers::CustomKey>,
) -> Result<LinkConfig, LinkConfigError> {
    let exe = ExeLinkInputs::from_exe(&sources.exe)?;
    let inputs = match key {
        None => exe,
        Some(key) => exe.with_custom_key(key),
    };
    let user_name = user_name(&sources.user_name)?;
    let computer_name = computer_name(&sources.computer_name)?;
    let exponent = PrivateExponent::random()?;
    let machine_id = load_or_create_machine_id(&sources.system_guid_record, &computer_name)?;
    Ok(LinkConfig::from_exe_inputs(
        inputs,
        exponent,
        user_name,
        computer_name,
        machine_id,
        0,
        0,
    ))
}

/// A user name `CtoA 1` carries: 1 to 31 UTF-16 units.
fn user_name(name: &str) -> Result<UserName, HostNameError> {
    let units = name.encode_utf16().count();
    if units == 0 || units > MAX_USER_NAME_UNITS {
        return Err(HostNameError::UserName);
    }
    Ok(UserName::new(name.to_owned()))
}

/// A computer name retail could send: a `NetBIOS` name, 1 to 15 ASCII
/// characters with no lower case (`GetComputerNameA`).
fn computer_name(name: &str) -> Result<ComputerName, HostNameError> {
    let valid = !name.is_empty()
        && name.len() <= MAX_COMPUTER_NAME
        && name.is_ascii()
        && !name
            .bytes()
            .any(|b| b.is_ascii_lowercase() || b.is_ascii_control());
    if !valid {
        return Err(HostNameError::ComputerName);
    }
    Ok(ComputerName::new(name.to_owned()))
}

#[cfg(test)]
mod tests;

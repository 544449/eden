//! The auth link's embedded Diffie–Hellman key blob, found by the search bytes of the one
//! function that returns it.
//!
//! The blob is part of the client, not sent by the server.
//!
//! # Exactly one, or nothing
//!
//! Zero matches and two matches are **different refusals** ([`ClientKeyError::NotFound`],
//! [`ClientKeyError::Ambiguous`]), as for [`super::build_id`]: a second match means the search no
//! longer identifies the blob, and one that happens to be right today would be a coincidence
//! relied on. The blob's first word, its version, must be `1` or it is
//! [`ClientKeyError::UnknownVersion`].
//!
//! # Key material
//!
//! The blob is a *public* parameter (`N`, `g`, `B`), but it is still the authentication input of
//! one build, and it has no place in a log line: [`ClientKeyBlob`]'s `Debug` prints its length,
//! and no error carries a byte of it.

use crate::pe::PeImage;

/// The blob's size, also part of the search bytes.
pub const CLIENT_KEY_BLOB_LEN: usize = 0x88;

/// The blob's only version so far: `(version = 1, g, N[64], B[64])`.
pub const CLIENT_KEY_BLOB_VERSION: u32 = 1;

// The search bytes, in order.
const SAVE_FRAME: u8 = 0x55;
const SET_FRAME: [u8; 2] = [0x8B, 0xEC];
const LOAD_LEN_ARG: [u8; 3] = [0x8B, 0x45, 0x08];
const STORE_LEN_IMM32: [u8; 2] = [0xC7, 0x00];
const RETURN_IMM32: u8 = 0xB8;
const RESTORE_FRAME: u8 = 0x5D;
const RETURN: u8 = 0xC3;
/// What follows the address.
const TAIL: [u8; 2] = [RESTORE_FRAME, RETURN];

/// The length of what comes before the blob's address.
const HEAD_LEN: usize =
    1 + SET_FRAME.len() + LOAD_LEN_ARG.len() + STORE_LEN_IMM32.len() + size_of::<u32>() + 1;
/// The whole match: head, the address, the tail.
const PATTERN_LEN: usize = HEAD_LEN + size_of::<u32>() + TAIL.len();

/// The head of the search bytes, the blob's size included.
const fn head() -> [u8; HEAD_LEN] {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "CLIENT_KEY_BLOB_LEN is 0x88; the u32 immediate holds it"
    )]
    let len = (CLIENT_KEY_BLOB_LEN as u32).to_le_bytes();
    [
        SAVE_FRAME,
        SET_FRAME[0],
        SET_FRAME[1],
        LOAD_LEN_ARG[0],
        LOAD_LEN_ARG[1],
        LOAD_LEN_ARG[2],
        STORE_LEN_IMM32[0],
        STORE_LEN_IMM32[1],
        len[0],
        len[1],
        len[2],
        len[3],
        RETURN_IMM32,
    ]
}

/// The 136-byte blob, copied out of the image.
///
/// `Debug` prints the length only (the module docs, "Key material").
#[derive(Clone, PartialEq, Eq)]
pub struct ClientKeyBlob([u8; CLIENT_KEY_BLOB_LEN]);

impl ClientKeyBlob {
    /// The blob's bytes, `(version, g, N, B)` little-endian.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; CLIENT_KEY_BLOB_LEN] {
        &self.0
    }

    /// The blob's bytes, by value.
    #[must_use]
    pub const fn into_bytes(self) -> [u8; CLIENT_KEY_BLOB_LEN] {
        self.0
    }
}

impl core::fmt::Debug for ClientKeyBlob {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "ClientKeyBlob([{} bytes])", self.0.len())
    }
}

/// Why the key blob could not be extracted. No variant carries a blob byte.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClientKeyError {
    /// Nothing in the image's code matches.
    #[error("no client key found in this image")]
    NotFound,
    /// More than one place does.
    #[error(
        "{sites} functions match the client-key accessor's body; refusing rather than guessing"
    )]
    Ambiguous {
        /// How many matched.
        sites: usize,
    },
    /// The address found is not 136 file-backed, readable, initialised, non-writable bytes.
    #[error("the client-key accessor returns {va:#010x}, which is not 136 bytes of constant data")]
    Unbacked {
        /// The returned address.
        va: u32,
    },
    /// The blob's version word is not [`CLIENT_KEY_BLOB_VERSION`].
    #[error("the key blob's version is {version}, not {CLIENT_KEY_BLOB_VERSION}")]
    UnknownVersion {
        /// The version read.
        version: u32,
    },
}

/// The key blob: exactly one match, a constant 136-byte target, version 1.
///
/// # Errors
///
/// Each [`ClientKeyError`] variant; see the module docs.
pub fn client_key(image: &PeImage<'_>) -> Result<ClientKeyBlob, ClientKeyError> {
    let head = head();
    let mut found: Option<u32> = None;
    let mut sites = 0usize;
    for (_, code) in image.code_sections() {
        for window in code.windows(PATTERN_LEN) {
            let (lead, rest) = window.split_at(HEAD_LEN);
            let (imm, tail) = rest.split_at(size_of::<u32>());
            if lead != head || tail != TAIL {
                continue;
            }
            let mut va = [0u8; size_of::<u32>()];
            va.copy_from_slice(imm);
            sites = sites.saturating_add(1);
            found = Some(u32::from_le_bytes(va));
        }
    }
    let va = match (sites, found) {
        (1, Some(va)) => va,
        (0, _) => return Err(ClientKeyError::NotFound),
        _ => return Err(ClientKeyError::Ambiguous { sites }),
    };

    #[allow(
        clippy::cast_possible_truncation,
        reason = "CLIENT_KEY_BLOB_LEN is 0x88"
    )]
    let len = CLIENT_KEY_BLOB_LEN as u32;
    let bytes =
        super::initializer::const_bytes(image, va, len).ok_or(ClientKeyError::Unbacked { va })?;
    let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
    blob.copy_from_slice(bytes);

    let [v0, v1, v2, v3, ..] = blob;
    let version = u32::from_le_bytes([v0, v1, v2, v3]);
    if version != CLIENT_KEY_BLOB_VERSION {
        return Err(ClientKeyError::UnknownVersion { version });
    }
    Ok(ClientKeyBlob(blob))
}

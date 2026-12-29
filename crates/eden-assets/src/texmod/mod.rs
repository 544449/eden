//! gMod / `TexMod` texture packs, renderer-neutral.
//!
//! A pack replaces a game texture by the hash of the bytes the client
//! uploads to Direct3D 9. This module reproduces that hash from Eden's own
//! decode ([`hash`]), indexes packs by it ([`pack`], over a minimal
//! [`zip`] reader), keeps the user's ordered list and the one table that
//! says which entry wins ([`table`]), and decodes a winning entry's image
//! ([`image`]). It names no graphics API; the upload hook, live
//! re-evaluation and capture are not part of this module, and runtime
//! composites wait for the block-domain compositor.
//!
//! # Keeping clean of gMod's source (GPL-3.0)
//!
//! Nothing here was written with gMod's source open. The interop constants —
//! the CRC parameters, the `DXTA` colour half, the `.tpf` XOR keys and its
//! 42-byte `ZipCrypto` password — are data: the CRC tables are generated from
//! their polynomials. The ZIP, `ZipCrypto`, TGA and BMP readers follow the
//! formats' public specifications.
//!
//! Source: behaviour and interop constants read from gMod (GPL-3.0) and
//! GWToolbox++ (MIT) — no gMod code transcribed.

pub mod hash;
pub mod image;
pub mod pack;
pub mod table;
pub mod zip;

pub use hash::{HashTuple, UploadLevel0, gmod_crc32, gmod_crc64, hash_len};
pub use pack::{Pack, PackEntry, PackError, PackIndex, PackKind};
pub use table::{EntryRef, PackList, TextureKind};

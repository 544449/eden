//! Shared primitives: asset identity, error taxonomy, bounded binary cursor, diagnostics.
//!
//! Depends on no other Eden crate. Everything may depend on this.

pub mod asset;
pub mod cursor;
pub mod endpoint;
pub mod error;
pub mod ident;
pub mod ids;
pub mod journal;
pub mod opaque;
pub mod retail;
pub mod secret;

pub use asset::{AssetId, SourceKey};
pub use cursor::{Cursor, CursorError, CursorErrorKind};
pub use endpoint::{Endpoint, Scheme};
pub use error::{Category, Classify, Retry};
pub use ident::{IdentHash, IdentKind, ident_hash};
pub use opaque::Opaque;
pub use secret::{OtpCode, Password, wipe};

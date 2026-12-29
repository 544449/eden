//! What the client stores for a file the file service sends: the one entry
//! point over the download-time bloats.
//!
//! # Where the client bloats — **at write, once, on the download path**
//!
//! The client's write step calls its file bloat on the served bytes **before**
//! the archive write. Then it writes stream 0: the bloat's output when there is
//! one, else the served bytes. A failed bloat discards the file. Readers never
//! bloat a texture or a map; they read what was stored. (A map has a second
//! route: the map loader re-bloats stream 0 when stream 1 fails to load.)
//!
//! The file bloat dispatches on the RIFF validate:
//!
//! | input | client | stored | here |
//! |---|---|---|---|
//! | `ATEX` (not a riff) | bloats the image | the output **replaces** stream 0 | [`StoredForm::Replace`] via [`crate::texture::bloat::bloat_atex`] |
//! | `ATTX` | bloats the terrain texture | the output replaces stream 0; a tile that is not a 256×256 `DXT3` leaves it empty, stream 0 as served | [`StoredForm::Replace`] via [`crate::texture::attx_bloat::bloat_attx`], else [`StoredForm::Unchanged`] |
//! | other non-riff | nothing | stream 0 as served | [`StoredForm::Unchanged`] |
//! | riff 2 or 5 (model) | bloating the model writes stream 2 | stream 0 as served, plus stream 2 | [`StoredForm::Beside`] stream 2 via [`crate::model::bloat::bloat_model_with`], or [`crate::model::bloat::bloat_skeleton_with`] for a file with no `0x0BB8` |
//! | riff 3 (map) | bloating the map writes stream 1 | stream 0 as served, plus stream 1 | [`StoredForm::Beside`] stream 1 via [`crate::map::bloat::bloat_map_as`] |
//! | riff 8 | nothing | as served | [`StoredForm::Unchanged`] |
//! | riff 1, 4, 6, 7, `>= 9` | an assertion (fatal) | — | [`ServiceFormError::RiffType`] |
//!
//! That is why no retail texture keeps a served form beside its chain:
//! the chain is stream 0.
//!
//! Assumed: the RIFF validate's type is the `ffna` container's type byte; a
//! non-`ffna` input is type 0. Its further validity checks are not modelled
//! here; each bloat refuses a malformed container itself.

use thiserror::Error;

use crate::map::MAGIC;
use crate::map::bloat::{
    BloatLimits, IntensityRounding, MapBloatError, MapDetail, ModelSource, bloat_map_as,
};
use crate::model::bloat::{BloatError, FetchFile, bloat_model_with, bloat_skeleton_with};
use crate::texture::attx_bloat::bloat_attx;
use crate::texture::bloat::{TextureBloatError, bloat_atex};

/// The `ffna` type byte of a map (the map file bloat).
const RIFF_MAP: u8 = 3;
/// The `ffna` type bytes of a model.
const RIFF_MODELS: [u8; 2] = [2, 5];
/// The `ffna` type byte the client stores untouched.
const RIFF_UNTOUCHED: u8 = 8;
/// The stream a map's bloat is written to.
const MAP_STREAM: u16 = 1;
/// The stream a model's bloat is written to.
const MODEL_STREAM: u16 = 2;

/// What the client writes into its archive for one served file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoredForm {
    /// Stream 0 holds these bytes instead of the served ones.
    Replace(Vec<u8>),
    /// Stream 0 holds the served bytes, and stream `stream` holds `bytes`.
    Beside {
        /// The stream the bloat writes.
        stream: u16,
        /// Its bytes.
        bytes: Vec<u8>,
    },
    /// Stream 0 holds the served bytes; nothing else.
    Unchanged,
}

/// Why a served file has no stored form.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ServiceFormError {
    /// A riff type the client refuses (in the file bloat).
    #[error("riff type {0} is not one the client accepts")]
    RiffType(u8),
    /// The texture bloat refused.
    #[error("texture: {0}")]
    Texture(#[from] TextureBloatError),
    /// The map bloat refused.
    #[error("map: {0}")]
    Map(#[from] MapBloatError),
    /// The model bloat refused.
    #[error("model: {0}")]
    Model(String),
}

impl From<BloatError> for ServiceFormError {
    fn from(e: BloatError) -> Self {
        Self::Model(e.to_string())
    }
}

/// The file bloat: the stored form of `served`.
///
/// A map's bloat reads its prop and zone models through `models` (the files
/// already in the archive, as the client's does) and places its zone scatter
/// over `foliage` (the client's tables, `eden_foliage::FoliageTables::find`).
/// The rounding is the current client's (`IntensityRounding::HalfAway`) at
/// the default map detail.
///
/// # Errors
///
/// [`ServiceFormError`]: the kinds the client refuses, the kinds not implemented,
/// and each bloat's own refusal. The client discards a file whose bloat
/// fails.
pub fn bloat_service_form(
    served: &[u8],
    models: &mut ModelSource<'_>,
    foliage: Option<&eden_foliage::FoliageTables>,
) -> Result<StoredForm, ServiceFormError> {
    bloat_service_form_with(served, models, foliage, &mut |_| None)
}

/// As [`bloat_service_form`], with `fetch` serving the files a model's
/// `0x0BBD` names (stream 0 of the archive), which the client's
/// The additional animation-file load merges into `0x0FA1`; without them a model
/// or skeleton that names any stores fewer sequences than the client's.
///
/// # Errors
///
/// As [`bloat_service_form`].
pub fn bloat_service_form_with(
    served: &[u8],
    models: &mut ModelSource<'_>,
    foliage: Option<&eden_foliage::FoliageTables>,
    fetch: &mut FetchFile<'_>,
) -> Result<StoredForm, ServiceFormError> {
    let riff = if served.starts_with(&MAGIC) {
        served.get(MAGIC.len()).copied().unwrap_or(0)
    } else {
        0
    };
    match riff {
        0 if served.starts_with(b"ATEX") => Ok(StoredForm::Replace(bloat_atex(served)?)),
        0 if served.starts_with(b"ATTX") => {
            Ok(bloat_attx(served).map_or(StoredForm::Unchanged, StoredForm::Replace))
        }
        0 | RIFF_UNTOUCHED => Ok(StoredForm::Unchanged),
        RIFF_MAP => {
            let map = bloat_map_as(
                served,
                models,
                &BloatLimits::default(),
                IntensityRounding::HalfAway,
                MapDetail::default(),
                foliage,
            )?;
            Ok(StoredForm::Beside {
                stream: MAP_STREAM,
                bytes: map.bytes,
            })
        }
        // The model decompressor runs over every model file: one with no
        // `0x0BB8` keeps its other blocks,
        // which for retail is the skeleton (`[3001, ...]`, 759 in the archive).
        t if RIFF_MODELS.contains(&t) => {
            let bytes = match bloat_model_with(served, fetch) {
                Err(BloatError::NoGeometry) => bloat_skeleton_with(served, fetch)?,
                other => other?.0,
            };
            Ok(StoredForm::Beside {
                stream: MODEL_STREAM,
                bytes,
            })
        }
        t => Err(ServiceFormError::RiffType(t)),
    }
}

#[cfg(test)]
mod tests;

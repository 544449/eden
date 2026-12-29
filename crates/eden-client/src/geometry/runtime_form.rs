//! Fetching a model file and bringing it to its renderable (runtime) form.

use std::sync::Arc;

use eden_assets::map::MapChunks;
use eden_assets::map::bloat::{
    BloatLimits, IntensityRounding, MAP_CONTAINER_TYPE, MapDetail, ModelCollision, STRIP_STAGE,
    bloat_map_as,
};
use eden_assets::material::GEOMETRY_CHUNK_ID;
use eden_assets::model::bloat::{
    ExpandedAdditional, FetchFile, bloat_model_with, bloat_skeleton_keeping, bloat_skeleton_with,
};
use eden_assets::model::{BloatError, SKELETON_CHUNK_ID};
use eden_core::AssetId;
use eden_store::{AssetSource, FetchRequest, StoreError, block_on};

use super::model::raw_chunk_id;

/// Fetches one `.dat` file id's decompressed payload.
///
/// The id mapping is `eden-store`'s own: `NetworkSource` narrows an
/// [`AssetId`]'s raw value back to a `u32` file id, so a legacy file id
/// round-trips through [`AssetId::from_raw`]. Same construction
/// [`crate::image`] uses for the dependency table.
pub(crate) fn fetch(source: &dyn AssetSource, file_id: u32) -> Result<Arc<[u8]>, StoreError> {
    let id = AssetId::from_raw(u64::from(file_id));
    // `block_on` rather than a runtime: `eden-client` has none, and async in
    // this tree is a completion-notification mechanism.
    block_on(source.fetch(FetchRequest::one_off(id))).map(|asset| asset.bytes)
}

/// A `.dat` file's bytes in the form Eden's model and skeleton readers
/// consume: as the source served them, or expanded from the download form.
///
/// Derefs to the bytes. The two arms exist so an expansion hands over the
/// buffer it allocated rather than copying it into an `Arc`.
#[derive(Debug)]
pub(crate) enum RuntimeForm {
    /// Already the runtime form, or neither form: the bytes the source served.
    Served(Arc<[u8]>),
    /// Expanded from the `0x0BB8` or `0x0BB9` download form.
    Expanded(Vec<u8>),
}

impl std::ops::Deref for RuntimeForm {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Served(bytes) => bytes,
            Self::Expanded(bytes) => bytes,
        }
    }
}

/// Why [`fetch_runtime_form`] has no bytes to give.
#[derive(Debug)]
pub(crate) enum FormError {
    /// The source would not serve the file.
    Unreadable(StoreError),
    /// The file is in the download form and would not expand. The reason is
    /// [`expansion_refused`]'s.
    Refused(&'static str),
}

impl FormError {
    /// [`Self::reason`] of a file the source did not serve.
    pub(crate) const UNREADABLE: &'static str = "unreadable";

    /// The short reason a caller puts in a skip report.
    pub(crate) const fn reason(&self) -> &'static str {
        match self {
            Self::Unreadable(_) => Self::UNREADABLE,
            Self::Refused(reason) => reason,
        }
    }
}

impl std::fmt::Display for FormError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(error) => write!(f, "{error}"),
            Self::Refused(reason) => f.write_str(reason),
        }
    }
}

/// Fetches a model or skeleton file and hands back its **runtime form**.
///
/// **The one expansion point.** Every reader of a model's `0x0FA0` or a
/// skeleton's `0x0FA1` goes through this: [`load_model_parts_with`](super::load_model_parts_with), the
/// character's rest pose, `scene::placement::character_placement` and the
/// scene's model lights. Before it existed each reader expanded (or did not)
/// on its own, and a container built from the file service lost the two that
/// did not: a card drew unposed and a backdrop lost its omni lights.
///
/// **The file service serves only stream 0, and stream 0 is the download
/// form.** A model's geometry there is `0x0BB8`, and a character's skeleton
/// file is `0x0BB9` with no `0x0BB8` at all. A local archive read through its
/// head stream is already in the runtime form, and is handed back untouched.
///
/// Nothing is cached here: a second call expands again. Measured: `bloat_model`
/// at 0.085 ms median over 808 models and a skeleton at 5-27 ms (Debug); agent
/// models keep the forms they expand in `agent_model::load_cache` (a merged
/// player skeleton measured 23-48 ms). **A skeleton with a `0x0BBD` table also
/// fetches and expands every additional animation file it names** (`15018`: 13)
/// — the merge the client's own stream 2 holds.
///
/// # Errors
///
/// [`FormError::Unreadable`] if the source will not serve it;
/// [`FormError::Refused`] if it is in the download form and will not expand.
pub(crate) fn fetch_runtime_form(
    source: &dyn AssetSource,
    file_id: u32,
) -> Result<RuntimeForm, FormError> {
    let fetched = fetch(source, file_id).map_err(FormError::Unreadable)?;
    // The additional animation files a skeleton's `0x0BBD` names come from
    // the same source. An unreadable one
    // is skipped, as the client skips a file it cannot find.
    let mut additional = |id: u32| fetch(source, id).ok().map(|bytes| bytes.to_vec());
    runtime_form_with(file_id, fetched, &mut additional).map_err(FormError::Refused)
}

/// [`fetch_runtime_form`], also handing back the expanded `0x0FA1` of every
/// additional animation file a skeleton-only file's merge opened
/// ([`bloat_skeleton_keeping`]: each byte for byte its own expansion), so an
/// agent model loading those files from `0x0FA8` next takes them instead of
/// expanding each again. Empty for any other file, or when the merge met a
/// cycle.
///
/// # Errors
///
/// As [`fetch_runtime_form`].
pub(crate) fn fetch_runtime_form_keeping(
    source: &dyn AssetSource,
    file_id: u32,
) -> Result<(RuntimeForm, ExpandedAdditional), FormError> {
    let fetched = fetch(source, file_id).map_err(FormError::Unreadable)?;
    let mut additional = |id: u32| fetch(source, id).ok().map(|bytes| bytes.to_vec());
    let mut kept = ExpandedAdditional::new();
    runtime_form_keeping(file_id, fetched, &mut additional, Some(&mut kept))
        .map(|form| (form, kept))
        .map_err(FormError::Refused)
}

/// [`runtime_form_with`] with no additional animation files: the tests'
/// entry point.
#[cfg(test)]
pub(super) fn runtime_form(file_id: u32, fetched: Arc<[u8]>) -> Result<RuntimeForm, &'static str> {
    runtime_form_with(file_id, fetched, &mut |_| None)
}

/// [`fetch_runtime_form`]'s decision, over bytes already fetched, with
/// `additional` serving the other files an expansion reads: the additional
/// animation files a skeleton merges (`eden_assets::animation::merge`), and
/// for a map each prop model, whose download form holds its collision input.
///
/// | the container carries | result |
/// |---|---|
/// | `0x0FA0` | as served |
/// | `0x0BB8` and no `0x0FA0` | [`bloat_model_with`], which also builds `0x0FA1` from any `0x0BB9` |
/// | `0x0FA1` and neither geometry form | as served |
/// | `0x0BB9` and none of the above | [`bloat_skeleton_with`]: a skeleton-only file |
/// | none of them, or no container | as served; the caller's own parse reports it with a better error than this has |
/// | a map (FFNA type 3) whose chunks carry stage 1 | [`bloat_map_as`]: the download (strip) form to stage 2 |
///
/// **A map bloats only as far as Eden implements it.** The bases whose filter is not
/// done yet (`BloatedMap::missing`: Path and Sight) are absent from the expanded form; a
/// loader takes them from a local archive or goes without. A prop model the source cannot
/// serve reads as no collision (`BloatedMap::missing_models`, logged with the map): the props
/// chunk then differs from the client's, which stops instead. A model served in its runtime
/// form (an archive head stream) carries no download-form collision chunks and reads the same
/// way. A map already at stage 2 (an archive head stream) is served untouched.
///
/// The container is walked twice on a path that expands: once here to decide,
/// once by the transform. A chunk-header walk is cheap beside the expansion it
/// guards.
pub(super) fn runtime_form_with(
    file_id: u32,
    fetched: Arc<[u8]>,
    additional: &mut FetchFile<'_>,
) -> Result<RuntimeForm, &'static str> {
    runtime_form_keeping(file_id, fetched, additional, None)
}

/// [`runtime_form_with`], with `kept` (when given) receiving a skeleton-only
/// file's merged additional files ([`fetch_runtime_form_keeping`]).
fn runtime_form_keeping(
    file_id: u32,
    fetched: Arc<[u8]>,
    additional: &mut FetchFile<'_>,
    kept: Option<&mut ExpandedAdditional>,
) -> Result<RuntimeForm, &'static str> {
    let Ok(chunks) = MapChunks::parse(&fetched) else {
        return Ok(RuntimeForm::Served(fetched));
    };
    if chunks.container_type == MAP_CONTAINER_TYPE
        && chunks.iter().any(|chunk| chunk.id.stage == STRIP_STAGE)
    {
        // Each prop model's collision input comes from the model file's own
        // download form, fetched from the same source.
        let mut models =
            |id: u32| additional(id).map(|bytes| ModelCollision::from_download_form(&bytes));
        // The zone scatter's tables, from the installed
        // client (`map_content::foliage::installed_tables`; none: nothing scattered).
        return match bloat_map_as(
            &fetched,
            &mut models,
            &BloatLimits::default(),
            IntensityRounding::default(),
            MapDetail::default(),
            crate::map_content::foliage::installed_tables(None),
        ) {
            Ok(map) => {
                tracing::debug!(
                    file_id,
                    download = fetched.len(),
                    runtime = map.bytes.len(),
                    missing = ?map.missing,
                    missing_models = ?map.missing_models,
                    "bloated a map's download form"
                );
                Ok(RuntimeForm::Expanded(map.bytes))
            }
            // Not logged here, as below.
            Err(_) => Err("the map's download form would not bloat"),
        };
    }
    let carries = |want| chunks.iter().any(|chunk| raw_chunk_id(chunk.id) == want);
    let expanded = if carries(GEOMETRY_CHUNK_ID) {
        None
    } else if carries(DOWNLOAD_GEOMETRY_CHUNK_ID) {
        Some(bloat_model_with(&fetched, additional).map(|(bytes, _)| bytes))
    } else if carries(SKELETON_CHUNK_ID) {
        None
    } else if carries(DOWNLOAD_SKELETON_CHUNK_ID) {
        Some(match kept {
            Some(kept) => bloat_skeleton_keeping(&fetched, additional).map(|(bytes, files)| {
                *kept = files;
                bytes
            }),
            None => bloat_skeleton_with(&fetched, additional),
        })
    } else {
        None
    };
    match expanded {
        None => Ok(RuntimeForm::Served(fetched)),
        Some(Ok(bytes)) => {
            tracing::debug!(
                file_id,
                download = fetched.len(),
                runtime = bytes.len(),
                "expanded a download form into the runtime form"
            );
            Ok(RuntimeForm::Expanded(bytes))
        }
        // Not logged here: every caller logs or reports the file id
        // beside this reason when it drops what it was reading.
        Some(Err(error)) => Err(expansion_refused(&error)),
    }
}

/// The chunk id the file service actually serves for a model: `0x0BB8`, the
/// **download** form of the geometry.
///
/// Every model the live service serves carries this and not
/// [`GEOMETRY_CHUNK_ID`]. The two are the same geometry in two forms -- stream
/// 0 and stream 2 of one archive directory record -- and the client builds the
/// second from the first.
pub(super) const DOWNLOAD_GEOMETRY_CHUNK_ID: u32 = 0x0000_0BB8;

/// The download form of the skeleton, `0x0BB9`: what a skeleton-only file
/// carries in stream 0, where its head stream carries [`SKELETON_CHUNK_ID`].
pub(super) const DOWNLOAD_SKELETON_CHUNK_ID: u32 = eden_assets::model::SOURCE_SKELETON_CHUNK_ID;

/// Turns a refused expansion into the caller's one-line reason.
///
/// **One reason.** Cloth had its own while cloth decompression was
/// unimplemented — 11.1 % of the archive's models set the bit, and a caller
/// could act on *"Eden cannot build this yet"* by falling back to a local
/// archive. Cloth now expands, all 3,672 of them, so what is left here is bytes
/// that are wrong, which no caller can route around.
fn expansion_refused(error: &BloatError) -> &'static str {
    match error {
        // The chunk is there and will not expand: malformed geometry, or a
        // section this transform reads differently than the client did.
        // Neither of the first two is reachable from `runtime_form`, which
        // parses the container and finds a `0x0BB8` before calling. Kept
        // distinct anyway: if one ever arrives, the reason must not claim the
        // expansion ran.
        BloatError::Container(_) => "not an FFNA container",
        BloatError::NoGeometry => "no 0x0BB8 chunk to expand",
        // `runtime_form` sends a file here only with `0x0BB9` present and
        // `0x0BB8` absent, so the first two are unreachable and are kept
        // distinct for the reason above.
        BloatError::HasGeometry => "a skeleton expansion was handed a model",
        BloatError::NoAnimation => "no 0x0BB9 chunk to expand",
        BloatError::Animation(_) => "the 0x0BB9 download form would not expand",
        // The chunk is there and will not expand: malformed geometry, or a
        // section this transform reads differently than the client did.
        _ => "the 0x0BB8 download form would not expand",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test fixtures")]

    use std::sync::Arc;

    use eden_assets::map::bloat::{BLOAT_STAGE, MAP_CONTAINER_TYPE, STRIP_STAGE};
    use eden_assets::map::{ChunkId, ChunkTag, MapChunks, write_container};

    use super::{RuntimeForm, runtime_form};

    /// A map container of one `Water` (pass-through) chunk at `stage`, plus a
    /// `Locations` chunk if `locations` is given.
    fn map(stage: u8, locations: Option<&[u8]>) -> Arc<[u8]> {
        let id = |base| ChunkId {
            base,
            variant: 0,
            stage,
        };
        let mut records = vec![(id(ChunkTag::Water), &[1_u8, 2, 3][..])];
        if let Some(bytes) = locations {
            records.push((id(ChunkTag::Locations), bytes));
        }
        let bytes = write_container(MAP_CONTAINER_TYPE, &records).expect("small");
        Arc::from(bytes.into_boxed_slice())
    }

    /// **A map's download form is bloated, a bloated map is served as is, and a
    /// map that will not bloat is refused** — the third row of
    /// `fetch_runtime_form`. Fails on a stage-1 map handed to the map parsers,
    /// which read stage-2 ids and find nothing; or a stage-2 map run through
    /// the transform.
    #[test]
    fn a_map_download_form_is_bloated() {
        let form = runtime_form(1, map(STRIP_STAGE, None)).expect("bloats");
        assert!(matches!(form, RuntimeForm::Expanded(_)));
        let chunks = MapChunks::parse(&form).expect("a container");
        let ids: Vec<(ChunkTag, u8)> = chunks.iter().map(|c| (c.id.base, c.id.stage)).collect();
        assert_eq!(ids, [(ChunkTag::Water, BLOAT_STAGE)]);

        let served = map(BLOAT_STAGE, None);
        let form = runtime_form(1, Arc::clone(&served)).expect("served");
        assert!(matches!(&form, RuntimeForm::Served(bytes) if Arc::ptr_eq(bytes, &served)));

        let refused = runtime_form(1, map(STRIP_STAGE, Some(&[0; 8])));
        assert_eq!(
            refused.err(),
            Some("the map's download form would not bloat")
        );
    }

    /// **A map's prop models come from the same source, in their download
    /// form**: one prop naming model 7, whose `0x0BB9` header holds one kind-0
    /// cylinder of radius 4, gets `+0x2A = scale × 4`; with the model unserved
    /// it gets 0. Fails on the map bloated with no model source.
    #[test]
    fn a_map_reads_its_prop_models_from_the_source() {
        const MODEL: u32 = 7;
        let mut props = 0x3958_3392_u32.to_le_bytes().to_vec();
        props.extend_from_slice(&[0x11, 0, 1, 0, 0, 0]);
        props.extend_from_slice(&[0; 12]);
        props.extend_from_slice(&[0, 0, 0, 128, 0, 0, 4, 0, 0, 0xFF]);
        let mut table = 0x2993_9830_u32.to_le_bytes().to_vec();
        table.push(1);
        // The file id conversion's encoding: `a + b · 0xFF00 − 0xFF00FF`.
        let a = 0x100 + u16::try_from(MODEL).expect("small") - 1;
        for unit in [a, 0x100, 0] {
            table.extend_from_slice(&unit.to_le_bytes());
        }
        let id = |variant| ChunkId {
            base: ChunkTag::Props,
            variant,
            stage: STRIP_STAGE,
        };
        let map = write_container(
            MAP_CONTAINER_TYPE,
            &[(id(0), props.as_slice()), (id(1), table.as_slice())],
        )
        .expect("small");
        let mut skeleton = vec![0_u8; 0x2C];
        skeleton[0x14] = 1;
        for word in [0, 4.0_f32.to_bits(), 1.0_f32.to_bits(), 0] {
            skeleton.extend_from_slice(&word.to_le_bytes());
        }
        let model =
            write_container(2, &[(ChunkId::from_raw(0x0BB9), skeleton.as_slice())]).expect("small");
        let radius = |served: bool| {
            let form =
                super::runtime_form_with(1, Arc::from(map.clone().into_boxed_slice()), &mut |id| {
                    (served && id == MODEL).then(|| model.clone())
                })
                .expect("bloats");
            let chunks = MapChunks::parse(&form).expect("a container");
            let props = chunks
                .iter()
                .find(|c| c.id.base == ChunkTag::Props && c.id.variant == 0)
                .expect("props")
                .bytes;
            // Header 5, section 0's tag and size 5, count 2, then the record.
            let at = 5 + 5 + 2 + 0x2A;
            f32::from_le_bytes(props[at..at + 4].try_into().expect("4"))
        };
        let scale = (255.0 * 128.0 + 256.0) / 32768.0;
        assert_eq!(radius(true).to_bits(), (scale * 4.0_f32).to_bits());
        assert_eq!(radius(false).to_bits(), 0);
    }
}

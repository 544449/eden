//! The skeleton-only expansion: [`bloat_skeleton`], [`bloat_skeleton_with`]
//! and [`bloat_skeleton_keeping`], [`super::bloat_model`]'s sibling for files
//! that carry a `0x0BB9` and no `0x0BB8`.

#[cfg(doc)]
use crate::animation::bloat::bloat_animation;
use crate::animation::bloat::expand_animation;
use crate::animation::merge::{ADDITIONAL_FILES_CHUNK_ID, ADDITIONAL_NAMES_CHUNK_ID};
use crate::map::{ChunkId, MapChunks, write_container};
use crate::model::{SKELETON_CHUNK_ID, SOURCE_SKELETON_CHUNK_ID};

#[cfg(doc)]
use super::{AnimationOutcome, STREAM2_ORDER, bloat_model};
use super::{
    BloatError, FetchFile, MODEL_RIFF_TYPE, Resolver, SOURCE_GEOMETRY_CHUNK_ID, find,
    framing_blocks,
};

/// Expands a **skeleton-only** stream-0 container, `3001` with no `3000`,
/// into the stream-2 form Eden reads.
///
/// [`bloat_model`]'s sibling, for the files it refuses with
/// [`BloatError::NoGeometry`]. A character's skeleton file carries
/// `[3001, 3004, 3005]` in stream 0 and `[4006, 4001, 4008]` in its head
/// stream. Assumed: such a file is expanded the same way, a missing source
/// skipping only its own block. This is those blocks without the geometry one,
/// emitted in [`STREAM2_ORDER`].
///
/// **`3005 -> 4008`.** `3005` is the `0x0BBD` name table of the additional
/// animation files; `4008` is the names accepted ([`crate::animation::merge`]).
/// Their sequences are merged into `4001`: skeleton `15018` goes from 110 own
/// sequences to the 237 its head stream holds. [`bloat_skeleton`] has no
/// `fetch` and so merges nothing; [`bloat_skeleton_with`] does.
///
/// **`4001` is byte-identical to retail's** with every `0x0BBD` file served
/// (`tests/real_model_skeleton_bloat.rs`).
///
/// Animation is the whole of this file, so unlike [`bloat_model`] a failed
/// `3001 -> 4001` is an error rather than an [`AnimationOutcome`].
///
/// # Errors
///
/// - [`BloatError::Container`] if `src` is not an FFNA container.
/// - [`BloatError::HasGeometry`] if it carries `3000`. That is a model.
/// - [`BloatError::NoAnimation`] if it carries no `3001`.
/// - [`BloatError::Animation`] if the `3001` will not expand.
pub fn bloat_skeleton(src: &[u8]) -> Result<Vec<u8>, BloatError> {
    bloat_skeleton_with(src, &mut |_| None)
}

/// As [`bloat_skeleton`], with `fetch` serving the additional animation
/// files the `0x0BBD` names — see [`FetchFile`].
///
/// # Errors
///
/// As [`bloat_skeleton`].
pub fn bloat_skeleton_with(src: &[u8], fetch: &mut FetchFile<'_>) -> Result<Vec<u8>, BloatError> {
    bloat_skeleton_keeping(src, fetch).map(|(bytes, _)| bytes)
}

/// The additional files a skeleton's merge expanded, by file id, each with
/// its expanded `0x0FA1` ([`bloat_skeleton_keeping`]).
pub type ExpandedAdditional = Vec<(u32, Vec<u8>)>;

/// As [`bloat_skeleton_with`], also handing back the expanded `0x0FA1` of
/// every additional file the merge opened — byte for byte what each one's
/// own expansion holds, so a loader that reads them next (the `0x0FA8`
/// files a model loads) need not expand them again. Empty when the merge met a
/// cycle or ran past [`MAX_DEPTH`](crate::animation::merge::MAX_DEPTH): an
/// expansion inside the merge may then differ from the file's own.
///
/// # Errors
///
/// As [`bloat_skeleton`].
pub fn bloat_skeleton_keeping(
    src: &[u8],
    fetch: &mut FetchFile<'_>,
) -> Result<(Vec<u8>, ExpandedAdditional), BloatError> {
    let parsed = MapChunks::parse(src)?;
    if find(&parsed, SOURCE_GEOMETRY_CHUNK_ID).is_some() {
        return Err(BloatError::HasGeometry);
    }
    let Some(source) = find(&parsed, SOURCE_SKELETON_CHUNK_ID) else {
        return Err(BloatError::NoAnimation);
    };
    let names = find(&parsed, ADDITIONAL_NAMES_CHUNK_ID);
    let mut resolver = Resolver::new(fetch);
    let expanded = expand_animation(source, names, &mut resolver).map_err(BloatError::Animation)?;
    let additional = resolver.into_expanded().unwrap_or_default();

    // `framing_blocks` is already in `STREAM2_ORDER`, and `4001` and `4008`
    // are that list's last two entries, so appending them is the whole of
    // rule 3. Rule 2: `expand_animation` always writes the 88-byte header, and
    // an empty `4008` is not emitted.
    let mut chunks = framing_blocks(&parsed);
    chunks.push((
        ChunkId::from_raw(SKELETON_CHUNK_ID),
        expanded.skeleton.as_slice(),
    ));
    if !expanded.additional_files.is_empty() {
        chunks.push((
            ChunkId::from_raw(ADDITIONAL_FILES_CHUNK_ID),
            expanded.additional_files.as_slice(),
        ));
    }
    Ok((write_container(MODEL_RIFF_TYPE, &chunks)?, additional))
}

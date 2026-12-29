//! Additional animation files for [`super::bloat_model_with`] and
//! [`super::bloat_skeleton_with`]: the additional animation-file load's source,
//! over a caller's [`FetchFile`].

use std::collections::BTreeMap;

use crate::animation::bloat::expand_animation;
use crate::animation::fa1::FA1_CHUNK_ID;
use crate::animation::merge::{
    ADDITIONAL_NAMES_CHUNK_ID, AdditionalFile, AdditionalFiles, MAX_DEPTH,
};
use crate::map::MapChunks;
use crate::model::SOURCE_SKELETON_CHUNK_ID;

use super::{FetchFile, find};

/// [`AdditionalFiles`] over a [`FetchFile`]: a served file's `0x0FA1` when it
/// already holds one (an archive head stream), else its `0x0BB9` expanded here
/// with its own additional files — which is what the client's stored stream 2
/// of that file holds.
///
/// Each file is expanded at most once per top-level expansion (cached by
/// id). **A file already being expanded is expanded again without its own
/// additional files** — a cycle the client never meets, because it reads a
/// stored stream 2 rather than recursing — and so is one past [`MAX_DEPTH`]
/// levels.
pub(super) struct Resolver<'f, 'g> {
    fetch: &'f mut FetchFile<'g>,
    cache: BTreeMap<u32, Option<AdditionalFile>>,
    open: Vec<u32>,
    /// A file was expanded without its own additional files (the cycle or
    /// depth rule above), so what it holds depends on where it was asked
    /// for ([`Resolver::into_expanded`]).
    guarded: bool,
}

impl<'f, 'g> Resolver<'f, 'g> {
    pub(super) fn new(fetch: &'f mut FetchFile<'g>) -> Self {
        Self {
            fetch,
            cache: BTreeMap::new(),
            open: Vec::new(),
            guarded: false,
        }
    }

    /// Every file this expansion opened, by id, with its expanded `0x0FA1`:
    /// what that file's own expansion would hold (`bloat_skeleton_with` of
    /// it alone), so a caller that loads it next need not expand it again.
    /// `None` when the cycle or depth rule fired anywhere: an expansion here
    /// may then differ from the file's own, and the caller expands again.
    /// A file that would not open or expand is left out.
    pub(super) fn into_expanded(self) -> Option<Vec<(u32, Vec<u8>)>> {
        if self.guarded {
            return None;
        }
        Some(
            self.cache
                .into_iter()
                .filter_map(|(id, file)| Some((id, file?.skeleton)))
                .collect(),
        )
    }

    fn load(&mut self, file_id: u32) -> Option<AdditionalFile> {
        let bytes = (self.fetch)(file_id)?;
        let parsed = MapChunks::parse(&bytes).ok()?;
        let names = find(&parsed, ADDITIONAL_NAMES_CHUNK_ID).map(<[u8]>::to_vec);
        if let Some(skeleton) = find(&parsed, FA1_CHUNK_ID) {
            return Some(AdditionalFile {
                skeleton: skeleton.to_vec(),
                names,
            });
        }
        let source = find(&parsed, SOURCE_SKELETON_CHUNK_ID)?;
        let recurse = !self.open.contains(&file_id) && self.open.len() < usize::from(MAX_DEPTH);
        if !recurse && names.is_some() {
            self.guarded = true;
        }
        self.open.push(file_id);
        let own = if recurse { names.as_deref() } else { None };
        let expanded = expand_animation(source, own, self);
        self.open.pop();
        Some(AdditionalFile {
            skeleton: expanded.ok()?.skeleton,
            names,
        })
    }
}

impl std::fmt::Debug for Resolver<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resolver")
            .field("cached", &self.cache.len())
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

impl AdditionalFiles for Resolver<'_, '_> {
    fn open(&mut self, file_id: u32, _depth: u8) -> Option<AdditionalFile> {
        if let Some(hit) = self.cache.get(&file_id) {
            return hit.clone();
        }
        let loaded = self.load(file_id);
        self.cache.insert(file_id, loaded.clone());
        loaded
    }
}

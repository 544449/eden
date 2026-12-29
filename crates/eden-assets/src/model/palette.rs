//! The transform palette: one matrix per vertex group, ready to draw.
//!
//! This is the join between the two halves a skinned draw needs, and it is the
//! **only** place in the tree where they meet:
//!
//! - a [`GroupTable`], which says which `1..=4` skeleton transforms each vertex
//!   group is bound to ([`geoset`](super::geoset)), and
//! - a [`Pose`], which says where each of those transforms is right now
//!   ([`pose`](super::pose)).
//!
//! [`group_palette`] collapses the pair into one matrix per group, in group
//! order, densely — which is exactly what a renderer indexes with the
//! per-vertex group attribute at
//! [`MeshDesc::group_offset`](super::MeshDesc::group_offset).
//!
//! # Why the collapse itself is NOT in this module
//!
//! The arithmetic — componentwise unweighted mean over `1..=4` matrices, no
//! re-orthonormalisation, `n == 1` a raw copy — is [`super::combine::combine_groups`],
//! with its own golden tests. It is a **game quirk to reproduce**, not an approximation
//! to improve: a nlerp or Gram-Schmidt "fix" would make the picture look better and be a
//! behaviour divergence, and GW1's segmented joints are the correct output.
//!
//! So this module *calls* the collapse and does not contain it. What it
//! contributes is the part the collapse does not have: the walk from a
//! [`TransformId`] to a matrix, which is not an array index.
//!
//! # Why this crate and not the client
//!
//! `eden-compat` may not name [`Pose`], [`GroupTable`] or [`TransformId`]:
//! `eden-assets` depends on `eden-compat`, and the reverse edge is a cycle. So
//! the caller has to be a crate that names both, and `eden-assets` is the one
//! that already does: all four types are defined here, and
//! [`Pose::at_tick`] is here, so **pose evaluation is already an asset-crate
//! concern** and collapsing a pose against a group table is the same kind of
//! operation on the same types.
//!
//! # What crosses out of here
//!
//! [`PoseMatrix`] values — plain `Copy` data, no lifetime, no graphics types.
//! A consumer that cannot name this crate takes `[[f32; 4]; 3]` instead, which
//! is the same twelve floats in the same order and is what
//! `eden_render::mesh::PaletteMatrix` already is. **Nothing converts at either
//! seam**, which is why the palette needs no new declared seam type.

use crate::model::{
    geoset::{GroupTable, TransformId},
    pose::{Pose, PoseMatrix},
};

/// Ways a group table and a pose can fail to describe one drawable subject.
///
/// **Every variant is a geoset/skeleton MISMATCH**, not a parse failure —
/// both halves parsed, and they disagree. That distinction is the reason this
/// is an error rather than a `None`: a caller that silently drew the identity
/// would put every affected part at the model origin, which reads as *"the
/// character did not load"* rather than as *"these two files are not a pair"*.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PaletteError {
    /// A group names a transform id the lookup could not resolve.
    ///
    /// The commonest real cause is a **geoset drawn against the wrong
    /// skeleton** — a worn item's model resolved against the base body's
    /// skeleton, or a model whose skeleton chunk did not decode.
    ///
    /// **The second cause is choosing the wrong array.** A `TransformId`
    /// indexes the pose's *compacted* palette on most retail models. It does
    /// **not** on the pregame character: skeleton file 15018 sets flag bit
    /// `0x1000_0000` on **all 86** of its transforms, so the compaction empties
    /// the palette and every id fails, while all 7 of its geosets resolve
    /// against the uncompacted [`Pose::world_matrices`] array (max id 84 of 86).
    /// That is why [`group_palette_with`] exists and why the lookup is the
    /// caller's.
    #[error(
        "vertex group transform id {id} did not resolve; the geoset and the pose are not a pair"
    )]
    UnresolvedTransform {
        /// The id the group named.
        id: u32,
    },

    /// The group table's two halves disagree, or a group names 0 or more than
    /// 4 transforms.
    ///
    /// `GroupTable` refuses these at the parser, so reaching this means the
    /// table was constructed rather than decoded. Kept distinct so that a
    /// caller can tell a bad table from a bad pairing.
    #[error(
        "the group table does not describe {groups} groups over {ids} transform ids with \
         every count in 1..=4"
    )]
    GroupTable {
        /// How many groups the table declares.
        groups: usize,
        /// How many flattened transform ids it carries.
        ids: usize,
    },
}

/// One matrix per vertex group, in group order, densely, with no gaps.
///
/// Slot `g` is the collapse of group `g`'s `1..=4` transform ids, for `g` in
/// `0..groups.group_count()`. **That is the whole contract, and the renderer's
/// per-vertex group attribute is the same `g`.**
///
/// # The lookup is a closure and that is not stylistic
///
/// A [`TransformId`] indexes the pose's **compacted** palette, not its
/// uncompacted transform array — a transform whose flag bit `0x1000_0000` is
/// set contributes to the matrix stack and occupies no slot. Only [`Pose`]
/// knows that mapping, and the collapse must not learn it, so
/// the resolution is handed to [`super::combine::combine_groups`] as a function
/// rather than as a slice.
///
/// # Errors
///
/// [`PaletteError::UnresolvedTransform`] when a group names an id the pose
/// cannot resolve — **checked first, so the error names the id**, which
/// `combine_groups`' own `Option` cannot. [`PaletteError::GroupTable`] when
/// the table's two halves disagree.
pub fn group_palette(groups: &GroupTable, pose: &Pose) -> Result<Vec<PoseMatrix>, PaletteError> {
    group_palette_with(groups, |id| pose.matrix(id))
}

/// The same palette, with the transform lookup supplied by the caller.
///
/// # This exists because WHICH ARRAY a `TransformId` indexes is not settled,
/// and the disagreement is real rather than theoretical
///
/// [`Pose::matrix`] resolves against the **compacted** palette — the
/// transforms with flag bit `0x1000_0000` clear — and for most retail models
/// that is right.
///
/// **It is wrong for the pregame character.** Skeleton file 15018 sets bit 28
/// on **all 86** of its transforms, so `palette_len` is 0 and `Pose::matrix`
/// refuses every id; its geosets name ids up to 84 and **all 7 resolve against
/// [`Pose::world_matrices`]**. A character composite differs from most models
/// in that the skeleton is file 15018 and the geometry is six other files, none
/// of which has a `0x0FA1` chunk.
///
/// The meaning of bit 28 is assumed (`skeleton.rs`), so it is not settled in this
/// function. So the lookup is a parameter, exactly as
/// [`super::combine::combine_groups`]' own is and for the same reason: the contested
/// choice lives at the call site with its argument written beside it, and when bit
/// 28 is settled, one call site changes instead of a shared function silently
/// changing meaning for everyone.
///
/// # Errors
///
/// As [`group_palette`].
pub fn group_palette_with<F>(
    groups: &GroupTable,
    mut matrix_of: F,
) -> Result<Vec<PoseMatrix>, PaletteError>
where
    F: FnMut(TransformId) -> Option<PoseMatrix>,
{
    let Some(collapsed) =
        super::combine::combine_groups(groups.transform_counts(), groups.transform_ids(), |id| {
            matrix_of(id).map(|matrix| matrix.rows)
        })
    else {
        // Only now tell the causes apart: `combine_groups` returns `Option`,
        // so an unresolved id and a malformed table are the same `None`. On
        // real data the first is common (a geoset paired with the wrong
        // pose, or the wrong array chosen above) and the second is
        // unreachable (`GroupTable` refuses it at the parser), so collapsing
        // them would report the impossible cause for the likely one. Any
        // unresolved id makes `combine_groups` fail, whether it reached that
        // id or stopped earlier, so this walk sees the same ids as a check
        // made before it.
        let ids = groups.transform_ids();
        return Err(match ids.iter().find(|id| matrix_of(**id).is_none()) {
            Some(missing) => PaletteError::UnresolvedTransform { id: missing.0 },
            None => PaletteError::GroupTable {
                groups: groups.transform_counts().len(),
                ids: ids.len(),
            },
        });
    };

    Ok(collapsed
        .into_iter()
        .map(|rows| PoseMatrix { rows })
        .collect())
}

/// The palette as bare row triples, for a consumer that cannot name this
/// crate's types.
///
/// `eden_render::mesh::PaletteMatrix` is `[[f32; 4]; 3]` and `eden-cli` may
/// name neither crate's types, so this is the form that crosses both
/// boundaries with no `use` at either end. It is the identical twelve floats
/// in the identical order — [`PoseMatrix`] is a newtype over exactly this — so
/// the conversion is a field access and not a reinterpretation, and **nothing
/// converts at either seam.**
///
/// # Errors
///
/// As [`group_palette`].
pub fn group_palette_rows<F>(
    groups: &GroupTable,
    matrix_of: F,
) -> Result<Vec<[[f32; 4]; 3]>, PaletteError>
where
    F: FnMut(TransformId) -> Option<PoseMatrix>,
{
    Ok(group_palette_with(groups, matrix_of)?
        .into_iter()
        .map(|matrix| matrix.rows)
        .collect())
}

/// The lookup that resolves a [`TransformId`] against a pose's **uncompacted**
/// transform array, which is what a composited skeleton needs.
///
/// Pass this to [`group_palette_with`] or [`group_palette_rows`] for a subject
/// whose skeleton sets bit 28 on every transform — the pregame character is
/// one, see [`group_palette_with`]. **Named
/// rather than written inline at each call site** so that the day bit 28 is
/// settled there is one symbol to grep for and delete, instead of a closure
/// repeated wherever a character is drawn.
pub fn uncompacted_lookup(pose: &Pose) -> impl FnMut(TransformId) -> Option<PoseMatrix> + '_ {
    |id| {
        usize::try_from(id.0)
            .ok()
            .and_then(|index| pose.world_matrices().get(index))
            .copied()
    }
}

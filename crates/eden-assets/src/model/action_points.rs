//! Action points evaluated against a pose: where a model's named points are.
//!
//! [`super::skeleton`] decodes the definitions (`hdr+0x34`, `{u32 id;
//! f32 local[3]; u8 tail[8]}`); [`super::pose`] composes every transform's
//! world matrix. This module joins the two: which transform owns each point,
//! and where the point and its direction land in model space.
//!
//! # The owner walk
//!
//! The transforms are walked once and each one owns the next
//! `(flags >> 8) & 0x1f` definitions. The owner of point `i` is therefore the
//! prefix sum of that field. The walk's total must equal the definition count,
//! which [`owners_from_flags`] enforces.
//!
//! # The coordinates
//!
//! A point is placed with the owner's transform before `T(−pivot)`, so in
//! [`Pose`]'s matrices, which include that translate, the point is
//! `W[owner] · (pivot + local)` and the direction is `W[owner] · (0, 1, 0)`
//! (local `+Y`, unnormalised).
//!
//! # Model lights ride the same walk
//!
//! A model's light records (`material::lights`) are placed by the same
//! transform walk, one per transform carrying [`TRANSFORM_FLAG_LIGHT`]; see
//! [`light_owners`]. A record's `+0x10` is therefore relative to its
//! transform, not to the model: Chapter 4's backdrop 301007 stores `(0, 0, 0)`
//! for a light whose transform pivots at `(−5071.7, −549.3, −16450.9)`.
//!
//! # Untrusted input
//!
//! No bytes are read here: the input is an already-parsed [`Skeleton`] (whose
//! parser bounds the definition table) and a [`Pose`]. What the flags words
//! and the table can still do wrong is answered as for a parser:
//!
//! - **Minimum valid input:** a skeleton with no action points and flags
//!   that own none. It places nothing and returns an empty list.
//! - **Maximum allocation:** one `usize` per definition for the owner list
//!   (the walk stops pushing at the table's count, whatever the flags claim),
//!   plus one `[f32; 3]` pivot per transform and one [`ActionCoords`] per
//!   match.
//! - **Truncation / invalid index:** a walk that hands out fewer or more
//!   points than the table defines is [`ActionPointError::OwnerCount`]; an
//!   owner with no matrix or pivot (a pose from another skeleton) is
//!   [`ActionPointError::NoMatrix`]. There is no version field to be unknown.
//!
//! [`ActionPoint::trailing`]: super::skeleton::ActionPoint::trailing

use super::pose::{Pose, PoseMatrix};
use super::skeleton::{ActionPoint, Skeleton, TRANSFORM_FLAG_LIGHT, Transform};

/// Transform flags bits 8..12: how many action points the transform owns.
pub const TRANSFORM_ACTION_POINT_MASK: u32 = 0x0000_1F00;

/// The shift that brings [`TRANSFORM_ACTION_POINT_MASK`] down to a count.
pub const TRANSFORM_ACTION_POINT_SHIFT: u32 = 8;

/// The local axis rotated into the point's direction.
const LOCAL_FORWARD: [f32; 3] = [0.0, 1.0, 0.0];

/// One evaluated action point, in model space.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ActionCoords {
    /// Index into [`Skeleton::action_points`].
    pub index: usize,
    /// The owning transform's index (not its palette slot).
    pub owner: usize,
    /// `W[owner] · (pivot + local)`.
    pub position: [f32; 3],
    /// `W[owner] · (0, 1, 0)`, unnormalised.
    pub direction: [f32; 3],
}

/// Why a skeleton's action points could not be placed.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ActionPointError {
    /// holds. Never seen on retail; a sign of a misread flags word.
    #[error("the transforms own {walked} action points, the table defines {defined}")]
    OwnerCount {
        /// Points the transform walk handed out.
        walked: usize,
        /// Definitions in the table.
        defined: usize,
    },
    /// The transforms flagged as carrying a light (bit 26) are not as many as
    /// the model's light records. Never seen on retail.
    #[error("{flagged} transforms carry a light, the model defines {defined}")]
    LightCount {
        /// Transforms with bit 26 set.
        flagged: usize,
        /// Light records.
        defined: usize,
    },
    /// The pose has no matrix for an owner: it was composed from another
    /// skeleton.
    #[error("transform {owner} owns a point but the pose has {matrices} matrices")]
    NoMatrix {
        /// The owning transform's index.
        owner: usize,
        /// Matrices in the pose.
        matrices: usize,
    },
}

/// The owning transform of each of `defined` points, from the transforms'
/// flags words in order.
///
/// # Errors
///
/// [`ActionPointError::OwnerCount`] when the walk does not hand out exactly
/// `defined` points.
pub fn owners_from_flags(
    flags: impl IntoIterator<Item = u32>,
    defined: usize,
) -> Result<Vec<usize>, ActionPointError> {
    let mut owners = Vec::with_capacity(defined);
    let mut walked = 0usize;
    for (transform, flags) in flags.into_iter().enumerate() {
        let owned = (flags & TRANSFORM_ACTION_POINT_MASK) >> TRANSFORM_ACTION_POINT_SHIFT;
        let owned = usize::try_from(owned).unwrap_or(usize::MAX);
        walked = walked.saturating_add(owned);
        // Counted past `defined` so the error carries the full total, but
        // never pushed past it: the allocation stays bounded by the table.
        if walked <= defined {
            owners.extend(std::iter::repeat_n(transform, owned));
        }
    }
    if walked == defined {
        Ok(owners)
    } else {
        Err(ActionPointError::OwnerCount { walked, defined })
    }
}

/// The model's action coordinates `(model, id)`: every point answering to `id`,
/// in table order, placed by `pose` (which must be `skeleton`'s).
///
/// Empty when no point carries `id`, which is normal. The model's own world
/// transform is the caller's to apply on the left.
///
/// # Errors
///
/// [`ActionPointError`] when the owner walk fails or `pose` is not this
/// skeleton's.
pub fn action_coords(
    skeleton: &Skeleton<'_>,
    pose: &Pose,
    id: u32,
) -> Result<Vec<ActionCoords>, ActionPointError> {
    let transforms = skeleton.transforms();
    let pivots: Vec<[f32; 3]> = transforms.iter().map(Transform::rest).collect();
    let flags = transforms.iter().map(Transform::flags);
    place_points(
        skeleton.action_points(),
        flags,
        &pivots,
        pose.world_matrices(),
        id,
    )
}

/// [`action_coords`] over plain slices: `pivots` and `flags` per transform,
/// `world` per transform. Every index is `get`-checked.
fn place_points(
    points: &[ActionPoint],
    flags: impl IntoIterator<Item = u32>,
    pivots: &[[f32; 3]],
    world: &[PoseMatrix],
    id: u32,
) -> Result<Vec<ActionCoords>, ActionPointError> {
    let owners = owners_from_flags(flags, points.len())?;
    let mut out = Vec::new();
    for (index, (point, &owner)) in points.iter().zip(&owners).enumerate() {
        if point.id != id {
            continue;
        }
        let (Some(matrix), Some(pivot)) = (world.get(owner), pivots.get(owner)) else {
            return Err(ActionPointError::NoMatrix {
                owner,
                matrices: world.len(),
            });
        };
        let (position, direction) = place(*matrix, *pivot, point.position);
        out.push(ActionCoords {
            index,
            owner,
            position,
            direction,
        });
    }
    Ok(out)
}

/// The transform carrying each of `defined` model light records: the
/// transforms with [`TRANSFORM_FLAG_LIGHT`] set, in order.
///
/// On a transform with bit 26, the next light's position is the record's
/// `+0x10` before the transform's `T(−pivot)`, multiplied by the full matrix,
/// translation included.
///
/// # Errors
///
/// [`ActionPointError::LightCount`] when the flagged transforms and the
/// records disagree.
pub fn light_owners(
    flags: impl IntoIterator<Item = u32>,
    defined: usize,
) -> Result<Vec<usize>, ActionPointError> {
    let mut owners = Vec::with_capacity(defined);
    let mut flagged = 0usize;
    for (transform, flags) in flags.into_iter().enumerate() {
        if flags & TRANSFORM_FLAG_LIGHT != 0 {
            flagged = flagged.saturating_add(1);
            if owners.len() < defined {
                owners.push(transform);
            }
        }
    }
    if flagged == defined {
        Ok(owners)
    } else {
        Err(ActionPointError::LightCount { flagged, defined })
    }
}

/// Model light positions placed by `pose`: record `i`'s `+0x10` vector
/// through its owning transform, `W[owner] · (pivot + vector)`.
///
/// The same product as an action point's. Only meaningful for omni records; a
/// directional record's vector is a direction and goes through the rotation
/// alone, which this does not do.
///
/// # Errors
///
/// [`ActionPointError`] when the owner walk fails or `pose` is not this
/// skeleton's.
pub fn place_light_positions(
    skeleton: &Skeleton<'_>,
    pose: &Pose,
    vectors: &[[f32; 3]],
) -> Result<Vec<[f32; 3]>, ActionPointError> {
    let transforms = skeleton.transforms();
    let owners = light_owners(transforms.iter().map(Transform::flags), vectors.len())?;
    let world = pose.world_matrices();
    let mut out = Vec::with_capacity(vectors.len());
    for (vector, owner) in vectors.iter().zip(owners) {
        let (Some(matrix), Some(transform)) = (world.get(owner), transforms.get(owner)) else {
            return Err(ActionPointError::NoMatrix {
                owner,
                matrices: world.len(),
            });
        };
        out.push(place(*matrix, transform.rest(), *vector).0);
    }
    Ok(out)
}

/// `W · (pivot + local)` and `W · (0, 1, 0)`.
fn place(world: PoseMatrix, pivot: [f32; 3], local: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let at = [
        pivot[0] + local[0],
        pivot[1] + local[1],
        pivot[2] + local[2],
    ];
    (
        world.transform_point(at),
        world.transform_direction(LOCAL_FORWARD),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        ActionPoint, ActionPointError, PoseMatrix, TRANSFORM_ACTION_POINT_MASK,
        TRANSFORM_FLAG_LIGHT, light_owners, owners_from_flags, place, place_points,
    };

    /// Bits 8..12 hand out points in transform order; other bits are ignored.
    #[test]
    fn owners_are_the_prefix_sum_of_the_count_field() {
        // The flags words 301007 and 386797 carry: an ancestor-only
        // transform owning one point (0x1000_0101), a light transform owning
        // none, then one owning two.
        let flags = [0x0000_0001, 0x1000_0101, 0x0400_0000, 0x0400_0201];
        assert_eq!(owners_from_flags(flags, 3), Ok(vec![1, 3, 3]));
    }

    /// Too few and too many are both refused, never truncated or padded.
    #[test]
    fn a_walk_that_disagrees_with_the_table_is_refused() {
        assert_eq!(
            owners_from_flags([0x0000_0100], 2),
            Err(ActionPointError::OwnerCount {
                walked: 1,
                defined: 2
            })
        );
        assert!(owners_from_flags([0x0000_0300], 2).is_err());
        assert_eq!(owners_from_flags([0x0000_0000], 0), Ok(vec![]));
    }

    /// The pivot goes inside the product: a pose matrix already carries
    /// `T(−pivot)`, so a point at the pivot with no local offset lands on the
    /// bone's animated origin, not at `−pivot`.
    #[test]
    fn the_pivot_is_added_before_the_matrix() {
        let pivot = [5.0, -3.0, -17_499.6];
        let world = PoseMatrix::from_rotation_translation([0.0, 0.0, 0.0, 1.0], [10.0, 0.0, 0.0])
            .translate([-pivot[0], -pivot[1], -pivot[2]]);
        let (at, dir) = place(world, pivot, [1.0, 2.0, 0.0]);
        assert!(close(at, [11.0, 2.0, 0.0]), "{at:?}");
        assert!(close(dir, [0.0, 1.0, 0.0]), "{dir:?}");
    }

    /// 301007's shape: four bit-26 transforms own the four lights in order;
    /// a disagreeing count is refused either way round.
    #[test]
    fn lights_belong_to_the_bit_26_transforms_in_order() {
        let light = TRANSFORM_FLAG_LIGHT;
        let flags = [0, light | 0x1000_0101, 0x0000_0100, light, 0, light, light];
        assert_eq!(light_owners(flags, 4), Ok(vec![1, 3, 5, 6]));
        assert_eq!(
            light_owners(flags, 3),
            Err(ActionPointError::LightCount {
                flagged: 4,
                defined: 3
            })
        );
        assert!(light_owners([light; 64], 65).is_err());
        assert_eq!(light_owners([0u32; 3], 0), Ok(vec![]));
    }

    fn point(id: u32) -> ActionPoint {
        ActionPoint {
            id,
            position: [1.0, 2.0, 3.0],
            trailing: [0; 8],
        }
    }

    /// Every transform claiming the maximum 31 points against a two-entry
    /// table: refused, and the owner list never grows past the table.
    #[test]
    fn flags_claiming_more_points_than_the_table_are_refused() {
        let flags = [TRANSFORM_ACTION_POINT_MASK; 64];
        assert_eq!(
            owners_from_flags(flags, 2),
            Err(ActionPointError::OwnerCount {
                walked: 31 * 64,
                defined: 2
            })
        );
    }

    /// A pose (or pivot list) from a smaller skeleton: an owner past its end
    /// is an error, not an out-of-bounds read.
    #[test]
    fn an_owner_the_pose_does_not_cover_is_refused() {
        let points = [point(0x8ebf)];
        let flags = [0, 0, 0x0000_0100];
        let pivots = [[0.0; 3]; 3];
        assert_eq!(
            place_points(&points, flags, &pivots, &[PoseMatrix::IDENTITY; 2], 0x8ebf),
            Err(ActionPointError::NoMatrix {
                owner: 2,
                matrices: 2
            })
        );
        assert!(
            place_points(
                &points,
                flags,
                &pivots[..2],
                &[PoseMatrix::IDENTITY; 3],
                0x8ebf
            )
            .is_err()
        );
    }

    /// The minimum input places nothing; an absent id is an empty list, and a
    /// present one is placed at `pivot + local` under the identity.
    #[test]
    fn an_empty_table_and_an_absent_id_place_nothing() {
        assert_eq!(place_points(&[], [0u32; 0], &[], &[], 0x8ebf), Ok(vec![]));
        let points = [point(0x1234), point(0x8ebf)];
        let flags = [0x0000_0200];
        let pivots = [[10.0, 0.0, 0.0]];
        let world = [PoseMatrix::IDENTITY];
        assert_eq!(place_points(&points, flags, &pivots, &world, 7), Ok(vec![]));
        let found = place_points(&points, flags, &pivots, &world, 0x8ebf).expect("placed");
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].index, found[0].owner), (1, 0));
        assert!(close(found[0].position, [11.0, 2.0, 3.0]));
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }
}

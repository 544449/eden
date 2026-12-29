//! Where the pregame character stands.
//!
//! The character, and the orbit camera's anchor, stand at a position with a
//! forward direction that each chapter takes once from an action point on one
//! of its own scene models:
//!
//! | Chapter | model | point |
//! |---|---|---|
//! | 2 | 386797 | `0x8ebf`, first match |
//! | 3 | 164364 | `0x8ebf`, first match |
//! | 4 | 301007 | `0x8ebf`, first match |
//!
//! Each takes the model's first `0x8ebf` position as is, and its first direction with
//! `z` zeroed and normalised.
//!
//! **Chapter 1 is posed.** Its model 386738 plays sequence `0x3001b0a7` with
//! flags 6 (one-shot, no cross-fade) for 100 s, and the character takes the
//! **fourth** `0x5f84d798` match, `z` zeroed and normalised. A one-shot
//! advanced 100 s clamps at the sequence's end, so the pose is the one at `end`
//! ([`eden_assets::model::SequencePlayback::advance`]).
//!
//! Chapters 2–4's action points are evaluated at the **rest pose**. In a retail
//! archive all three owning transforms answer the same point at every tick
//! sampled (`t = 0 .. 10 s`), so the time of evaluation does not matter for
//! Chapters 2–4. The results are in
//! `the_four_chapters_stand_where_the_archive_says`.

use eden_assets::map::MapChunks;
use eden_assets::material::{LightKind, ModelLight};
use eden_assets::model::{
    Pose, SEQUENCE_FLAG_NO_CROSSFADE, SEQUENCE_FLAG_ONE_SHOT, SKELETON_CHUNK_ID, SequencePlayback,
    Skeleton, action_coords, place_light_positions,
};
use eden_assets::pregame::Chapter;
use eden_store::AssetSource;

use crate::geometry::{RuntimeForm, fetch_runtime_form};

/// The action point Chapters 2–4 stand the character on.
pub const CHARACTER_POINT: u32 = 0x8ebf;

/// Where the pregame character stands and which way it faces, in the
/// environment's model space (which is world space: the scene models are
/// created at the origin).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CharacterPlacement {
    /// The point, `−Z` up.
    pub position: [f32; 3],
    /// Unit, horizontal (`z == 0`): the character's `+Y`.
    pub forward: [f32; 3],
}

/// The point Chapter 1 stands the character on.
pub const CH1_CHARACTER_POINT: u32 = 0x5f84_d798;

/// The sequence Chapter 1 poses its stand-point model with.
pub const CH1_STAND_SEQUENCE: u32 = 0x3001_b0a7;

/// How one chapter finds its stand point (module docs).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct PlacementRule {
    /// The scene model carrying the point.
    file_id: u32,
    /// The action point.
    point: u32,
    /// The sequence played to its end first; `None` for the rest pose.
    sequence: Option<u32>,
    /// Which match is taken, 0-based.
    nth: usize,
}

fn placement_rule(chapter_pref: u32) -> PlacementRule {
    let rest = |file_id| PlacementRule {
        file_id,
        point: CHARACTER_POINT,
        sequence: None,
        nth: 0,
    };
    match Chapter::from_pref_value(chapter_pref) {
        Chapter::Prophecies => PlacementRule {
            file_id: 386_738,
            point: CH1_CHARACTER_POINT,
            sequence: Some(CH1_STAND_SEQUENCE),
            nth: 3,
        },
        Chapter::Factions => rest(386_797),
        Chapter::Nightfall => rest(164_364),
        Chapter::EyeOfTheNorth => rest(301_007),
    }
}

/// The scene model carrying `chapter_pref`'s stand point.
#[must_use]
pub fn placement_model(chapter_pref: u32) -> Option<u32> {
    Some(placement_rule(chapter_pref).file_id)
}

/// The character placement for `chapter_pref`, evaluated out of `source`.
///
/// `None`, with a logged reason, when the model will not fetch, parse or place.
/// Total otherwise.
#[must_use]
pub fn character_placement(
    source: &dyn AssetSource,
    chapter_pref: u32,
) -> Option<CharacterPlacement> {
    let rule = placement_rule(chapter_pref);
    let file_id = rule.file_id;
    let bytes = match fetch_runtime_form(source, file_id) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(
                file_id,
                %error,
                "no stand point: the scene model will not fetch or expand"
            );
            return None;
        }
    };
    let placed = with_pose(&bytes, rule.sequence, |skeleton, pose| {
        action_coords(skeleton, pose, rule.point).map_err(|error| error.to_string())
    });
    let first = match placed {
        Ok(points) => points.into_iter().nth(rule.nth),
        Err(error) => {
            tracing::warn!(file_id, %error, "no stand point: the skeleton will not place");
            return None;
        }
    };
    let Some(point) = first else {
        tracing::warn!(
            file_id,
            point = rule.point,
            match_index = rule.nth,
            "no stand point: no such point"
        );
        return None;
    };
    Some(CharacterPlacement {
        position: point.position,
        forward: horizontal_unit(point.direction),
    })
}

/// The model's omni light positions placed through their owning transforms
/// at the rest pose ([`eden_assets::model::place_light_positions`]), one per
/// record of `lights`, or `None` when the model has no runtime skeleton or
/// will not place (the caller keeps the file's vectors).
///
/// Directional records keep their vector: it is a direction, and no retail
/// model declares one.
pub(crate) fn placed_light_vectors(
    bytes: &RuntimeForm,
    lights: &[ModelLight],
) -> Option<Vec<[f32; 3]>> {
    let vectors: Vec<[f32; 3]> = lights.iter().map(|light| light.vector).collect();
    let placed = with_rest_pose(bytes, |skeleton, pose| {
        place_light_positions(skeleton, pose, &vectors).map_err(|error| error.to_string())
    });
    match placed {
        Ok(positions) => Some(
            lights
                .iter()
                .zip(positions)
                .map(|(light, at)| match light.kind {
                    LightKind::Omni => at,
                    LightKind::Directional => light.vector,
                })
                .collect(),
        ),
        Err(error) => {
            tracing::warn!(%error, "model lights left at their file positions");
            None
        }
    }
}

/// Runs `f` on the rest pose of the runtime skeleton in `bytes`.
///
/// **`bytes` is the runtime form** (`geometry::fetch_runtime_form`, the one
/// expansion point), and the type says so: a reader that takes plain bytes
/// can be handed the download form.
fn with_rest_pose<T>(
    bytes: &RuntimeForm,
    f: impl FnOnce(&Skeleton<'_>, &Pose) -> Result<T, String>,
) -> Result<T, String> {
    with_pose(bytes, None, f)
}

/// [`with_rest_pose`], or with `sequence` played one-shot to its end
/// (flags 6, 100 s) when it is `Some`.
fn with_pose<T>(
    bytes: &RuntimeForm,
    sequence: Option<u32>,
    f: impl FnOnce(&Skeleton<'_>, &Pose) -> Result<T, String>,
) -> Result<T, String> {
    let bytes: &[u8] = bytes;
    let chunks =
        MapChunks::parse(bytes).map_err(|_| "the model is not an FFNA container".to_owned())?;
    let chunk = chunks
        .iter()
        .find(|chunk| raw_chunk_id(chunk.id) == SKELETON_CHUNK_ID)
        .ok_or_else(|| "the model has no skeleton".to_owned())?;
    let skeleton = Skeleton::parse(chunk.bytes).map_err(|error| error.to_string())?;
    let pose = match sequence {
        None => Pose::rest(&skeleton),
        Some(id) => {
            let flags = SEQUENCE_FLAG_ONE_SHOT | SEQUENCE_FLAG_NO_CROSSFADE;
            let index = crate::agent_model::deformer::sequence_by_id(&skeleton, id)
                .ok_or_else(|| format!("no sequence {id:#x}"))?;
            let mut play = skeleton
                .sequence(index)
                .and_then(|s| SequencePlayback::start(s, flags))
                .ok_or_else(|| format!("sequence {id:#x} will not play"))?;
            play.advance(ANIMATE_TICKS, flags);
            Pose::at_tick(&skeleton, play.tick())
        }
    }
    .map_err(|error| error.to_string())?;
    f(&skeleton, &pose)
}

/// 100 s in animation ticks.
const ANIMATE_TICKS: i32 = 10_000_000;

/// `z` zeroed, then normalised. A vertical direction has no horizontal part;
/// Assumed: `+Y`, the local axis the direction came from, stands in.
fn horizontal_unit(d: [f32; 3]) -> [f32; 3] {
    let len = d[0].hypot(d[1]);
    if len > f32::EPSILON {
        [d[0] / len, d[1] / len, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// `geometry.rs`'s helper of the same name: the raw 32-bit chunk id.
fn raw_chunk_id(id: eden_assets::map::ChunkId) -> u32 {
    id.base.id() | (u32::from(id.variant) << 24) | (u32::from(id.stage) << 28)
}

#[cfg(test)]
mod tests {
    use super::{CharacterPlacement, character_placement, horizontal_unit, placement_model};
    use crate::scene::CHAPTER_PREFS;

    /// Every chapter names its stand-point model; Chapter 1's is the
    /// stand-points model, not its backdrop.
    #[test]
    fn every_chapter_names_its_model() {
        let models: Vec<Option<u32>> = CHAPTER_PREFS.iter().map(|&p| placement_model(p)).collect();
        assert_eq!(
            models,
            vec![Some(386_738), Some(386_797), Some(164_364), Some(301_007)]
        );
    }

    #[test]
    fn the_forward_is_flattened_and_unit() {
        assert!(close(
            horizontal_unit([3.0, 4.0, 9.0]),
            [0.6, 0.8, 0.0],
            1e-6
        ));
        assert!(close(
            horizontal_unit([0.0, 0.0, -1.0]),
            [0.0, 1.0, 0.0],
            0.0
        ));
    }

    fn close(a: [f32; 3], b: [f32; 3], tolerance: f32) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
    }

    /// The four chapters' stand points out of the retail archive. Skipped
    /// (and says so) without `EDEN_GAME_DAT`.
    ///
    /// Chapter 4's is the one that matters: its environment sits ~17,500
    /// units above the origin (`−Z` up), so a character left at the origin
    /// stands in empty space.
    #[test]
    fn the_four_chapters_stand_where_the_archive_says() {
        let Some(path) = crate::retail_dat::game_dat() else {
            return;
        };
        let chain = match eden_store::bootstrap_legacy_archive(std::path::Path::new(&path)) {
            Ok(chain) => chain,
            Err(error) => {
                crate::retail_dat::skip(&format!("the archive will not open: {error}"));
                return;
            }
        };
        let source = chain.source();
        let expect: [(u32, [f32; 3]); 3] = [
            (CHAPTER_PREFS[1], [-1.469, -2.086, -301.387]),
            (CHAPTER_PREFS[2], [0.0, -0.005, -52.006]),
            (CHAPTER_PREFS[3], [0.0, -0.004, -17_499.602]),
        ];
        for (pref, at) in expect {
            let CharacterPlacement { position, forward } =
                character_placement(source.as_ref(), pref).expect("placed");
            assert!(
                close(position, at, 0.01),
                "chapter pref {pref}: {position:?}"
            );
            assert!(
                close(forward, [0.0, 1.0, 0.0], 1e-6),
                "chapter pref {pref}: {forward:?}"
            );
        }
        // Chapter 1: the fourth `0x5f84d798` of 386738 at the end of
        // `0x3001b0a7`.
        let CharacterPlacement { position, forward } =
            character_placement(source.as_ref(), CHAPTER_PREFS[0]).expect("chapter 1 placed");
        assert!(close(position, [6.021, 53.579, -0.5], 0.01), "{position:?}");
        assert!(close(forward, [0.0, 1.0, 0.0], 1e-4), "{forward:?}");
    }
}

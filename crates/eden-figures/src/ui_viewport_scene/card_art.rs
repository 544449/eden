//! A roster card's background picture, camera and light.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use eden_client::CharacterCard;
use eden_client::ui_art::UiImage;
use eden_client::ui_missions::MissionNames;
use eden_render::ScenePose;
use eden_render::light::LightRig;

use super::camera::card_rig;

/// The silhouette face a character card shows until its thumbnail is first
/// rendered.
pub const CARD_PLACEHOLDER_FACE: u32 = 164_398;

/// A card's colour when its background art is not available (no archive art
/// was handed over). Eden's; the client always has the art.
pub(super) const CARD_FALLBACK_COLOUR: [f32; 4] = [0.16, 0.18, 0.22, 1.0];

/// The character card's construction: the card art when the
/// character summary does not import or its map is past the table.
pub const CARD_BACKGROUND_DEFAULT: u32 = 164_404;

/// The character card's constructor: the card art for a map's region below 27:
/// `fileId 164400`, or the region table for regions 1–24.
const CARD_BACKGROUND_REGION_ANY: u32 = 164_400;

const CARD_BACKGROUND_BY_REGION: [u32; 24] = [
    164_406, 164_414, 164_418, 164_410, 164_402, 164_422, 164_404, 164_420, 164_408, 164_416,
    164_412, 256_676, 256_674, 256_670, 256_672, 256_678, 283_980, 283_986, 283_982, 283_984,
    293_931, 256_674, 283_984, 164_412,
];

/// The card art of the character card for a character whose last
/// map lies in `region` (`None`: the summary did not import, or the map is
/// past `0x373`, the table's 883 rows: past the table).
pub fn card_background_file(region: Option<u32>) -> u32 {
    match region {
        None | Some(27..) => CARD_BACKGROUND_DEFAULT,
        Some(r) => r
            .checked_sub(1)
            .and_then(|i| CARD_BACKGROUND_BY_REGION.get(usize::try_from(i).ok()?))
            .copied()
            .unwrap_or(CARD_BACKGROUND_REGION_ANY),
    }
}

/// Every card art file the client can pick ([`card_background_file`]).
pub(super) fn card_background_files() -> BTreeSet<u32> {
    CARD_BACKGROUND_BY_REGION
        .into_iter()
        .chain([CARD_BACKGROUND_DEFAULT, CARD_BACKGROUND_REGION_ANY])
        .collect()
}

/// The card art by file and the region table that picks one per card
/// (by the region of the character's last outpost).
#[derive(Clone, Debug, Default)]
pub(super) struct CardArt {
    pub(super) images: BTreeMap<u32, Arc<UiImage>>,
    pub(super) missions: MissionNames,
}

/// The outpost the character card's constructor reads off `card`'s summary, `None`
/// when the summary did not import (the no-summary art). Eden keeps such a
/// record as `CharacterSummary::blank` (session.rs), the one summary with
/// campaign 0 and appearance word 0: every record the client imports leaves
/// campaign 1 (the 1- and 8-byte forms) or a non-zero appearance word. Assumed:
/// a version-8 record with both 0 also reads as not imported.
pub(super) fn card_outpost(card: &CharacterCard) -> Option<u16> {
    (card.campaign != 0 || card.appearance_word != 0).then_some(card.last_outpost)
}

/// The target when the model has no point `0x9a20`.
const CARD_POINT_FALLBACK: [f32; 3] = [0.0, 0.0, -60.0];

/// The eye is the point plus this (on `+Y`, the side
/// the character faces, and 27.7 **below** it: −Z is up).
const CARD_EYE_OFFSET: [f32; 3] = [0.0, 77.077_08, 27.727_728];

/// The frustum's half angle, square.
pub(super) const CARD_HALF_FOV: f32 = 0.105_275;

/// The model point the card looks at.
pub const CARD_POINT: u32 = 0x9a20;

/// The character card's camera on the model's point [`CARD_POINT`]
/// (the character model's action point, `CharacterGeometry::action_point`), or on
/// [`CARD_POINT_FALLBACK`] when it has none: eye, target and the vertical fov.
pub fn card_camera(point: Option<[f32; 3]>) -> (ScenePose, f32) {
    let target = point.unwrap_or(CARD_POINT_FALLBACK);
    let eye = [
        target[0] + CARD_EYE_OFFSET[0],
        target[1] + CARD_EYE_OFFSET[1],
        target[2] + CARD_EYE_OFFSET[2],
    ];
    (ScenePose { eye, target }, 2.0 * CARD_HALF_FOV)
}

/// `image`'s texels when it is exactly `size`: every card art decoded is
/// 128², the target's size, so the client's full-target quad is 1:1. Any
/// other size is not resampled here: the card takes the flat colour.
pub fn fit_texels(image: &UiImage, size: [u32; 2]) -> Option<&[u8]> {
    ([image.width, image.height] == size).then_some(&image.rgba[..])
}

/// The light and mod2x latch a card's character takes: the card
/// sets no light, and the card's model is one of the scene's slot models,
/// which the scene's frame prepare lights with the stage
/// character: the chapter's character zone (its own on Chapters 3 and 4,
/// the doll zone on 1 and 2; `pregame_scene::scene_rig`). Without a chapter
/// (a UI demo), the doll zone's lights as a plain rig ([`card_rig`]).
pub(super) fn card_light(chapter: Option<u32>) -> (LightRig, bool) {
    chapter.map_or((card_rig(), false), |chapter| {
        (
            crate::pregame_scene::scene_rig(chapter, None, &[]),
            eden_client::pregame_scene(chapter).mod2x(),
        )
    })
}

impl CardArt {
    /// The art file for a character last in `outpost` (`None`: no
    /// character or no summary, the no-summary art).
    pub(super) fn file(&self, outpost: Option<u16>) -> u32 {
        card_background_file(outpost.and_then(|m| self.missions.region(m)))
    }

    /// The art for a character last in `outpost`, when it was loaded.
    pub(super) fn image(&self, outpost: Option<u16>) -> Option<&UiImage> {
        self.images.get(&self.file(outpost)).map(|i| &**i)
    }
}

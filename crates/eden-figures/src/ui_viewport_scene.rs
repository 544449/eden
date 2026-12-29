//! What the UI demo's 3D viewport shows, and the paper-doll camera that
//! drives it.
//!
//! The subject is the **pregame default character** (the developer appearance
//! word, no worn items), decoded out of `EDEN_GAME_DAT` exactly as the pregame
//! window decodes it and loaded through the pregame window's own texture join.
//! Without an archive it is the synthetic placeholder prism, which is visibly
//! not a character.
//!
//! # The camera is the game view's doll's
//!
//! - The doll's mouse move: yaw `+= dx × −0.002`, zoom `= clamp(zoom + dy ×
//!   0.001 × 2, 0, 1)`.
//! - The doll's wheel: zoom `= clamp(zoom + wheel
//!   × 0.001 × 2, 0, 1)`.
//! - The doll's render: eye = target +
//!   `lerp((cos yaw, sin yaw) × 110 × 0.99254614, (cos yaw, sin yaw) × 110, zoom)`
//!   horizontally, `lerp(−13.405627, zoomed eye height, zoom)` vertically (the
//!   game's up is `−Z`); a look-at `(eye, target, up = (0, 0, −1))`; the far plane
//!   at 250. At zoom 0 the eye sits 110 units from the target, 7° above it.
//! - Target and fov: target `= (zoom × p.x, zoom × p.y, lerp(−34, p.z, zoom))`,
//!   fov `= lerp(0.90757126 (52°), f, zoom)`, where `p` and `f` come from the
//!   doll's zoom step: `f = max(10°, 2·atan2(r, 110))` over a model bound or
//!   action point.
//! - Lights (colour bytes, B, G, R — `bgr`): key `(134, 164, 209) × 0.5205`
//!   with ambient `(112, 98, 98) × 1.0`, fill `(255, 205, 125) × 0.484848`,
//!   ambient 0 — RGB a warm key, a cool fill; both `× 0.5` under the model's
//!   global mod2x lighting. Both directions turn with the yaw (the fill is
//!   `(−cos yaw, −sin yaw, 0)`, the key is built below).
//!
//! The posse dolls use zoom preset 3 ([`portrait_camera`], with its preset
//! table).
//!
//! **Pending** (each named where it is used): the interactive doll's input
//! preset, so its zoomed-in point and radius are Eden's (the top of the
//! bounds); the critically damped springs that ease yaw, zoom, fov and target
//! (applied immediately here); the wheel's unit (the
//! delta is taken as the composition root passes it); the mod2x halving (not
//! applied); the far plane (the scene derives its own from the bounds, not
//! 250).
//!
//! # The character-select cards
//!
//! [`CardThumbnails`] renders each roster card the ring shows into the
//! 128 × 128 target `eden-ui` reserved for it (`GameFrame::scene_textures`,
//! `card_scene`), as the client renders its character cards.
//!
//! - The card camera: target = model point `0x9a20` (the model's action
//!   point), or `(0, 0, −60)` when the model has none; eye = target
//!   `+ (0, 77.07708, 27.727728)`; up `(0, 0, −1)`; a square frustum of half
//!   angle `0.105275` to a far plane of 1000. The card sets no light.
//!   [`card_camera`].
//! - The card art follows the character's last map's region and is drawn first,
//!   covering the whole card. [`card_background_file`]. The art is 128², the
//!   target's size.
//!
//! Point `0x9a20` is read off the animated model each render
//! (`PregameIdle::point`; the rest pose's until the idle loads). A card's
//! art follows its character's last outpost's region
//! (`MissionNames::region`; `CardArt`). The card sets no light of its own: the
//! slot model's shared character zone (`card_light`).
//!
//! # When a card loads
//!
//! The client builds a character model for **every** roster card when the screen opens,
//! and its textures fill in afterwards. It re-renders every drawn card each frame.
//! Eden: a few threads
//! ([`workers`]) decode and build every roster card, the standing card and the ring's
//! first, when the ring first asks for one or a card is to stand. A card shows the client's
//! placeholder face (`164398`) until its target arrives. A finished card is rendered once
//! and kept, texels and scene, for the life of the roster, so a revisit costs nothing.
//! Divergence: a render target per roster card, kept. Each frame every card's
//! idle moves on and every shown card is re-rendered with its camera on the animated point
//! ([`CardThumbnails::animate`]), lit by the chapter's character zone as the stage
//! character (`card_light`).

mod camera;
mod card_art;
mod cards;
mod decode;
mod doll;
mod portrait;

pub mod doll_motion;
mod doll_room;
pub mod doll_worker;
pub mod reward_model;
pub mod workers;

#[cfg(test)]
use crate::doll_draw::doll_palettes;
#[cfg(test)]
use crate::doll_draw::{CLOTH_SETTLE_STEPS, CLOTH_STEP};
use eden_client::PieceDye;
use eden_ui::game::ViewportId;

pub use camera::{DollCamera, RestView, card_rig};
pub use card_art::{
    CARD_BACKGROUND_DEFAULT, CARD_PLACEHOLDER_FACE, CARD_POINT, card_background_file, card_camera,
    fit_texels,
};
use cards::CardIdle;
pub use cards::{CardThumbnails, Loading, Preloaded};
pub use decode::{decode_card, decode_character, decode_player, decode_subject, load_character};
pub use doll::{BuiltDoll, Doll, build_model_doll, doll_fov_y};
pub use portrait::{
    BuiltPortrait, HAIR_INPUT_PRESET, Posed, RestReading, ZoomPreset, build_animated_portrait,
    build_portrait, key_scale, portrait_camera, portrait_fov_y, posed_portrait_camera,
    rescales_only, rest_reading, zoom_preset,
};

/// One roster card's draw key: the character, its outpost, its pieces and
/// their dyes.
type RosterCard = (u32, Option<u16>, Vec<u16>, Vec<PieceDye>);

/// The demo's one 3D viewport: the doll.
pub const DOLL: ViewportId = ViewportId(1);

/// The game's world up, as the pregame window uses it.
const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];

/// The doll's wheel zoom counts in `WM_MOUSEWHEEL` units (120 a notch); Eden's
/// wheel arrives in notches.
const WHEEL_UNITS_PER_NOTCH: f32 = eden_ui::game::widgets::scroll_bar::WHEEL_DETENT;

impl Default for DollCamera {
    /// Eden's choice: the eye on `+Y`, the pregame window's view axis, so the
    /// character faces it; zoomed out. **Pending**: the doll's initial yaw.
    fn default() -> Self {
        Self {
            yaw: std::f32::consts::FRAC_PI_2,
            zoom: 0.0,
            rest: None,
            near: None,
        }
    }
}

impl std::fmt::Debug for CardIdle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CardIdle")
            .field("parts", &self.ids.len())
            .field("elapsed", &self.elapsed)
            .finish_non_exhaustive()
    }
}

/// A subject's `(min, max)` in game world space (`Scene::subject_bounds`).
type Bounds = ([f32; 3], [f32; 3]);

/// The guild emblemer's doll subject: the controlled player's appearance and
/// equipped items, with the design on its cape, the cape shown and both costume
/// slots hidden (`dress::tabard_override_hidden`).
///
/// `subject` is the controlled player's appearance and drawn slots
/// (`SessionWorld::armory_view`); without it, `controlled` (its world key)
/// wears the design as it is. **Pending**: the player's helm bit (not tracked:
/// 0, the helm shows).
pub fn tabard_doll_key(
    subject: Option<&eden_base::armory_view::ArmoryView>,
    controlled: Option<eden_client::agent_model::ModelKey>,
    design: eden_client::tabard::GuildTabard,
) -> Option<eden_client::agent_model::ModelKey> {
    use eden_client::agent_model::dress::{doll_pieces, tabard_override_hidden};
    use eden_client::agent_model::{AgentKind, ModelKey};
    let kind = match subject {
        Some(s) => AgentKind::Player {
            appearance: s.appearance,
            worn: doll_pieces(
                &s.slots,
                tabard_override_hidden(0),
                s.profession,
                eden_base::armory_view::costume_sets(),
            ),
        },
        None => controlled?.kind,
    };
    Some(ModelKey {
        kind,
        cape: Some(design),
    })
}

/// The hair stylist's `Preview` doll: the controlled player (`subject`'s
/// drawn slots) with the previewed appearance `word`, the head piece left
/// out while `helm` is off; without a subject, the word with nothing worn.
pub fn hair_doll_key(
    subject: Option<&eden_base::armory_view::ArmoryView>,
    word: u32,
    helm: bool,
) -> eden_client::agent_model::ModelKey {
    use eden_client::agent_model::dress::{doll_pieces, doll_vis};
    use eden_client::agent_model::{AgentKind, ModelKey};
    let hidden = if helm { 0 } else { doll_vis::HELM };
    let pieces = subject.map_or_else(Vec::new, |s| {
        doll_pieces(
            &s.slots,
            hidden,
            s.profession,
            eden_base::armory_view::costume_sets(),
        )
    });
    ModelKey {
        kind: AgentKind::Player {
            appearance: word,
            worn: pieces,
        },
        cape: None,
    }
}

/// A doll of appearance `word` wearing `pieces` in order (the mercenary
/// roster's registered slot: its hero row's pieces).
pub fn worn_doll_key(
    word: u32,
    pieces: &[eden_client::WornPiece],
) -> eden_client::agent_model::ModelKey {
    use eden_client::agent_model::{AgentKind, ModelKey};
    ModelKey {
        kind: AgentKind::Player {
            appearance: word,
            worn: pieces.to_vec(),
        },
        cape: None,
    }
}

/// The Dye dialog's `Preview` doll: the controlled player (`subject`'s
/// drawn slots) wearing `piece` (the dyed item as it would look) in its
/// slot; a piece with no slot leaves the player as dressed.
pub fn dye_doll_key(
    subject: &eden_base::armory_view::ArmoryView,
    piece: Option<eden_client::inventory::ItemData>,
) -> eden_client::agent_model::ModelKey {
    use eden_client::agent_model::dress::doll_pieces;
    use eden_client::agent_model::{AgentKind, ModelKey};
    let mut slots = subject.slots;
    let kind = piece.and_then(|p| eden_client::armory::PieceKind::from_item_type(p.item_type));
    if let Some(held) = kind.and_then(|k| slots.get_mut(k.slot().index())) {
        *held = piece;
    }
    ModelKey {
        kind: AgentKind::Player {
            appearance: subject.appearance,
            worn: doll_pieces(
                &slots,
                0,
                subject.profession,
                eden_base::armory_view::costume_sets(),
            ),
        },
        cape: None,
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)] // clamped values are exact
mod tests;

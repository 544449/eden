//! The character-select idle: what the client's character model plays on every pregame
//! character.
//!
//! - the idle sequence id is `0x8985fc38` ([`PREGAME_IDLE_SEQUENCE`]);
//! - the scene update sets every card but the selected one to that id and
//!   randomizes its animation offset (the same id for all);
//! - the appearance set picks the id's variant `first + Rand % count` and
//!   installs it with flags 0 or 2 ([`PregameIdle::new`]: the variant
//!   `seed % count`, the client's random number);
//! - the animate `(dt)` advances the model, looping; once after the offset
//!   randomize, `dt = length · (Rand % 50) · 0.01` instead
//!   ([`PregameIdle::advance`], [`PregameIdle::offset`]).
//!
//! Flags `2` is `SEQUENCE_FLAG_NO_CROSSFADE`: the clip loops either way.
//!
//! # The in-game doll's sequence
//!
//! The Inventory / hero doll is not an agent and no state drives it. Its model
//! is the player composite's; the doll's composite fixup applies the nine equip
//! slots (the doll's item apply), slot 0 last again with flag 1, and the
//! character model's item apply on slot 0 or 1 ends in
//! [`select_animation_sequence`] on the lead item (the client's animation
//! sequence select), which installs it by index with [`DOLL_SEQUENCE_FLAGS`].
//! The doll's frame render then animates the model by the frame's time (held
//! while a countdown runs), every frame.

use eden_assets::model::{PoseMatrix, SEQUENCE_FLAG_NO_CROSSFADE, SequencePlayback, Skeleton};
use eden_particles::clock::seconds_to_ticks;
use std::sync::Arc;

use super::model::AgentModel;

/// Sequence slot 1's one id, the pregame idle.
pub const PREGAME_IDLE_SEQUENCE: u32 = 0x8985_fc38;

/// The animation offset randomize's spread: `Rand % 50` hundredths of the clip.
const OFFSET_STEPS: u32 = 50;

/// The animation sequence select's letter orders (12 rows of 12
/// bytes: 7 letters, then 5 zeros). Row `k` starts with wield id `k`'s
/// letter (`super::wield`: `'u'` unarmed, `'a'` spear, ...).
const LETTER_ORDERS: [&[u8; 7]; 12] = [
    b"usthbcr", b"stuhbcr", b"wstuhcr", b"hbwsucr", b"bswuhcr", b"tsrcubh", b"phbuscr", b"rswcubh",
    b"crswuhb", b"dswtuhc", b"yhcwsur", b"atrswch",
];

/// The sequence select: a letter's sequence id is this plus its code
/// ([`letter_sequence_id`]); `0x8985fc25 + 19` (`'u'`) is
/// [`PREGAME_IDLE_SEQUENCE`].
const LETTER_SEQUENCE_BASE: u32 = 0x8985_fc25;

/// The sequence select: the id a row's zero bytes try.
const NON_LETTER_SEQUENCE: u32 = 0x33e4_6f23;

/// The sequence select's sequence-index flags:
/// `SEQUENCE_FLAG_SAME_CLIP` (`0x10`), with `SEQUENCE_FLAG_NO_CROSSFADE`
/// when asked (`0x12`); the composite fixup's last apply asks.
pub const DOLL_SEQUENCE_FLAGS: u32 = super::crossfade::SEQUENCE_FLAG_SAME_CLIP;

/// [`DOLL_SEQUENCE_FLAGS`] as the composite fixup's last item apply `(0, ..,
/// 1)` installs it.
pub const DOLL_SEQUENCE_FLAGS_CUT: u32 = DOLL_SEQUENCE_FLAGS | SEQUENCE_FLAG_NO_CROSSFADE;

/// The sequence select's row for the lead item's type (`None`:
/// no lead): every type not named is row 0.
#[must_use]
pub const fn letter_row(item_type: Option<u8>) -> usize {
    use super::wield::item_type as t;
    match item_type {
        Some(t::TYPE_1 | t::AXE | t::OFFHAND | t::SWORD) => 2,
        Some(t::BOW) => 4,
        Some(t::BUNDLE) => 6,
        Some(t::HAMMER) => 3,
        Some(t::WAND) => 7,
        Some(t::SHIELD) => 1,
        Some(t::STAFF) => 8,
        Some(t::TYPE_28) => 5,
        Some(t::DAGGERS) => 9,
        Some(t::SCYTHE) => 10,
        Some(t::SPEAR) => 11,
        _ => 0,
    }
}

/// The sequence select's id for one byte `c` of a row: a lowercase
/// letter `0x8985fc25 + (c − 'a' − [c > 'j'] − [c > 'u'] − [c > 'y'] −
/// 4·[c = 'v'] − [c = 'z'])`, any other byte `NON_LETTER_SEQUENCE`.
#[must_use]
pub const fn letter_sequence_id(c: u8) -> u32 {
    if !c.is_ascii_lowercase() {
        return NON_LETTER_SEQUENCE;
    }
    // `c` is `a`..=`z`: at most 25 less at most 4, so none of these wraps.
    let mut code = c.wrapping_sub(b'a') as u32;
    code = code
        .wrapping_sub((c > b'j') as u32)
        .wrapping_sub((c > b'u') as u32)
        .wrapping_sub((c > b'y') as u32)
        .wrapping_sub((c == b'z') as u32);
    if c == b'v' {
        code = code.wrapping_sub(4);
    }
    LETTER_SEQUENCE_BASE.wrapping_add(code)
}

/// The animation sequence select: the sequence index the doll plays for a lead
/// item of `item_type`. Its row's letters in order, then the zero bytes' id,
/// each looked up with the model's sequence count (the run of that id in the
/// id-sorted table, here its lowest index); the first id the model has wins,
/// its first variant (no roll). None found: index 0. `None` when the skeleton
/// has no sequence.
#[must_use]
pub fn select_animation_sequence(skeleton: &Skeleton<'_>, item_type: Option<u8>) -> Option<u32> {
    let count = skeleton.sequence_count();
    if count == 0 {
        return None;
    }
    let first = |id: u32| (0..count).find(|&i| skeleton.sequence(i).is_some_and(|s| s.id() == id));
    let row = LETTER_ORDERS.get(letter_row(item_type)).copied()?;
    row.iter()
        .map(|&c| letter_sequence_id(c))
        .chain(std::iter::once(NON_LETTER_SEQUENCE))
        .find_map(first)
        .or(Some(0))
}

/// One pregame character's idle clock on its model.
#[derive(Debug)]
pub struct PregameIdle {
    /// Shared by [`Self::twin`]s: only read once loaded.
    model: Arc<AgentModel>,
    sequence: u32,
    play: SequencePlayback,
    /// The clip at its start, for a twin.
    start: SequencePlayback,
    seconds: f32,
    /// One simulation per cloth piece
    /// ([`AgentModel::cloths`]), as a world agent's: the character model's animate
    /// is the model animate, which runs
    /// the cloth animate (`ui_viewport_scene/doll_motion.rs`).
    cloths: Vec<super::cloth::ClothSim>,
}

impl PregameIdle {
    /// The idle of `model`: the `seed % count`-th of its skeleton's sequences
    /// with id [`PREGAME_IDLE_SEQUENCE`] (the sequence count's run).
    /// `None` when the model has no skeleton or no such sequence.
    #[must_use]
    pub fn new(model: AgentModel, seed: u32) -> Option<Self> {
        let skeleton = model.skeleton()?;
        let run: Vec<u32> = (0..skeleton.sequence_count())
            .filter(|&i| {
                skeleton
                    .sequence(i)
                    .is_some_and(|s| s.id() == PREGAME_IDLE_SEQUENCE)
            })
            .collect();
        let count = u32::try_from(run.len()).ok().filter(|&n| n > 0)?;
        let sequence = *run.get(usize::try_from(seed.checked_rem(count)?).ok()?)?;
        let clip = skeleton.sequence(sequence)?;
        let play = SequencePlayback::start_additional(clip, 0)?;
        let seconds = model.sequence_seconds(sequence).unwrap_or(0.0);
        drop(skeleton);
        let cloths = model
            .cloths()
            .iter()
            .map(|(_, record)| super::cloth::ClothSim::new(record))
            .collect();
        Some(Self {
            model: Arc::new(model),
            sequence,
            play,
            start: play,
            seconds,
            cloths,
        })
    }

    /// The same idle on the same model with a clock of its own, from the
    /// clip's start: what [`Self::new`] gives for the same model and seed,
    /// without decoding the model again (a character switch took
    /// 50–140 ms on the frame for that decode).
    #[must_use]
    pub fn twin(&self) -> Self {
        Self {
            model: Arc::clone(&self.model),
            sequence: self.sequence,
            play: self.start,
            start: self.start,
            seconds: self.seconds,
            cloths: self
                .model
                .cloths()
                .iter()
                .map(|(_, record)| super::cloth::ClothSim::new(record))
                .collect(),
        }
    }

    /// The offset randomize then the first animate: the clip moved on
    /// by `length · (seed % 50) · 0.01` seconds.
    pub fn offset(&mut self, seed: u32) {
        #[allow(clippy::cast_precision_loss, reason = "a value below 50")]
        let steps = (seed % OFFSET_STEPS) as f32;
        self.advance(self.seconds * steps * 0.01);
    }

    /// [`Self::advance_in_wind`] with no wind.
    pub fn advance(&mut self, dt: f32) {
        self.advance_in_wind(dt, [0.0; 3]);
    }

    /// The model animate `(model, dt)`: the loop moves on `dt` seconds, and the
    /// cloth pieces step under the new pose in `wind`: the global
    /// wind force every pregame environment sets each frame
    /// (`eden_client::scene::effects::chapter_wind`), which the client's
    /// cloth animate reads for every model, the characters' too.
    pub fn advance_in_wind(&mut self, dt: f32, wind: [f32; 3]) {
        let ticks = i32::try_from(seconds_to_ticks(dt)).unwrap_or(i32::MAX);
        let _finished = self.play.advance(ticks, 0);
        if self.cloths.is_empty() {
            return;
        }
        let Some(palettes) = self.palettes() else {
            return;
        };
        let tick = self.play.tick();
        let ids = super::cloth_bones(&self.model);
        let bones = if ids.is_empty() {
            Vec::new()
        } else {
            self.model
                .bone_matrices_on_sequence(self.sequence, tick, PoseMatrix::IDENTITY, &ids)
        };
        super::advance_cloths_posed(
            &self.model,
            &mut self.cloths,
            (&palettes, &bones),
            (dt, wind),
        );
    }

    /// One palette per part at the current tick, the model at its origin
    /// (the caller places it); `None` when the rig will not pose.
    #[must_use]
    pub fn palettes(&self) -> Option<Vec<Vec<[[f32; 4]; 3]>>> {
        self.model
            .palettes_on_sequence(self.sequence, self.play.tick(), PoseMatrix::IDENTITY)
    }

    /// Action point `id` at the current tick, the model at its origin
    /// (the character model's action point on the animated model).
    #[must_use]
    pub fn point(&self, id: u32) -> Option<[f32; 3]> {
        self.model
            .point_on_sequence(self.sequence, self.play.tick(), id)
    }

    /// [`Self::palettes`] as the pregame character draws them: a cloth
    /// piece's ([`AgentModel::cloths`]) placed vertex by vertex by its
    /// simulation, as a world agent's (`AgentScene`). The agent model and
    /// `crate::geometry`'s pregame character decode the same files with the
    /// cloth pieces after each file's geosets, so the two
    /// part lists are the same, in the same order.
    #[must_use]
    pub fn drawn_palettes(&self) -> Option<Vec<Vec<[[f32; 4]; 3]>>> {
        let mut palettes = self.palettes()?;
        for ((part, record), sim) in self.model.cloths().iter().zip(&self.cloths) {
            if let Some(palette) = palettes.get_mut(*part) {
                *palette = sim.part_palette(record, palette);
            }
        }
        Some(palettes)
    }

    /// The model the idle plays.
    #[must_use]
    pub fn model(&self) -> &AgentModel {
        &self.model
    }

    /// How many of the parts are cloth pieces.
    #[must_use]
    pub fn cloth_count(&self) -> usize {
        self.cloths.len()
    }

    /// How many cube maps the model's techniques sample (`AgentModel::cubes`).
    #[must_use]
    pub fn cube_count(&self) -> usize {
        self.model.cubes().len()
    }

    /// The cloth pieces' part indices.
    #[must_use]
    pub fn cloth_parts(&self) -> Vec<usize> {
        self.model.cloths().iter().map(|&(part, _)| part).collect()
    }

    /// How many parts [`Self::drawn_palettes`] gives (cloth pieces
    /// included), to match against the drawn geometry's.
    #[must_use]
    pub fn drawn_len(&self) -> usize {
        self.model.len()
    }

    /// The model's part count, cloth pieces included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.model.len()
    }

    /// Whether the model has no parts.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.model.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{PREGAME_IDLE_SEQUENCE, PregameIdle};
    use crate::agent_model::{AgentKind, AgentModel};

    /// **The doll's letters are the sequence select's.** `'u'`
    /// (row 0's first, no lead) is the pregame idle; the zero bytes try
    /// `0x33e46f23`; a sword's row starts `'w'`, a spear's `'a'`, an
    /// unnamed type falls to row 0. Fails on a letter off by the client's skips
    /// (`j`, `u`, `v`, `y`, `z`), or a type in the wrong row.
    #[test]
    fn the_doll_letters_are_the_clients() {
        use super::{LETTER_ORDERS, letter_row, letter_sequence_id};
        use crate::agent_model::wield::item_type as t;
        assert_eq!(letter_sequence_id(b'u'), PREGAME_IDLE_SEQUENCE);
        assert_eq!(letter_sequence_id(b'a'), 0x8985_fc25);
        assert_eq!(letter_sequence_id(b'k'), 0x8985_fc25 + 9);
        // `v` is past `j` and `u`, then the client's own `- 4`
        // (`c - (c > 'j') - (c > 'u') - (c > 'y') - 4·(c ==
        // 'v') - (c == 'z') - 'a'`).
        assert_eq!(letter_sequence_id(b'v'), 0x8985_fc25 + 21 - 2 - 4);
        assert_eq!(letter_sequence_id(b'z'), 0x8985_fc25 + 25 - 3 - 1);
        assert_eq!(letter_sequence_id(0), 0x33e4_6f23);
        assert_eq!(LETTER_ORDERS[letter_row(None)][0], b'u');
        assert_eq!(LETTER_ORDERS[letter_row(Some(t::SWORD))][0], b'w');
        assert_eq!(LETTER_ORDERS[letter_row(Some(t::SPEAR))][0], b'a');
        assert_eq!(LETTER_ORDERS[letter_row(Some(t::BOW))][0], b'b');
        assert_eq!(letter_row(Some(t::HEADPIECE)), 0);
    }

    /// **The pregame character plays the client's idle**:
    /// the base player model (`PREGAME_APPEARANCE_WORD`, nothing
    /// worn) has [`PREGAME_IDLE_SEQUENCE`], its pose moves between two
    /// moments of the loop, it comes back round after one length, and its
    /// part count matches the pregame `CharacterGeometry` the scene draws
    /// (the palettes are handed over part for part). Fails on no idle found, a
    /// frozen clock, or the two loaders' parts out of step. An archive without
    /// the sequence skips, and says so.
    #[test]
    #[ignore = "retail measurement: needs EDEN_GAME_DAT"]
    fn retail_the_pregame_character_plays_the_clients_idle() {
        let Some((source, _archive)) = super::super::survey::open() else {
            return;
        };
        let word = crate::geometry::PREGAME_APPEARANCE_WORD;
        let model = AgentModel::load(
            &source,
            &AgentKind::Player {
                appearance: word,
                worn: Vec::new(),
            },
        )
        .expect("the base player loads");
        let geometry = crate::geometry::load_character(&source, word, Vec::new(), 0)
            .expect("the pregame geometry loads");
        let Some(mut idle) = PregameIdle::new(model, 0) else {
            crate::retail_dat::skip(&format!("no sequence {PREGAME_IDLE_SEQUENCE:#x}"));
            return;
        };
        assert_eq!(idle.len(), geometry.len(), "the two loaders' parts");
        let first = idle.palettes().expect("it poses");
        idle.advance(0.5);
        let later = idle.palettes().expect("it poses");
        assert_ne!(first, later, "the idle moves");
        // A twin starts at the clip's start on its own clock.
        let mut twin = idle.twin();
        assert_eq!(twin.palettes().as_ref(), Some(&first), "a twin starts over");
        twin.advance(0.25);
        assert_eq!(
            idle.palettes().as_ref(),
            Some(&later),
            "the original keeps its time"
        );
        println!("idle length {} s", idle.seconds);
    }
}

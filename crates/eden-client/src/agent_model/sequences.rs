//! Agent animation state to model sequence, and the per-agent clock.
//!
//! # The resolution rule
//!
//! The client resolves `(wield, animation)` lazily, first match wins:
//!
//! 1. For each of the state descriptor's two hashes, primary then fallback
//!    (-1 = none):
//! 2. for attempts 0..3: attempt 0 uses the hash, attempts 1-2 the fallback
//!    table's word for it (-1 = none: next attempt);
//! 3. the base id is `h * 0x17 - 0x20000061`;
//! 4. for the wield's eight ordered slots, then every other slot 0..11 lowest
//!    first, the id is `base + char[slot] - ((0x4e7 >> slot) & 1) - ((slot &
//!    !8) == 2)`, looked up by binary search in the model's sequence runs.
//!
//! For state 44, attempt 0 skips the other slots. The state descriptors and the
//! wield table are [`ANIMATION_DESCRIPTORS`] and [`WIELD_RECORDS`]
//! ([`AnimationTables`]). The sequence data is the model's sequence ids sorted,
//! equal ids grouped as `{id, first index, count}` -- the variant runs a
//! [`SequenceRun`] names.
//!
//! Attempts 1-2 read a static table: the fallback lookup looks the hash up in
//! [`SEQUENCE_FALLBACKS`]'s 57 rows; attempt `k` answers the row's word `k`, a hash absent from
//! the table `-1`, and a `-1` skips to the next attempt ([`SequenceFallbacks`]) -- so a model
//! without the standing turn states plays the other turn, else idle (NPC 270415). A new agent's
//! wield id is `0`, so slot `'u'` first; the view's wield step rewrites it from the wielded
//! items ([`super::wield`]), and each model resolves every wield's set.
//!
//! # Degradation
//!
//! A state whose sequence keys live in a `0x0FA8` additional animation file
//! (`Sequence::is_local` false -- state 17 on the player) cannot be played:
//! Eden loads no additional animation file (`SequencePlayback::start`). Such a
//! state plays the idle state's sequence instead, and the fallback is counted
//! ([`AgentAnimator::substituted`]). A state with no sequence at all plays
//! sequence 0, which is the sequence lookup's own failure answer.
//!
//! The same rows also make a model-level list — every row whose word 3 is
//! not `-1` (all `0x9F04883F`), keyed for nine slot characters
//! `"bhwsutpd\0"` — that the model's sequence set `(id, flags)` consults
//! once when a model lacks `id` ([`SequenceFallbacks::model_fallback`]; a
//! linked item's pick, `super::link::link_sequence`).

use eden_assets::model::{
    SEQUENCE_FLAG_NO_CROSSFADE, SEQUENCE_FLAG_ONE_SHOT, Sequence, SequencePlayback, SequenceTable,
    Skeleton,
};
use eden_particles::clock::{TICK_SECONDS, seconds_to_ticks};

use super::crossfade::{BlendTicks, Clip, CrossFade};
use crate::world::CharAnimation;

/// State 2: what the default animation select's stationary arm returns with no
/// posture bit set and no class fidget. The
/// world snapshot's `movement_animation` is `None` for a standing agent, and
/// the view plays this.
pub const IDLE: CharAnimation = 2;

/// `SEQ_FALLBACKS`: attempt 0 is the hash itself, 1 and 2 the table's
/// (the fallback lookup stops past the last fallback).
const SEQ_FALLBACKS: usize = 3;

/// No sequence: an empty word of [`SEQUENCE_FALLBACKS`].
const NO_SEQ: u32 = u32::MAX;
/// The model-level fallback every row that has one names.
const MODEL_SEQ: u32 = 0x9f04_883f;

/// The client's sequence fallbacks, one row per animation-sequence name
/// hash, in the client's order: `{hash, attempt 1, attempt 2, model-level
/// fallback}`, `NO_SEQ` = none.
#[rustfmt::skip]
pub const SEQUENCE_FALLBACKS: [[u32; 4]; 57] = [
    [0x337c_96c1, 0x3712_868a, NO_SEQ, MODEL_SEQ],
    [0x34d2_901f, 0x337c_96c1, 0x3712_868a, MODEL_SEQ],
    [0x3021_3bc4, 0x3001_eff5, NO_SEQ, MODEL_SEQ],
    [0x3001_dcfe, 0x337c_96c1, 0x3712_868a, MODEL_SEQ],
    [0x33e4_7bf0, NO_SEQ, NO_SEQ, NO_SEQ],
    [0x3001_eff5, 0x3380_19b5, NO_SEQ, MODEL_SEQ],
    [0x3712_8598, 0x3712_868a, 0x33e4_6f23, NO_SEQ],
    [0x33e4_6e31, 0x33e4_6f23, NO_SEQ, NO_SEQ],
    [0x370d_234d, 0x33e4_8d3c, NO_SEQ, NO_SEQ],
    [0x372f_7bdc, 0x33e4_8df5, NO_SEQ, NO_SEQ],
    [0x3002_2d0d, 0x3001_ce8e, NO_SEQ, NO_SEQ],
    [0x3001_ce8e, 0x3001_eff5, NO_SEQ, MODEL_SEQ],
    [0x3011_e7b1, 0x337c_96c1, NO_SEQ, MODEL_SEQ],
    [0x35b1_c59c, 0x33e4_6f23, NO_SEQ, NO_SEQ],
    [0x365b_d0e4, 0x365b_ea51, 0x365b_e353, MODEL_SEQ],
    [0x3713_6d6f, 0x3713_86dc, 0x365b_ea51, MODEL_SEQ],
    [0x372d_0c35, 0x372d_25a2, 0x365b_ea51, MODEL_SEQ],
    [0x35a3_bf31, 0x365b_e353, 0x365b_ea51, MODEL_SEQ],
    [0x365b_ea51, 0x3731_6ac3, 0x365b_e353, MODEL_SEQ],
    [0x3713_86dc, 0x365b_ea51, 0x365b_e353, MODEL_SEQ],
    [0x372d_25a2, 0x365b_ea51, 0x365b_e353, MODEL_SEQ],
    [0x304e_d229, 0x365b_ea51, 0x365b_e353, MODEL_SEQ],
    [0x304f_ef53, 0x365b_ea51, 0x365b_e353, MODEL_SEQ],
    [0x3731_6ac3, 0x365b_ea51, 0x365b_e353, MODEL_SEQ],
    [0x3000_25fb, 0x33e4_6f23, NO_SEQ, NO_SEQ],
    [0x33e4_8d3c, 0x33e4_6f23, NO_SEQ, NO_SEQ],
    [0x305e_a15b, 0x3032_1b82, 0x3158_bd67, MODEL_SEQ],
    [0x3424_9693, 0x3573_1eb7, 0x3050_09be, MODEL_SEQ],
    [0x3039_8267, 0x3050_09be, 0x337c_96c1, MODEL_SEQ],
    [0x3160_244c, 0x3039_8267, 0x3050_09be, MODEL_SEQ],
    [0x3050_09be, 0x3176_aba3, 0x337c_96c1, MODEL_SEQ],
    [0x3176_aba3, 0x3050_09be, 0x337c_96c1, MODEL_SEQ],
    [0x3869_a0d8, 0x3712_868a, NO_SEQ, NO_SEQ],
    [0x3730_6e37, 0x3050_09be, 0x337c_96c1, MODEL_SEQ],
    [0x3050_0ff1, 0x3730_6e37, 0x337c_96c1, MODEL_SEQ],
    [0x3562_1277, 0x3573_1eb7, 0x3050_09be, MODEL_SEQ],
    [0x3032_1b82, 0x3158_bd67, 0x3712_868a, MODEL_SEQ],
    [0x3158_bd67, 0x3032_1b82, 0x3712_868a, MODEL_SEQ],
    [0x3655_7af2, 0x3032_1b82, 0x3158_bd67, MODEL_SEQ],
    [0x3719_e6e0, 0x3032_1b82, 0x33e4_6f23, MODEL_SEQ],
    [0x300f_0b66, 0x3712_868a, NO_SEQ, NO_SEQ],
    [0x3712_868a, 0x33e4_6f23, NO_SEQ, NO_SEQ],
    [0x33d7_112b, 0x300f_0b66, 0x3712_868a, NO_SEQ],
    [0x33e4_6f23, 0x3712_868a, NO_SEQ, NO_SEQ],
    [0x370d_243f, 0x33d7_112b, NO_SEQ, NO_SEQ],
    [0x372f_7cce, 0x370d_243f, NO_SEQ, NO_SEQ],
    [0x3380_19b5, NO_SEQ, NO_SEQ, NO_SEQ],
    [0x36ff_1a97, 0x304f_ef10, 0x33e4_6f23, MODEL_SEQ],
    [0x304f_ef10, 0x36ff_1a97, 0x33e4_6f23, MODEL_SEQ],
    [0x33e4_8df5, 0x33e4_8d3c, 0x33e4_6f23, NO_SEQ],
    [0x3673_8a6d, 0x3380_19b5, NO_SEQ, NO_SEQ],
    [0x31b7_057b, 0x3000_25fb, 0x33e4_6f23, NO_SEQ],
    [0x33bb_d495, 0x300f_0b66, 0x3050_09be, MODEL_SEQ],
    [0x3374_28c9, 0x365b_e353, NO_SEQ, MODEL_SEQ],
    [0x3712_c1c2, 0x365b_e353, NO_SEQ, MODEL_SEQ],
    [0x372c_6088, 0x365b_e353, NO_SEQ, MODEL_SEQ],
    [0x365b_e353, 0x365b_ea51, 0x3374_28c9, MODEL_SEQ],
];

/// The client's sequence fallbacks, decoded from rows
/// ([`SequenceFallbacks::from_rows`]; the client's,
/// [`SequenceFallbacks::client`]): `(hash, attempt 1, attempt 2)` per row,
/// `u32::MAX` = none, and the model-level keys of each row's word 3. Empty
/// (the [`Default`]): attempt 0 only — a state without its own sequence
/// plays sequence 0.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SequenceFallbacks {
    entries: Vec<(u32, u32, u32)>,
    /// The model-level fallbacks ([`Self::model_fallback`]):
    /// `(key, fallback id)` sorted by key.
    model: std::sync::Arc<[(u32, u32)]>,
}

/// The slot characters each model-level fallback is keyed under, one key per
/// character, the terminating NUL included (9 keys per entry).
const MODEL_FALLBACK_CHARS: [u8; 9] = *b"bhwsutpd\0";
/// The model-level key's slot whose index takes one more off (`k == 2`).
const MODEL_FALLBACK_EXTRA_SLOT: usize = 2;
/// The model-level key's slots that take one off (`k − 2 < 5`).
const MODEL_FALLBACK_ADJUSTED: std::ops::Range<usize> = 2..7;

/// The model-level key of `hash` in slot `k` (character `c`):
/// `h·0x17 − 0x20000061 + c − (k == 2) − (k − 2 < 5)`.
fn model_fallback_key(hash: u32, k: usize, c: u8) -> u32 {
    let extra = u32::from(k == MODEL_FALLBACK_EXTRA_SLOT);
    let adjust = u32::from(MODEL_FALLBACK_ADJUSTED.contains(&k));
    hash.wrapping_mul(STATE_HASH_STRIDE)
        .wrapping_sub(SEQUENCE_BASE_BIAS)
        .wrapping_add(u32::from(c))
        .wrapping_sub(extra)
        .wrapping_sub(adjust)
}

/// Why fallback rows were refused.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SequenceFallbacksError {
    /// An entry's hash is `-1` (the client's hash map's empty key) or
    /// repeats an earlier entry's, so the client's lookup would not find it
    /// as Eden does.
    #[error("fallback entry {index}: hash {hash:#010x} is -1 or repeats an earlier entry's")]
    Key {
        /// The entry.
        index: usize,
        /// Its hash.
        hash: u32,
    },
}

impl SequenceFallbacks {
    /// The client's fallbacks, [`SEQUENCE_FALLBACKS`].
    #[must_use]
    pub fn client() -> Self {
        static CLIENT: std::sync::OnceLock<SequenceFallbacks> = std::sync::OnceLock::new();
        CLIENT
            .get_or_init(|| Self::from_rows(&SEQUENCE_FALLBACKS).unwrap_or_default())
            .clone()
    }

    /// Fallbacks from `{hash, attempt 1, attempt 2, model-level fallback}`
    /// rows, `u32::MAX` = none.
    ///
    /// # Errors
    ///
    /// [`SequenceFallbacksError::Key`] for a `-1` or repeated hash.
    pub fn from_rows(rows: &[[u32; 4]]) -> Result<Self, SequenceFallbacksError> {
        let mut entries: Vec<(u32, u32, u32)> = Vec::new();
        let mut model: Vec<(u32, u32)> = Vec::new();
        for (index, &[hash, first, second, fallback]) in rows.iter().enumerate() {
            if hash == u32::MAX || entries.iter().any(|(h, ..)| *h == hash) {
                return Err(SequenceFallbacksError::Key { index, hash });
            }
            entries.push((hash, first, second));
            // Every row whose model-level word is not `-1`, keyed once per
            // slot character.
            if fallback != u32::MAX {
                for (k, &c) in MODEL_FALLBACK_CHARS.iter().enumerate() {
                    model.push((model_fallback_key(hash, k, c), fallback));
                }
            }
        }
        // A repeated key keeps its first entry (which one the client's lookup
        // answers is not known; every retail word 3 is `0x9f04883f`, so it
        // cannot matter there).
        model.sort_by_key(|&(key, _)| key);
        model.dedup_by_key(|&mut (key, _)| key);
        Ok(Self {
            entries,
            model: model.into(),
        })
    }

    /// The model-level fallback table's one lookup, as the model's sequence set
    /// `(id, flags)` takes it when the model has no sequence `id`: the id to
    /// search for instead; `None` for a key the table lacks.
    #[must_use]
    pub fn model_fallback(&self, id: u32) -> Option<u32> {
        let at = self.model.binary_search_by_key(&id, |&(key, _)| key).ok()?;
        self.model.get(at).map(|&(_, fallback)| fallback)
    }

    /// How many entries were read.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether none were (attempt 0 only).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The sequence fallback lookup `(hash, attempt)`:
    /// attempt 0 is `hash`; attempt `k ≥ 1` is the entry's
    /// word `k`; `None` for a hash the table lacks, a `-1` word, or an
    /// attempt past the table's.
    #[must_use]
    pub fn get(&self, hash: u32, attempt: usize) -> Option<u32> {
        let h = match attempt.checked_sub(1) {
            None => hash,
            Some(word) => {
                let (_, first, second) = self.entries.iter().find(|(h, ..)| *h == hash)?;
                *[*first, *second].get(word)?
            }
        };
        (h != u32::MAX).then_some(h)
    }
}

/// The slots a wield record orders (its eight words after the character).
const WIELD_ORDER_SLOTS: usize = 8;

/// One wield record: the slot's character and the order its wield tries
/// slots in (itself first).
type Wield = (u8, [u8; WIELD_ORDER_SLOTS]);

/// Agent animation tables (the client's: [`AnimationTables::client`]):
/// each state's descriptor ([`StateDescriptor`]), each wield's slot
/// character and order, and the sequence fallbacks
/// ([`SequenceFallbacks`]). Empty (the [`Default`]): no state resolves,
/// and every agent plays sequence 0.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnimationTables {
    fallbacks: SequenceFallbacks,
    states: Vec<StateDescriptor>,
    wields: Vec<Wield>,
}

/// One state's descriptor, eight words per state
/// ([`ANIMATION_DESCRIPTORS`]). The fourth word is not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateDescriptor {
    /// The primary sequence hash (`u32::MAX` none).
    pub primary: u32,
    /// The fallback sequence hash (`u32::MAX` none).
    pub fallback: u32,
    /// The state's priority (the character view's advance gate).
    pub priority: u32,
    /// Agent flags the state holds while it is current.
    pub held: u32,
    /// Agent flags set on entry and never cleared by a transition.
    pub set: u32,
    /// Only [`AGENT_FLAG_KEPT`] is read — clear, it clears that agent flag on
    /// entry.
    pub keep: u32,
    /// The behaviour word the animation update hands the sequence set
    /// (`SEQUENCE_FLAG_*`).
    pub behaviour: u32,
}

impl StateDescriptor {
    /// The descriptor's eight words, the fourth unread.
    const fn from_words(w: [u32; DESCRIPTOR_WORDS]) -> Self {
        let [primary, fallback, priority, _, held, set, keep, behaviour] = w;
        Self {
            primary,
            fallback,
            priority,
            held,
            set,
            keep,
            behaviour,
        }
    }
}

/// A descriptor's `u32` words.
const DESCRIPTOR_WORDS: usize = 8;
/// A wield record's `u32` words: the character, then the slot order.
const WIELD_WORDS: usize = 1 + WIELD_ORDER_SLOTS;

/// The keep word's one bit, and the agent flag it guards (the agent-flags
/// step).
pub const AGENT_FLAG_KEPT: u32 = 0x20;

/// No hash: an empty descriptor hash.
const NO_HASH: u32 = u32::MAX;

/// The client's state descriptors, state 0 first: `{primary hash, fallback
/// hash, priority, unread, held flags, set flags, keep, behaviour}`
/// ([`StateDescriptor`]).
#[rustfmt::skip]
pub const ANIMATION_DESCRIPTORS: [[u32; DESCRIPTOR_WORDS]; 63] = [
    [0x33e4_8df5, NO_HASH, 0x000, 0, 0x000, 0x00, 0x00, 0],
    [0x33e4_8d3c, NO_HASH, 0x000, 0, 0x000, 0x00, 0x00, 0],
    [0x33e4_6f23, NO_HASH, 0x000, 0, 0x000, 0x00, 0x00, 0],
    [0x3712_868a, NO_HASH, 0x001, 0, 0x000, 0x00, 0x20, 0],
    [0x372f_7bdc, NO_HASH, 0x010, 0, 0x000, 0x00, 0x00, 4],
    [0x370d_234d, 0x33e3_fea7, 0x010, 0, 0x000, 0x00, 0x00, 4],
    [0x33e4_6e31, NO_HASH, 0x010, 0, 0x000, 0x00, 0x00, 4],
    [0x3712_8598, NO_HASH, 0x011, 0, 0x000, 0x00, 0x20, 4],
    [0x31b7_057b, NO_HASH, 0x018, 0, 0x000, 0x00, 0x00, 4],
    [0x372f_7cce, NO_HASH, 0x018, 0, 0x000, 0x00, 0x00, 4],
    [0x3000_25fb, NO_HASH, 0x018, 0, 0x000, 0x00, 0x00, 4],
    [0x370d_243f, NO_HASH, 0x018, 0, 0x000, 0x00, 0x00, 4],
    [0xffff_fffd, NO_HASH, 0x020, 0, 0x002, 0x00, 0x00, 4],
    [0xffff_fffd, NO_HASH, 0x020, 0, 0x002, 0x00, 0x00, 0],
    [0x3001_ce8e, NO_HASH, 0x030, 0, 0x000, 0x00, 0x00, 4],
    [0x3002_2d0d, NO_HASH, 0x030, 0, 0x000, 0x00, 0x00, 4],
    [0x33bb_d495, NO_HASH, 0x030, 0, 0x000, 0x00, 0x00, 4],
    [0x365b_e353, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x3374_28c9, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x3712_c1c2, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x372c_6088, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x365b_d0e4, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x3713_6d6f, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x372d_0c35, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x365b_ea51, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x304e_d229, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x304f_ef53, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x3713_86dc, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x372d_25a2, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x35a3_bf31, 0, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x365b_f223, 0x3731_6ac3, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x36ff_1a97, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x304f_ef10, NO_HASH, 0x040, 0, 0x008, 0x00, 0x00, 0],
    [0x35b1_c59c, NO_HASH, 0x050, 0, 0x000, 0x00, 0x00, 4],
    [0x33d7_112b, 0x300f_0b66, 0x050, 0, 0x400, 0x00, 0x00, 4],
    [0x3712_868a, NO_HASH, 0x110, 0, 0x000, 0x20, 0x00, 0],
    [0x3032_1b82, NO_HASH, 0x110, 0, 0x001, 0x00, 0x00, 0],
    [0x3158_bd67, NO_HASH, 0x110, 0, 0x001, 0x00, 0x00, 0],
    [0x3655_7af2, NO_HASH, 0x110, 0, 0x001, 0x00, 0x00, 0],
    [0x3719_e6e0, NO_HASH, 0x110, 0, 0x001, 0x00, 0x00, 0],
    [0x305e_a15b, NO_HASH, 0x110, 0, 0x000, 0x00, 0x00, 0],
    [0x337c_96c1, NO_HASH, 0x120, 0, 0x000, 0x20, 0x00, 4],
    [0x3001_dcfe, NO_HASH, 0x120, 0, 0x000, 0x20, 0x00, 4],
    [0x3011_e7b1, NO_HASH, 0x120, 0, 0x000, 0x20, 0x00, 4],
    [0x34d2_901f, NO_HASH, 0x120, 1, 0x000, 0x20, 0x00, 4],
    [0xffff_fffc, NO_HASH, 0x120, 0, 0x000, 0x00, 0x00, 4],
    [0x3424_9693, NO_HASH, 0x120, 0, 0x001, 0x00, 0x00, 4],
    [0x3562_1277, NO_HASH, 0x120, 0, 0x001, 0x00, 0x00, 4],
    [0x3039_8267, NO_HASH, 0x120, 0, 0x001, 0x00, 0x00, 4],
    [0x3160_244c, NO_HASH, 0x120, 0, 0x001, 0x00, 0x00, 4],
    [0x3050_09be, NO_HASH, 0x120, 0, 0x001, 0x00, 0x00, 4],
    [0x3176_aba3, NO_HASH, 0x120, 0, 0x001, 0x00, 0x00, 4],
    [0x3730_6e37, 0x3050_0ff1, 0x120, 0, 0x001, 0x00, 0x00, 4],
    [0x3380_19b5, NO_HASH, 0x180, 0, 0x000, 0x00, 0x00, 4],
    [0x3673_8a6d, NO_HASH, 0x180, 0, 0x000, 0x00, 0x00, 4],
    [0x3380_19b5, 0x36d2_d133, 0x200, 0, 0x410, 0x00, 0x00, 4],
    [0x3001_eff5, NO_HASH, 0x201, 0, 0x410, 0x00, 0x00, 4],
    [0x33e4_7bf0, NO_HASH, 0x200, 0, 0x410, 0x00, 0x00, 0],
    [0x33d7_112b, 0x300f_0b66, 0x201, 0, 0x410, 0x00, 0x00, 4],
    [0xffff_fffe, NO_HASH, 0x300, 0, 0x000, 0x00, 0x00, 4],
    [0xffff_fffe, NO_HASH, 0x300, 0, 0x000, 0x00, 0x00, 0],
    [0x3021_3bc4, NO_HASH, 0x500, 0, 0x000, 0x00, 0x00, 7],
    [0x3021_3bc4, NO_HASH, 0x500, 0, 0x400, 0x00, 0x00, 4],
];

/// The client's wield records, wield 0 first: the wield's slot character,
/// then the order its wield tries the slots in (itself first).
#[rustfmt::skip]
pub const WIELD_RECORDS: [[u32; WIELD_WORDS]; 12] = [
    [0x75, 0, 1, 9, 5, 3, 4, 8, 7],  // 'u'
    [0x73, 1, 9, 5, 0, 3, 4, 8, 7],  // 's'
    [0x77, 2, 1, 9, 5, 0, 3, 4, 7],  // 'w'
    [0x68, 3, 4, 2, 1, 9, 0, 8, 7],  // 'h'
    [0x62, 4, 1, 2, 9, 0, 3, 8, 7],  // 'b'
    [0x74, 5, 1, 7, 8, 0, 4, 3, 9],  // 't'
    [0x70, 6, 3, 4, 0, 1, 8, 7, 9],  // 'p'
    [0x72, 7, 1, 2, 8, 9, 0, 4, 3],  // 'r'
    [0x63, 8, 7, 1, 2, 9, 0, 3, 4],  // 'c'
    [0x64, 9, 1, 2, 5, 0, 3, 8, 4],  // 'd'
    [0x79, 10, 3, 8, 2, 1, 0, 7, 9], // 'y'
    [0x61, 11, 5, 1, 8, 2, 7, 3, 9], // 'a'
];

/// Why animation tables were refused.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AnimationTablesError {
    /// The fallback rows were refused.
    #[error("{0}")]
    Fallbacks(#[from] SequenceFallbacksError),
    /// A wield record names a slot past the table.
    #[error("wield record {index} is not a slot order")]
    Wields {
        /// The record.
        index: usize,
    },
}

impl AnimationTables {
    /// The client's tables: [`SEQUENCE_FALLBACKS`],
    /// [`ANIMATION_DESCRIPTORS`] and [`WIELD_RECORDS`].
    #[must_use]
    pub fn client() -> Self {
        static CLIENT: std::sync::OnceLock<AnimationTables> = std::sync::OnceLock::new();
        CLIENT
            .get_or_init(|| {
                Self::from_parts(&SEQUENCE_FALLBACKS, &ANIMATION_DESCRIPTORS, &WIELD_RECORDS)
                    .unwrap_or_default()
            })
            .clone()
    }

    /// The tables from fallback rows ([`SequenceFallbacks::from_rows`]),
    /// state descriptors and wield records.
    ///
    /// # Errors
    ///
    /// [`AnimationTablesError::Fallbacks`], or
    /// [`AnimationTablesError::Wields`] for a slot past the table.
    pub fn from_parts(
        fallbacks: &[[u32; 4]],
        descriptors: &[[u32; DESCRIPTOR_WORDS]],
        wields: &[[u32; WIELD_WORDS]],
    ) -> Result<Self, AnimationTablesError> {
        let states = descriptors
            .iter()
            .map(|&d| StateDescriptor::from_words(d))
            .collect();
        let count = wields.len();
        let mut decoded = Vec::with_capacity(count);
        for (index, &[c, ref order @ ..]) in wields.iter().enumerate() {
            let slot = |v: u32| u8::try_from(v).ok().filter(|&s| usize::from(s) < count);
            let mut slots = [0u8; WIELD_ORDER_SLOTS];
            for (to, &from) in slots.iter_mut().zip(order) {
                *to = slot(from).ok_or(AnimationTablesError::Wields { index })?;
            }
            // The character is the word's low byte.
            let [character, ..] = c.to_le_bytes();
            decoded.push((character, slots));
        }
        Ok(Self {
            fallbacks: SequenceFallbacks::from_rows(fallbacks)?,
            states,
            wields: decoded,
        })
    }

    /// The sequence fallbacks.
    #[must_use]
    pub const fn fallbacks(&self) -> &SequenceFallbacks {
        &self.fallbacks
    }

    /// How many state descriptors were read (63 in retail).
    #[must_use]
    pub fn state_count(&self) -> usize {
        self.states.len()
    }

    /// How many wield records were read (12 in retail): the wield ids a model
    /// resolves.
    #[must_use]
    pub fn wield_count(&self) -> usize {
        self.wields.len()
    }

    /// State `state`'s descriptor.
    #[must_use]
    pub fn descriptor(&self, state: CharAnimation) -> Option<&StateDescriptor> {
        self.states.get(usize::from(state))
    }

    /// The sequence id `state_hash` resolves to in slot `slot`, or `None`
    /// past the wield table.
    #[must_use]
    pub fn sequence_id(&self, state_hash: u32, slot: u8) -> Option<u32> {
        let (c, _) = self.wields.get(usize::from(slot))?;
        Some(slot_sequence_id(state_hash, slot, *c))
    }

    /// The slots `wield` tries, in the client's order: its row, then every
    /// slot not in it, lowest first (`mask & -mask`). `own_only`: the row's
    /// first.
    fn slot_order(&self, wield: u8, own_only: bool) -> Vec<u8> {
        let Some((_, row)) = self.wields.get(usize::from(wield)) else {
            return Vec::new();
        };
        if own_only {
            return row.iter().take(1).copied().collect();
        }
        let count = u8::try_from(self.wields.len()).unwrap_or(u8::MAX);
        let rest = (0_u8..count).filter(|s| !row.contains(s));
        row.iter().copied().chain(rest).collect()
    }
}

/// The wield an agent is resolved with until its equipment says otherwise:
/// `0`, slot `'u'`. The view's wield step writes it ([`super::wield`]).
pub const DEFAULT_WIELD: u8 = super::wield::WIELD_UNARMED;

/// The bit ignored to match states 2 and 3, which re-install on a new wield.
const WIELD_REDRAW_BIT: CharAnimation = 1;

/// The state (44) whose first attempt tries its own wield's slot only.
const OWN_SLOT_ONLY: u8 = 0x2c;

/// The animation table init: the state hash's multiplier in
/// `base = h * 0x17 - 0x20000061`.
const STATE_HASH_STRIDE: u32 = 0x17;

/// The bias subtracted from `h * 0x17`.
const SEQUENCE_BASE_BIAS: u32 = 0x2000_0061;

/// The init: slots whose bit is set here take one more off the id,
/// `(0x4e7 >> slot) & 1`.
const SLOT_ADJUST_MASK: u32 = 0x4e7;

/// The init: `(slot & ~8) == 2` takes one more off the id.
const SLOT_ADJUST_BIT: u8 = 8;

/// The init: the slot value `(slot & ~SLOT_ADJUST_BIT)` compares with.
const SLOT_ADJUST_SLOT: u8 = 2;

/// The init's id for `state_hash` in slot `slot`, whose wield record
/// holds the character `slot_char`:
/// `h·0x17 − 0x20000061 + char − ((0x4e7 >> slot) & 1) − ((slot & ~8) == 2)`.
#[must_use]
pub fn slot_sequence_id(state_hash: u32, slot: u8, slot_char: u8) -> u32 {
    let adjust = SLOT_ADJUST_MASK.checked_shr(u32::from(slot)).unwrap_or(0) & 1;
    let two = u32::from(slot & !SLOT_ADJUST_BIT == SLOT_ADJUST_SLOT);
    state_hash
        .wrapping_mul(STATE_HASH_STRIDE)
        .wrapping_sub(SEQUENCE_BASE_BIAS)
        .wrapping_add(u32::from(slot_char))
        .wrapping_sub(adjust)
        .wrapping_sub(two)
}

/// One state's resolution: a run of `variants` sequences starting at `base`,
/// the client's sequence data less its `code`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SequenceRun {
    /// The first sequence index of the run.
    pub base: u32,
    /// How many adjacent sequences carry the id, `>= 1`.
    pub variants: u32,
}

/// Every selectable state's [`SequenceRun`] in one model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnimationSet {
    runs: Vec<(CharAnimation, SequenceRun)>,
    /// The tables' state descriptors, state 0 first: the priorities, agent
    /// flags and behaviours [`AgentAnimator::select`] reads.
    states: Vec<StateDescriptor>,
    /// The can-animate lookup's three slot characters for the resolved wield: its own,
    /// then its order's second and third slots'.
    can_animate_chars: Option<[u8; 3]>,
    /// Which `0x0FA8` additional animation files the model holds (index
    /// `k − 1` for animation file `k`): their sequences play
    /// ([`AgentModel::skeleton_for`](super::AgentModel::skeleton_for)).
    additional: Vec<bool>,
    /// The tables' sequence fallbacks: the model-level one a sequence id
    /// handed to this model consults ([`AnimationSet::model_fallback`]).
    fallbacks: SequenceFallbacks,
}

impl AnimationSet {
    /// Resolves every state the client's descriptors hold against
    /// `skeleton` for `wield`, as the animation table init does (module docs): primary
    /// hash, then fallback; for each, the three fallback-lookup
    /// attempts over the tables' fallbacks; the wield's slot order, then the
    /// rest. Without tables, nothing resolves.
    #[must_use]
    pub fn resolve(skeleton: &Skeleton<'_>, wield: u8, tables: &AnimationTables) -> Self {
        let states = tables.states.clone();
        let char_of = |slot: u8| tables.wields.get(usize::from(slot)).map(|(c, _)| *c);
        let can_animate_chars = tables
            .wields
            .get(usize::from(wield))
            .and_then(|(own, row)| Some([*own, char_of(*row.get(1)?)?, char_of(*row.get(2)?)?]));
        let fallbacks = tables.fallbacks.clone();
        let SequenceTable::Decoded(table) = skeleton.sequence_table() else {
            return Self {
                runs: Vec::new(),
                states,
                can_animate_chars,
                additional: Vec::new(),
                fallbacks,
            };
        };
        let runs = (0_u8..=u8::MAX)
            .zip(&tables.states)
            .filter_map(|(state, d)| {
                let hashes = [d.primary, d.fallback];
                Some((state, resolve_state(table, state, hashes, wield, tables)?))
            })
            .collect();
        Self {
            runs,
            states,
            can_animate_chars,
            additional: Vec::new(),
            fallbacks,
        }
    }

    /// The model-level fallback for a sequence id this model lacks
    /// ([`SequenceFallbacks::model_fallback`]).
    #[must_use]
    pub fn model_fallback(&self, id: u32) -> Option<u32> {
        self.fallbacks.model_fallback(id)
    }

    /// The set with the model's loaded additional animation files
    /// ([`AgentModel::additional_loaded`](super::AgentModel::additional_loaded)).
    #[must_use]
    pub fn with_additional(mut self, loaded: Vec<bool>) -> Self {
        self.additional = loaded;
        self
    }

    /// Whether a sequence whose animation file is `file` can be played: its own
    /// (`0`), or a loaded additional file's.
    #[must_use]
    pub fn plays_file(&self, file: u8) -> bool {
        usize::from(file)
            .checked_sub(1)
            .is_none_or(|i| self.additional.get(i).copied().unwrap_or(false))
    }

    /// The can-animate lookup `(wield, hash, &seq)`:
    /// the first sequence of the first of
    /// [`super::cast::can_animate_ids`] the model holds; `None` for hash 0
    /// or no match. No variant is rolled.
    #[must_use]
    pub fn can_animate(&self, skeleton: &Skeleton<'_>, hash: u32) -> Option<u32> {
        if hash == 0 {
            return None;
        }
        let chars = self.can_animate_chars?;
        let SequenceTable::Decoded(table) = skeleton.sequence_table() else {
            return None;
        };
        super::cast::can_animate_ids(hash, chars)
            .into_iter()
            .find_map(|id| run_of(table, id))
            .map(|run| run.base)
    }

    /// State `state`'s descriptor, if the tables hold it.
    #[must_use]
    pub fn descriptor(&self, state: CharAnimation) -> Option<&StateDescriptor> {
        self.states.get(usize::from(state))
    }

    /// The run `state` resolved to, if any.
    #[must_use]
    pub fn run(&self, state: CharAnimation) -> Option<SequenceRun> {
        self.runs
            .iter()
            .find(|(held, _)| *held == state)
            .map(|(_, run)| *run)
    }

    /// How many states resolved.
    #[must_use]
    pub fn len(&self) -> usize {
        self.runs.len()
    }

    /// Whether no state resolved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }
}

/// One state's init loop: for each of `hashes` (primary, then
/// fallback; `u32::MAX` skipped), attempts `0..SEQ_FALLBACKS` through
/// `fallbacks`, each over the wield's slots (state 44's attempt 0: its own
/// slot only); the first id the table holds.
fn resolve_state(
    table: &[Sequence],
    state: CharAnimation,
    hashes: [u32; 2],
    wield: u8,
    tables: &AnimationTables,
) -> Option<SequenceRun> {
    let fallbacks = &tables.fallbacks;
    hashes
        .into_iter()
        .filter(|&h| h != u32::MAX)
        .flat_map(|hash| {
            (0..SEQ_FALLBACKS)
                .filter_map(move |attempt| Some((fallbacks.get(hash, attempt)?, attempt)))
        })
        .flat_map(|(hash, attempt)| {
            // State 44's first attempt tries its own slot only.
            let own_only = state == OWN_SLOT_ONLY && attempt == 0;
            tables
                .slot_order(wield, own_only)
                .into_iter()
                .filter_map(move |s| tables.sequence_id(hash, s))
        })
        .find_map(|id| run_of(table, id))
}

/// The run of sequences carrying `id`. The table is sorted by id
/// (the model's sequence set binary-searches it), so the run is adjacent.
fn run_of(table: &[Sequence], id: u32) -> Option<SequenceRun> {
    let start = table.partition_point(|s| s.id() < id);
    let len = table
        .get(start..)?
        .iter()
        .take_while(|s| s.id() == id)
        .count();
    Some(SequenceRun {
        base: u32::try_from(start).ok()?,
        variants: u32::try_from(len).ok().filter(|&n| n > 0)?,
    })
}

/// One agent's animation: its state, the sequence playing, and its clock.
///
/// The world model chooses the state (`crate::world::movement_animation`, in
/// the snapshot row; [`IDLE`] when standing) and [`AgentAnimator::update`]
/// takes it; a change of state installs its sequence at its start (the animation set then
/// the animation update). The clock runs at the authored rate: the
/// one-argument animation set passes `INFINITY`, so the rate is `1.0`.
///
/// **The variant roll is deterministic here.** The client re-rolls
/// `Rand % variants` on every resolve; Eden steps a per-agent counter
/// instead so a shot is a function of its inputs.
///
/// **Transitions** ([`AgentAnimator::select`]):
/// the per-frame selection goes through the character view's advance priority gate
/// and every sequence change through the model's cross-fade ([`CrossFade`]).
#[derive(Debug, Clone, PartialEq)]
pub struct AgentAnimator {
    state: Option<CharAnimation>,
    /// The agent flags the states set and hold.
    flags: u32,
    current: Option<Clip>,
    fade: CrossFade,
    /// This frame's outgoing-clip weight (the time advance's answer).
    blend: f32,
    roll: u32,
    substituted: u32,
    /// Seconds on this animator's clock (the trigger queue's time); started
    /// again from zero past [`ANIMATOR_CLOCK_REBASE_SECONDS`].
    now: f32,
    /// Queued footstep triggers (type 10): when, and the payload (`0` from
    /// event tag 2, `1` from tag 6).
    pending: Vec<(f32, u8)>,
    /// The footsteps that fired in the last frame, in order.
    fired: Vec<u8>,
    /// The playback rate the animation set computed for the installed sequence
    /// (`1.0` at the authored speed).
    rate: f32,
    /// The pending trigger 5 of a spell warmup ([`super::cast`]): when (this
    /// clock), the release state and its sequence.
    release: Option<(f32, CharAnimation, Option<u32>)>,
    /// The pending trigger 4 of a padded attack ([`super::attack`]):
    /// the end-of-pad trigger's time, state and sequence.
    pad_end: Option<(f32, CharAnimation, Option<u32>)>,
    /// The pending stun recovery trigger ([`super::stun`]): when, the
    /// get-up's sequence and its play length.
    stun_recovery: Option<(f32, u32, f32)>,
    /// The corpse flag ([`super::death`]); every default request answers
    /// [`super::death::CORPSE_STATE`].
    corpse: bool,
    /// An end trigger or fizzle asked for the default animation:
    /// the next [`AgentAnimator::select`] installs the requested state.
    to_default: bool,
    /// The sound windows of the last frame:
    /// the sequence and `[from, to)` ticks after its window's start.
    sound_windows: Vec<(u32, i32, i32)>,
    /// The emote id the playing emote state was installed with
    /// ([`AgentAnimator::emote`]), `None` after any other install.
    emote_code: Option<u32>,
    /// A sequence installed by index ([`AgentAnimator::set_sequence_index`],
    /// a UI doll's): no state drives the model, so [`AgentAnimator::select`]
    /// only runs its clock.
    pinned: bool,
    /// The model's deformers ([`super::deformer`]).
    deformers: super::deformer::Deformers,
}

/// The emote action's state for a one-shot emote, and the state whose
/// priority gates every emote (`PRIO[current] <= PRIO[12]`).
pub const EMOTE_STATE: CharAnimation = 0xc;
/// The pick-up action's state: the pick-up (`0x21`), played while the
/// current state's priority is below its own.
pub const PICKUP_STATE: CharAnimation = 0x21;
/// The emote action's state for a looping emote (flags `& 0x10`).
pub const EMOTE_LOOP_STATE: CharAnimation = 0xd;
/// A starting cinematic sequence's one-shot state, and the state whose priority
/// gates it.
pub const CINEMATIC_STATE: CharAnimation = 0x3b;
/// A starting cinematic sequence's looping state.
pub const CINEMATIC_LOOP_STATE: CharAnimation = 0x3c;
pub use crate::casting::EMOTE_FLAG_LOOP;
/// With [`EMOTE_FLAG_LOOP`]: the same emote already playing is left alone.
pub const EMOTE_FLAG_KEEP_SAME: u32 = 0x8;

/// The contact hit's flinch state (`0x35`): the sequence the lookup gives
/// it is blended, never installed.
pub const FLINCH_STATE: CharAnimation = 0x35;
/// The flinch state under status bit [`STATUS_FLINCH_ALT`] (`0x36`).
pub const FLINCH_STATE_ALT: CharAnimation = 0x36;
/// The status bit (`0x4000`) that picks [`FLINCH_STATE_ALT`] (also the default
/// select's state-0 posture bit).
pub const STATUS_FLINCH_ALT: u32 = 0x4000;
/// Agent flag `0x10`: held by states 55–58 (the knockdown chain, the
/// descriptors from `0x37`); no flinch while it is set.
pub const AGENT_FLAG_NO_FLINCH: u32 = 0x10;
/// The contact hit's sequence-blend arguments for a plain hit:
/// blend, rise, fall (seconds) and ratio.
pub const FLINCH: (f32, f32, f32, f32) = (0.25, 0.05, 0.2, 0.5);
/// The same for a critical hit (`flags & 1`).
pub const FLINCH_CRITICAL: (f32, f32, f32, f32) = (0.4, 0.1, 0.3, 0.8);

/// Model triggers 2 and 6: the sequence events the animation update schedules
/// trigger 10 (the footstep trigger) on, with payloads 0 and 1.
const FOOTSTEP_EVENTS: [(u8, u8); 2] = [(2, 0), (6, 1)];
/// Agent flag `0x80`: an install drops the queued footsteps first.
pub const AGENT_FLAG_DROP_FOOTSTEPS: u32 = 0x80;

/// The animator's clock, seconds (about 9 h), at which the next frame starts
/// it again from zero: its f32 step there is 3.9 ms, so a 500 fps frame still
/// moves it; at twice that a 300 fps frame no longer would.
const ANIMATOR_CLOCK_REBASE_SECONDS: f32 = 32_768.0;

/// The state before the first animation set: none (`0x3f`; the agent-flags step
/// clears no held flags from it).
pub const NO_STATE: CharAnimation = 0x3f;
/// Agent flag `8`, held by every movement and turn state (17–32): while it
/// is set, a standing agent's stationary arm runs.
pub const AGENT_FLAG_STATIONARY_ARM: u32 = 0x8;
/// Agent flag `4`, refreshed on every install to "the state loops": an install
/// of the sequence already playing is skipped while it is set.
pub const AGENT_FLAG_LOOPING: u32 = 0x4;

/// The agent-flags step `(from, to)` applied to the
/// agent flags `old`: `to`'s held and set flags on, `from`'s held flags and
/// (unless `to` keeps it) [`AGENT_FLAG_KEPT`] off.
fn agent_flags(set: &AnimationSet, from: CharAnimation, to: CharAnimation, old: u32) -> u32 {
    let to_d = set.descriptor(to);
    let on = to_d.map_or(0, |d| d.set | d.held);
    let kept_off = !to_d.map_or(0, |d| d.keep) & AGENT_FLAG_KEPT;
    let off = if from == NO_STATE {
        kept_off
    } else {
        set.descriptor(from).map_or(0, |d| d.held) | kept_off
    };
    on | (old & !off)
}

impl AgentAnimator {
    /// A fresh animator; `seed` spreads the variant choice across agents.
    #[must_use]
    pub fn new(seed: u32) -> Self {
        Self {
            state: None,
            flags: 0,
            current: None,
            fade: CrossFade::default(),
            blend: 0.0,
            roll: seed,
            substituted: 0,
            now: 0.0,
            pending: Vec::new(),
            fired: Vec::new(),
            rate: 1.0,
            release: None,
            pad_end: None,
            stun_recovery: None,
            corpse: false,
            to_default: false,
            sound_windows: Vec::new(),
            emote_code: None,
            pinned: false,
            deformers: super::deformer::Deformers::default(),
        }
    }

    /// The model's deformers.
    #[must_use]
    pub const fn deformers(&self) -> &super::deformer::Deformers {
        &self.deformers
    }

    /// The model's deformers, to add, remove or place one.
    pub const fn deformers_mut(&mut self) -> &mut super::deformer::Deformers {
        &mut self.deformers
    }

    /// The model's sequence-index set `(model, index, flags)`
    /// on a model no agent
    /// state drives: the UI doll's (the UI's animation sequence select,
    /// [`super::pregame_idle::select_animation_sequence`]). Sequence `index`
    /// becomes the current clip under `flags` (cross-faded unless
    /// `SEQUENCE_FLAG_NO_CROSSFADE`), and from now on [`Self::select`] only
    /// advances its clock (the model's animate). A sequence of an additional file
    /// the model did not load, or one with no window, installs nothing.
    pub fn set_sequence_index(
        &mut self,
        set: &AnimationSet,
        skeleton: &Skeleton<'_>,
        index: u32,
        flags: u32,
    ) {
        self.pinned = true;
        self.state = None;
        self.to_default = false;
        self.release = None;
        self.pad_end = None;
        self.emote_code = None;
        self.rate = 1.0;
        let clip = skeleton.sequence(index).and_then(|s| {
            let play = if s.is_local() {
                SequencePlayback::start(s, flags)
            } else if set.plays_file(s.animation_file()) {
                SequencePlayback::start_additional(s, flags)
            } else {
                None
            }?;
            Some(Clip {
                sequence: index,
                flags,
                play,
            })
        });
        match clip {
            Some(clip) => self.fade.set_sequence(&mut self.current, clip),
            None => self.current = None,
        }
    }

    /// The character view's emote action for the
    /// emote `emote` (a model sequence id), `variant` and `flags`
    /// ([`crate::casting::CastView::Emote`]):
    ///
    /// - nothing unless `PRIO[current] <= PRIO[`[`EMOTE_STATE`]`]`;
    /// - [`EMOTE_LOOP_STATE`] under [`EMOTE_FLAG_LOOP`], else
    ///   [`EMOTE_STATE`]; a looping emote already playing the same id is
    ///   left alone under [`EMOTE_FLAG_KEEP_SAME`];
    /// - the sequence is the sequence index of `(model, emote, variant)`:
    ///   the run of `emote` in the model's sorted table
    ///   (the model's sequence count), one variant as is,
    ///   `variant ≠ 0` → `(variant − 1) % count`, else a roll;
    /// - the animation set `(state, emote, seq, INFINITY)`; a model without the
    ///   emote returns to its default animation.
    ///
    /// The dancer table and the class link effects of flags `1`/`2`/`4`
    /// (the collector dancers, added links) are [`super::emote_effects`]'s,
    /// between [`Self::emote_admits`] and [`Self::play_emote`].
    pub fn emote(
        &mut self,
        set: &AnimationSet,
        skeleton: &Skeleton<'_>,
        emote: u32,
        (variant, flags): (u32, u32),
    ) {
        if self.emote_admits(set, emote, flags) {
            self.play_emote(set, skeleton, emote, (variant, flags));
        }
    }

    /// The emote action's two gates: `PRIO[current] <= PRIO[`
    /// [`EMOTE_STATE`]`]`, and not a looping [`EMOTE_FLAG_KEEP_SAME`] of
    /// the emote already playing.
    #[must_use]
    pub fn emote_admits(&self, set: &AnimationSet, emote: u32, flags: u32) -> bool {
        let prio = |s| set.descriptor(s).map(|d| d.priority);
        if let (Some(current), Some(gate)) = (self.state.and_then(prio), prio(EMOTE_STATE))
            && current > gate
        {
            return false;
        }
        let looped = flags & EMOTE_FLAG_LOOP != 0;
        !(looped && flags & EMOTE_FLAG_KEEP_SAME != 0 && self.emote_code == Some(emote))
    }

    /// [`Self::emote`] past its gates: the animation set of `emote` (the one
    /// [`super::emote_effects`] chose to play).
    pub fn play_emote(
        &mut self,
        set: &AnimationSet,
        skeleton: &Skeleton<'_>,
        emote: u32,
        (variant, flags): (u32, u32),
    ) {
        let looped = flags & EMOTE_FLAG_LOOP != 0;
        let state = if looped {
            EMOTE_LOOP_STATE
        } else {
            EMOTE_STATE
        };
        let Some(sequence) = self.sequence_index(skeleton, emote, variant) else {
            // The sequence index answered -1: the default animation.
            self.to_default = true;
            return;
        };
        self.install_chosen(set, skeleton, state, Some(sequence), f32::INFINITY);
        self.emote_code = Some(emote);
    }

    /// The sequence index `(model, id, variant)`:
    /// the run of `id` in the model's sorted table; one
    /// variant as is, `variant != 0` -> `(variant - 1) % count`, else a roll.
    /// `None` is the client's `-1`.
    fn sequence_index(&mut self, skeleton: &Skeleton<'_>, id: u32, variant: u32) -> Option<u32> {
        let run = match skeleton.sequence_table() {
            SequenceTable::Decoded(table) => run_of(table, id),
            SequenceTable::Unreachable { .. } => None,
        }?;
        Some(if run.variants == 1 {
            run.base
        } else if let Some(n) = variant.checked_sub(1) {
            run.base
                .saturating_add(n.checked_rem(run.variants).unwrap_or(0))
        } else {
            let seq = pick(run, self.roll);
            self.roll = self.roll.wrapping_add(1);
            seq
        })
    }

    /// A cinematic's statements 50-53, a cinematic sequence starting `(agent,
    /// anim, loop, offset)`:
    ///
    /// - nothing unless `PRIO[current] <= PRIO[`[`CINEMATIC_STATE`]`]`;
    /// - the sequence is the sequence index of `(model, anim, offset)` (as an
    ///   emote's: `offset 0` rolls); `-1` does **nothing** (unlike an emote);
    /// - the state [`CINEMATIC_LOOP_STATE`] with `looped`, else
    ///   [`CINEMATIC_STATE`]; the sequence, `anim` and speed 1.0 are installed.
    ///   Assumed: no time limit (`INFINITY`, as an emote's); the state's own
    ///   behaviour ends a one-shot.
    pub fn cinematic_sequence(
        &mut self,
        set: &AnimationSet,
        skeleton: &Skeleton<'_>,
        anim: u32,
        (looped, offset): (bool, u32),
    ) {
        let prio = |s| set.descriptor(s).map(|d| d.priority);
        if let (Some(current), Some(gate)) = (self.state.and_then(prio), prio(CINEMATIC_STATE))
            && current > gate
        {
            return;
        }
        let Some(sequence) = self.sequence_index(skeleton, anim, offset) else {
            return;
        };
        let state = if looped {
            CINEMATIC_LOOP_STATE
        } else {
            CINEMATIC_STATE
        };
        self.install_chosen(set, skeleton, state, Some(sequence), f32::INFINITY);
        self.emote_code = Some(anim);
    }

    /// Statement 54, stopping the cinematic sequence: only a looping cinematic
    /// sequence ([`CINEMATIC_LOOP_STATE`]) goes back to the default animation
    /// (the default animation, `INFINITY`).
    pub fn cinematic_sequence_stop(&mut self) {
        if self.state == Some(CINEMATIC_LOOP_STATE) {
            self.to_default = true;
        }
    }

    /// The last frame's sound windows: `(sequence, from, to)`,
    /// ticks after the sequence window's start, `to` exclusive.
    #[must_use]
    pub fn sound_windows(&self) -> &[(u32, i32, i32)] {
        &self.sound_windows
    }

    /// The model half of the spell warmup action ([`super::cast`] module
    /// docs) for a warmup of `duration` seconds: the release and loop
    /// states, the skill's own animation hashes, the timing against the
    /// release's trigger-1 event.
    pub fn spell_warmup(
        &mut self,
        set: &AnimationSet,
        skeleton: &Skeleton<'_>,
        warmup: &super::cast::Warmup,
    ) {
        use super::cast;
        if !cast::animates(warmup.duration) {
            return;
        }
        let (release, looped) = cast::cast_states(
            warmup.duration,
            warmup.foreign_target,
            warmup.kind,
            warmup.flags,
        );
        // The skill's two animation hashes in turn (the can-animate lookup), else the
        // sequence lookup with its variant roll.
        let custom = warmup
            .animations
            .iter()
            .find_map(|&hash| set.can_animate(skeleton, hash));
        let sequence = custom.or_else(|| {
            let seq = pick(set.run(release)?, self.roll);
            self.roll = self.roll.wrapping_add(1);
            Some(seq)
        });
        let offset = sequence.and_then(|s| skeleton.sequence_trigger(s, cast::RELEASE_TRIGGER));
        let (rem, long) = cast::loop_remainder(warmup.duration, offset);
        if long {
            self.install(set, skeleton, looped);
            self.release = Some((self.now + rem, release, sequence));
        } else {
            let natural = sequence
                .and_then(|s| skeleton.sequence(s))
                .map_or(1.0, sequence_seconds);
            let requested = cast::scaled_duration(natural, warmup.duration, offset);
            self.install_chosen(set, skeleton, release, sequence, requested);
        }
    }

    /// The model half of the attack warmup action /
    /// the skill warmup's attack-skill arm ([`super::attack`]
    /// module docs): the state, the sequence, then the attack warmup's stretch
    /// or pad. Returns what was played (the swing's debug line).
    pub fn attack_warmup(
        &mut self,
        set: &AnimationSet,
        skeleton: &Skeleton<'_>,
        attack: &super::attack::Attack,
    ) -> super::attack::Swing {
        use super::attack;
        let resolved = if attack.dual {
            attack::DUAL_ATTACK_STATE
        } else if attack.skill.is_none() && self.flags & attack::AGENT_FLAG_ALT_ATTACK != 0 {
            attack::ALT_ATTACK_STATE
        } else {
            attack::ATTACK_STATE
        };
        let installed = if attack.skill.is_some() {
            super::cast::ATTACK_SKILL_STATE
        } else {
            resolved
        };
        // An attack skill's two animation hashes in turn (the can-animate lookup),
        // else the sequence lookup with its variant roll.
        let custom = attack
            .skill
            .and_then(|hashes| hashes.iter().find_map(|&h| set.can_animate(skeleton, h)));
        let sequence = custom.or_else(|| {
            let seq = pick(set.run(resolved)?, self.roll);
            self.roll = self.roll.wrapping_add(1);
            Some(seq)
        });
        let offset = sequence.and_then(|s| skeleton.sequence_trigger(s, attack::HIT_TRIGGER));
        let natural = sequence
            .and_then(|s| skeleton.sequence(s))
            .map_or(0.0, sequence_seconds);
        let play = attack::attack_play(attack.duration, attack.dual, offset, natural);
        match play {
            attack::AttackPlay::Scaled { duration } => {
                self.install_chosen(set, skeleton, installed, sequence, duration);
            }
            attack::AttackPlay::Padded { after } => {
                self.install(set, skeleton, attack::PAD_STATE);
                self.pad_end = Some((self.now + after, installed, sequence));
            }
        }
        attack::Swing {
            natural,
            offset,
            play,
        }
    }

    /// The model half of the pick-up action: while
    /// `PRIO[current] < PRIO[`[`PICKUP_STATE`]`]`, the animation set `(0x21,
    /// sequence of (wield, 0x21), INFINITY)`; its end (end trigger 33)
    /// returns to the default animation. **Not here**: the trigger
    /// `0x10` it schedules at the sequence's pick-up event
    /// over the rate, which takes the item off the ground
    /// (the item agent's pick-up trigger).
    pub fn pickup(&mut self, set: &AnimationSet, skeleton: &Skeleton<'_>) {
        let prio = |s| set.descriptor(s).map(|d| d.priority);
        if let (Some(current), Some(gate)) = (self.state.and_then(prio), prio(PICKUP_STATE))
            && current >= gate
        {
            return;
        }
        self.install(set, skeleton, PICKUP_STATE);
    }

    /// The character view's class override's animation on its new
    /// model:
    /// the animation set of [`super::class_override::OVERRIDE_STATE`] when the
    /// table has that state; else the default animation, which a fresh
    /// animator selects anyway. `true` when state 15 was installed.
    pub fn class_override(&mut self, set: &AnimationSet, skeleton: &Skeleton<'_>) -> bool {
        use super::class_override::OVERRIDE_STATE;
        if set.run(OVERRIDE_STATE).is_none() {
            return false;
        }
        self.install(set, skeleton, OVERRIDE_STATE);
        true
    }

    /// The contact hit's flinch on the victim: unless the
    /// agent is a corpse or its flags hold [`AGENT_FLAG_NO_FLINCH`], the
    /// sequence of (wield, [`FLINCH_STATE_ALT`] under status `0x4000`, else
    /// [`FLINCH_STATE`]) (a variant rolled) blended over the playing animation
    /// by the model's sequence blend — [`FLINCH_CRITICAL`] for a critical hit,
    /// else [`FLINCH`]. The state does not change. Returns the sequence
    /// blended, `None` when nothing was (a model without the state, a blend
    /// still running).
    pub fn flinch(
        &mut self,
        set: &AnimationSet,
        skeleton: &Skeleton<'_>,
        critical: bool,
        status: u32,
    ) -> Option<u32> {
        if self.corpse || self.flags & AGENT_FLAG_NO_FLINCH != 0 {
            return None;
        }
        let state = if status & STATUS_FLINCH_ALT != 0 {
            FLINCH_STATE_ALT
        } else {
            FLINCH_STATE
        };
        let index = pick(set.run(state)?, self.roll);
        self.roll = self.roll.wrapping_add(1);
        let sequence = skeleton.sequence(index)?;
        let play = if sequence.is_local() {
            SequencePlayback::start(sequence, 0)
        } else if set.plays_file(sequence.animation_file()) {
            SequencePlayback::start_additional(sequence, 0)
        } else {
            None
        }?;
        let (blend, rise, fall, ratio) = if critical { FLINCH_CRITICAL } else { FLINCH };
        let clip = Clip {
            sequence: index,
            flags: 0,
            play,
        };
        self.fade
            .blend_sequence(clip, BlendTicks::from_seconds(blend, rise, fall), ratio)
            .then_some(index)
    }

    /// Whether a flinch (or any merge blend) is still drawn over the clip.
    #[must_use]
    pub const fn is_blending(&self) -> bool {
        self.fade.is_merging()
    }

    /// The model half of the attack fizzle action:
    /// the pending pad end goes; an attack (41–44) or its pad (35) returns to
    /// the default animation.
    pub fn attack_fizzle(&mut self) {
        use super::attack;
        self.pad_end = None;
        if self.state.is_some_and(|s| {
            (attack::ATTACK_STATE..=attack::ALT_ATTACK_STATE).contains(&s) || s == attack::PAD_STATE
        }) {
            self.to_default = true;
        }
    }

    /// The death status update's dead arm and the fall the action queue installs
    /// ([`super::death`] module docs): the corpse flag on, the death state
    /// at the authored rate. **Eden's**: a pending release or pad end is
    /// dropped (the client's action flush empties the action queue, not
    /// the trigger queue; a pad end would swing the corpse).
    pub fn death(&mut self, set: &AnimationSet, skeleton: &Skeleton<'_>) {
        self.corpse = true;
        self.release = None;
        self.pad_end = None;
        self.stun_recovery = None;
        self.install(set, skeleton, super::death::DEATH_STATE);
    }

    /// The stun effect of a knockdown lasting `duration` seconds
    /// ([`super::stun`] module docs): the fall, then the get-up timed to
    /// end with the stun; a knockdown while down only re-times the get-up.
    pub fn stun(&mut self, set: &AnimationSet, skeleton: &Skeleton<'_>, duration: f32) {
        use super::stun::{DOWN_STATE, FALL_STATE, RECOVERY_STATE, timing};
        let prio = |s| set.descriptor(s).map(|d| d.priority);
        if let (Some(current), Some(gate)) = (self.state.and_then(prio), prio(FALL_STATE))
            && current > gate
        {
            return;
        }
        let fall = set.run(FALL_STATE).map(|run| pick(run, self.roll));
        let recovery = set.run(RECOVERY_STATE).map(|run| pick(run, self.roll));
        self.roll = self.roll.wrapping_add(1);
        let (Some(fall), Some(recovery)) = (fall, recovery) else {
            self.install_chosen(set, skeleton, RECOVERY_STATE, recovery, duration);
            return;
        };
        let seconds = |s| skeleton.sequence(s).map_or(0.0, sequence_seconds);
        let (fall_length, recovery_length) = timing(duration, seconds(fall), seconds(recovery));
        let down = self.flags & AGENT_FLAG_NO_FLINCH != 0
            && matches!(self.state, Some(FALL_STATE | DOWN_STATE));
        if !down {
            self.install_chosen(set, skeleton, FALL_STATE, Some(fall), fall_length);
        }
        self.flags |= AGENT_FLAG_NO_FLINCH;
        let at = self.now + (duration - recovery_length).max(0.0);
        self.stun_recovery = Some((at, recovery, recovery_length));
    }

    /// The death status update's alive arm: the corpse flag off, the get-up.
    pub fn resurrect(&mut self, set: &AnimationSet, skeleton: &Skeleton<'_>) {
        self.corpse = false;
        self.install(set, skeleton, super::death::RESURRECT_STATE);
    }

    /// Whether the corpse flag is set.
    #[must_use]
    pub const fn is_corpse(&self) -> bool {
        self.corpse
    }

    /// The default animation select's answer for `requested` (the view's
    /// movement or turn state, `None` standing): the corpse state under the
    /// corpse flag, else the request or [`IDLE`].
    const fn default_state(&self, requested: Option<CharAnimation>) -> CharAnimation {
        if self.corpse {
            super::death::CORPSE_STATE
        } else if let Some(state) = requested {
            state
        } else {
            IDLE
        }
    }

    /// The model half of the spell fizzle action (`spell`) or
    /// the skill fizzle action: the default animation comes back
    /// ([`super::cast`] module docs).
    pub fn fizzle(&mut self, spell: bool) {
        use super::cast;
        if spell {
            self.release = None;
            if self.flags & cast::AGENT_FLAG_ACTION != 0 {
                self.to_default = true;
            }
        } else {
            // An attack skill stopped while it still winds up does not swing later.
            self.pad_end = None;
            if self.state == Some(cast::ATTACK_SKILL_STATE) {
                self.to_default = true;
            }
        }
    }

    /// The view's wield step's tail once the wield
    /// changed: while the state is 2 or 3, the default animation with the new
    /// wield's sequence — the next [`AgentAnimator::select`] installs the
    /// default state from the new wield's set. Any other state keeps its
    /// sequence until it ends.
    pub fn wield_changed(&mut self) {
        if self.state.is_some_and(|s| s & !WIELD_REDRAW_BIT == IDLE) {
            self.to_default = true;
        }
    }

    /// The footsteps (the footstep trigger's payload: 0 or 1) the
    /// last [`AgentAnimator::select`] / [`AgentAnimator::update`] fired.
    #[must_use]
    pub fn footsteps(&self) -> &[u8] {
        &self.fired
    }

    /// The animation update's footstep half: drop the queue under
    /// [`AGENT_FLAG_DROP_FOOTSTEPS`], then queue trigger 10 at each footstep
    /// event of `sequence`, `at` seconds being the install.
    fn schedule_footsteps(&mut self, skeleton: &Skeleton<'_>, sequence: Option<u32>, at: f32) {
        if self.flags & AGENT_FLAG_DROP_FOOTSTEPS != 0 {
            self.pending.clear();
        }
        let Some(sequence) = sequence else {
            return;
        };
        for (event, payload) in FOOTSTEP_EVENTS {
            if let Some(offset) = skeleton.sequence_trigger(sequence, event) {
                self.pending.push((at + offset, payload));
            }
        }
    }

    /// The state last selected.
    #[must_use]
    pub const fn state(&self) -> Option<CharAnimation> {
        self.state
    }

    /// The sequence index playing, or `None` for the rest pose.
    #[must_use]
    pub fn sequence(&self) -> Option<u32> {
        self.current.map(|c| c.sequence)
    }

    /// The outgoing clip's sequence while a cross-fade still draws it
    /// ([`AgentAnimator::blend`]).
    #[must_use]
    pub fn outgoing_sequence(&self) -> Option<u32> {
        self.blend().and(self.fade.old().map(|c| c.sequence))
    }

    /// The tick to pose at, or `None` for the rest pose.
    #[must_use]
    pub fn tick(&self) -> Option<i32> {
        self.current.map(|c| c.play.tick())
    }

    /// The installed sequence's playback rate (`1.0` at the authored speed).
    #[must_use]
    pub const fn rate(&self) -> f32 {
        self.rate
    }

    /// The agent flags as the states left them.
    #[must_use]
    pub const fn agent_flags(&self) -> u32 {
        self.flags
    }

    /// The outgoing clip to blend in this frame: its tick and weight
    /// (the double animate's `w`), or `None` to draw the current clip alone.
    #[must_use]
    pub fn blend(&self) -> Option<(i32, f32)> {
        if self.blend == 0.0 {
            return None;
        }
        self.fade.old().map(|old| (old.play.tick(), self.blend))
    }

    /// One frame of the character view's advance selector
    /// for `requested` — the 8-way or turn
    /// state the view picked, `None` standing without a turn — then the
    /// clock and the cross-fade by `dt` seconds:
    ///
    /// - a requested state replaces the current one only when it differs and
    ///   `PRIO[current] <= PRIO[requested]`;
    /// - standing, the stationary arm sets [`IDLE`] at once, but only while
    ///   the agent flags hold [`AGENT_FLAG_STATIONARY_ARM`].
    ///
    /// The first frame installs at once (the constructor's animation set). Without
    /// the tables' descriptors there is no gate: a change installs.
    pub fn select(
        &mut self,
        set: &AnimationSet,
        skeleton: &Skeleton<'_>,
        requested: Option<CharAnimation>,
        dt: f32,
    ) {
        // A sequence installed by index plays on, whatever is asked.
        if self.pinned {
            self.advance(set, skeleton, dt);
            return;
        }
        // Under the corpse flag the selector answers the corpse state even
        // for a moving agent.
        let requested = if self.corpse {
            requested.map(|_| super::death::CORPSE_STATE)
        } else {
            requested
        };
        let next = match (self.state, requested) {
            (None, r) => Some(self.default_state(r)),
            // The default animation asked for by an
            // end trigger or a fizzle: no gate.
            (Some(_), r) if self.to_default => Some(self.default_state(r)),
            (Some(cur), Some(new)) => {
                let prio = |s| set.descriptor(s).map(|d| d.priority);
                let gate = match (prio(cur), prio(new)) {
                    (Some(c), Some(n)) => c <= n,
                    _ => true,
                };
                (new != cur && gate).then_some(new)
            }
            (Some(cur), None) => {
                let arm = match set.descriptor(cur) {
                    Some(_) => self.flags & AGENT_FLAG_STATIONARY_ARM != 0,
                    None => cur != IDLE,
                };
                arm.then_some(self.default_state(None))
            }
        };
        if let Some(state) = next {
            self.install(set, skeleton, state);
        }
        self.advance(set, skeleton, dt);
    }

    /// How many installs played another state's sequence because the chosen
    /// one lives in an additional animation file.
    #[must_use]
    pub const fn substituted(&self) -> u32 {
        self.substituted
    }

    /// One frame: install `state` if it changed, then advance the clock by
    /// `dt` seconds.
    pub fn update(
        &mut self,
        set: &AnimationSet,
        skeleton: &Skeleton<'_>,
        state: CharAnimation,
        dt: f32,
    ) {
        if self.state != Some(state) {
            self.install(set, skeleton, state);
        }
        self.advance(set, skeleton, dt);
    }

    /// The clock and the cross-fade by `dt` seconds (the time advance), then
    /// the idle re-roll at a wrap.
    fn advance(&mut self, set: &AnimationSet, skeleton: &Skeleton<'_>, dt: f32) {
        self.sound_windows.clear();
        // The client's frame advance runs the trigger queue
        // before the agents' render: a release or swing due this frame
        // installs before its time advance, so the frame draws it fading in
        // at its rate, never alone at the last frame's weight.
        self.rebase_clock();
        self.now += dt.max(0.0);
        self.fire_release(set, skeleton);
        // The model is handed `elapsed · rate`.
        let ticks = i32::try_from(seconds_to_ticks(dt.max(0.0) * self.rate)).unwrap_or(i32::MAX);
        // The time advance's deformer loop.
        self.deformers.advance(ticks);
        let Some(cur) = self.current else {
            self.blend = 0.0;
            self.fire_footsteps();
            return;
        };
        let end = skeleton
            .sequence(cur.sequence)
            .map_or(i64::MAX, |s| i64::from(s.end()));
        let overshoot = i64::from(cur.play.tick())
            .saturating_add(i64::from(ticks))
            .saturating_sub(end);
        let wrapped = overshoot >= 0;
        self.blend = self.fade.animate_time(&mut self.current, skeleton, ticks);
        self.note_sound_windows(skeleton, cur);
        // The end trigger: 8–11, 14–16, the pick-up
        // (33), the get-up (34), 41–52 and 55 end in
        // the default animation (41–52's alert not
        // modelled); the next `select` installs it. 62 (the death fall)
        // installs nothing.
        if let Some(state) = self.state
            && wrapped
            && matches!(
                state,
                8..=11
                    | 14..=16
                    | PICKUP_STATE
                    | super::death::RESURRECT_STATE
                    | 41..=52
                    | 55
                    | super::stun::RECOVERY_STATE
            )
        {
            self.to_default = true;
        }
        // End trigger 0x38 (the end of the stun fall): lying down, unless a
        // state above it came in.
        if self.state == Some(super::stun::FALL_STATE) && wrapped {
            let prio = |s| set.descriptor(s).map(|d| d.priority);
            let gate = match (prio(super::stun::FALL_STATE), prio(super::stun::DOWN_STATE)) {
                (Some(c), Some(n)) => c <= n,
                _ => true,
            };
            if gate {
                self.install(set, skeleton, super::stun::DOWN_STATE);
                self.blend = self.fade.weight_now();
            }
        }
        // End trigger 12 (a one-shot emote) re-runs the stationary arm:
        // the default animation; 13 (a looping emote) replays the same
        // sequence with the same code, no re-roll.
        // The end trigger fires from the trigger queue (type 3) before the next
        // frame's time advance; the clip reached its end in this one. So this
        // frame draws the clip as it ended (the fade's outgoing clip at its
        // start weight) and the next one fades, as the idle re-roll below.
        if let Some(state) = self.state
            && wrapped
        {
            if state == EMOTE_STATE {
                self.to_default = true;
            } else if state == EMOTE_LOOP_STATE {
                let code = self.emote_code;
                let sequence = self.sequence();
                let before = self.current;
                self.install_chosen(set, skeleton, state, sequence, f32::INFINITY);
                self.emote_code = code;
                if self.current != before {
                    self.blend = self.fade.weight_now();
                }
            }
        }
        // The end trigger's movement states restart in place, and the restart's
        // animation update queues the next cycle's footsteps from the wrap.
        if let Some(state) = self.state
            && wrapped
            && matches!(state, 17..=20 | 24..=30)
        {
            #[expect(clippy::cast_precision_loss, reason = "a frame's ticks")]
            let late = overshoot as f32 * TICK_SECONDS;
            let sequence = self.sequence();
            self.schedule_footsteps(skeleton, sequence, self.now - late);
        }
        // A looping sequence reached its end. Idle states re-resolve on their
        // end trigger (end triggers 0..=2): the variant is re-rolled.
        // Movement states restart in place with the same sequence, which the
        // wrap is. Eden re-rolls inside this frame, so the fade it starts is
        // drawn at its start weight now.
        // The cast loops (end triggers 35–40) re-resolve the same way while
        // they are current.
        if let Some(state) = self.state
            && wrapped
            && matches!(state, 0..=2 | 35..=40 | super::stun::DOWN_STATE)
            && set.run(state).is_some_and(|run| run.variants > 1)
        {
            self.install(set, skeleton, state);
            self.blend = self.fade.weight_now();
        }
        self.fire_footsteps();
    }

    /// An f32 clock grows coarse as it runs (after about 18 hours a 300 fps
    /// frame's `dt` no longer moves it): past [`ANIMATOR_CLOCK_REBASE_SECONDS`]
    /// it starts again from zero, every queued trigger kept the same time
    /// ahead.
    fn rebase_clock(&mut self) {
        if self.now < ANIMATOR_CLOCK_REBASE_SECONDS {
            return;
        }
        let shift = self.now;
        self.now = 0.0;
        for (at, _) in &mut self.pending {
            *at -= shift;
        }
        for at in [
            self.release.as_mut().map(|r| &mut r.0),
            self.pad_end.as_mut().map(|p| &mut p.0),
            self.stun_recovery.as_mut().map(|s| &mut s.0),
        ]
        .into_iter()
        .flatten()
        {
            *at -= shift;
        }
    }

    /// Trigger 5 once due: the animation set `(release, code, seq, INFINITY)`.
    /// Trigger 4 (the end-of-pad trigger) the same way.
    fn fire_release(&mut self, set: &AnimationSet, skeleton: &Skeleton<'_>) {
        if let Some((at, state, sequence)) = self.release
            && at <= self.now
        {
            self.release = None;
            self.install_chosen(set, skeleton, state, sequence, f32::INFINITY);
        }
        if let Some((at, state, sequence)) = self.pad_end
            && at <= self.now
        {
            self.pad_end = None;
            self.install_chosen(set, skeleton, state, sequence, f32::INFINITY);
        }
        // Trigger 0x13, the stun recovery: the get-up while still down.
        if let Some((at, sequence, length)) = self.stun_recovery
            && at <= self.now
        {
            use super::stun::RECOVERY_STATE;
            self.stun_recovery = None;
            let prio = |s| set.descriptor(s).map(|d| d.priority);
            let gate = match (self.state.and_then(prio), prio(RECOVERY_STATE)) {
                (Some(c), Some(n)) => c <= n,
                _ => true,
            };
            if self.flags & AGENT_FLAG_NO_FLINCH != 0 && gate {
                self.install_chosen(set, skeleton, RECOVERY_STATE, Some(sequence), length);
            }
        }
    }

    /// The sequence time advance's sound windows for the clip `before`:
    /// inside the window `[t0, t1)`; a wrap plays
    /// `[t0, end)` then `[loop, t1)`; a one-shot clamped at its end plays
    /// `[t0, end)`. Ticks are taken from the window's start.
    fn note_sound_windows(&mut self, skeleton: &Skeleton<'_>, before: Clip) {
        let Some(after) = self.current.filter(|c| c.sequence == before.sequence) else {
            return;
        };
        let Some(seq) = skeleton.sequence(before.sequence) else {
            return;
        };
        let start = seq.start();
        let (t0, t1) = (before.play.tick(), after.play.tick());
        let rel = |t: i32| t.saturating_sub(start);
        if t1 >= t0 {
            if t1 > t0 {
                self.sound_windows.push((before.sequence, rel(t0), rel(t1)));
            }
        } else {
            self.sound_windows
                .push((before.sequence, rel(t0), rel(seq.end())));
            self.sound_windows
                .push((before.sequence, rel(seq.loop_point()), rel(t1)));
        }
    }

    /// The trigger queue's footsteps that are due (the trigger queue's advance),
    /// oldest first, into [`AgentAnimator::footsteps`].
    fn fire_footsteps(&mut self) {
        self.fired.clear();
        self.pending.sort_by(|a, b| a.0.total_cmp(&b.0));
        let due = self.pending.partition_point(|&(at, _)| at <= self.now);
        self.fired
            .extend(self.pending.drain(..due).map(|(_, payload)| payload));
    }

    /// The animation set `(state)` and the animation update that installs it:
    /// the agent flags move (the agent-flags step); the sequence is
    /// resolved (the variant rolled) and handed to the sequence set with the
    /// state's behaviour — unless it is the one playing and the flags say the
    /// state loops — and the flags' loop bit is refreshed. The first install
    /// cuts (the model was never drawn).
    fn install(&mut self, set: &AnimationSet, skeleton: &Skeleton<'_>, state: CharAnimation) {
        let chosen = set.run(state).map(|run| pick(run, self.roll));
        self.roll = self.roll.wrapping_add(1);
        self.install_chosen(set, skeleton, state, chosen, f32::INFINITY);
    }

    /// The four-argument animation set `(state, code, sequence, duration)` and
    /// the animation update that installs it: [`Self::install`]'s body for
    /// a sequence already chosen, the rate `natural / duration`
    /// ([`super::cast::rate`]; `INFINITY` plays at the authored speed).
    fn install_chosen(
        &mut self,
        set: &AnimationSet,
        skeleton: &Skeleton<'_>,
        state: CharAnimation,
        chosen: Option<u32>,
        duration: f32,
    ) {
        let from = self.state.unwrap_or(NO_STATE);
        self.flags = agent_flags(set, from, state, self.flags);
        self.emote_code = None;
        let drawn = self.state.is_some();
        self.state = Some(state);
        // A state change ends a pending default request.
        self.to_default = false;
        let behaviour = set.descriptor(state).map_or(0, |d| d.behaviour);
        let flags = behaviour | if drawn { 0 } else { SEQUENCE_FLAG_NO_CROSSFADE };
        // A sequence of a loaded additional file plays on that file's
        // skeleton (`AgentModel::skeleton_for`); one whose file is not held
        // is refused and idle stands in.
        let playable = |index: u32| {
            skeleton
                .sequence(index)
                .and_then(|s| {
                    if s.is_local() {
                        SequencePlayback::start(s, flags)
                    } else if set.plays_file(s.animation_file()) {
                        SequencePlayback::start_additional(s, flags)
                    } else {
                        None
                    }
                })
                .map(|play| Clip {
                    sequence: index,
                    flags,
                    play,
                })
        };
        let started = match chosen {
            Some(index) => playable(index).or_else(|| {
                self.substituted = self.substituted.saturating_add(1);
                set.run(IDLE).and_then(|run| playable(pick(run, self.roll)))
            }),
            // The sequence lookup's failure answer is sequence 0.
            None => playable(0),
        };
        let same = started.map(|c| c.sequence) == self.sequence();
        if !same || self.flags & AGENT_FLAG_LOOPING == 0 {
            match started {
                Some(clip) => self.fade.set_sequence(&mut self.current, clip),
                None => self.current = None,
            }
        }
        self.flags = ((behaviour & SEQUENCE_FLAG_ONE_SHOT) | (self.flags & !AGENT_FLAG_LOOPING))
            ^ AGENT_FLAG_LOOPING;
        let sequence = started.map(|c| c.sequence);
        // The rate: a sequence of `-1` or an `INFINITY` duration plays at
        // `1.0`.
        self.rate = match sequence.and_then(|s| skeleton.sequence(s)) {
            Some(s) if duration != f32::INFINITY => {
                super::cast::rate(sequence_seconds(s), duration)
            }
            _ => 1.0,
        };
        self.schedule_footsteps(skeleton, sequence, self.now);
    }
}

/// The sequence lookup's variant pick: `base + roll % variants`.
fn pick(run: SequenceRun, roll: u32) -> u32 {
    run.base
        .saturating_add(roll.checked_rem(run.variants).unwrap_or(0))
}

/// The sequence duration / the model's sequence data length: the
/// window's ticks times `TICK_SECONDS` in `f64`, stored as `f32`.
fn sequence_seconds(sequence: &Sequence) -> f32 {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the client stores the product as f32"
    )]
    let seconds = (f64::from(sequence.duration_ticks()) * f64::from(TICK_SECONDS)) as f32;
    seconds
}

#[cfg(test)]
mod tests;

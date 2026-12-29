//! The full-screen reward screen (quest complete): the two cases GWToolbox
//! hides, with its two switches (`GameSettings.cpp` 1243, 1880, 1882, 2336),
//! and the end of a mission.
//!
//! | here | when and what |
//! |---|---|
//! | [`Completion::dungeon`] | a dungeon reward `(a, b, c)`: the mission screen, one reward record; none when all three are 0 |
//! | [`Completion::challenge`] | a challenge reward `(a, b, c)` (`StoC 78`): the quest screen, the record as the dungeon's |
//! | [`Completion::vanquish`] | a vanquish `(mission, a, b)` (`StoC 251`): the vanquish screen |
//! | [`Completion::mission_parts`] | a mission reward `(a, b, c, d, e)` (`StoC 150`), for a mission without medals (Prophecies, Eye of the North) |
//! | [`Completion::medal`] | a medal reward `(medal, notes)` (`StoC 151`), with the rows of each `StoC 152` before it |
//! | [`ScreenKind`] | the model and sequence of each screen; the mission and vanquish screens also write their rewards to chat. The sequences run 9.84 s, 7.83 s and 7.17 s (quest, mission, vanquish) |
//! | [`Completion::blurb`] | the rewards' text: for a simple reward `0xf16b {1, 2, 3}`, `0xf16a {1, 2}` (no 3), `0xfd83 {1: v1, 2: v3}` (no 2), `0x4d5 {1}`, `3` when `v1` is 0; for a medal list `0x835f`, then for each row `2` and `0x835e {1, 2, 3, 10: the medal's name}` |
//! | [`Completion::chat_lines`] | the notes go to chat channel 10; `0x4d3` for the mission and `0x4d4` for the bonus gained; the rewards' text when the screen writes to chat, for a medal list a `0x8360 {1, 2, 3, 10: the medal's name, 11: the mission's}` a row |
//! | the timers ([`Step`]) | the model closes at its sequence's end; the notes and the rewards each fade out over 1 s, seven seconds after they appear; the screen goes once all three are gone |
//! | the layout ([`notes_y`], [`rewards_y`]) | each block at its native size, centred across; the notes end `70` above the bottom letterbox bar, the rewards start `60` below the top one |
//!
//! The 3-D half: eye [`EYE`] looking at the origin, up `−Z`, a projection
//! (fov [`FOV`], far [`FAR`]), a depth clear, one white light (direction
//! [`LIGHT_DIRECTION`], ambient × [`LIGHT_AMBIENT`]), no haze, the model
//! animated by the frame's time. Eden draws it in a UI viewport scene
//! (`eden-cli` `ui_viewport_scene::reward_model`).
//!
//! **Eden's**: an unknown medal, continent or part gets the nearest screen
//! that exists; a row without a known medal is left out; at most
//! [`MAX_ROWS`] rows are kept.

use eden_text::{CONCAT_CODED, PARAM_SEGMENT_FIRST, TERM_INTERMEDIATE, encode_u32};

/// The quest / challenge screen's model.
pub const QUEST_MODEL: u32 = 301_094;
/// The mission / dungeon screen's model.
pub const MISSION_MODEL: u32 = 301_107;
/// The vanquish screen's model.
pub const VANQUISH_MODEL: u32 = 293_044;
/// The medal screen's model in Cantha.
pub const CANTHA_MEDAL_MODEL: u32 = 175_190;
/// The medal screen's model in Elona and the Realm of Torment.
pub const ELONA_MEDAL_MODEL: u32 = 229_493;
/// The model of a mission without medals.
pub const PARTS_MODEL: u32 = 9_179;
/// The continent Cantha.
const CANTHA: u32 = 2;
/// The medal screen's sequences by medal, 1 to 3: normal and hard mode.
const MEDAL_SEQUENCES: [[u32; 3]; 2] = [
    [0x31e4_da33, 0x3637_5250, 0x3000_a470],
    [MISSION_ALONE, 0x3637_5250, 0x3000_a470],
];
/// The mission gained, the bonus not held.
const MISSION_ALONE: u32 = 0xeed5_9343;
/// The mission gained, the bonus held.
const MISSION_WITH_BONUS: u32 = 0xcb8a_2e7f;
/// The bonus gained, the mission not held.
const BONUS_ALONE: u32 = 0xeffc_3528;
/// The bonus gained, the mission held.
const BONUS_WITH_MISSION: u32 = 0xb238_44d1;
/// Both parts in hard mode.
const HARD_BOTH: u32 = 0x3637_5250;
/// The bit of a mission's own part in the parts gained and held.
const MISSION_PART: u32 = 1;
/// The bit of its bonus.
const BONUS_PART: u32 = 2;
/// The rows of a medal list kept (**Eden's** limit).
pub const MAX_ROWS: usize = 16;
/// The quest and mission screens' sequence.
pub const COMPLETE_SEQUENCE: u32 = 0x35e6_ae29;
/// The vanquish screen's sequence.
pub const VANQUISH_SEQUENCE: u32 = 0xd089_81e2;
/// The model's sequence flags: one-shot.
pub const SEQUENCE_FLAGS: u32 = 4;
/// A record's medal value for a simple reward (no medal).
pub const SIMPLE_REWARD: u32 = 4;
/// The notes and the rewards fade out this long after they appear.
pub const TEXT_HOLD: f32 = 7.0;
/// Every block's fade in and out (1.0 s).
pub const FADE: f32 = 1.0;
/// How often the screen checks whether it is done.
pub const IDLE_POLL: f32 = 1.0;
/// The notes' bottom sits this far above the bottom border.
pub const NOTES_ABOVE_BORDER: f32 = 70.0;
/// The rewards' top sits this far under the top border.
pub const REWARDS_BELOW_BORDER: f32 = 60.0;
/// The 3-D view's eye (`{0, 250, −35}`), looking at the origin.
pub const EYE: [f32; 3] = [0.0, 250.0, -35.0];
/// Its field of view (`1.308997`, 75°), across the diagonal.
pub const FOV: f32 = 1.308_997;
/// Its far plane.
pub const FAR: f32 = 1000.0;
/// The light's direction `{1, −1, 1}`.
pub const LIGHT_DIRECTION: [f32; 3] = [1.0, -1.0, 1.0];
/// The light's ambient: white, 0.5.
pub const LIGHT_AMBIENT: f32 = 0.5;
/// Chat channel 10, the system notice channel the lines go to.
pub const NOTICE_CHANNEL: u8 = 10;

/// The rewards text's string ids, as the game data says them (`retail.rs`):
/// `v1` is experience, `v2` skill points, `v3` gold.
pub mod text {
    /// "You have earned {v1} experience, {v3} gold, and {v2} skill points!"
    pub const THREE: u32 = 0xf16b;
    /// "You have earned {v1} experience and {v2} skill points!"
    pub const FIRST_TWO: u32 = 0xf16a;
    /// "You have earned {v1} experience and {v3} gold!" (`v3` as `%num2%`).
    pub const FIRST_AND_THIRD: u32 = 0xfd83;
    /// "You have earned {v1} experience!"
    pub const FIRST: u32 = 0x4d5;
    /// "..." (no experience).
    pub const NONE: u32 = 3;
    /// The chat lines of a mission's parts gained: the mission, its bonus.
    pub const PARTS: [u32; 2] = [0x4d3, 0x4d4];
    /// The medal list's head, and what stands before each of its rows.
    pub const MEDALS: u32 = 0x835f;
    /// A line break.
    pub const BREAK: u32 = 2;
    /// A row of the medal list on the screen, and one in the chat.
    pub const MEDAL_ROW: u32 = 0x835e;
    /// See [`MEDAL_ROW`].
    pub const MEDAL_CHAT: u32 = 0x8360;
    /// The medals' names, 1 to 3.
    pub const MEDAL_NAMES: [u32; 3] = [0x8361, 0x8363, 0x8362];
}

/// The string-encode `%numN%` parameter word (`0x100 + N`).
const NUM: [u16; 3] = [0x101, 0x102, 0x103];
/// The second text parameter, a medal's chat line's mission.
const MISSION_NAME: u16 = 0x10b;

/// Which screen a message raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenKind {
    /// A quest (challenge).
    Quest,
    /// A mission or a dungeon chest.
    Mission,
    /// A vanquish.
    Vanquish,
    /// The end of a mission: its model and its sequence.
    MissionEnd(Animation),
}

/// Whether `parts` has `part`.
const fn has(parts: u32, part: u32) -> bool {
    parts & part != 0
}

/// A model and the sequence it plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Animation {
    /// The model's file.
    pub model: u32,
    /// The sequence's id.
    pub sequence: u32,
}

impl Animation {
    /// The screen of `medal` (1 to 3) on `continent`, in hard mode or not.
    #[must_use]
    pub fn medal(medal: u32, continent: u32, hard: bool) -> Self {
        let [normal_mode, hard_mode] = MEDAL_SEQUENCES;
        let [first, second, third] = if hard { hard_mode } else { normal_mode };
        Self {
            model: match (hard, continent) {
                (true, _) => VANQUISH_MODEL,
                (false, CANTHA) => CANTHA_MEDAL_MODEL,
                (false, _) => ELONA_MEDAL_MODEL,
            },
            sequence: match medal {
                0 | 1 => first,
                2 => second,
                _ => third,
            },
        }
    }

    /// The screen of the parts `gained` of a mission without medals, `held`
    /// the parts the message says the player has (bit 1 the mission, bit 2
    /// the bonus), in hard mode or not.
    #[must_use]
    pub const fn parts(gained: u32, held: u32, hard: bool) -> Self {
        if hard {
            let all = gained | held;
            let sequence = match (has(all, MISSION_PART), has(all, BONUS_PART)) {
                (true, true) => HARD_BOTH,
                (true, false) => MISSION_ALONE,
                (false, _) => BONUS_ALONE,
            };
            return Self {
                model: VANQUISH_MODEL,
                sequence,
            };
        }
        let sequence = if has(gained, MISSION_PART) {
            if has(held, BONUS_PART) {
                MISSION_WITH_BONUS
            } else {
                MISSION_ALONE
            }
        } else if has(held, MISSION_PART) {
            BONUS_WITH_MISSION
        } else {
            BONUS_ALONE
        };
        Self {
            model: PARTS_MODEL,
            sequence,
        }
    }
}

impl ScreenKind {
    /// The model's file id.
    #[must_use]
    pub const fn model(self) -> u32 {
        match self {
            Self::Quest => QUEST_MODEL,
            Self::Mission => MISSION_MODEL,
            Self::Vanquish => VANQUISH_MODEL,
            Self::MissionEnd(a) => a.model,
        }
    }

    /// The sequence's id.
    #[must_use]
    pub const fn sequence(self) -> u32 {
        match self {
            Self::Quest | Self::Mission => COMPLETE_SEQUENCE,
            Self::Vanquish => VANQUISH_SEQUENCE,
            Self::MissionEnd(a) => a.sequence,
        }
    }

    /// Whether the rewards are also written to chat.
    #[must_use]
    pub const fn rewards_to_chat(self) -> bool {
        !matches!(self, Self::Quest)
    }
}

/// One reward record of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RewardRecord {
    /// `[0]`: the medal, 1 to 3, [`SIMPLE_REWARD`] for none.
    pub medal: u32,
    /// `[1]`, `[2]`, `[3]`.
    pub values: [u32; 3],
}

/// One completion screen's contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    /// The screen.
    pub kind: ScreenKind,
    /// The coded notes; `None` makes none.
    pub notes: Option<Vec<u16>>,
    /// The records; empty makes none.
    pub rewards: Vec<RewardRecord>,
    /// The parts of a mission gained, a chat line each.
    pub gained: u32,
    /// The name of the mission, for a medal list's chat lines.
    pub mission_name: u32,
}

/// String `name` as the text parameter `param`.
fn push_name(out: &mut Vec<u16>, param: u16, name: u32) {
    out.push(param);
    out.extend(encode_u32(name));
    out.push(TERM_INTERMEDIATE);
}

impl RewardRecord {
    /// A medal's row as string `id`: its values and its medal's name; `None`
    /// for a medal there is not.
    fn row(&self, id: u32) -> Option<Vec<u16>> {
        let index = usize::try_from(self.medal.checked_sub(1)?).ok()?;
        let name = *text::MEDAL_NAMES.get(index)?;
        let mut out = encode_u32(id);
        for (&param, &value) in NUM.iter().zip(&self.values) {
            out.push(param);
            out.extend(encode_u32(value));
        }
        push_name(&mut out, PARAM_SEGMENT_FIRST, name);
        Some(out)
    }
}

impl Completion {
    /// `108 DungeonReward(a, b, c)`: the mission screen over `{4, a, c, b}`
    /// (experience, gold, skill points by the blurbs' strings).
    #[must_use]
    pub fn dungeon(values: [u32; 3]) -> Self {
        let [a, b, c] = values;
        let rewards = if values == [0; 3] {
            Vec::new()
        } else {
            vec![RewardRecord {
                medal: SIMPLE_REWARD,
                values: [a, c, b],
            }]
        };
        Self {
            kind: ScreenKind::Mission,
            notes: None,
            rewards,
            gained: 0,
            mission_name: text::NONE,
        }
    }

    /// `78 ChallengeMissionReward(a, b, c)`: the quest screen over the
    /// record `108` has.
    #[must_use]
    pub fn challenge(values: [u32; 3]) -> Self {
        Self {
            kind: ScreenKind::Quest,
            ..Self::dungeon(values)
        }
    }

    /// `150 MissionReward(gained, held, c, d, e)`: the parts of a mission
    /// without medals gained and held, over `{4, c, e, d}`.
    #[must_use]
    pub fn mission_parts([gained, held, c, d, e]: [u32; 5], hard: bool) -> Self {
        let record = RewardRecord {
            medal: SIMPLE_REWARD,
            values: [c, e, d],
        };
        Self {
            kind: ScreenKind::MissionEnd(Animation::parts(gained, held, hard)),
            notes: None,
            rewards: (c != 0 || e != 0).then_some(record).into_iter().collect(),
            gained,
            mission_name: text::NONE,
        }
    }

    /// `151 MissionRewardMedalFinalize(medal, notes)` on `continent`, over
    /// the `rows` that came before it, the mission's name `mission_name`.
    #[must_use]
    pub fn medal(
        medal: u32,
        (continent, hard): (u32, bool),
        notes: Vec<u16>,
        rows: Vec<RewardRecord>,
        mission_name: Option<u32>,
    ) -> Self {
        Self {
            kind: ScreenKind::MissionEnd(Animation::medal(medal, continent, hard)),
            notes: Some(notes),
            rewards: rows,
            gained: 0,
            mission_name: mission_name.unwrap_or(text::NONE),
        }
    }

    /// `251 VanquishMission(mission, a, b)`: the vanquish screen over
    /// `{4, a, 0, b}`.
    #[must_use]
    pub fn vanquish(a: u32, b: u32) -> Self {
        Self {
            kind: ScreenKind::Vanquish,
            notes: None,
            rewards: vec![RewardRecord {
                medal: SIMPLE_REWARD,
                values: [a, 0, b],
            }],
            gained: 0,
            mission_name: text::NONE,
        }
    }

    /// The rewards' coded text, unterminated; `None` with no rewards.
    #[must_use]
    pub fn blurb(&self) -> Option<Vec<u16>> {
        let one = self.rewards.first()?;
        if one.medal != SIMPLE_REWARD {
            let mut out = encode_u32(text::MEDALS);
            for row in self.rewards.iter().filter_map(|r| r.row(text::MEDAL_ROW)) {
                out.push(CONCAT_CODED);
                out.extend(encode_u32(text::BREAK));
                out.push(CONCAT_CODED);
                out.extend(row);
            }
            return Some(out);
        }
        let [v1, v2, v3] = one.values;
        let (id, args): (u32, &[u32]) = match (v1, v2, v3) {
            (0, _, _) => (text::NONE, &[]),
            (_, 0, 0) => (text::FIRST, &[v1]),
            (_, 0, _) => (text::FIRST_AND_THIRD, &[v1, v3]),
            (_, _, 0) => (text::FIRST_TWO, &[v1, v2]),
            _ => (text::THREE, &[v1, v2, v3]),
        };
        let mut out = encode_u32(id);
        for (&param, &value) in NUM.iter().zip(args) {
            out.push(param);
            out.extend(encode_u32(value));
        }
        Some(out)
    }

    /// The lines the screen queues on [`NOTICE_CHANNEL`], in order: the
    /// notes (always), the parts gained, then the blurb when the kind logs
    /// its rewards, a medal list a line a row.
    #[must_use]
    pub fn chat_lines(&self) -> Vec<Vec<u16>> {
        let mut out: Vec<Vec<u16>> = self.notes.iter().cloned().collect();
        for (part, line) in [MISSION_PART, BONUS_PART].into_iter().zip(text::PARTS) {
            if has(self.gained, part) {
                out.push(encode_u32(line));
            }
        }
        if !self.kind.rewards_to_chat() {
            return out;
        }
        if self
            .rewards
            .first()
            .is_some_and(|r| r.medal != SIMPLE_REWARD)
        {
            let rows = self.rewards.iter().filter_map(|r| r.row(text::MEDAL_CHAT));
            out.extend(rows.map(|mut row| {
                push_name(&mut row, MISSION_NAME, self.mission_name);
                row
            }));
        } else {
            out.extend(self.blurb());
        }
        out
    }
}

/// The notes' top in a frame `height` tall whose border is `border` (the
/// letterbox bar) for a native height `h`.
#[must_use]
pub fn notes_y(height: f32, border: f32, h: f32) -> f32 {
    height - border - NOTES_ABOVE_BORDER - h
}

/// The rewards' top under a `border`.
#[must_use]
pub fn rewards_y(border: f32) -> f32 {
    border + REWARDS_BELOW_BORDER
}

/// A step of the screen's timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The model's sequence ended.
    ModelDone,
    /// The notes fade out (and go).
    NotesOut,
    /// The rewards fade out (and go).
    RewardsOut,
}

/// When each step is due, seconds since the screen opened; each fires once
/// ([`Self::due`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timers {
    /// The model's end (`None`: no model).
    pub model: Option<f32>,
    /// The notes' fade out (`None`: no notes).
    pub notes: Option<f32>,
    /// The rewards' fade out (`None`: no rewards).
    pub rewards: Option<f32>,
}

impl Timers {
    /// The timers a completion sets at `t`: the model's (`sequence` seconds,
    /// `None` without one), [`TEXT_HOLD`] for each block it shows.
    #[must_use]
    pub fn open(c: &Completion, t: f32, sequence: Option<f32>) -> Self {
        Self {
            model: sequence.map(|s| t + s),
            notes: c.notes.is_some().then_some(t + TEXT_HOLD),
            rewards: c.blurb().is_some().then_some(t + TEXT_HOLD),
        }
    }

    /// The steps due by `t`, each taken off.
    pub fn due(&mut self, t: f32) -> Vec<Step> {
        let mut out = Vec::new();
        for (slot, step) in [
            (&mut self.model, Step::ModelDone),
            (&mut self.notes, Step::NotesOut),
            (&mut self.rewards, Step::RewardsOut),
        ] {
            if slot.is_some_and(|at| t >= at) {
                *slot = None;
                out.push(step);
            }
        }
        out
    }
}

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;

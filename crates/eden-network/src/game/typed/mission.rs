//! The mission-HUD messages: the
//! goals (`187`–`189`), the Mission Goals blurbs (`185`/`186`), the game clock
//! (`382`–`386`), the progress bars (`416`–`419`), the score boxes
//! (`422`–`425`), the party countdowns (`443`, `473`) and the mission entry
//! warning (`485`). Carried with the
//! inventory feed ([`super::ItemMessage::Mission`]), as `239` and the agent
//! notifies are. Text fields are encoded strings, as the wire has them.
//!
//! Field order is the recv table's (`super::super::table`). The progress bars'
//! first float is the **rate**, the second the **value**.

use super::wire::{Value, text, u};
use super::{EncodedText, Reader, TypedError};
use crate::game::opcode::StocOpcode;

/// One mission-HUD message.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MissionMessage {
    /// `185 QuestBlurb`: a Mission Goals blurb.
    Blurb {
        /// The text.
        text: EncodedText,
        /// Bit 1: replace the window's blurbs.
        flags: u32,
    },
    /// `186 QuestBlurbsClear`.
    BlurbsClear,
    /// `187 QuestGoalAdd` (a duplicate id is ignored by the store).
    GoalAdd {
        /// The goal id.
        id: u32,
        /// Bit 1 completed; bit 0 the row style.
        kind: u32,
        /// The text.
        text: EncodedText,
    },
    /// `188 QuestGoalComplete`.
    GoalComplete {
        /// The goal id.
        id: u32,
    },
    /// `189 QuestGoalUpdate`: the text replaced.
    GoalUpdate {
        /// The goal id.
        id: u32,
        /// The text.
        text: EncodedText,
    },
    /// `382 ClockClear`.
    ClockClear,
    /// `383 ClockRefresh`.
    ClockRefresh {
        /// Elapsed, ms.
        elapsed_ms: u32,
    },
    /// `384 ClockStart`: replaces the clock.
    ClockStart {
        /// The label.
        text: EncodedText,
        /// Bit 0 highlight, bit 1 label only.
        flags: u8,
        /// Elapsed, ms.
        elapsed_ms: u32,
        /// A countdown's limit, ms (0: count up).
        limit_ms: u32,
    },
    /// `385 ClockStop`: frozen at the server's value.
    ClockStop {
        /// Frozen elapsed, ms.
        frozen_ms: u32,
    },
    /// `386 ClockUpdateText`.
    ClockUpdateText {
        /// The label.
        text: EncodedText,
        /// The new bit 0.
        bit: u8,
    },
    /// `416 ProgressBarCreate`.
    ProgressCreate {
        /// The bar (`< 32`).
        id: u8,
        /// Text A.
        text_a: EncodedText,
        /// Text B.
        text_b: EncodedText,
        /// `≤ 1`.
        orientation: u8,
        /// The rate's bits (per second).
        rate_bits: u32,
        /// The value's bits (`0..=1`).
        value_bits: u32,
        /// The two colours.
        colors: [u32; 2],
    },
    /// `417 ProgressBarDestroy`.
    ProgressDestroy {
        /// The bar.
        id: u8,
    },
    /// `418 ProgressBarUpdate`.
    ProgressUpdate {
        /// The bar.
        id: u8,
        /// `≤ 1`.
        orientation: u8,
        /// The rate's bits.
        rate_bits: u32,
        /// The value's bits.
        value_bits: u32,
        /// The two colours.
        colors: [u32; 2],
    },
    /// `419 ProgressBarUpdateText`.
    ProgressText {
        /// The bar.
        id: u8,
        /// Text A.
        text_a: EncodedText,
        /// Text B.
        text_b: EncodedText,
    },
    /// `422 ScoreBoxCreate`.
    ScoreCreate {
        /// The score position.
        pos: u8,
        /// `0x01` large value, `0x02` clock, `0x04` highlight.
        flags: u8,
        /// A countdown limit, ms.
        limit_ms: u32,
        /// The label.
        label: EncodedText,
        /// Its colour.
        label_color: u32,
        /// The value.
        value: EncodedText,
        /// Its colour.
        value_color: u32,
        /// The icon (0x12 none).
        icon: u8,
        /// Its tint (the colour id).
        icon_color: u8,
    },
    /// `423 ScoreBoxDestroy`.
    ScoreDestroy {
        /// The position.
        pos: u8,
    },
    /// `424 ScoreBoxClockStart`: resume.
    ScoreClockStart {
        /// The position.
        pos: u8,
    },
    /// `425 ScoreBoxClockStop`: freeze at the server's value.
    ScoreClockStop {
        /// The position.
        pos: u8,
        /// Frozen, ms.
        frozen_ms: u32,
    },
    /// `443 EnterCountdown`: the redirect countdown.
    EnterCountdown {
        /// Seconds (0: label only).
        seconds: u16,
        /// The countdown's look.
        flag: u8,
        /// The label.
        text: EncodedText,
    },
    /// `473 RedirectState`.
    RedirectState {
        /// Non-zero: entering.
        state: u8,
        /// The countdown flag.
        b: u8,
        /// The label.
        text: EncodedText,
    },
    /// `485 SelectWarning`: the server's answer to `CtoS 165 {1}` when the
    /// entry needs a Yes.
    SelectWarning {
        /// The party-warning id.
        warning: u8,
    },
    /// `149 MissionComplete` `(mission, u32)`.
    MissionComplete {
        /// The mission id.
        mission: u16,
        /// The `u32` (meaning not known).
        value: u32,
    },
    /// `150 MissionReward` `(a, b, c, d, e)`: the non-medal reward screen, one
    /// simple record.
    MissionReward {
        /// Its low two bits: the message's last flags word.
        a: u32,
        /// Low two bits: the first flags word.
        b: u32,
        /// The record's second value.
        c: u32,
        /// The record's fourth value.
        d: u32,
        /// The record's third value.
        e: u32,
    },
    /// `151 MissionRewardMedalFinalize` `(medal, notes)`: the medal screen.
    MedalFinalize {
        /// The medal id.
        medal: u8,
        /// The coded completion notes.
        notes: EncodedText,
    },
    /// `399 EnvironmentFade`: the environment fades `(a, b, ms / 1000.0)`.
    EnvironmentFade {
        /// The first `u16`.
        a: u16,
        /// The second `u16`.
        b: u16,
        /// The fade's length, ms.
        ms: u32,
    },
    /// `400 Event`: the mission event is handled.
    Event {
        /// The mission event id.
        event: u8,
        /// Its value.
        value: u32,
    },
    /// `401 ErrorRedirect`: the player is sent to `mission` (territory −3,
    /// district 0, language −1).
    ErrorRedirect {
        /// The mission id.
        mission: u16,
    },
    /// `402 FeatEntry`: one Feat board score row.
    FeatEntry {
        /// The feat.
        feat: u16,
        /// The row type, the cycle and the row's slot.
        bytes: [u8; 3],
        /// The score.
        value: u32,
        /// The coded name (`wstr[64]`).
        name: EncodedText,
        /// The coded member names (`wstr[20]`, ≤ 8).
        entries: Vec<EncodedText>,
    },
    /// `403 FeatFinalize`: the `(feat, cycle)` batch is complete.
    FeatFinalize {
        /// The feat.
        feat: u16,
        /// The cycle.
        flag: u8,
    },
    /// `404 LaunchError`: the mission launch failed.
    LaunchError {
        /// The wire byte.
        code: u8,
    },
    /// `152 MissionRewardMedalList` `(medal, u32, u32, u32)`: one medal row.
    MedalList {
        /// The medal id.
        medal: u8,
        /// The row's three values (the reward display's `v1`–`v3`).
        values: [u32; 3],
    },
}

impl MissionMessage {
    /// The message `named` is, if it is one of these.
    #[allow(clippy::too_many_lines, reason = "one arm per opcode")]
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        let t = |r: &mut Reader<'_, '_>| r.units().map(EncodedText);
        Ok(Some(match named {
            S::QuestBlurb => Self::Blurb {
                text: t(r)?,
                flags: r.u32()?,
            },
            S::QuestBlurbsClear => Self::BlurbsClear,
            S::QuestGoalAdd => Self::GoalAdd {
                id: r.u32()?,
                kind: r.u32()?,
                text: t(r)?,
            },
            S::QuestGoalComplete => Self::GoalComplete { id: r.u32()? },
            S::QuestGoalUpdate => Self::GoalUpdate {
                id: r.u32()?,
                text: t(r)?,
            },
            S::ClockClear => Self::ClockClear,
            S::ClockRefresh => Self::ClockRefresh {
                elapsed_ms: r.u32()?,
            },
            S::ClockStart => Self::ClockStart {
                text: t(r)?,
                flags: r.u8()?,
                elapsed_ms: r.u32()?,
                limit_ms: r.u32()?,
            },
            S::ClockStop => Self::ClockStop {
                frozen_ms: r.u32()?,
            },
            S::ClockUpdateText => Self::ClockUpdateText {
                text: t(r)?,
                bit: r.u8()?,
            },
            S::ProgressBarCreate => Self::ProgressCreate {
                id: r.u8()?,
                text_a: t(r)?,
                text_b: t(r)?,
                orientation: r.u8()?,
                rate_bits: r.u32()?,
                value_bits: r.u32()?,
                colors: [r.u32()?, r.u32()?],
            },
            S::ProgressBarDestroy => Self::ProgressDestroy { id: r.u8()? },
            S::ProgressBarUpdate => Self::ProgressUpdate {
                id: r.u8()?,
                orientation: r.u8()?,
                rate_bits: r.u32()?,
                value_bits: r.u32()?,
                colors: [r.u32()?, r.u32()?],
            },
            S::ProgressBarUpdateText => Self::ProgressText {
                id: r.u8()?,
                text_a: t(r)?,
                text_b: t(r)?,
            },
            S::ScoreBoxCreate => Self::ScoreCreate {
                pos: r.u8()?,
                flags: r.u8()?,
                limit_ms: r.u32()?,
                label: t(r)?,
                label_color: r.u32()?,
                value: t(r)?,
                value_color: r.u32()?,
                icon: r.u8()?,
                icon_color: r.u8()?,
            },
            S::ScoreBoxDestroy => Self::ScoreDestroy { pos: r.u8()? },
            S::ScoreBoxClockStart => {
                let pos = r.u8()?;
                // The second field is not used.
                let _ = r.u32()?;
                Self::ScoreClockStart { pos }
            }
            S::ScoreBoxClockStop => Self::ScoreClockStop {
                pos: r.u8()?,
                frozen_ms: r.u32()?,
            },
            S::EnterCountdown => Self::EnterCountdown {
                seconds: r.u16()?,
                flag: r.u8()?,
                text: t(r)?,
            },
            S::RedirectState => Self::RedirectState {
                state: r.u8()?,
                b: r.u8()?,
                text: t(r)?,
            },
            S::SelectWarning => Self::SelectWarning { warning: r.u8()? },
            S::MissionComplete => Self::MissionComplete {
                mission: r.u16()?,
                value: r.u32()?,
            },
            S::MissionReward => Self::MissionReward {
                a: r.u32()?,
                b: r.u32()?,
                c: r.u32()?,
                d: r.u32()?,
                e: r.u32()?,
            },
            S::MissionRewardMedalFinalize => Self::MedalFinalize {
                medal: r.u8()?,
                notes: t(r)?,
            },
            S::EnvironmentFade => Self::EnvironmentFade {
                a: r.u16()?,
                b: r.u16()?,
                ms: r.u32()?,
            },
            S::Event => Self::Event {
                event: r.u8()?,
                value: r.u32()?,
            },
            S::ErrorRedirect => Self::ErrorRedirect { mission: r.u16()? },
            S::FeatEntry => {
                let feat = r.u16()?;
                let bytes = [r.u8()?, r.u8()?, r.u8()?];
                let value = r.u32()?;
                let name = t(r)?;
                let n = r.repeat()?;
                let entries = (0..n).map(|_| t(r)).collect::<Result<_, _>>()?;
                Self::FeatEntry {
                    feat,
                    bytes,
                    value,
                    name,
                    entries,
                }
            }
            S::FeatFinalize => Self::FeatFinalize {
                feat: r.u16()?,
                flag: r.u8()?,
            },
            S::LaunchError => Self::LaunchError { code: r.u8()? },
            S::MissionRewardMedalList => Self::MedalList {
                medal: r.u8()?,
                values: [r.u32()?, r.u32()?, r.u32()?],
            },
            _ => return Ok(None),
        }))
    }

    /// The opcode and field values ([`super::GameMessage::to_wire`]).
    #[allow(clippy::too_many_lines, reason = "one arm per message, nothing else")]
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        match self {
            Self::Blurb { text: x, flags } => (S::QuestBlurb, vec![text(&x.0), u(*flags)]),
            Self::BlurbsClear => (S::QuestBlurbsClear, vec![]),
            Self::GoalAdd { id, kind, text: x } => {
                (S::QuestGoalAdd, vec![u(*id), u(*kind), text(&x.0)])
            }
            Self::GoalComplete { id } => (S::QuestGoalComplete, vec![u(*id)]),
            Self::GoalUpdate { id, text: x } => (S::QuestGoalUpdate, vec![u(*id), text(&x.0)]),
            Self::ClockClear => (S::ClockClear, vec![]),
            Self::ClockRefresh { elapsed_ms } => (S::ClockRefresh, vec![u(*elapsed_ms)]),
            Self::ClockStart {
                text: x,
                flags,
                elapsed_ms,
                limit_ms,
            } => (
                S::ClockStart,
                vec![text(&x.0), u(*flags), u(*elapsed_ms), u(*limit_ms)],
            ),
            Self::ClockStop { frozen_ms } => (S::ClockStop, vec![u(*frozen_ms)]),
            Self::ClockUpdateText { text: x, bit } => {
                (S::ClockUpdateText, vec![text(&x.0), u(*bit)])
            }
            Self::ProgressCreate {
                id,
                text_a,
                text_b,
                orientation,
                rate_bits,
                value_bits,
                colors,
            } => (
                S::ProgressBarCreate,
                vec![
                    u(*id),
                    text(&text_a.0),
                    text(&text_b.0),
                    u(*orientation),
                    u(*rate_bits),
                    u(*value_bits),
                    u(colors[0]),
                    u(colors[1]),
                ],
            ),
            Self::ProgressDestroy { id } => (S::ProgressBarDestroy, vec![u(*id)]),
            Self::ProgressUpdate {
                id,
                orientation,
                rate_bits,
                value_bits,
                colors,
            } => (
                S::ProgressBarUpdate,
                vec![
                    u(*id),
                    u(*orientation),
                    u(*rate_bits),
                    u(*value_bits),
                    u(colors[0]),
                    u(colors[1]),
                ],
            ),
            Self::ProgressText { id, text_a, text_b } => (
                S::ProgressBarUpdateText,
                vec![u(*id), text(&text_a.0), text(&text_b.0)],
            ),
            Self::ScoreCreate {
                pos,
                flags,
                limit_ms,
                label,
                label_color,
                value,
                value_color,
                icon,
                icon_color,
            } => (
                S::ScoreBoxCreate,
                vec![
                    u(*pos),
                    u(*flags),
                    u(*limit_ms),
                    text(&label.0),
                    u(*label_color),
                    text(&value.0),
                    u(*value_color),
                    u(*icon),
                    u(*icon_color),
                ],
            ),
            Self::ScoreDestroy { pos } => (S::ScoreBoxDestroy, vec![u(*pos)]),
            Self::ScoreClockStart { pos } => (S::ScoreBoxClockStart, vec![u(*pos), u(0u32)]),
            Self::ScoreClockStop { pos, frozen_ms } => {
                (S::ScoreBoxClockStop, vec![u(*pos), u(*frozen_ms)])
            }
            Self::EnterCountdown {
                seconds,
                flag,
                text: x,
            } => (S::EnterCountdown, vec![u(*seconds), u(*flag), text(&x.0)]),
            Self::RedirectState { state, b, text: x } => {
                (S::RedirectState, vec![u(*state), u(*b), text(&x.0)])
            }
            Self::SelectWarning { warning } => (S::SelectWarning, vec![u(*warning)]),
            Self::MissionComplete { mission, value } => {
                (S::MissionComplete, vec![u(*mission), u(*value)])
            }
            Self::MissionReward { a, b, c, d, e } => {
                (S::MissionReward, vec![u(*a), u(*b), u(*c), u(*d), u(*e)])
            }
            Self::MedalFinalize { medal, notes } => (
                S::MissionRewardMedalFinalize,
                vec![u(*medal), text(&notes.0)],
            ),
            Self::EnvironmentFade { a, b, ms } => (S::EnvironmentFade, vec![u(*a), u(*b), u(*ms)]),
            Self::Event { event, value } => (S::Event, vec![u(*event), u(*value)]),
            Self::ErrorRedirect { mission } => (S::ErrorRedirect, vec![u(*mission)]),
            Self::FeatEntry {
                feat,
                bytes: [b0, b1, b2],
                value,
                name,
                entries,
            } => {
                let entries = entries.get(..usize::from(u8::MAX)).unwrap_or(entries);
                let mut v = vec![
                    u(*feat),
                    u(*b0),
                    u(*b1),
                    u(*b2),
                    u(*value),
                    text(&name.0),
                    Value::Repeat(u8::try_from(entries.len()).unwrap_or(u8::MAX)),
                ];
                v.extend(entries.iter().map(|e| text(&e.0)));
                (S::FeatEntry, v)
            }
            Self::FeatFinalize { feat, flag } => (S::FeatFinalize, vec![u(*feat), u(*flag)]),
            Self::LaunchError { code } => (S::LaunchError, vec![u(*code)]),
            Self::MedalList {
                medal,
                values: [v1, v2, v3],
            } => (
                S::MissionRewardMedalList,
                vec![u(*medal), u(*v1), u(*v2), u(*v3)],
            ),
        }
    }
}

#[cfg(test)]
pub(super) mod tests;

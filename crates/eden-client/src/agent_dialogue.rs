//! The agent dialogue panel's rules: what `StoC 158 NotifyDialogue` shows in one of two
//! dialogue panels, each with its own queue. The panel is `eden_ui::game::agent_dialogue`'s;
//! the queue is [`crate::qol::hints::HintQueue`].
//!
//! - [`DialogueLine`]: `158`'s agent, name, line and flag; the flag picks the panel
//!   ([`DialogueLine::window`]) and the portrait's side ([`DialogueLine::portrait_right`]).
//! - [`reading_time`]: the reading time of the body's resolved text.
//! - [`shown_secs`]: the panel appears with the portrait, fades in over 1 s and is shown 4 s
//!   when another is queued and the time is over 4, else the time + 1; sound 175322 plays and
//!   the line goes to chat.
//! - [`behind`]: when one more is queued, a panel shown 4 s or more fades out now; else a time
//!   over 4 is cut to `4 − shown`.
//! - At the end of its time the panel fades out over 1 s and goes; the next one appears. A
//!   press on the close box closes it at once (assumed: the next one appears).
//!
//! A hidden panel gets the chat line only. **Not built**: hiding the panel (Eden always shows
//! it: assumed the panels are shown by default). Assumed: a line still waiting on its text when
//! another queues behind it is cut at once.

pub use crate::qol::hints::reading_time;

/// The first panel (`flag != 0`).
pub const WINDOW_FIRST: u32 = 0x69;
/// The second panel (`flag == 0`).
pub const WINDOW_SECOND: u32 = 0x6a;
/// The name's text style.
pub const NAME_STYLE: u32 = 8;
/// The body's text style.
pub const BODY_STYLE: u32 = 7;
/// Every fade in and out, seconds.
pub const FADE: f32 = 1.0;
/// The cut a queued sibling makes, seconds.
pub const CUT: f32 = 4.0;
/// The sound activation plays.
pub const OPEN_SOUND: u32 = 175_322;
/// The chat channel of the line (chat channel 11).
pub const CHAT_CHANNEL: u8 = 0xb;

/// One `158`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogueLine {
    /// The speaker.
    pub agent: u32,
    /// The coded name (`wstr[32]`).
    pub name: Vec<u16>,
    /// The coded line (`wstr[122]`).
    pub line: Vec<u16>,
    /// The byte: picks the window.
    pub flag: u8,
}

impl DialogueLine {
    /// The panel it goes to.
    #[must_use]
    pub const fn window(&self) -> u32 {
        if self.flag != 0 {
            WINDOW_FIRST
        } else {
            WINDOW_SECOND
        }
    }

    /// Whether its portrait sits on the right.
    #[must_use]
    pub const fn portrait_right(&self) -> bool {
        self.flag == 0
    }
}

/// The time shown: `CUT` when a sibling is queued and `secs` is over it, else
/// `secs + FADE`.
#[must_use]
pub fn shown_secs(secs: f32, sibling_queued: bool) -> f32 {
    if sibling_queued && secs > CUT {
        CUT
    } else {
        secs + FADE
    }
}

/// What a newly queued sibling does to the current item.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Behind {
    /// Fade out and retire now.
    Now,
    /// The timer set again, at this many seconds from now.
    Cut(f32),
    /// Nothing.
    Keep,
}

/// What a queued sibling does to an item shown `shown` seconds ago (`None`: not
/// activated: cut at once) whose timer was set to `secs`.
#[must_use]
pub fn behind(shown: Option<f32>, secs: f32) -> Behind {
    let Some(shown) = shown else {
        return Behind::Now;
    };
    if shown >= CUT {
        Behind::Now
    } else if secs > CUT {
        Behind::Cut(CUT - shown)
    } else {
        Behind::Keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window by the flag, the time shown (reading time + 1, or 4
    /// with a sibling queued), and the cut a sibling makes. Fails when
    /// `shown_secs` drops the `+ 1`.
    #[test]
    fn the_dialogue_rules_pick_the_window_and_the_time() {
        let line = |flag| DialogueLine {
            agent: 1,
            name: Vec::new(),
            line: Vec::new(),
            flag,
        };
        assert_eq!(line(1).window(), WINDOW_FIRST);
        assert_eq!(line(0).window(), WINDOW_SECOND);
        assert!(line(0).portrait_right() && !line(1).portrait_right());
        assert!((shown_secs(3.0, false) - 4.0).abs() < 1e-6);
        assert!((shown_secs(6.0, true) - CUT).abs() < 1e-6);
        assert!((shown_secs(3.0, true) - 4.0).abs() < 1e-6);
        assert_eq!(behind(Some(4.5), 7.0), Behind::Now);
        assert_eq!(behind(Some(1.0), 7.0), Behind::Cut(3.0));
        assert_eq!(behind(Some(1.0), 3.0), Behind::Keep);
        assert_eq!(behind(None, 3.0), Behind::Now);
    }
}

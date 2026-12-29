//! An agent's in-world name tag: which agents get a tag and when (the name flag word), what it
//! says, and the events the UI's name tags follow (show, update, hide).
//!
//! | here | what it is |
//! |---|---|
//! | [`visibility`], [`NameTags`] | Which tags show |
//! | [`CharText`] | What a tag says and its colour |
//! | [`filter`] | The name filters and the keys and prefs behind them |
//! | [`place`] | The tag's place and fade |
//! | [`names`] | The agent's name |
//!
//! **One diff per frame.** Eden computes the agent's whole word once a frame and diffs it once
//! ([`NameTags::set`]). The tag that results is the client's; a frame in which two bits change
//! sends one event.
//!
//! **What Eden sets** (bits with no input are left clear):
//! `0x10` hovered, `0x80`/`0x100` the selection, `0x20` within 1500 of the
//! viewpoint, `0x400`/`0x1000` the name filters ([`filter`]). `0x8`
//! (the cursor's thin cone) is not done;
//! `0x200` (the UI hidden) is set while a cinematic plays; `0x800` (items) has
//! no source in Eden.
//!
//! Source: the bit names from GWCA `NameTagFlags`, as labels only.

pub mod filter;
pub mod names;
pub mod place;

use std::collections::BTreeMap;

use crate::ui_strings::WireText;

/// The name flag word's bits.
pub mod name_flag {
    /// The cursor pick's cone passes the agent (not done).
    pub const PICKED: u32 = 0x8;
    /// The hover agent.
    pub const HIGHLIGHTED: u32 = 0x10;
    /// Within 1500 units of the viewpoint.
    pub const IN_RANGE: u32 = 0x20;
    /// The target the UI shows (the primary selection).
    pub const EVALUATED_TARGET: u32 = 0x80;
    /// The manual target (the secondary selection).
    pub const MANUAL_TARGET: u32 = 0x100;
    /// The UI is hidden: every tag goes.
    pub const SUPPRESSED: u32 = 0x200;
    /// Passes the name filter.
    pub const PASSES_FILTER: u32 = 0x400;
    /// An item not owned by the player: blocks the transient arm only.
    pub const NOT_OWNED_BY_PLAYER: u32 = 0x800;
    /// Passes the nearby filter.
    pub const PASSES_TRANSIENT_FILTER: u32 = 0x1000;
    /// Any of these shows a tag (`& 0x598`).
    pub const ALWAYS: u32 = PICKED | HIGHLIGHTED | EVALUATED_TARGET | MANUAL_TARGET | PASSES_FILTER;
    /// The transient arm: both bits (`& 0x1020 == 0x1020`).
    pub const TRANSIENT_ARM: u32 = IN_RANGE | PASSES_TRANSIENT_FILTER;
}

/// Whether a word shows a tag, and whether only through the transient arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Visibility {
    /// A tag shows.
    pub shown: bool,
    /// It shows through the transient arm only.
    pub transient_only: bool,
}

/// Whether a word shows a tag:
/// `!(f & 0x200) && ((f & 0x598) != 0 || (!(f & 0x800) && (f & 0x1020) == 0x1020))`.
#[must_use]
pub const fn visibility(f: u32) -> Visibility {
    use name_flag::{ALWAYS, NOT_OWNED_BY_PLAYER, SUPPRESSED, TRANSIENT_ARM};
    if f & SUPPRESSED != 0 {
        return Visibility {
            shown: false,
            transient_only: false,
        };
    }
    if f & ALWAYS != 0 {
        return Visibility {
            shown: true,
            transient_only: false,
        };
    }
    let transient = f & NOT_OWNED_BY_PLAYER == 0 && f & TRANSIENT_ARM == TRANSIENT_ARM;
    Visibility {
        shown: transient,
        transient_only: transient,
    }
}

/// The tag's state: hovered beats evaluated beats plain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagState {
    /// `0`.
    Plain,
    /// `1`: the evaluated target.
    Evaluated,
    /// `2`: hovered.
    Hovered,
}

/// The layers by state: plain, evaluated, hovered.
pub const LAYER_PLAIN: i32 = -8;
/// See [`LAYER_PLAIN`].
pub const LAYER_EVALUATED: i32 = -7;
/// See [`LAYER_PLAIN`].
pub const LAYER_HOVERED: i32 = -6;

impl TagState {
    /// `f & 0x10 ? 2 : (f & 0x80 ? 1 : 0)`.
    #[must_use]
    pub const fn of(f: u32) -> Self {
        if f & name_flag::HIGHLIGHTED != 0 {
            Self::Hovered
        } else if f & name_flag::EVALUATED_TARGET != 0 {
            Self::Evaluated
        } else {
            Self::Plain
        }
    }

    /// The tag's frame layer: a hovered tag draws over the others.
    #[must_use]
    pub const fn layer(self) -> i32 {
        match self {
            Self::Plain => LAYER_PLAIN,
            Self::Evaluated => LAYER_EVALUATED,
            Self::Hovered => LAYER_HOVERED,
        }
    }
}

/// The coded name and its colours (ARGB). The title line (outposts, hovered players with a
/// title tier) is not built — Eden has no title tiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharText {
    /// The coded name ([`names`]).
    pub name: WireText,
    /// The consider colour `(1)` ([`filter::consider_colour`]) for a character,
    /// [`filter::GADGET_TAG_COLOUR`] for a gadget, [`filter::item_tag`]'s for
    /// an item.
    pub colour: u32,
    /// The colour of a transient-only tag that is not the evaluated target.
    pub transient_colour: u32,
    /// The tag keeps its backing and clicks on the transient arm (`0` for
    /// characters and gadgets, `1` for items).
    pub flag: bool,
}

impl CharText {
    /// A character's (and a gadget's) text: flag `0`, the transient colour `colour` with alpha
    /// `0xC0`.
    #[must_use]
    pub const fn character(name: WireText, colour: u32) -> Self {
        Self {
            name,
            colour,
            transient_colour: (colour & 0x00FF_FFFF) | (TRANSIENT_ALPHA << 24),
            flag: false,
        }
    }

    /// An item's text: flag `1`, both colours [`filter::item_tag::of`]'s. `name` is the coded
    /// name under that function's flags.
    #[must_use]
    pub const fn item(name: WireText, reserved_for_other: bool) -> Self {
        let (_, colour) = filter::item_tag::of(reserved_for_other);
        Self {
            name,
            colour,
            transient_colour: colour,
            flag: true,
        }
    }
}

/// The text effects of a hovered tag. Assumed (GWCA `AgentNameTagInfo`): underline.
pub const HOVER_EFFECTS: u32 = 0x100;

/// The effect bit a tag's name line always carries.
pub const NAME_EFFECTS: u32 = 0x10;

/// The text's second colour: the first with this alpha, for a transient-only tag that is not
/// the evaluated target.
pub const TRANSIENT_ALPHA: u32 = 0xC0;

/// The text style of characters.
pub const CHAR_TEXT_STYLE: u32 = 0;

/// One agent's name tag, as the UI draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameMessage {
    /// The agent.
    pub agent: u32,
    /// Draw the backing box.
    pub backing: bool,
    /// The tag takes clicks.
    pub clickable: bool,
    /// The coded name.
    pub name: WireText,
    /// The layer's state.
    pub state: TagState,
    /// ARGB, applied when its alpha byte is not zero.
    pub colour: u32,
    /// The text style.
    pub style: u32,
    /// The name line's effects.
    pub effects: u32,
}

/// What a change of the name flag word sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameEvent {
    /// The tag became visible.
    Show(NameMessage),
    /// It changed while its visibility did not.
    Update(NameMessage),
    /// It went.
    Hide(u32),
}

/// The event for agent `agent`'s word changing from `old` to `new`. `text` is asked only when
/// an event is due; no name, no event.
pub fn name_update(
    agent: u32,
    old: u32,
    new: u32,
    force: bool,
    text: impl FnOnce() -> Option<CharText>,
) -> Option<NameEvent> {
    let (was, now) = (visibility(old), visibility(new));
    if was.shown && !now.shown {
        return Some(NameEvent::Hide(agent));
    }
    let state = TagState::of(new);
    if !force && TagState::of(old) == state && was == now {
        return None;
    }
    let text = text()?;
    let evaluated = new & name_flag::EVALUATED_TARGET != 0;
    // Backing and clicks: `transientOnly ? (text.flag || evaluated) : 1`.
    let takes = !now.transient_only || evaluated || text.flag;
    // The transient colour for a transient-only tag not evaluated, else the
    // colour.
    let colour = if now.transient_only && !evaluated {
        text.transient_colour
    } else {
        text.colour
    };
    let hovered = new & name_flag::HIGHLIGHTED != 0;
    let message = NameMessage {
        agent,
        backing: takes,
        clickable: takes,
        name: text.name,
        state,
        colour,
        style: CHAR_TEXT_STYLE,
        effects: NAME_EFFECTS | if hovered { HOVER_EFFECTS } else { 0 },
    };
    Some(if was.shown == now.shown {
        NameEvent::Update(message)
    } else {
        NameEvent::Show(message)
    })
}

/// A tag's own mouse focus as the hover. A clickable tag gaining the mouse focus hovers its
/// agent (the underline, the glow and the ring); losing the focus keeps the hover. The world
/// pick waits while a tag holds the focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagHover {
    /// The tag that held the focus at the last frame.
    last: Option<u32>,
}

impl TagHover {
    /// One frame with `under` (the clickable tag under the pointer): the
    /// agent to hover now (a focus gained), or `None` (no change).
    pub fn frame(&mut self, under: Option<u32>) -> Option<u32> {
        if under == self.last {
            return None;
        }
        self.last = under;
        under
    }

    /// A tag holds the focus, the world pick waits.
    #[must_use]
    pub const fn held(&self) -> bool {
        self.last.is_some()
    }
}

/// Every agent's name flag word, and the diff into [`NameEvent`]s.
#[derive(Debug, Default)]
pub struct NameTags {
    words: BTreeMap<u32, u32>,
}

impl NameTags {
    /// Agent `agent`'s word (`0` before its first [`Self::set`]).
    #[must_use]
    pub fn word(&self, agent: u32) -> u32 {
        self.words.get(&agent).copied().unwrap_or(0)
    }

    /// Agent `agent`'s word becomes `new` ([`name_update`], not forced).
    pub fn set(
        &mut self,
        agent: u32,
        new: u32,
        text: impl FnOnce() -> Option<CharText>,
    ) -> Option<NameEvent> {
        self.set_forced(agent, new, false, text)
    }

    /// [`Self::set`], forced when `force` (the Agent Appearance rules the
    /// tag colours come from changed, `qol::name_colours`): a shown tag is
    /// updated even when its word did not change.
    pub fn set_forced(
        &mut self,
        agent: u32,
        new: u32,
        force: bool,
        text: impl FnOnce() -> Option<CharText>,
    ) -> Option<NameEvent> {
        let old = self.words.get(&agent).copied().unwrap_or(0);
        let mut named = true;
        let event = name_update(agent, old, new, force && visibility(new).shown, || {
            let text = text();
            named = text.is_some();
            text
        });
        // No name yet: nothing was sent, so the next frame tries again.
        self.words.insert(agent, if named { new } else { old });
        event
    }

    /// Forgets every agent `keep` refuses (it left view): a visible tag goes with it.
    pub fn retain(&mut self, keep: impl Fn(u32) -> bool) -> Vec<NameEvent> {
        let mut gone = Vec::new();
        self.words.retain(|&agent, &mut word| {
            let stays = keep(agent);
            if !stays && visibility(word).shown {
                gone.push(NameEvent::Hide(agent));
            }
            stays
        });
        gone
    }
}

#[cfg(test)]
mod tests;

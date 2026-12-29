//! What a left press on a slot does, as a pure function of `(bar style, map,
//! alert key, suppress key, hero, slot)`: a truth table.
//!
//! **Fire on press**: the slot acts on mouse DOWN (desktop; the mobile probe
//! and commit-on-up are not Eden's). **Left only**: the right and middle
//! buttons do nothing, and there is no double-click action — a double click
//! is two presses. None of the rules is a preference.

use super::MapKind;

/// Bar and slot style bits.
pub mod style {
    /// Slot: the tooltip ignores the "disable tips on skill hotkeys" pref.
    pub const TIP_OVERRIDE: u32 = 0x1000;
    /// Slot: a click opens the skills window; darkened while one is open.
    pub const PICKER: u32 = 0x2000;
    /// Slot: may activate (cast / hero priority); gates the key badge.
    pub const CAST: u32 = 0x4000;
    /// Bar only: draw the mode-edge background (HUD).
    pub const BACKGROUND: u32 = 0x8000;
    /// Bar only: force one 8×1 row.
    pub const SINGLE_ROW: u32 = 0x1_0000;
    /// Bar only: no effect.
    pub const UNUSED_100: u32 = 0x100;
    /// The bits the bar passes down to its slots.
    pub const SLOT_MASK: u32 = TIP_OVERRIDE | PICKER | CAST;
}

/// Which skill bar it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind {
    /// The HUD bar.
    Hud,
    /// The hero commander panel's bar.
    Hero,
    /// The skills window's own bar (the editing surface).
    SkillsWindow,
    /// The mobile interface's action cluster: the HUD bar's slots without
    /// its background.
    Mobile,
}

impl BarKind {
    /// The bar's style word: an outpost adds
    /// [`style::PICKER`] to the HUD, hero and mobile bars.
    #[must_use]
    pub const fn bar_style(self, map: MapKind) -> u32 {
        let outpost = matches!(map, MapKind::Outpost);
        match self {
            Self::Hud => {
                let base = style::BACKGROUND | style::CAST;
                if outpost { base | style::PICKER } else { base }
            }
            Self::Hero => {
                let base = style::SINGLE_ROW | style::CAST | style::UNUSED_100;
                if outpost { base | style::PICKER } else { base }
            }
            Self::Mobile => {
                if outpost {
                    style::CAST | style::PICKER
                } else {
                    style::CAST
                }
            }
            Self::SkillsWindow => style::SINGLE_ROW | style::TIP_OVERRIDE | style::UNUSED_100,
        }
    }

    /// The style its eight slots inherit.
    #[must_use]
    pub const fn slot_style(self, map: MapKind) -> u32 {
        self.bar_style(map) & style::SLOT_MASK
    }
}

/// The pointer button of a press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// Left.
    Left,
    /// Right.
    Right,
    /// Middle.
    Middle,
}

/// Everything a press reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the tree's independent inputs, one per branch"
)]
pub struct PressInput {
    /// The slot's style ([`BarKind::slot_style`]).
    pub style: u32,
    /// The map.
    pub map: MapKind,
    /// An alert may be sent: not an observer and a key bound to action `0x94`
    /// is down ([`super::keys::ALERT`]).
    pub alert_held: bool,
    /// The suppress-actions key (action `0xD0`) is held.
    pub suppress_held: bool,
    /// The slot's agent is a hero.
    pub is_hero: bool,
    /// The slot holds a skill (a non-zero skill id).
    pub has_skill: bool,
}

/// What the press does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// 1. Hero + suppress-actions: `CommandHotKeyDisableAi(agent, hotKey)`.
    HeroAiToggle,
    /// 2. Alert key in an outpost: `OrderAlertSimple(9, agent)`.
    AlertSimple,
    /// 3. Picker: toggle the skills window for the slot's agent (a second press
    ///    closes it).
    ToggleSkillsWindow,
    /// 4. No use: the caller starts a drag (which does nothing for an empty
    ///    slot).
    Drag,
    /// 5. Hero, explorable: toggle priority on the current target.
    HeroPriorityToggle,
    /// 6. Cast.
    Cast,
}

/// The simple alert a slot press sends in an outpost.
pub const ALERT_SKILL_SLOT: u32 = 9;

/// A press on a slot: `None` for the right and middle buttons, else
/// [`slot_press`].
#[must_use]
pub const fn mouse_down(button: Button, input: PressInput) -> Option<Press> {
    match button {
        Button::Left => Some(slot_press(input)),
        Button::Right | Button::Middle => None,
    }
}

/// The decision tree of a press.
#[must_use]
pub const fn slot_press(i: PressInput) -> Press {
    if i.is_hero && i.has_skill && i.suppress_held {
        return Press::HeroAiToggle;
    }
    if i.alert_held && matches!(i.map, MapKind::Outpost) {
        return Press::AlertSimple;
    }
    if i.style & style::PICKER != 0 {
        return Press::ToggleSkillsWindow;
    }
    if i.style & style::CAST == 0 || !i.has_skill || !matches!(i.map, MapKind::Explorable) {
        return Press::Drag;
    }
    if i.is_hero {
        return Press::HeroPriorityToggle;
    }
    Press::Cast
}

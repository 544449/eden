//! GWToolbox's minimap "Hold + Click modifiers"
//! (`Widgets/Minimap/Minimap.cpp` at `d67747b9b`) on Eden's compass: which
//! held key makes a compass press draw (the client's own drag), target the
//! agent nearest the press, or walk the player there.
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`KEYS`], [`key_down`] | `available_modifiers_combo` `{"None", "Ctrl", "Shift", "Alt", "Disabled"}` (65-66) and `IsKeyDown` (435-445): None = no modifier held, Disabled = never |
//! | [`DEFAULT_DRAW`], [`DEFAULT_TARGET`], [`DEFAULT_MOVE_TO`] | `MinimapModifierBehaviour_Keymap` (68): Draw None, Target Ctrl, `MoveTo` Alt |
//! | [`press`] | `OnMouseDown` 1730-1755: Target first, then `MoveTo`, then the drawing |
//! | [`nearest`] | `SelectTarget` 1618-1640: the agent closest to the press within 600, living, or a gadget too with "Target gadgets" (`target_gadgets_on_ctrl_click`, off) |
//!
//! Eden's divergences: the Drag key is not built (Eden's compass shows
//! compass range only, it does not pan); a locked chest is not special-cased
//! (GWToolbox targets one without "Target gadgets"); the player's own agent
//! is not a candidate.
//!
//! Source: transcribed from GWToolbox++ `Minimap.cpp` (`upstream/dev`
//! `d67747b9b`).

/// The key choices, by pref value: None, Ctrl, Shift, Alt, Disabled.
pub const KEYS: u32 = 5;
/// `None`: the press with no modifier held.
pub const NONE: u32 = 0;
/// Ctrl (in Eden: the client's alert key, Ctrl by default).
pub const CTRL: u32 = 1;
/// Shift.
pub const SHIFT: u32 = 2;
/// Alt.
pub const ALT: u32 = 3;
/// Never.
pub const DISABLED: u32 = 4;
/// Draw's default (None: the client's plain drag).
pub const DEFAULT_DRAW: u32 = NONE;
/// Target's default.
pub const DEFAULT_TARGET: u32 = CTRL;
/// `MoveTo`'s default.
pub const DEFAULT_MOVE_TO: u32 = ALT;
/// `SelectTarget`'s reach, game units (`600.0f * 600.0f` squared).
pub const TARGET_REACH: f32 = 600.0;

/// The modifiers held at a press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "three independent keys")]
pub struct Mods {
    /// Ctrl (the alert key).
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
    /// Alt.
    pub alt: bool,
}

/// `IsKeyDown(behaviour)` for the behaviour's `key` choice.
#[must_use]
pub const fn key_down(key: u32, m: Mods) -> bool {
    match key {
        NONE => !m.ctrl && !m.shift && !m.alt,
        CTRL => m.ctrl,
        SHIFT => m.shift,
        ALT => m.alt,
        _ => false,
    }
}

/// What a compass press does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Target the nearest agent ([`nearest`]).
    Target,
    /// Walk the player to the point.
    MoveTo,
    /// Draw (the client's drag).
    Draw,
    /// Nothing.
    Nothing,
}

/// The behaviours' keys: draw, target, move to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys {
    /// "Draw".
    pub draw: u32,
    /// "Target".
    pub target: u32,
    /// "`MoveTo`".
    pub move_to: u32,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            draw: DEFAULT_DRAW,
            target: DEFAULT_TARGET,
            move_to: DEFAULT_MOVE_TO,
        }
    }
}

/// `OnMouseDown`'s order: Target, then `MoveTo`, then Draw.
#[must_use]
pub const fn press(keys: Keys, m: Mods) -> Press {
    if key_down(keys.target, m) {
        Press::Target
    } else if key_down(keys.move_to, m) {
        Press::MoveTo
    } else if key_down(keys.draw, m) {
        Press::Draw
    } else {
        Press::Nothing
    }
}

/// `SelectTarget(pos)`: of `agents` (id, position, living), the closest to
/// `at` within [`TARGET_REACH`]; a non-living one only with `gadgets`.
#[must_use]
pub fn nearest(agents: &[(u32, [f32; 2], bool)], at: [f32; 2], gadgets: bool) -> Option<u32> {
    let mut best = TARGET_REACH * TARGET_REACH;
    let mut found = None;
    for &(id, p, living) in agents {
        if !(living || gadgets) {
            continue;
        }
        let (dx, dy) = (p[0] - at[0], p[1] - at[1]);
        let d = dx.mul_add(dx, dy * dy);
        if d < best {
            best = d;
            found = Some(id);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn mods(ctrl: bool, shift: bool, alt: bool) -> Mods {
        Mods { ctrl, shift, alt }
    }

    /// Catches the key choices not reading as GWToolbox's (None = no modifier,
    /// Disabled = never).
    #[test]
    fn click_keys_read_as_gwtoolbox() {
        assert!(key_down(NONE, mods(false, false, false)));
        assert!(!key_down(NONE, mods(false, true, false)));
        assert!(key_down(CTRL, mods(true, false, false)));
        assert!(key_down(SHIFT, mods(false, true, false)));
        assert!(key_down(ALT, mods(false, false, true)));
        assert!(!key_down(DISABLED, mods(true, true, true)));
    }

    /// The Target key: Catches Ctrl+press not targeting, or a plain press
    /// targeting, with the defaults.
    #[test]
    fn click_keys_target_on_ctrl() {
        let k = Keys::default();
        assert_eq!(press(k, mods(true, false, false)), Press::Target);
        assert_eq!(press(k, mods(false, false, false)), Press::Draw);
    }

    /// The `MoveTo` key: Catches Alt+press not walking, or Target losing to it
    /// when both keys are the same.
    #[test]
    fn click_keys_move_to_on_alt() {
        let k = Keys::default();
        assert_eq!(press(k, mods(false, false, true)), Press::MoveTo);
        let same = Keys { move_to: CTRL, ..k };
        assert_eq!(press(same, mods(true, false, false)), Press::Target);
    }

    /// The Draw key: Catches a Draw key set to Shift still drawing on a plain
    /// press, or Disabled drawing.
    #[test]
    fn click_keys_draw_key() {
        let shift = Keys {
            draw: SHIFT,
            ..Keys::default()
        };
        assert_eq!(press(shift, mods(false, true, false)), Press::Draw);
        assert_eq!(press(shift, mods(false, false, false)), Press::Nothing);
        let off = Keys {
            draw: DISABLED,
            ..Keys::default()
        };
        assert_eq!(press(off, mods(false, false, false)), Press::Nothing);
    }

    /// "Target gadgets": Catches the nearest agent past 600, or a gadget,
    /// targeted without the switch.
    #[test]
    fn click_keys_target_gadgets() {
        let agents = [
            (1, [100.0, 0.0], false),
            (2, [300.0, 0.0], true),
            (3, [50.0, 900.0], true),
        ];
        assert_eq!(
            nearest(&agents, [0.0, 0.0], false),
            Some(2),
            "the living one"
        );
        assert_eq!(
            nearest(&agents, [0.0, 0.0], true),
            Some(1),
            "the gadget too"
        );
        assert_eq!(nearest(&agents, [5000.0, 0.0], true), None, "past 600");
    }
}

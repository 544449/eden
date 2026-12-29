//! The client's window styles, the one source of whether a
//! window resizes and how small it may get.
//!
//! Each floating dialog opens with its row's window
//! style: its width is fixed unless `style & 0x08` and its
//! height unless `style & 0x10`. Those two bits are the dialog's
//! resizable axes, and its body art (`window_frame::style::resizable`). The
//! rows' names and styles are `eden_client::floating_dialogs`. The minimum is
//! archive file 96337 `[GmView-Dialog]`'s `SizeMin` ([`SIZE_MIN`]).

use super::widgets::window_frame::style;
use eden_client::floating_dialogs::{self, FIRST_CODE};
use std::cell::Cell;

use super::{FrameId, Nonclient, Rect, Tree, Unit};

/// What a window is, and so where its resizable axes come from: the one
/// source every window's [`Nonclient`] is made from ([`Nonclient::new`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowKind {
    /// A client floating dialog by frame code: the table row's style
    /// ([`dialog`]).
    Dialog(u32),
    /// A client dialog frame of this style outside the
    /// floating-dialog table ([`dlg_axes`]).
    Style(u32),
    /// A client prompt or message box: fixed.
    Prompt,
    /// A GWToolbox or Eden window: resizes both ways, as an `ImGui` window
    /// does ([`GWTB`]).
    Toolbox,
    /// A GWToolbox window that sets `ImGuiWindowFlags_NoResize` (a locked
    /// size) or `ImGuiWindowFlags_AlwaysAutoResize` (the hero team editor),
    /// or a collapsed one: fixed.
    ToolboxFixed,
    /// A HUD element in customize mode ([`CUSTOMIZE`]).
    Customize,
}

impl WindowKind {
    /// The resizable axes, width and height.
    #[must_use]
    pub fn axes(self) -> [bool; 2] {
        match self {
            Self::Dialog(code) => dialog(code).resizable(),
            Self::Style(s) => dlg_axes(s),
            Self::Prompt | Self::ToolboxFixed => [false, false],
            Self::Toolbox => GWTB.resizable(),
            Self::Customize => CUSTOMIZE.resizable(),
        }
    }
}

/// One window's row: its client frame code and name, its dialog
/// style, its minimum size (frame units; 0 = none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyleRow {
    /// The frame code (the floating-dialog index + `0x13`).
    pub code: u32,
    /// The form key and frame name.
    pub name: &'static str,
    /// The dialog style.
    pub style: u32,
    /// `SizeMin`.
    pub min: [Unit; 2],
}

impl StyleRow {
    /// The resizable axes: `style & 0x08` width, `style & 0x10` height.
    #[must_use]
    pub const fn resizable(&self) -> [bool; 2] {
        [
            self.style & style::BODY_08 != 0,
            self.style & style::BODY_10 != 0,
        ]
    }

    /// The window's nonclient area: a caption `caption_h` high across its
    /// width, this row's axes and minimum.
    #[must_use]
    pub fn nonclient(&self, caption_h: Unit) -> Nonclient {
        self.nonclient_min(caption_h, self.min)
    }

    /// [`Self::nonclient`] with another form row's minimum: a dialog shown
    /// on its own form section (`[GmView-Vendor-Big]`, the skill pages').
    #[must_use]
    pub fn nonclient_min(&self, caption_h: Unit, min: [Unit; 2]) -> Nonclient {
        Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, caption_h),
            WindowKind::Dialog(self.code),
            min,
        )
    }
}

/// The row of frame code `code` (`0x13`..=`0x4c`): its name and style from
/// the floating-dialog table, its minimum from [`SIZE_MIN`]. Past the
/// table: no name, style 0, a fixed window.
#[must_use]
pub fn dialog(code: u32) -> StyleRow {
    let index = code
        .checked_sub(FIRST_CODE)
        .and_then(|i| usize::try_from(i).ok());
    let min = index
        .and_then(|i| SIZE_MIN.get(i))
        .copied()
        .unwrap_or([0.0; 2]);
    let (name, style) = floating_dialogs::row(code).unwrap_or(("", 0));
    StyleRow {
        code,
        name,
        style,
        min,
    }
}

/// A window taken from GWToolbox. In GWToolbox every such
/// window and widget opens with `ImGui::Begin(Name(), …, GetWinFlags())`, and
/// `ToolboxUIElement::GetWinFlags` adds `ImGuiWindowFlags_NoResize` only while
/// the user has locked its size (`lock_size`, off by default). So it resizes
/// both ways; its minimum is the builder's own (its content).
pub const GWTB: StyleRow = StyleRow {
    code: 0,
    name: "GWToolbox window",
    style: style::BODY_08 | style::BODY_10,
    min: [0.0, 0.0],
};

/// The axes a dialog frame of style `style` resizes in: the resize grip
/// exists only with `style & 0x18`, `0x08` the
/// width, `0x10` the height. The
/// message boxes and the login-flow dialogs have none.
#[must_use]
pub const fn dlg_axes(style: u32) -> [bool; 2] {
    [style & style::BODY_08 != 0, style & style::BODY_10 != 0]
}

/// Customize mode's frames. The eight corner/edge handles exist
/// only in customize mode: a HUD element being placed resizes both ways.
pub const CUSTOMIZE: StyleRow = StyleRow {
    code: 0,
    name: "customize mode",
    style: style::BODY_08 | style::BODY_10,
    min: [0.0, 0.0],
};

/// A GWToolbox widget's least size, device px: Dear `ImGui`'s
/// `ImGuiStyle::WindowMinSize` default (32 × 32), which bounds a resize of
/// an `ImGui` window that sets no minimum of its own.
pub const GWTB_MIN_PX: Unit = 32.0;

/// The frame code of row 55, `Vendor`.
const VENDOR: u32 = 0x4a;
/// The frame code of row 46, `SkillTome`.
const SKILL_TOME: u32 = 0x41;
/// The frame code of row 44, `DlgSkillCapture`.
const SKILL_CAPTURE: u32 = 0x3f;

/// Row 55, `Vendor` (code `0x4a`): every NPC service page's window.
#[must_use]
pub fn vendor() -> StyleRow {
    dialog(VENDOR)
}

/// Row 46, `SkillTome` (code `0x41`).
#[must_use]
pub fn skill_tome() -> StyleRow {
    dialog(SKILL_TOME)
}

/// Row 44, `DlgSkillCapture` (code `0x3f`).
#[must_use]
pub fn skill_capture() -> StyleRow {
    dialog(SKILL_CAPTURE)
}

/// The size a window's content was last laid out at, so a
/// per-frame hook lays it out again after a grip drag.
#[derive(Debug, Default)]
pub struct LaidSize(Cell<[Unit; 2]>);

impl LaidSize {
    /// Records `window`'s current size (at the start of a layout).
    pub fn note(&self, tree: &Tree, window: FrameId) {
        if let Some(r) = tree.rect(window) {
            self.0.set([r.w, r.h]);
        }
    }

    /// `window`'s size differs from the one last noted.
    #[must_use]
    #[allow(clippy::float_cmp, reason = "exact change detection of a stored size")]
    pub fn changed(&self, tree: &Tree, window: FrameId) -> bool {
        tree.rect(window)
            .is_some_and(|r| [r.w, r.h] != self.0.get())
    }
}

/// `SizeMin` by floating-dialog row (frame code `0x13 + row`), frame units;
/// 0 = none. Each row's archive form key is in its comment.
pub const SIZE_MIN: [[Unit; 2]; floating_dialogs::ROWS] = [
    [0.0, 0.0],     // 0x13 AgentCommander0
    [0.0, 0.0],     // 0x14 AgentCommander1
    [0.0, 0.0],     // 0x15 AgentCommander2
    [0.0, 0.0],     // 0x16 AgentCommander3
    [0.0, 0.0],     // 0x17 AgentCommander4
    [0.0, 0.0],     // 0x18 AgentCommander5
    [0.0, 0.0],     // 0x19 AgentCommander6
    [200.0, 200.0], // 0x1a Announcement
    [280.0, 250.0], // 0x1b Attributes
    [400.0, 400.0], // 0x1c AutoTourn
    [250.0, 500.0], // 0x1d DeckBuilder
    [290.0, 380.0], // 0x1e Dye
    [450.0, 300.0], // 0x1f FeatBoard
    [240.0, 150.0], // 0x20 Friends
    [380.0, 450.0], // 0x21 Guild
    [700.0, 640.0], // 0x22 HairStyle
    [200.0, 150.0], // 0x23 HelpGuide
    [0.0, 0.0],     // 0x24 Inventory
    [0.0, 0.0],     // 0x25 InvAccount
    [0.0, 0.0],     // 0x26 InvAggregate
    [0.0, 0.0],     // 0x27 InvAuxiliary
    [0.0, 0.0],     // 0x28 InvEquipSet
    [500.0, 0.0],   // 0x29 InvUpgrade
    [128.0, 160.0], // 0x2a MapWindow
    [500.0, 590.0], // 0x2b MercenaryRoster
    [0.0, 100.0],   // 0x2c NPCInteract
    [300.0, 200.0], // 0x2d ObserveSelect
    [350.0, 200.0], // 0x2e PartyBattle
    [0.0, 100.0],   // 0x2f PartyContextMenu
    [200.0, 240.0], // 0x30 PartyMinions
    [600.0, 300.0], // 0x31 PartySearch
    [0.0, 0.0],     // 0x32 PetCommanderPlayer
    [0.0, 0.0],     // 0x33 PetCommanderHero0
    [0.0, 0.0],     // 0x34 PetCommanderHero1
    [0.0, 0.0],     // 0x35 PetCommanderHero2
    [0.0, 0.0],     // 0x36 PetCommanderHero3
    [0.0, 0.0],     // 0x37 PetCommanderHero4
    [0.0, 0.0],     // 0x38 PetCommanderHero5
    [0.0, 0.0],     // 0x39 PetCommanderHero6
    [600.0, 500.0], // 0x3a PvpItemCreate
    [200.0, 300.0], // 0x3b Quest
    [500.0, 0.0],   // 0x3c Salvage
    [230.0, 154.0], // 0x3d ScoreChart
    [350.0, 300.0], // 0x3e SelectMission
    [350.0, 400.0], // 0x3f DlgSkillCapture
    [0.0, 0.0],     // 0x40 DlgSkillPlace
    [250.0, 350.0], // 0x41 SkillTome
    [0.0, 0.0],     // 0x42 TempltCodeEquip
    [0.0, 0.0],     // 0x43 TempltCodeSkill
    [250.0, 150.0], // 0x44 TempltLoadEquip
    [250.0, 150.0], // 0x45 TempltLoadSkill
    [250.0, 150.0], // 0x46 TempltManage
    [250.0, 150.0], // 0x47 TempltSaveEquip
    [250.0, 150.0], // 0x48 TempltSaveSkill
    [0.0, 0.0],     // 0x49 DlgTrade
    // `[GmView-Vendor] Vendor = 262,134,470,500, (no lock), 470,400`:
    // the dialog form has no row; the min is the Vendor form's.
    [470.0, 400.0], // 0x4a Vendor
    [0.0, 100.0],   // 0x4b NPCInteract
    [0.0, 0.0],     // 0x4c Vote
];

#[cfg(test)]
mod tests {
    use super::{SKILL_CAPTURE, SKILL_TOME, VENDOR, dialog};

    #[test]
    fn no_builder_writes_its_axes_by_hand() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/game");
        let mut files = Vec::new();
        walk(&root, &mut files);
        let mut found = Vec::new();
        for f in files {
            let rel = f
                .strip_prefix(&root)
                .map_or_default(|r| r.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"));
            if rel.contains("tests")
                || ["tree.rs", "tree/geometry.rs", "demo.rs", "window_styles.rs"]
                    .contains(&rel.as_str())
            {
                continue;
            }
            let text = std::fs::read_to_string(&f).unwrap_or_default();
            if text
                .lines()
                .any(|l| l.trim_start().starts_with("resizable: ["))
            {
                found.push(rel);
            }
        }
        assert!(
            found.is_empty(),
            "take the axes from `window_styles` (a client row, `dlg_axes`, GWTB): {found:?}"
        );
    }

    /// A row takes its name and style from the table and its minimum from
    /// `SIZE_MIN`; past the table there is no row. Catches the minimum taken
    /// from the wrong row.
    #[test]
    fn a_row_takes_the_tables_style_and_its_minimum() {
        let vendor = dialog(VENDOR);
        assert_eq!(vendor.name, "Vendor");
        assert_eq!(vendor.resizable(), [true, true]);
        assert_eq!(vendor.min, [470.0, 400.0]);
        assert_eq!(dialog(SKILL_TOME).min, [250.0, 350.0]);
        assert_eq!(dialog(SKILL_CAPTURE).min, [350.0, 400.0]);
        for past in [0x12, 0x4d] {
            let r = dialog(past);
            assert_eq!((r.name, r.style, r.min), ("", 0, [0.0, 0.0]), "{past:#x}");
        }
    }

    /// The named rows are the Vendor, `SkillTome` and `DlgSkillCapture`;
    /// they and the templates' Load / Save / Manage rows resize both ways;
    /// Inventory, `DlgTrade`, Salvage, the first agent commander and the
    /// templates' Code rows are fixed.
    #[test]
    fn the_client_rows_give_the_axes() {
        assert_eq!(
            [VENDOR, SKILL_TOME, SKILL_CAPTURE].map(|c| dialog(c).name),
            ["Vendor", "SkillTome", "DlgSkillCapture"]
        );
        for code in [VENDOR, SKILL_TOME, SKILL_CAPTURE] {
            assert_eq!(dialog(code).resizable(), [true, true], "{code:#x}");
        }
        for code in 0x44..=0x48 {
            assert_eq!(dialog(code).resizable(), [true, true], "{code:#x}");
        }
        for code in [0x24, 0x49, 0x3c, 0x13, 0x42, 0x43] {
            assert_eq!(dialog(code).resizable(), [false, false], "{code:#x}");
        }
    }
}

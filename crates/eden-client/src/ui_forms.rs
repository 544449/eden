//! The retail UI forms file as owned data: every form's design size and every
//! control's default rect, lock letters and minimum size.
//!
//! `eden-ui` may not name `eden-assets`, so this module is the
//! seam, the same shape as [`crate::ui_art`]: it reads the archive **fileId
//! 96337** through `eden-store`, parses it with `eden_assets::forms`, and hands
//! out only the owned types below. Every `eden-assets` value is converted by
//! **exhaustive destructuring**, so a field added on that side fails to
//! compile here instead of being dropped silently.
//!
//! What the values mean — the INI grammar, the field reads, the lock letters —
//! is `eden_assets::forms`' module docs. The placement math is
//! `eden_ui::game::forms`'.
//!
//! Names are authored data from the archive, never runtime text: a
//! form or control name is the client's own identifier, and the frame tree
//! binds children by it.
//!
//! No game bytes are held beyond run time.

use std::path::Path;

use eden_assets::forms::{ControlSpec, Form, FormsFile};
use eden_store::LegacyArchiveSource;

/// The forms file's id.
pub const FORMS_FILE_ID: u32 = 96_337;

/// The forms file's lock bits, as `eden-ui` may name them. The values are
/// `eden_assets::forms::locks`', so the two cannot drift. **Not** the frame's
/// anchor bits: `b1 l2 r4 t8` here.
pub mod locks {
    use eden_assets::forms::locks as l;
    /// `b`: keep the distance to the bottom edge.
    pub const BOTTOM: u32 = l::BOTTOM;
    /// `l`: keep the distance to the left edge.
    pub const LEFT: u32 = l::LEFT;
    /// `r`: keep the distance to the right edge.
    pub const RIGHT: u32 = l::RIGHT;
    /// `t`: keep the distance to the top edge.
    pub const TOP: u32 = l::TOP;
    /// `s`: size and place relative to the screen.
    pub const SCREEN: u32 = l::SCREEN;
    /// `h`: centre horizontally; `PosX` is an offset from that.
    pub const H_CENTRE: u32 = l::H_CENTRE;
    /// `v`: centre vertically; `PosY` is an offset from that.
    pub const V_CENTRE: u32 = l::V_CENTRE;
    /// `bz`: inset the bottom edge by the safe zone.
    pub const BOTTOM_SAFE: u32 = l::BOTTOM_SAFE;
    /// `lz`: inset the left edge by the safe zone.
    pub const LEFT_SAFE: u32 = l::LEFT_SAFE;
    /// `rz`: inset the right edge by the safe zone.
    pub const RIGHT_SAFE: u32 = l::RIGHT_SAFE;
    /// `tz`: inset the top edge by the safe zone.
    pub const TOP_SAFE: u32 = l::TOP_SAFE;
}

/// Why the forms file could not be had.
#[derive(Debug, thiserror::Error)]
pub enum UiFormsError {
    /// The archive would not open, or fileId 96337 would not read.
    #[error("forms archive: {0}")]
    Archive(String),
    /// The file was read and refused (`eden_assets::forms::FormsError`).
    #[error("forms file: {0}")]
    Parse(String),
}

/// One control key: design-space units, top-down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiFormControl {
    /// The key, as written; matching is ASCII case-insensitive.
    pub name: String,
    /// `PosX`, `PosY`.
    pub pos: [i16; 2],
    /// `SizeX`, `SizeY`; 0 is "the frame's own size".
    pub size: [u16; 2],
    /// The lock letters as [`locks`] bits.
    pub locks: u32,
    /// `SizeMinX`, `SizeMinY`; 0 is "no minimum".
    pub min: [u16; 2],
}

/// One form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiForm {
    /// The section name; matching is ASCII case-insensitive.
    pub name: String,
    /// `DefSize`: the design size the controls are written against.
    pub def_size: [u16; 2],
    /// `ScaleMode = contain`.
    pub contain: bool,
    /// The controls, in file order.
    pub controls: Vec<UiFormControl>,
}

impl UiForm {
    /// The control named `name`, compared case-insensitively, as the client does. `&'static` so
    /// only authored names are looked up.
    pub fn control(&self, name: &'static str) -> Option<&UiFormControl> {
        self.controls
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }
}

/// The parsed forms file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiForms {
    forms: Vec<UiForm>,
}

impl UiForms {
    /// Forms made by the caller (Eden's own layouts).
    #[must_use]
    pub const fn new(forms: Vec<UiForm>) -> Self {
        Self { forms }
    }

    /// Reads fileId 96337 from `game_dat` and parses it.
    ///
    /// # Errors
    ///
    /// [`UiFormsError::Archive`] if `game_dat` will not open or the file will
    /// not read; [`UiFormsError::Parse`] if the parser refuses it.
    pub fn open(game_dat: &Path) -> Result<Self, UiFormsError> {
        let source = LegacyArchiveSource::open(game_dat)
            .map_err(|e| UiFormsError::Archive(e.to_string()))?;
        Self::open_source(&source)
    }

    /// Over any game-data source.
    ///
    /// # Errors
    ///
    /// As [`Self::open`], minus the archive's open.
    pub fn open_source(source: &dyn eden_store::AssetSource) -> Result<Self, UiFormsError> {
        let bytes = crate::geometry::fetch(source, FORMS_FILE_ID)
            .map_err(|e| UiFormsError::Archive(e.to_string()))?;
        Self::parse(&bytes)
    }

    /// Parses forms-file bytes (a test, or a caller that already has them).
    ///
    /// # Errors
    ///
    /// [`UiFormsError::Parse`] if the parser refuses them.
    pub fn parse(bytes: &[u8]) -> Result<Self, UiFormsError> {
        let file = FormsFile::parse(bytes).map_err(|e| UiFormsError::Parse(e.to_string()))?;
        Ok(convert(file))
    }

    /// Every form, in file order.
    pub fn forms(&self) -> &[UiForm] {
        &self.forms
    }

    /// The form named `name`, compared case-insensitively, as the client does. `&'static` so only
    /// authored names are looked up.
    pub fn form(&self, name: &'static str) -> Option<&UiForm> {
        self.forms
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
    }
}

/// Exhaustive destructuring: a field added to `eden_assets::forms` breaks
/// this, not the caller.
fn convert(file: FormsFile) -> UiForms {
    let FormsFile { forms } = file;
    UiForms {
        forms: forms.into_iter().map(convert_form).collect(),
    }
}

fn convert_form(form: Form) -> UiForm {
    let Form {
        name,
        def_size,
        contain,
        controls,
    } = form;
    UiForm {
        name,
        def_size,
        contain,
        controls: controls.into_iter().map(convert_control).collect(),
    }
}

fn convert_control(control: ControlSpec) -> UiFormControl {
    let ControlSpec {
        name,
        pos,
        size,
        locks,
        min,
    } = control;
    UiFormControl {
        name,
        pos,
        size,
        locks,
        min,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_crosses_the_seam() {
        let forms = UiForms::parse(
            b"[Dlg]\r\nDefSize= 640, 435\r\nScaleMode = contain\r\n\
              BtnOk= 668, -566, 120, 32, rzb, 100, 20\r\n",
        )
        .unwrap();
        let dlg = forms.form("DLG").unwrap();
        assert_eq!((dlg.def_size, dlg.contain), ([640, 435], true));
        assert_eq!(
            *dlg.control("btnok").unwrap(),
            UiFormControl {
                name: "BtnOk".into(),
                pos: [668, -566],
                size: [120, 32],
                locks: locks::RIGHT | locks::RIGHT_SAFE | locks::BOTTOM,
                min: [100, 20],
            }
        );
        assert_eq!(forms.forms().len(), 1);
    }

    #[test]
    fn a_refused_file_is_a_parse_error() {
        assert!(matches!(
            UiForms::parse(b"K=1\n[A]\n"),
            Err(UiFormsError::Parse(_))
        ));
        assert!(matches!(
            UiForms::open(Path::new("no/such/archive.dat")),
            Err(UiFormsError::Archive(_))
        ));
    }

    #[test]
    #[ignore = "requires the real Gw.dat; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
    fn the_retail_forms_load() {
        let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
        let Some(dat) = crate::retail_dat::game_dat() else {
            return;
        };
        let forms = match UiForms::open(&dat) {
            Ok(forms) => forms,
            Err(error) => {
                assert!(
                    !required,
                    "EDEN_REQUIRE_GAME_DAT=1 and UiForms::open failed: {error}"
                );
                println!("SKIPPED -- NOT A PASS: UiForms::open failed ({error}).");
                return;
            }
        };
        // Every form a window is placed by; how many others there are differs
        // from one archive to the next.
        let missing: Vec<&str> = [
            "GmView",
            "GmView-Dialog",
            "GmView-Dye",
            "GmView-Hair",
            "GmView-MercenaryRoster",
            "GmView-Party",
            "GmView-Trade",
            "GmView-Trade-Prompt",
            "GmMobileActionCluster",
            "GmGoldSplit",
            "GmGoldEdit",
            "Inventory-Aux",
            "Inventory-Bags",
            "Inventory-EquipSet",
            "Inventory-Equipment",
            "InventoryMobile",
            "Attributes-ListItem-Mobile",
            "ObGameCard",
            "FriendsListStatus",
            "UiOptions",
            "VnBuy",
            "VnQuantity",
            "UiCharSelect",
            "CharCreate-ItemColorGroup",
            "CharCreate-PvpPvm",
            "ActCdKey",
            "Loading",
            // The map info frame's three forms: hyphens, not underscores.
            "GmMapInfo",
            "GmMapInfo-GuildHall",
            "GmMapInfo-UsingPortList",
        ]
        .into_iter()
        .filter(|name| forms.form(name).is_none())
        .collect();
        assert_eq!(missing, Vec::<&str>::new());
        let friends = forms
            .form("GmView-Dialog")
            .unwrap()
            .control("Friends")
            .unwrap();
        assert_eq!(
            (friends.pos, friends.size, friends.locks, friends.min),
            ([600, 60], [300, 500], locks::TOP | locks::RIGHT, [240, 150])
        );
    }
}

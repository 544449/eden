//! The floating dialogs: each one's frame name and window style, by frame code (`0x13 + row`).
//!
//! Saved window positions and the layout files key on the names; the row order (the frame
//! code) and the styles are the client's. In a style, `0x08` and `0x10` are the
//! resizable axes, width and height.

/// The frame code of row 0.
pub const FIRST_CODE: u32 = 0x13;
/// The table's rows.
pub const ROWS: usize = 58;

/// The window styles the rows use.
pub mod style {
    /// No style bit.
    pub const NONE: u32 = 0x0;
    /// Bit `0x01` alone.
    pub const BARE: u32 = 0x1;
    /// No resize axis.
    pub const FIXED: u32 = 0x141;
    /// [`FIXED`] with both resize axes (`0x08 | 0x10`).
    pub const SIZED: u32 = 0x159;
    /// [`SIZED`] with bit `0x400`.
    pub const SIZED_400: u32 = 0x559;
    /// The agent and pet commanders' style: no resize axis.
    pub const COMMANDER: u32 = 0x563;
}

/// Each floating dialog's `(frame name, window style)`, row 0 (frame code
/// [`FIRST_CODE`]) first. `NPCInteract` has two rows.
pub const FLOATING_DIALOGS: [(&str, u32); ROWS] = {
    use style::{BARE, COMMANDER, FIXED, NONE, SIZED, SIZED_400};
    [
        ("AgentCommander0", COMMANDER),
        ("AgentCommander1", COMMANDER),
        ("AgentCommander2", COMMANDER),
        ("AgentCommander3", COMMANDER),
        ("AgentCommander4", COMMANDER),
        ("AgentCommander5", COMMANDER),
        ("AgentCommander6", COMMANDER),
        ("Announcement", SIZED),
        ("Attributes", SIZED),
        ("AutoTourn", SIZED),
        ("DeckBuilder", SIZED),
        ("Dye", SIZED_400),
        ("FeatBoard", SIZED),
        ("Friends", SIZED),
        ("Guild", SIZED),
        ("HairStyle", FIXED),
        ("HelpGuide", SIZED),
        ("Inventory", FIXED),
        ("InvAccount", FIXED),
        ("InvAggregate", SIZED),
        ("InvAuxiliary", FIXED),
        ("InvEquipSet", FIXED),
        ("InvUpgrade", FIXED),
        ("MapWindow", SIZED),
        ("MercenaryRoster", FIXED),
        ("NPCInteract", BARE),
        ("ObserveSelect", SIZED),
        ("PartyBattle", SIZED),
        ("PartyContextMenu", NONE),
        ("PartyMinions", SIZED),
        ("PartySearch", SIZED),
        ("PetCommanderPlayer", COMMANDER),
        ("PetCommanderHero0", COMMANDER),
        ("PetCommanderHero1", COMMANDER),
        ("PetCommanderHero2", COMMANDER),
        ("PetCommanderHero3", COMMANDER),
        ("PetCommanderHero4", COMMANDER),
        ("PetCommanderHero5", COMMANDER),
        ("PetCommanderHero6", COMMANDER),
        ("PvpItemCreate", SIZED),
        ("Quest", SIZED),
        ("Salvage", FIXED),
        ("ScoreChart", SIZED),
        ("SelectMission", SIZED),
        ("DlgSkillCapture", SIZED),
        ("DlgSkillPlace", BARE),
        ("SkillTome", SIZED),
        ("TempltCodeEquip", FIXED),
        ("TempltCodeSkill", FIXED),
        ("TempltLoadEquip", SIZED),
        ("TempltLoadSkill", SIZED),
        ("TempltManage", SIZED),
        ("TempltSaveEquip", SIZED),
        ("TempltSaveSkill", SIZED),
        ("DlgTrade", FIXED),
        ("Vendor", SIZED),
        ("NPCInteract", FIXED),
        ("Vote", NONE),
    ]
};

/// The `(frame name, window style)` of frame code `code`, if the table has
/// a row for it.
#[must_use]
pub fn row(code: u32) -> Option<(&'static str, u32)> {
    let index = usize::try_from(code.checked_sub(FIRST_CODE)?).ok()?;
    FLOATING_DIALOGS.get(index).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One row per code from `0x13`, none before or past them; the two
    /// `NPCInteract` rows differ in style.
    #[test]
    fn the_rows_are_by_frame_code() {
        assert_eq!(row(0x13), Some(("AgentCommander0", style::COMMANDER)));
        assert_eq!(row(0x4a), Some(("Vendor", style::SIZED)));
        assert_eq!(row(0x4c), Some(("Vote", style::NONE)));
        assert_eq!(row(0x12), None);
        assert_eq!(row(0x13 + 58), None);
        assert_eq!(row(0x2c), Some(("NPCInteract", style::BARE)));
        assert_eq!(row(0x4b), Some(("NPCInteract", style::FIXED)));
    }

    /// Every name but `NPCInteract` names one row.
    #[test]
    fn every_other_name_is_one_row() {
        for (i, (name, _)) in FLOATING_DIALOGS.iter().enumerate() {
            let count = FLOATING_DIALOGS.iter().filter(|(n, _)| n == name).count();
            let expected = if *name == "NPCInteract" { 2 } else { 1 };
            assert_eq!(count, expected, "row {i} {name}");
        }
    }
}

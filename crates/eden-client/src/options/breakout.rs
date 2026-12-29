//! GWToolbox's per-element breakout button
//! settings (`ToolboxUIElement.cpp` 147-149 fields, 514-531 rows, upstream
//! `d67747b9b`): "Lock breakout button position" (`lock_breakout_button`,
//! off) and "Breakout position" (`breakout_pos`, the button's top-left
//! corner), one set per element with a "Show breakout button" box
//! ([`PrefId::Breakout`]`(slot, field)`; the slots are [`SLOTS`]).
//!
//! Stored as the model's other set prefs and written to the prefs file as
//! `EdenBreakoutSlot_<slot>_<field> <value>` lines ([`KEY_PREFIX`]): one key
//! per setting, as `eden.toml`'s `[prefs]` table keeps one value per key.
//! The position is device px; the HUD keeps it equal to where the button
//! stands.
//!
//! Source: transcribed from GWToolbox++ `ToolboxUIElement.cpp`
//! (`upstream/dev` `d67747b9b`).

use super::{EdenPref, PrefId};

/// The prefs file's line keys' start (then `<slot>_<field>`).
pub const KEY_PREFIX: &str = "EdenBreakoutSlot_";
/// `lock_breakout_button` (default off).
pub const LOCK: u8 = 0;
/// `breakout_pos[0]`, device px.
pub const X: u8 = 1;
/// `breakout_pos[1]`, device px.
pub const Y: u8 = 2;
/// The field count.
pub const FIELDS: u8 = 3;
/// A position's top, device px (**OURS**: GWToolbox's drag has none).
pub const POS_MAX_PX: u32 = 8192;

/// The elements with a breakout button, by slot: each one's "Show
/// breakout button" switch. Append only: a slot's number is saved in the
/// prefs file.
pub const SLOTS: [EdenPref; 50] = {
    use EdenPref as P;
    [
        P::BreakoutPcons,
        P::BreakoutHotkeys,
        P::BreakoutBuilds,
        P::BreakoutHeroBuilds,
        P::BreakoutTravel,
        P::BreakoutNotepad,
        P::BreakoutObjectives,
        P::BreakoutDailyQuests,
        P::BreakoutAccountInv,
        P::BreakoutCompletion,
        P::BreakoutDropTracker,
        P::BreakoutEnemies,
        P::BreakoutObserverExport,
        P::BreakoutObserverParties,
        P::BreakoutObserverPlayer,
        P::BreakoutObserverTarget,
        P::BreakoutTargetInfo,
        P::BreakoutInfo,
        P::BreakoutPartySearch,
        P::BreakoutPartyStats,
        P::BreakoutReroll,
        P::BreakoutArmory,
        P::BreakoutTrade,
        P::BreakoutDamage,
        P::BreakoutSettings,
        P::BreakoutMarket,
        P::BreakoutMaterialPrices,
        P::BreakoutPacketLogger,
        P::BreakoutStringDecoder,
        P::BreakoutPerformance,
        P::BreakoutSkillList,
        P::BreakoutDoorMonitor,
        P::BreakoutGamePreferences,
        P::BreakoutHealth,
        P::BreakoutDistance,
        P::BreakoutCorpses,
        P::BreakoutServerInfo,
        P::BreakoutClock,
        P::BreakoutTimer,
        P::BreakoutLatency,
        P::BreakoutVanquish,
        P::BreakoutFavor,
        P::BreakoutTitleTracker,
        P::BreakoutAlcohol,
        P::BreakoutBonds,
        P::BreakoutBountyKills,
        P::BreakoutGold,
        P::BreakoutFps,
        P::BreakoutActiveQuest,
        P::BreakoutDayNight,
    ]
};

/// The slot of the element whose "Show breakout button" switch is `shown`.
#[must_use]
pub fn slot_of(shown: EdenPref) -> Option<u8> {
    SLOTS
        .iter()
        .position(|&p| p == shown)
        .and_then(|i| u8::try_from(i).ok())
}

/// Whether `(slot, field)` names a setting.
#[must_use]
pub const fn valid(slot: u8, field: u8) -> bool {
    (slot as usize) < SLOTS.len() && field < FIELDS
}

/// `value` brought into `field`'s domain.
#[must_use]
pub const fn clamp(field: u8, value: u32) -> u32 {
    if field == LOCK {
        if value == 0 { 0 } else { 1 }
    } else if value > POS_MAX_PX {
        POS_MAX_PX
    } else {
        value
    }
}

/// Setting `(slot, field)`'s line key.
#[must_use]
pub fn key(slot: u8, field: u8) -> String {
    format!("{KEY_PREFIX}{slot}_{field}")
}

/// One line's `key` and `raw` value, `None` when it is not such a line,
/// will not parse or names no setting.
#[must_use]
pub fn parse(key: &str, raw: &str) -> Option<(PrefId, u32)> {
    let (slot, field) = key.strip_prefix(KEY_PREFIX)?.split_once('_')?;
    let slot = slot.parse::<u8>().ok()?;
    let field = field.parse::<u8>().ok()?;
    let value = raw.trim().parse::<u32>().ok()?;
    valid(slot, field).then(|| (PrefId::Breakout(slot, field), clamp(field, value)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Catches the line form, a slot moving, or an out-of-range field accepted.
    #[test]
    fn breakout_lines_parse_and_slots_stay_put() {
        assert_eq!(slot_of(EdenPref::BreakoutPcons), Some(0));
        assert_eq!(slot_of(EdenPref::BreakoutBountyKills), Some(45));
        assert_eq!(slot_of(EdenPref::BreakoutFps), Some(47));
        assert_eq!(slot_of(EdenPref::BreakoutDayNight), Some(49));
        assert_eq!(slot_of(EdenPref::MainWindow), None);
        assert_eq!(key(3, LOCK), "EdenBreakoutSlot_3_0");
        assert_eq!(
            parse(&key(3, LOCK), "5"),
            Some((PrefId::Breakout(3, LOCK), 1))
        );
        assert_eq!(
            parse(&key(2, X), "9000"),
            Some((PrefId::Breakout(2, X), POS_MAX_PX))
        );
        assert_eq!(parse(&key(2, 3), "1"), None, "no such field");
        assert_eq!(parse(&key(50, 0), "1"), None, "no such slot");
        assert_eq!(parse(&key(2, 0), "x"), None, "no number");
        assert_eq!(parse("EdenBreakoutPcons", "1"), None, "a switch's own line");
    }

    /// Catches a setting not surviving the prefs file, or an unset one not
    /// reading 0 (unlocked, unplaced).
    #[test]
    fn breakout_settings_survive_the_prefs_file() {
        use super::super::OptionsPrefs;
        let mut prefs = OptionsPrefs::new();
        assert_eq!(prefs.get(PrefId::Breakout(5, LOCK)), 0);
        assert!(prefs.set(PrefId::Breakout(5, LOCK), 1));
        assert!(prefs.set(PrefId::Breakout(5, Y), 320));
        assert!(!prefs.set(PrefId::Breakout(50, LOCK), 1));
        let text = prefs.merge_into("");
        assert!(text.contains("EdenBreakoutSlot_5_0 1\n"), "{text}");
        let (back, notes) = OptionsPrefs::decode(&text);
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(back.get(PrefId::Breakout(5, LOCK)), 1);
        assert_eq!(back.get(PrefId::Breakout(5, Y)), 320);
        assert_eq!(back.get(PrefId::Breakout(5, X)), 0);
        assert_eq!(back.merge_into(&text).matches(KEY_PREFIX).count(), 2);
    }

    /// `eden.toml`'s `[prefs]` table keeps one value per key: two elements'
    /// settings both survive it (each its own key). Fails with one
    /// `EdenBreakout` key for every line (the last line alone stays).
    #[test]
    fn breakout_settings_survive_the_settings_file() {
        use super::super::OptionsPrefs;
        use crate::setup::settings::Settings;
        let mut prefs = OptionsPrefs::new();
        assert!(prefs.set(PrefId::Breakout(1, LOCK), 1));
        assert!(prefs.set(PrefId::Breakout(7, X), 40));
        let mut settings = Settings::new();
        settings.set_prefs_text(&prefs.merge_into(""));
        let (back, _) = OptionsPrefs::decode(&settings.prefs_text());
        assert_eq!(back.get(PrefId::Breakout(1, LOCK)), 1);
        assert_eq!(back.get(PrefId::Breakout(7, X)), 40);
    }
}

//! GWToolbox's `AcceptFirstAvailableBounty` (`DialogModule.cpp`
//! 405–446, `origin/dev` `090f4ef59`): `/dialog take` with no quest and no
//! tick option takes the open dialog's bounty.
//!
//! - The faction priests (the speaker's coded name, `GetAgentEncName`, is
//!   [`LUXON_PRIEST`] or [`KURZICK_PRIEST`]): unless the player already has
//!   the blessing's effect, GWToolbox's reply chain ([`LUXON_DIALOGS`],
//!   [`KURZICK_DIALOGS`]) is queued ("GW allows you to grab factions
//!   blessings more than once!").
//! - Anyone else: the first option with the bounty icon ([`BOUNTY_ICON`])
//!   and a skill ([`NO_SKILL`] is none) is queued.
//!
//! The option's skill word (`StoC 126`'s last field) is the skill id. The
//! priests' names and the blessings' ids are GWToolbox's / GWCA's (`Skills.h`:
//! `Blessing_of_the_Kurzicks` 593, `Blessing_of_the_Luxons` 1947), checked
//! against the retail text (`retail` tests).
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT) and GWCA.

use eden_text::TERM_FINAL;

use super::DialogQueue;
use crate::npc_dialog::DialogOption;
use crate::ui_strings::WireText;

/// `luxon_priest` (`DialogModule.cpp` 412).
pub const LUXON_PRIEST: &[u16] = &[0x3F69, 0xBAA2, 0xF307, 0x2CC1];
/// `kurzick_priest` (413).
pub const KURZICK_PRIEST: &[u16] = &[0x3E98, 0xDA05, 0xAA38, 0x045D];
/// GWCA `SkillID::Blessing_of_the_Luxons`.
pub const BLESSING_OF_THE_LUXONS: u32 = 1947;
/// GWCA `SkillID::Blessing_of_the_Kurzicks`.
pub const BLESSING_OF_THE_KURZICKS: u32 = 593;
/// The Luxon priest's replies (425).
pub const LUXON_DIALOGS: [u32; 4] = [0x85, 0x86, 0x2, 0x84];
/// The Kurzick priest's: "Interested > Thanks || Lets talk this over >
/// Bribe > Thanks" (432).
pub const KURZICK_DIALOGS: [u32; 5] = [0x85, 0x86, 0x81, 0x2, 0x84];
/// `button_icon == 0x1b`: the option that carries a skill.
pub const BOUNTY_ICON: u32 = 0x1b;
/// `skill_id != 0xffffffff`.
pub const NO_SKILL: u32 = u32::MAX;

/// What the bounty needs besides the dialog's options.
#[derive(Clone, Copy)]
pub struct BountyFacts<'a> {
    /// `GetAgentEncName(dialog agent)` (the agent's coded name); `None`:
    /// no name (nothing is taken).
    pub speaker: Option<&'a WireText>,
    /// `GetPlayerEffectBySkillId(skill) != nullptr`.
    pub has_effect: &'a dyn Fn(u32) -> bool,
}

impl std::fmt::Debug for BountyFacts<'_> {
    /// The speaker's name is not printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BountyFacts")
            .field("speaker", &self.speaker.is_some())
            .finish_non_exhaustive()
    }
}

/// `priest`'s coded name as the server sends it (for a mock or a test that
/// speaks for the server).
#[must_use]
pub fn priest_name(priest: &[u16]) -> WireText {
    let mut units = priest.to_vec();
    units.push(TERM_FINAL);
    WireText::from_wire(units)
}

/// `wcscmp(name, priest) == 0`: the name's units up to its terminator.
fn is_named(name: &WireText, priest: &[u16]) -> bool {
    let units = name.units();
    let end = units
        .iter()
        .position(|&u| u == TERM_FINAL)
        .unwrap_or(units.len());
    units.get(..end) == Some(priest)
}

impl DialogQueue {
    /// `AcceptFirstAvailableBounty`: 1 when replies were queued, else 0.
    pub fn accept_first_bounty(
        &mut self,
        options: &[DialogOption],
        facts: BountyFacts<'_>,
        now_ms: u64,
    ) -> u32 {
        if options.is_empty() {
            return 0;
        }
        let Some(speaker) = facts.speaker else {
            return 0;
        };
        let priests: [(&[u16], u32, &[u32]); 2] = [
            (LUXON_PRIEST, BLESSING_OF_THE_LUXONS, &LUXON_DIALOGS),
            (KURZICK_PRIEST, BLESSING_OF_THE_KURZICKS, &KURZICK_DIALOGS),
        ];
        for (priest, blessing, replies) in priests {
            if is_named(speaker, priest) {
                if (facts.has_effect)(blessing) {
                    return 0;
                }
                self.send_all(replies, now_ms);
                return 1;
            }
        }
        match options
            .iter()
            .find(|o| o.icon == BOUNTY_ICON && o.skill != NO_SKILL)
        {
            Some(o) => {
                self.send(o.id, now_ms);
                1
            }
            None => 0,
        }
    }
}

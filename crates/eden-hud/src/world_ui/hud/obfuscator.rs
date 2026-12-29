//! GWToolbox's Obfuscator (`eden_client::qol::hide_names`) on the world UI.
//!
//! The Obfuscator learns the player table's names (`89`/`90`, before the
//! chat pump names any message from them) and the guild roster's, and
//! hands its swaps to the string service, which applies them to every
//! coded string as it resolves; a switch change re-asks every string.
//! A whisper to a swapped name goes to the real one; `/hideme` and
//! `/obfuscate` flip the switch with a chat line. The player table's names
//! are also the Party Search, Observer Export, Reroll and trade feed's.
//!
//! Source: GWToolbox++ `Obfuscator.cpp` (`origin/dev` `090f4ef59`).

use std::collections::BTreeMap;
use std::sync::Arc;

use eden_client::chat::CommType;
use eden_client::eden_text::{EdenText, resolve};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::QolPrefs;
use eden_client::qol::hide_names::{self, HideNames, Seen};
use eden_client::ui_strings::{Language, StringService};
use eden_ui::game::Resources;

use super::super::WorldUi;
use eden_feeds::chat_feed::ChatFeedItem;

/// The Obfuscator's state and the player table's names.
#[derive(Debug, Default)]
pub(super) struct Obfuscator {
    /// The Obfuscator while on.
    hide: Option<HideNames>,
    /// The player table's names by slot (`89` / `90`).
    players: BTreeMap<u16, Vec<u16>>,
    /// The last friend table (`pump_friends`), for the friends'
    /// aliases.
    pub(in crate::world_ui) friends: Option<eden_client::friends::FriendTable>,
    /// The swaps' version last handed to the string service.
    sent: Option<u32>,
    /// The string service's language at the last pump.
    language: Option<Language>,
    /// A test's shuffle seed.
    seed: Option<u64>,
}

impl Obfuscator {
    /// Player `slot`'s name in the player table (`89`/`90`),
    /// for the Party Search window's local rows.
    pub(super) fn player_name(&self, slot: u16) -> Option<&[u16]> {
        self.players.get(&slot).map(Vec::as_slice)
    }

    /// Finds a player by name: the slot of the player table's row named `name`,
    /// if any.
    pub(super) fn player_named(&self, name: &[u16]) -> Option<u16> {
        self.players
            .iter()
            .find(|(_, n)| n.as_slice() == name)
            .map(|(&slot, _)| slot)
    }
}

/// The shuffle's seed: the clock (GWToolbox seeds with `time(nullptr)`).
fn seed_now() -> u64 {
    eden_client::player_stats::filetime_now()
}

impl WorldUi {
    /// Before each chat pump: the player rows in `items` and the guild
    /// roster learned, the swaps handed to `service`; a switch change asks
    /// every string again.
    pub(in crate::world_ui) fn qol_hide_names(
        &mut self,
        items: &[ChatFeedItem],
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let prefs = QolPrefs::from_prefs(self.options.prefs()).hide_names;
        let own_name = self.options.lists().hide_names_own().to_owned();
        let me = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.player_of(a))
            .and_then(|p| u16::try_from(p).ok());
        let roster = self.hud.guild.roster_names();
        let account = self.skills.account_name().map(<[u16]>::to_vec);
        let aliases = self.friend_alias.aliases();
        let ob = &mut self.hud.obfuscator;
        ob.language = Some(service.language());
        for item in items {
            match item {
                ChatFeedItem::Player { slot, name } => {
                    ob.players.insert(*slot, name.clone());
                }
                ChatFeedItem::Blank { slot } => {
                    ob.players.remove(slot);
                }
                ChatFeedItem::Message(_) | ChatFeedItem::Badges { .. } => {}
            }
        }
        let want = prefs.enabled.then_some(prefs);
        // A switch or the own name changed: `Reset`.
        let changed = want != ob.hide.as_ref().map(HideNames::prefs)
            || ob
                .hide
                .as_ref()
                .is_some_and(|h| !h.own_name().iter().copied().eq(own_name.encode_utf16()));
        if changed {
            let seed = ob.seed.unwrap_or_else(seed_now);
            ob.hide = want.map(|p| HideNames::new(p, seed).with_own_name(&own_name));
        }
        // GWToolbox names the player before it can tell who it is: Eden
        // waits for the controlled slot, so the own names are never swapped
        // by accident.
        if let (Some(hide), Some(me)) = (ob.hide.as_mut(), me) {
            let mut own: Vec<Vec<u16>> = ob
                .players
                .get(&me)
                .map(|n| hide_names_own(n))
                .into_iter()
                .collect();
            own.extend(
                roster
                    .iter()
                    .filter(|r| r.2)
                    .flat_map(|(invited, current, _)| {
                        [hide_names_own(invited), hide_names_own(current)]
                    }),
            );
            // Each name's friend alias (`GetFriend(name)`), as the
            // whisper line finds it (`friend_alias::alias_for`).
            let friends: Vec<(Vec<u16>, Vec<u16>)> = ob.friends.as_ref().map_or_default(|table| {
                ob.players
                    .values()
                    .chain(roster.iter().flat_map(|(i, c, _)| [i, c]))
                    .filter_map(|n| {
                        let alias = eden_client::friend_alias::alias_for(table, aliases, n)?;
                        Some((hide_names_own(n), alias.to_vec()))
                    })
                    .collect()
            });
            let seen = Seen {
                in_char_select: false,
                map_loaded: true,
                own: &own,
                friends: &friends,
            };
            for name in ob.players.values() {
                hide.name(name, seen);
            }
            // `ObfuscateGuildRoster`: the current name, the invited one
            // shown as it; the invited one alone when no current.
            for (invited, current, _) in &roster {
                if current.is_empty() {
                    hide.name(invited, seen);
                } else if let Some(swap) = hide.name(current, seen) {
                    hide.alias(invited, &swap);
                }
            }
            // (404–421): the account name, asked
            // as a character-select name (`ObfuscateName(.., true)`); with a
            // map loaded that swaps only with `rename_self`.
            if let Some(account) = account.as_deref() {
                hide.name(
                    account,
                    Seen {
                        in_char_select: true,
                        ..seen
                    },
                );
            }
        }
        let version = ob.hide.as_ref().map(HideNames::version);
        if changed || version != ob.sent {
            service.set_name_rewrite(ob.hide.as_ref().map(|h| Arc::new(h.rewrite())));
            ob.sent = version;
        }
        if changed {
            service.refetch();
            res.strings().invalidate_all(service.epoch());
        }
    }

    /// A double click on a sender's name in the chat log: the player-name
    /// lookup in the player table (a swapped name is the real one's), the
    /// agent known to the targeting, then the keyboard focus dropped and the
    /// agent selected (local; nothing is sent). An unknown name does nothing.
    pub(in crate::world_ui) fn chat_target_player(
        &mut self,
        tree: &mut eden_ui::game::Tree,
        name: &[u16],
    ) {
        let ob = &self.hud.obfuscator;
        let real = ob
            .hide
            .as_ref()
            .and_then(|h| h.unobfuscate(name))
            .unwrap_or(name);
        let Some(agent) = ob
            .player_named(real)
            .and_then(|p| self.party_host.agent_of(u32::from(p)))
            .filter(|&a| self.targeting.position(a).is_some())
        else {
            return;
        };
        tree.set_key_focus(None);
        self.selections.push(agent);
    }

    /// `OnSendChat`: a whisper to a swapped name goes to the real one.
    pub(in crate::world_ui) fn qol_whisper(&self, text: Vec<u16>) -> Vec<u16> {
        self.hud
            .obfuscator
            .hide
            .as_ref()
            .and_then(|h| hide_names::whisper_recipient(h, &text))
            .unwrap_or(text)
    }

    /// `/hideme`, `/obfuscate` (`CmdObfuscate`): the switch flips, with a
    /// chat line (`Obfuscate`'s flash); never sent.
    pub(in crate::world_ui) fn qol_command(&mut self, typed: &[u16]) -> bool {
        // The `/transmo` family, never sent.
        if self.qol_transmo_command(typed) {
            return true;
        }
        if !hide_names::is_command(typed) {
            return false;
        }
        let on = QolPrefs::from_prefs(self.options.prefs())
            .hide_names
            .enabled;
        self.options
            .set_pref(PrefId::Eden(EdenPref::HideNames), u32::from(!on));
        let language = self.hud.obfuscator.language.unwrap_or(Language(0));
        let text = if on {
            EdenText::QolHideNamesOff
        } else {
            EdenText::QolHideNamesOn
        };
        self.chat
            .system_text(CommType::Global.wire(), &resolve(text, None, language));
        true
    }
}

/// A name as the Obfuscator compares it (`SanitizePlayerName`).
fn hide_names_own(name: &[u16]) -> Vec<u16> {
    eden_client::qol::attention::sanitize_name(name)
}

#[cfg(test)]
mod tests;

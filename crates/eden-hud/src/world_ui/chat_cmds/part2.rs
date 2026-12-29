//! GWToolbox's chat commands part 2 in the world
//! (`eden_client::qol::cmds_part2`' rules; `ChatCommands.cpp`):
//!
//! - `/pref <name> [value|toggle]`, `/pref list`: a client pref of Eden's
//!   Options model, found by its label decoded in English and slugged (the
//!   string service's English request; the client's language when the
//!   install has no English row). Answered once the labels have landed
//!   (GWToolbox matches whatever has decoded at the time).
//! - `/custommarker clear|<x> <y>`: the world map's custom marker
//!   (`MapsHud::custom_marker_command`), placed on the current zone's world,
//!   once the player is in a map (`GetControlledCharacter`).
//!
//! Left out (no Eden counterpart): `/config` (GWToolbox's own settings
//! registry and its ini sections), `/exportskills` (the Skill List window's
//! `skills.json`), `/litecensus` (Eden's own `LITE` chunk debug census,
//! `eden_client::qol::lite_census`). The lines are GWToolbox's English `Log` text.
//!
//! Eden-original glue; the rules are `eden_client::qol::cmds_part2`'.

use std::collections::HashMap;

use eden_client::options::PrefId;
use eden_client::qol::cmds_part2::{
    self, MARKER_SYNTAX, MarkerArg, PREF_CURRENT, PREF_LIST, PREF_SYNTAX, PREF_UNKNOWN,
    PREF_VALUES, PREFS, PrefLabel, PrefWrite,
};
use eden_client::ui_strings::{Language, StringKey, StringService};
use eden_ui::game::strings::{StringState, plain_text};
use eden_ui::game::{Resources, Tree};

use eden_client::game_order::GameOrder;

use super::super::{WorldRequest, WorldUi};

/// The chat channel of `RedirectCancel`'s message.
const CANCEL_CHANNEL: u8 = 10;

/// What the part-2 commands asked for, answered next frame.
#[derive(Debug, Default)]
pub(crate) struct Part2Host {
    /// `/pref`'s words, each waiting for the labels.
    prefs: Vec<Vec<String>>,
    /// The English labels' slugs, by string id.
    english: HashMap<u32, String>,
    /// The epoch they were asked under (`None`: not asked).
    asked: Option<u32>,
    /// No English row: the labels are the client's language's.
    fallback: bool,
    /// The chat's suggestions asked for the slugs, and those last found.
    wanted: bool,
    slugs: Option<Vec<String>>,
    /// `/custommarker`'s, for the maps ([`WorldUi::take_custom_markers`]).
    markers: Vec<MarkerArg>,
}

impl WorldUi {
    /// `CmdPref`: kept until the labels land (`chat_cmds_part2_frame`).
    pub(super) fn cmd_pref(&mut self, args: Vec<String>) {
        if args.is_empty() {
            for line in PREF_SYNTAX {
                self.cmd_text(line);
            }
            return;
        }
        self.chat_cmds_part2.prefs.push(args);
    }

    /// `CmdCustomMarker`: the syntax, or the marker for the maps once in a
    /// map.
    pub(super) fn cmd_custom_marker(&mut self, args: &[String]) {
        let Some(arg) = cmds_part2::custom_marker(args) else {
            for line in MARKER_SYNTAX {
                self.cmd_text(line);
            }
            return;
        };
        if self.party_host.controlled().is_none() {
            tracing::info!("/custommarker: no map yet");
            return;
        }
        tracing::info!("/custommarker: the marker asked of the maps");
        self.chat_cmds_part2.markers.push(arg);
    }

    /// `/custommarker`'s since the last call, for `MapsHud`.
    pub fn take_custom_markers(&mut self) -> Vec<MarkerArg> {
        std::mem::take(&mut self.chat_cmds_part2.markers)
    }

    /// One frame: the labels asked and taken, then each waiting `/pref`
    /// answered once every label has a slug.
    pub(in super::super) fn chat_cmds_part2_frame(
        &mut self,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        if self.chat_cmds_part2.prefs.is_empty() && !self.chat_cmds_part2.wanted {
            return;
        }
        let Some(slugs) = self.pref_slugs(res, service) else {
            return;
        };
        if std::mem::take(&mut self.chat_cmds_part2.wanted) {
            self.chat_cmds_part2.slugs = Some(slugs.clone());
        }
        for args in std::mem::take(&mut self.chat_cmds_part2.prefs) {
            self.answer_pref(&args, &slugs);
        }
    }

    /// The names `/pref` takes, for the chat's suggestions, and whether they
    /// are still on their way.
    pub(in super::super) fn suggested_prefs(
        &mut self,
    ) -> (Vec<eden_client::qol::command_list::Value>, bool) {
        self.chat_cmds_part2.wanted = true;
        let mut seen = std::collections::BTreeSet::new();
        let slugs = self.chat_cmds_part2.slugs.as_ref();
        let values = slugs
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty() && seen.insert(s.as_str()))
            .map(|s| eden_client::qol::command_list::Value::new(s.as_str()))
            .collect();
        (values, slugs.is_none())
    }

    /// Every row's slug, or `None` while one is pending.
    fn pref_slugs(
        &mut self,
        res: &mut Resources,
        service: &mut StringService,
    ) -> Option<Vec<String>> {
        let host = &mut self.chat_cmds_part2;
        let english = service.language() != Language::ENGLISH && !host.fallback;
        if english && host.asked != Some(service.epoch()) {
            host.asked = Some(service.epoch());
            host.english.clear();
            for row in PREFS {
                if let PrefLabel::Id(id) = row.label
                    && !service.request_in(StringKey::Id(id), Language::ENGLISH)
                {
                    host.fallback = true;
                    tracing::info!(
                        "/pref: the install has no English text row; labels in the client's language"
                    );
                    break;
                }
            }
        }
        let ids: Vec<u32> = PREFS
            .iter()
            .filter_map(|r| match r.label {
                PrefLabel::Id(id) => Some(id),
                PrefLabel::Literal(_) => None,
            })
            .collect();
        let ours = |language: Language, key: StringKey| {
            language == Language::ENGLISH && matches!(key, StringKey::Id(id) if ids.contains(&id))
        };
        for (_, landed) in service.poll_in(ours) {
            if let StringKey::Id(id) = landed.key {
                let text = landed.result.map_or_default(|t| plain_text(&t));
                host.english.insert(id, cmds_part2::sanitise(&text));
            }
        }
        let english = service.language() != Language::ENGLISH && !host.fallback;
        let mut out = Vec::with_capacity(PREFS.len());
        for row in PREFS {
            let slug = match row.label {
                PrefLabel::Literal(text) => cmds_part2::sanitise(text),
                PrefLabel::Id(id) if english => host.english.get(&id)?.clone(),
                PrefLabel::Id(id) => match res.strings().get(StringKey::Id(id)) {
                    StringState::Ready(text) => cmds_part2::sanitise(&plain_text(&text)),
                    StringState::Failed(_) => String::new(),
                    StringState::Pending => return None,
                },
            };
            out.push(slug);
        }
        Some(out)
    }

    /// `CmdPref` over the rows' `slugs`.
    fn answer_pref(&mut self, args: &[String], slugs: &[String]) {
        let Some(name) = args.first() else {
            return;
        };
        if name == "list" {
            self.cmd_text(PREF_LIST);
            self.cmd_text(&slugs.join(", "));
            return;
        }
        let wanted = cmds_part2::sanitise(name);
        let Some(row) = slugs
            .iter()
            .position(|s| *s == wanted)
            .and_then(|i| PREFS.get(i))
        else {
            self.cmd_text(&PREF_UNKNOWN.replace("%1", name));
            return;
        };
        let plan = cmds_part2::plan(row.kind, args.get(1).map(String::as_str));
        // The client pref's value (the anti-aliasing row converted).
        let current = cmds_part2::from_model(row.id, self.options.prefs().get(row.id));
        match plan.write {
            Some(PrefWrite::To(v)) => self.set_pref_logged(row.id, cmds_part2::to_model(row.id, v)),
            Some(PrefWrite::Toggle) => self.set_pref_logged(row.id, u32::from(current == 0)),
            None => {}
        }
        if plan.current {
            self.cmd_text(
                &PREF_CURRENT
                    .replace("%1", name)
                    .replace("%2", &current.to_string()),
            );
        }
        if plan.values {
            let values: Vec<String> = cmds_part2::enum_values(row.id)
                .iter()
                .map(u32::to_string)
                .collect();
            self.cmd_text(
                &PREF_VALUES
                    .replace("%1", name)
                    .replace("%2", &values.join(", ")),
            );
        }
        if plan.syntax {
            for line in PREF_SYNTAX {
                self.cmd_text(line);
            }
        }
    }

    /// The party no longer waits to go somewhere: a countdown's Cancel button,
    /// the party window's, or `/enter` during the mission-enter countdown
    /// (`CancelEnterChallenge` → the party table's redirect cancel): `CtoS 163`,
    /// or, with a cancel or a selection pending, the client's line
    /// `0xa27` on chat channel 10 and nothing sent.
    pub(in crate::world_ui) fn cmd_enter_cancel(&mut self) {
        use eden_client::qol::auto_sends::{CANCEL_BUSY_LINE, RedirectCancel};
        match self.auto_sends.defeat.cancel() {
            RedirectCancel::Send => {
                tracing::info!("the party's wait cancelled (CtoS 163)");
                self.requests
                    .push(WorldRequest::game(GameOrder::RedirectCancel));
            }
            RedirectCancel::Busy => {
                tracing::info!("a cancel of the wait is pending; the client's line");
                self.chat.system_line(
                    CANCEL_CHANNEL,
                    eden_client::quest_log::plain(CANCEL_BUSY_LINE),
                );
            }
        }
    }

    /// The battle guide each frame, and its refusals' lines on the same
    /// chat channel.
    pub(in crate::world_ui) fn battle_guide_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let status = self.party_host.battle_status(service);
        self.hud.set_battle_status(status);
        let book = self.hud.auto_tourn.book();
        let lines = self.party_host.battle_frame(tree, res, service, book);
        // "Tournament Information": the guide stays.
        if let Some(id) = self.party_host.take_shown_tournament() {
            self.hud.auto_tourn.show(tree, id);
        }
        for line in lines {
            self.chat.system_line(CANCEL_CHANNEL, line);
        }
        // A tournament's battle picked once the party is registered.
        self.send_party_commands(tree);
    }

    /// Sends what the party window asked for since the last call.
    pub(in crate::world_ui) fn send_party_commands(&mut self, tree: &mut Tree) {
        let commands = self.party_host.take_commands();
        // The prompt holds an Enter Mission back.
        let commands = self.enter_prompt_filter(tree, commands);
        self.requests
            .extend(commands.into_iter().map(WorldRequest::Party));
    }

    /// The Options model's write (persisted, as the Options window's).
    fn set_pref_logged(&mut self, id: PrefId, value: u32) {
        tracing::info!(?id, value, "/pref: the pref set");
        self.options.set_pref(id, value);
    }
}

#[cfg(test)]
mod tests;

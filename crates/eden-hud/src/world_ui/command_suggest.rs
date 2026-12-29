//! The chat's command suggestions in the world: what the player's settings and
//! the running client's lists add to `eden_client::qol::command_list`, and the
//! shot pages. The list itself is the chat window's (`eden_ui::game::chat`).
//! Each value comes from the list its command reads, and only the list the
//! typed line is at is read. Nothing here sends, and no name is logged.

use eden_client::chat::ChatTab;
use eden_client::options::PrefId;
use eden_client::qol::chat_commands::command_aliases;
use eden_client::qol::command_list::{COMMANDS, Context, Source, Value, source_at};
use eden_client::qol::lists::ListId;
use eden_client::qol::{party_add, target_cmd, title_cmd, transmo};
use eden_client::ui_strings::StringKey;
use eden_ui::game::chat::PREF_WINDOW;
use eden_ui::game::strings::{StringState, plain_text};
use eden_ui::game::{FrameId, KeyEvent, Modifiers, Rect, Resources, Tree, UiKey, Unit};

use super::WorldUi;
use eden_feeds::party_feed::PartyHost;

/// The shot pages: every command, a word's letters in order, a command's
/// arguments, the windows, the settings, little room below the chat, none.
pub(crate) const SHOT_PAGES: [&str; 7] = [
    "chat_suggest_all",
    "chat_suggest_fuzzy",
    "chat_suggest_args",
    "chat_suggest_windows",
    "chat_suggest_settings",
    "chat_suggest_short",
    "chat_suggest_up",
];
/// What each page types, and the room it leaves under the edit (infinite:
/// the chat at the screen's top).
const SHOTS: [(&str, Unit); 7] = [
    ("/", Unit::INFINITY),
    ("/skl", Unit::INFINITY),
    ("/hero ", Unit::INFINITY),
    ("/show ", Unit::INFINITY),
    ("/config set eden chat", Unit::INFINITY),
    ("/", 90.0),
    ("/", 12.0),
];

impl WorldUi {
    /// Each frame, after the chat's layout: the suggestions follow the line
    /// being typed.
    pub(super) fn suggest_frame(&mut self, tree: &mut Tree, res: &mut Resources) {
        let on = self.options.prefs().command_suggest();
        let line = self.chat.suggest_due(tree).filter(|_| on);
        let context = line.map_or_else(Context::default, |l| self.suggest_context(res, &l));
        self.chat.suggest(tree, on, || context);
    }

    /// What the running client adds for the typed `line`.
    fn suggest_context(&mut self, res: &mut Resources, line: &str) -> Context {
        let mut pending = false;
        let values = source_at(line).map(|source| {
            let values;
            (values, pending) = self.suggest_values(res, source);
            (source, values)
        });
        let options = &mut self.options;
        Context {
            off: COMMANDS
                .iter()
                .filter_map(|c| c.module)
                .filter(|&m| options.pref(PrefId::Eden(m)) == 0)
                .collect(),
            aliases: command_aliases(options.lists().get(ListId::CommandAliases))
                .iter()
                .map(|a| {
                    (
                        String::from_utf16_lossy(&a.alias),
                        String::from_utf16_lossy(&a.command),
                    )
                })
                .collect(),
            values,
            pending,
        }
    }

    /// `source`'s values as its command reads them now, and whether more are
    /// on their way.
    fn suggest_values(&mut self, res: &mut Resources, source: Source) -> (Vec<Value>, bool) {
        match source {
            // Eden's own: the command list has them.
            Source::Window | Source::Setting => (Vec::new(), false),
            Source::Outpost => self.suggested_outposts(),
            Source::Character => (self.suggested_characters(), false),
            Source::Condition => (self.suggested_conditions(), false),
            Source::Preference => self.suggested_prefs(),
            Source::Build => (super::template_cmds::suggested_builds(), false),
            Source::Piece => (self.armory.suggested(), false),
            Source::Transmo => {
                let list = transmo::named(self.options.lists().get(ListId::Transmo));
                (transmo::values(&list), false)
            }
            Source::Profile => (eden_feeds::share_host::profile_names(), false),
            Source::Hero => {
                let keys = self
                    .party_host
                    .hero_ids()
                    .filter_map(|h| Some((h, PartyHost::hero_name_key(h)?)))
                    .collect();
                let (names, pending) = names_of(res, keys);
                let here: Vec<u32> = self
                    .party_host
                    .my_heroes()
                    .into_iter()
                    .filter_map(|agent| self.inventory_host.hero_of(agent).map(u32::from))
                    .collect();
                (party_add::values(&names, |h| !here.contains(&h)), pending)
            }
            Source::Henchman => {
                let host = &self.party_host;
                let keys = self
                    .party_add
                    .henchmen()
                    .iter()
                    .filter(|&&a| !host.is_henchman(a) && host.henchman_is_named(a))
                    .filter_map(|&a| Some((a, host.name_of(a)?)))
                    .collect();
                let (names, pending) = names_of(res, keys);
                (party_add::values(&names, |_| true), pending)
            }
            Source::PartyHero => {
                let heroes = (1..).zip(self.party_host.my_heroes());
                let keys = heroes
                    .filter_map(|(n, agent)| Some((n, self.party_host.name_of(agent)?)))
                    .collect();
                numbered(names_of(res, keys))
            }
            Source::PartyMember => {
                let players: Vec<(u32, u32)> = self
                    .party_host
                    .client_players()
                    .iter()
                    .map(|m| (m.player, 0))
                    .collect();
                let owners = self.party_host.client_hero_owners();
                let keys = target_cmd::priority_numbers(&players, &owners)
                    .into_iter()
                    .filter_map(|(n, player)| {
                        let agent = self.party_host.agent_of(player)?;
                        Some((n, self.party_host.name_of(agent)?))
                    })
                    .collect();
                numbered(names_of(res, keys))
            }
            Source::Title => {
                let data = self.skill_host.data();
                let keys = (0..=title_cmd::title::CODEX)
                    .filter_map(|t| {
                        let id = data.as_ref()?.title_name_id(u8::try_from(t).ok()?)?;
                        Some((t, StringKey::Id(id)))
                    })
                    .collect();
                numbered(names_of(res, keys))
            }
        }
    }

    /// Shot page `page` (an index into [`SHOT_PAGES`]).
    pub(super) fn suggest_shot(&mut self, tree: &mut Tree, page: usize) {
        let Some(&(line, room)) = SHOTS.get(page) else {
            return;
        };
        // The size before typed the same line: it counts as a new one.
        self.chat.suggest(tree, false, Context::default);
        self.chat.start_tab(tree, ChatTab::All);
        self.chat
            .add_text(tree, &line.encode_utf16().collect::<Vec<_>>());
        let places = chat_window(tree).zip(tree.key_focus());
        if let Some((window, edit)) = places
            && let (Some(rect), Some(at)) = (tree.abs_rect(window), tree.abs_rect(edit))
        {
            let [_, screen] = tree.scale().screen;
            let y = rect.y + (screen - room) - at.bottom();
            tree.set_window_rect(window, Rect::new(rect.x, y.max(0.0), rect.w, rect.h));
        }
    }

    /// The shot page leaves: the line emptied, the chat back at its place.
    pub(super) fn suggest_close_shot(&mut self, tree: &mut Tree) {
        let inner = tree.key_focus().and_then(|edit| tree.parent(edit));
        let typed_in = inner.and_then(|inner| tree.parent(inner));
        if typed_in.is_none() || typed_in != chat_window(tree) {
            return;
        }
        let escape = KeyEvent {
            key: UiKey::Escape,
            pressed: true,
            repeat: false,
            mods: Modifiers::default(),
        };
        // The list's, then the edit's.
        for _ in 0..2 {
            self.chat.key(tree, &escape, None);
        }
        tree.reset_window(PREF_WINDOW);
    }
}

/// The landed texts of `keys`, and whether one is still on its way. A name
/// that failed for good is left out.
fn names_of(res: &mut Resources, keys: Vec<(u32, StringKey)>) -> (Vec<(u32, String)>, bool) {
    let mut names = Vec::with_capacity(keys.len());
    let mut pending = false;
    for (id, key) in keys {
        match res.strings().get(key) {
            StringState::Ready(text) => names.push((id, plain_text(&text))),
            StringState::Pending => pending = true,
            StringState::Failed(_) => {}
        }
    }
    (names, pending)
}

/// Numbers with the names they stand for.
fn numbered((names, pending): (Vec<(u32, String)>, bool)) -> (Vec<Value>, bool) {
    let values = names
        .into_iter()
        .map(|(n, name)| Value::noted(n.to_string(), name))
        .collect();
    (values, pending)
}

/// The chat's window.
fn chat_window(tree: &Tree) -> Option<FrameId> {
    tree.windows_keyed(PREF_WINDOW.0..=PREF_WINDOW.0)
        .first()
        .copied()
}

#[cfg(test)]
mod tests {

    use super::{Source, WorldUi};

    /// Asking for any list's values sends nothing. Catches a value read through
    /// a command.
    #[test]
    fn looking_values_up_sends_nothing() {
        let mut ui = WorldUi::default();
        let mut res = eden_ui::game::test_support::stepped_resources();
        for source in [
            Source::Outpost,
            Source::Window,
            Source::Hero,
            Source::PartyHero,
            Source::Henchman,
            Source::PartyMember,
            Source::Character,
            Source::Build,
            Source::Title,
            Source::Condition,
            Source::Preference,
            Source::Setting,
            Source::Piece,
            Source::Transmo,
            Source::Profile,
        ] {
            let _ = ui.suggest_values(&mut res, source);
            assert!(ui.take_requests().is_empty(), "{source:?}");
        }
    }
}

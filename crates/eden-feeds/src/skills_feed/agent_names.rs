//! The agents' names and the account page's line.

use eden_client::agent_text::names;
use eden_client::skills_window::text;
use eden_client::ui_strings::{StringKey, StringService, WireText};

use super::{MOCK_AGENT, SkillsHost};

/// The text encoding `(0xea2b, 7, name)`: the account name as `%str1%` (literal).
const ACCOUNT_NAME_ARG: u8 = 7;

/// The shot page's player name: the mock flow's first character
/// (`MockCharacter::plain("Test Alpha", …)`). Invented.
const SHOT_PLAYER_NAME: &str = "Test Alpha";

impl SkillsHost {
    /// `48`–`50`: the account name's units and the six words; `None` keeps the
    /// last.
    pub fn set_account(&mut self, name: Option<&[u16]>, stats: Option<[u32; 6]>) {
        if let Some(n) = name {
            let n: Vec<u16> = n.iter().copied().take_while(|&u| u != 0).collect();
            if self.account_name.as_ref() != Some(&n) {
                self.account_name = Some(n);
                self.account_dirty = true;
            }
        }
        if stats.is_some() {
            self.account_stats = stats;
        }
    }

    /// `48`/`50`'s six words, as the account page reads them.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn account_stats(&self) -> Option<[u32; 6]> {
        self.account_stats
    }

    /// The account name's units (`48`/`49`), for the
    /// Obfuscator; never logged.
    pub fn account_name(&self) -> Option<&[u16]> {
        self.account_name.as_deref()
    }

    /// With the string service: the account page's name line,
    /// the text encoding `(0xea2b, 7, name)` as a wire.
    pub fn compose_account(&mut self, service: &mut StringService) {
        if !self.account_dirty {
            return;
        }
        self.account_dirty = false;
        if let Some((old, _)) = self.account_wire.take() {
            service.release(old);
        }
        let Some(name) = self.account_name.as_ref().filter(|n| !n.is_empty()) else {
            return;
        };
        let args = [(
            ACCOUNT_NAME_ARG,
            eden_client::guild_window::Arg::Literal(name),
        )];
        if let Some(wire) = eden_client::guild_window::coded_wire(
            eden_ui::game::hero_window::account::NAME_TEXT,
            &args,
        ) {
            let h = service.submit_wire(wire);
            self.account_wire = Some((h, StringKey::Wire(h)));
        }
    }

    /// An agent's name from the name tags: composes the caption
    /// (the text encoding `(0xca3c, 10, 0x8c2e, 11, name)`) and the list's title
    /// (the text encoding `(0xac80, 10, name)`) once.
    ///
    /// Agent ids are the instance's, so a different name for a named id
    /// replaces the old one and its wires are released, as
    /// `PartyHost::name_agent` does.
    pub fn name_agent(&mut self, agent: u32, name: &WireText, service: &mut StringService) {
        if self.wires.get(&agent) != Some(name) {
            let release = |key: StringKey, service: &mut StringService| {
                if let StringKey::Wire(h) = key {
                    service.release(h);
                }
            };
            if let Some(old) = self.names.remove(&agent) {
                release(old, service);
            }
            if let Some((title, list)) = self.titles.remove(&agent) {
                release(title, service);
                release(list, service);
            }
            self.wires.insert(agent, name.clone());
            self.dirty = true;
        }
        self.names
            .entry(agent)
            .or_insert_with(|| StringKey::Wire(service.submit_wire(name.clone())));
        self.templates.name_agent(agent, name);
        if self.titles.contains_key(&agent) {
            return;
        }
        let (Some(title), Some(list)) = (
            names::naming_pair(text::TITLE_WITH_AGENT, text::TITLE, name),
            names::naming(text::SKILLS_OF, name, None),
        ) else {
            return;
        };
        let title = StringKey::Wire(service.submit_wire(title));
        let list = StringKey::Wire(service.submit_wire(list));
        self.titles.insert(agent, (title, list));
        self.dirty = true;
    }

    /// The shot page's name for its player (the page has no name tags, and
    /// its hook no string service): the mock flow's first character's
    /// ([`SHOT_PLAYER_NAME`]), so the caption and list title compose.
    pub fn shot_name(&mut self, service: &mut StringService) {
        if self.window.is_none() && self.hero.is_none() {
            return;
        }
        let agent = self.posse.first().copied().unwrap_or(MOCK_AGENT);
        let units: Vec<u16> = SHOT_PLAYER_NAME.encode_utf16().collect();
        if let Some(name) = names::player_name(&units) {
            self.name_agent(agent, &name, service);
        }
    }
}

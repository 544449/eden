//! GWToolbox's `/load` and `/pingbuild` (`ChatCommands.cpp`
//! `CmdLoad` 2723-2746, `CmdPingBuild` 2748-2771) over Eden's template codec
//! (`eden_client::template`) and its skill Load (the
//! Templates window's / Builds window's `load_skill_code`: `CtoS 65` when
//! needed, `16`, `93`).
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `<personal dir>/GUILD WARS/Templates/Skills/<arg>.txt`, else the argument itself as the code | [`skill_file`] under Eden's own template tree (`skills_feed::templates`: `<profile>/Templates/Skills`), else the argument |
//! | `/load <t>`: the controlled character; `/load <t> <n>`: hero `n` (1-8, `GetHeroAgentID`) | `PartyHost::my_heroes()[n − 1]` |
//! | `LoadSkillTemplate(agent, code)` | `SkillsHost::load_skill_code` |
//! | `/pingbuild <name>…`: per name, the file (a missing file ends the command), the code checked by `DecodeSkillTemplate`, `SendChat('#', "[name;code]")` | the same, the line through `compose` on the party tab (`CtoS 100`) |
//!
//! The player's own typed command; nothing is sent otherwise.
//!
//! Source: GWToolbox++.

use std::path::PathBuf;

use eden_client::chat::{ChatTab, compose};
use eden_client::qol::command_list::Value;

use super::{WorldRequest, WorldUi};

/// `GetHeroAgentID`'s range (`0 < n <= 8`).
const HEROES_MAX: u32 = 8;

/// `<templates>/Skills`, `None` without a profile.
fn skill_dir() -> Option<PathBuf> {
    let mut path = eden_base::profile::data_file("")?;
    for part in eden_client::template::apply::STORE_DIRS.first()?.split('/') {
        path.push(part);
    }
    Some(path)
}

/// `<templates>/Skills/<name>.txt`, `None` without a profile.
fn skill_file(name: &str) -> Option<PathBuf> {
    Some(skill_dir()?.join(format!("{name}.txt")))
}

/// The saved builds [`skill_file`] finds by one word, by name, for the
/// chat's suggestions.
pub(super) fn suggested_builds() -> Vec<Value> {
    let files = skill_dir().and_then(|dir| std::fs::read_dir(dir).ok());
    let mut names: Vec<String> = files
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let stem = name.strip_suffix(".txt")?;
            (!stem.is_empty() && !stem.contains(char::is_whitespace)).then(|| stem.to_owned())
        })
        .collect();
    names.sort_unstable();
    names.into_iter().map(Value::new).collect()
}

/// A template file's code (its text, trimmed), `None` when unreadable.
fn read_code(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(skill_file(name)?).ok()?;
    Some(text.trim().to_owned())
}

impl WorldUi {
    /// `CmdLoad`: `args` the words after `/load`.
    pub(super) fn cmd_load(&mut self, args: &[String]) {
        let Some(first) = args.first() else {
            return;
        };
        let code = read_code(first).unwrap_or_else(|| first.clone());
        let units: Vec<u16> = code.encode_utf16().collect();
        let agent = match args {
            [_] => self.party_host.controlled(),
            [_, n] => {
                let Some(n) = eden_client::qol::dialog::parse_uint(n, 10) else {
                    return;
                };
                if !(1..=HEROES_MAX).contains(&n) {
                    return;
                }
                let heroes = self.party_host.my_heroes();
                usize::try_from(n.saturating_sub(1))
                    .ok()
                    .and_then(|i| heroes.get(i).copied())
            }
            // GWToolbox does nothing past three words.
            _ => None,
        };
        let Some(agent) = agent else {
            return;
        };
        if self.skills.load_skill_code(agent, &units) {
            tracing::info!("/load: the template's CtoS 65 / 16 / 93 sent");
        }
    }

    /// `CmdPingBuild`: each named file's code to the party chat.
    pub(super) fn cmd_ping_build(&mut self, names: &[String]) {
        let data = self.skill_host.data();
        for name in names {
            // GWToolbox `return`s on the first file it cannot read.
            let Some(code) = read_code(name) else {
                return;
            };
            let units: Vec<u16> = code.encode_utf16().collect();
            let valid = data
                .as_ref()
                .is_some_and(|d| eden_client::template::decode_skill(&units, d).is_ok());
            if !valid {
                continue;
            }
            let typed: Vec<u16> = format!("[{name};{code}]").encode_utf16().collect();
            if let Ok(compose::Outgoing::Send { agent, text }) =
                compose::compose(ChatTab::Party, &typed, &[], self.selected)
            {
                tracing::info!("/pingbuild: the template line to the party chat (CtoS 100)");
                self.requests.push(WorldRequest::Chat { agent, text });
            }
        }
    }
}

//! The `/transmo` commands and the transmo files dropped on the window.

use eden_client::chat::CommType;
use eden_client::eden_text::{EdenText, resolve};
use eden_client::qol::lists::ListId;
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_feeds::wire_release::release_all;
use eden_ui::game::Tree;

use super::super::super::WorldUi;

/// `/transmo` orders kept until the map view takes them (Eden's bound: a
/// party of twelve, a few lines).
const MAX_TRANSMO_ORDERS: usize = 64;

/// The most lines one typed line's aliases make (Eden's
/// bound).
const MAX_ALIAS_LINES: usize = 64;

/// A GWToolbox `Log::…("…%s…", arg)` line: `text` in
/// `language` with its `{}` as `arg`.
pub(in crate::world_ui) fn arg_line(language: Language, text: EdenText, arg: &str) -> String {
    resolve(text, None, language).replacen("{}", arg, 1)
}

/// `Log::Info("Transmo entry '%s' added", name)`
/// (`TransmoModule.cpp` 446) in `language`.
pub(super) fn transmo_added_line(language: Language, name: &str) -> String {
    arg_line(language, EdenText::QolTransmoAdded, name)
}

/// `AddCurrentTargetToTransmoList`'s pending entry
/// (`pending_transmo_add_data` and its name).
#[derive(Debug)]
pub(super) struct TransmoAdd {
    /// The target.
    pub(super) agent: u32,
    /// Its tagged model id.
    pub(super) model_id: u32,
    /// Its coded name in the string service: `None` before the next frame
    /// submits it, `Some(None)` without a name.
    #[allow(clippy::option_option, reason = "not composed / none / a handle")]
    pub(super) name: Option<Option<WireHandle>>,
}

impl WorldUi {
    /// GWToolbox's chat command aliases (`OnSendChat`,
    /// `ChatCommands.cpp` 771–797) over the typed lines, before any other
    /// command reads them: a `/` line that is an alias of the Options list
    /// becomes its command lines, each then read as if typed (another
    /// alias, a command, or a chat line in the line's tab). An alias never
    /// re-enters itself (`processing`); at most [`MAX_ALIAS_LINES`] lines
    /// come of one typed line (Eden's bound).
    pub(in crate::world_ui) fn qol_alias_lines(
        &mut self,
        lines: Vec<eden_ui::game::chat::SentLine>,
    ) -> Vec<eden_ui::game::chat::SentLine> {
        use eden_client::qol::chat_commands::{CommandAlias, alias_lines, matching_aliases};
        use eden_ui::game::chat::SentLine;
        fn expand(
            aliases: &[CommandAlias],
            line: SentLine,
            active: &mut Vec<usize>,
            out: &mut Vec<SentLine>,
        ) {
            if out.len() >= MAX_ALIAS_LINES {
                return;
            }
            let hits: Vec<usize> = matching_aliases(&line.typed, aliases)
                .into_iter()
                .filter(|i| !active.contains(i))
                .collect();
            if hits.is_empty() {
                out.push(line);
                return;
            }
            tracing::info!(
                aliases = hits.len(),
                "chat command alias: lines sent as typed"
            );
            for i in hits {
                active.push(i);
                for typed in aliases.get(i).map_or_default(alias_lines) {
                    let next = SentLine {
                        tab: line.tab,
                        typed,
                        name: Vec::new(),
                    };
                    expand(aliases, next, active, out);
                }
                active.pop();
            }
        }
        let aliases = eden_client::qol::chat_commands::command_aliases(
            self.options.lists().get(ListId::CommandAliases),
        );
        let mut out = Vec::with_capacity(lines.len());
        for line in lines {
            let mut one = Vec::new();
            expand(&aliases, line, &mut Vec::new(), &mut one);
            out.extend(one);
        }
        out
    }

    /// GWToolbox's `/transmo` family
    /// (`eden_client::qol::transmo`), answered locally: `false` when `typed`
    /// is not one. Nothing is sent; the orders wait for the map view
    /// ([`Self::take_transmo_orders`]). A refused line gets a system line.
    pub(in crate::world_ui) fn qol_transmo_command(&mut self, typed: &[u16]) -> bool {
        use eden_client::qol::transmo::{self, Who};
        // The names are the Options transmo list's.
        let list = transmo::named(self.options.lists().get(ListId::Transmo));
        let Some(parsed) = transmo::parse_with(typed, &list) else {
            return false;
        };
        // `/transmo add` (`CmdTransmo` 353–356).
        if matches!(parsed, Ok(c) if c.what == transmo::What::AddTarget) {
            self.qol_transmo_add();
            return true;
        }
        let target = self.selected;
        let target_class = target
            .and_then(|t| self.name_context.identities.get(&t))
            .and_then(|i| transmo::class_of(i.model_id));
        let orders = parsed.map(|command| {
            let agents = match command.who {
                Who::Me => self.party_host.controlled().into_iter().collect(),
                Who::Target => target.into_iter().collect(),
                Who::Party => self.party_host.party_members(),
                Who::Agent(id) => vec![id],
            };
            transmo::orders(&command, &agents, target_class)
        });
        if let Ok(orders) = orders {
            tracing::info!(agents = orders.len(), "/transmo: local model orders");
            let room = MAX_TRANSMO_ORDERS.saturating_sub(self.hud.qol.transmo.len());
            self.hud.qol.transmo.extend(orders.into_iter().take(room));
        } else {
            let language = self.hud.qol.language.unwrap_or(Language(0));
            let text = resolve(EdenText::QolTransmoRefused, None, language);
            self.chat.system_text(CommType::Global.wire(), &text);
        }
        true
    }

    /// `AddCurrentTargetToTransmoList` (122–165):
    /// "No target selected" / "Target must be an NPC" as system lines, else
    /// the target waits for its name ([`Self::qol_transmo_add_frame`]).
    fn qol_transmo_add(&mut self) {
        use eden_client::qol::transmo::{self, AddRefusal};
        let target = self
            .selected
            .and_then(|t| Some((t, self.name_context.identities.get(&t)?.model_id)));
        match transmo::target_entry(target.map(|(_, m)| m), None, None) {
            Ok(_) => {
                if let Some((agent, model_id)) = target {
                    let old = self.hud.qol.transmo_add.replace(TransmoAdd {
                        agent,
                        model_id,
                        name: None,
                    });
                    // The replaced add's name, if it was asked for.
                    if let Some(h) = old.and_then(|a| a.name.flatten()) {
                        self.hud.qol.transmo_release.push(h);
                    }
                }
            }
            Err(refusal) => {
                let text = match refusal {
                    AddRefusal::NoTarget => EdenText::QolTransmoNoTarget,
                    AddRefusal::NotNpc => EdenText::QolTransmoNotNpc,
                };
                self.qol_transmo_line(&self.qol_text(text));
            }
        }
    }

    /// `text` in the language of the last frame.
    fn qol_text(&self, text: EdenText) -> String {
        resolve(text, None, self.hud.qol.language.unwrap_or(Language(0)))
    }

    /// `text` with `arg` ([`arg_line`]) as a system line,
    /// in the language of the last frame.
    pub(in crate::world_ui) fn qol_arg_line(&mut self, text: EdenText, arg: &str) {
        let line = arg_line(self.hud.qol.language.unwrap_or(Language(0)), text, arg);
        self.qol_transmo_line(&line);
    }

    /// A system line (`Log::Info` / `Log::Error`).
    fn qol_transmo_line(&mut self, text: &str) {
        self.chat.system_text(CommType::Global.wire(), text);
    }

    /// Files dropped on the window: each texture pack
    /// (`.tpf`, `.zip`, `.dds`) is installed at the top of the pack list,
    /// enabled (`OptionsHost::install_mods`), and a chat line says so; any
    /// other file, or one that will not copy, is refused with its line.
    /// The last line also shows as the window's
    /// toast (`eden_feeds::options::lists::drop_line`, one text for both).
    pub fn files_dropped(&mut self, tree: &mut Tree, paths: &[std::path::PathBuf]) {
        let refused = self.options.install_mods(tree, paths);
        let language = self.hud.qol.language.unwrap_or(Language(0));
        let mut last = None;
        for path in paths {
            let line = eden_feeds::options::lists::drop_line(language, path, &refused);
            self.qol_transmo_line(&line);
            last = Some(line);
        }
        if let Some(line) = last {
            self.hud.game_label.pack_toast.show(tree, &line);
        }
    }

    /// Once a frame: the Options editors' "Add current
    /// target" enabled while an NPC is targeted (543–546) and its press
    /// taken; a pending target's name submitted, and once it lands
    /// (`Update` 427–448) its row ([`eden_client::qol::transmo::target_entry`],
    /// `record`: the session's class records) added to the list and "Transmo
    /// entry '…' added" written.
    pub fn qol_transmo_add_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut eden_ui::game::Resources,
        service: &mut StringService,
        record: &dyn Fn(u32) -> Option<eden_client::qol::transmo::ClassRecord>,
    ) {
        use eden_client::qol::transmo;
        let npc = self
            .selected
            .and_then(|t| self.name_context.identities.get(&t))
            .and_then(|i| transmo::class_of(i.model_id))
            .is_some();
        self.options.set_target_available(tree, npc);
        if self.options.take_add_target().is_some() {
            self.qol_transmo_add();
        }
        release_all(service, self.hud.qol.transmo_release.drain(..));
        let Some(add) = self.hud.qol.transmo_add.as_mut() else {
            return;
        };
        let handle = *add.name.get_or_insert_with(|| {
            self.name_context
                .names
                .get(&add.agent)
                .map(|n| service.submit_wire(n.clone()))
        });
        // A name that failed for good is no name: the add goes on without it
        // rather than waiting for ever.
        let name = match handle {
            Some(h) => {
                let failed = matches!(
                    res.strings().get(StringKey::Wire(h)),
                    eden_ui::game::strings::StringState::Failed(_)
                );
                match super::super::travel::text_of(res, StringKey::Wire(h)) {
                    Some(t) => Some(t.into_iter().collect::<String>()),
                    None if failed => None,
                    None => return,
                }
            }
            None => None,
        };
        let model_id = add.model_id;
        self.hud.qol.transmo_add = None;
        if let Some(h) = handle {
            service.release(h);
        }
        let Ok(row) = transmo::target_entry(Some(model_id), record(model_id), name.as_deref())
        else {
            return;
        };
        let Some(entry) = row.first() else {
            return;
        };
        let line = transmo_added_line(self.hud.qol.language.unwrap_or(Language(0)), entry);
        tracing::info!(%entry, "transmo list: target added");
        self.options.add_list_row(tree, ListId::Transmo, row);
        self.qol_transmo_line(&line);
    }

    /// The `/transmo` orders since the last call (the map view applies them
    /// to the session, `eden_world::agent_view::qol_transmo`).
    pub fn take_transmo_orders(&mut self) -> Vec<eden_client::qol::transmo::TransmoOrder> {
        std::mem::take(&mut self.hud.qol.transmo)
    }
}

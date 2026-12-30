//! The template dialogs' host (`eden_ui::game::templates`): the store on
//! disk, the codes, and the orders a Load sends (`eden_client::template`).
//!
//! **Where templates live.** The client keeps them under
//! the install's user data path — assumed: on Windows the user's Documents,
//! `Guild Wars` — as `Templates/Skills/<name>.txt` and
//! `Templates/Equipment/<name>.txt`, each file the bare code. **Eden keeps the
//! same tree in its own data directory** (`eden_base::profile`:
//! `<profile>/Templates/…`), never the user's Documents: a code there is the
//! same text, so a retail file copied in loads.
//!
//! **The sends** (the skill and the equipment template applies, one
//! tick each): skill Load `CtoS 65` (when the template needs its secondary) +
//! `16` + `93`; equipment Save / Code opening `133` (the equipment spec
//! request), Load `134` per item; Send to chat `CtoS 100` on the party channel
//! (`[<name>;<code>]`).
//!
//! Eden's differences: Save overwrites a file of the same name without the
//! client's overwrite prompt; the folder action re-reads the directory
//! (assumed); Manage's rename dialog closes when its tab or folder is left;
//! a hero's equipment is not done; the Skills window's sheet takes a
//! Load at once, as its raise / lower do (`54`–`59` are not typed by the link).
//!
//! Eden-original glue; the rules are `eden_client::template`'s.

pub(super) mod equip;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eden_client::agent_text::names;
use eden_client::game_order::{ATTRIB_SET_ALL, GameOrder, PVP_ITEM_PARTS};
use eden_client::guild_window::{self, Arg};
use eden_client::pvp_catalogue::PvpCatalogue;
use eden_client::skill::{SkillData, SkillId};
use eden_client::skills_window::template_row;
use eden_client::template::apply::{
    self, EquipTarget, Equipped, STORE_DIRS, SkillTarget, SpecEntry, error,
};
use eden_client::template::{self as codec, EquipItem, EquipTemplate, SkillTemplate};
use eden_client::ui_strings::{StringKey, StringService, WireText};
use eden_ui::game::Notify;
use eden_ui::game::skills_window::menu::TEMPLATE_DISABLE_MAP;
use eden_ui::game::strings::{StringState, Strings};
use eden_ui::game::templates::rename::{RENAME_TITLE, RenameDialog, RenameNotify, TITLE_NAME_TAG};
use eden_ui::game::templates::{
    Dialog, Entry, SummarySkill, TYPE_EQUIPMENT, TYPE_SKILL, TemplatesDialog, TemplatesNotify,
};
use eden_ui::game::{DrawList, Rect, Resources, Tree};

use crate::world_request::WorldRequest;
use equip::Preview;

/// The parent directory's row.
const PARENT: &str = "..";
/// The name edit's default by type: string `0xac80` ("`<name>`'s Skills") /
/// `0xea33`, with the agent's name.
const DEFAULT_NAME: [u32; 2] = [0xac80, 0xea33];
/// The Code summary's header by type: string `0xe618` ("[`<name>`'s Skills and
/// Attributes]") / `0xe617`, with the agent's name.
const SUMMARY_HEADER: [u32; 2] = [0xe618, 0xe617];
/// The rename's chat line on success: string `0xf725` (10 the type, 8 the old
/// name, 9 the new).
const RENAMED: u32 = 0xf725;
/// …on a refusal: string `0xf726` (10 the type, 8 the old name).
const RENAME_REFUSED: u32 = 0xf726;
/// The template type's name in those lines, by type (skill, equipment).
const TYPE_NAME: [u32; 2] = [0xd3e6, 0xd3e5];
/// The lines' tags: the type (a table string), the old and the new name.
const TAG_TYPE: u8 = 10;
const TAG_OLD: u8 = 8;
const TAG_NEW: u8 = 9;

/// The summary's error line for a chosen file that holds no template of the
/// dialog's type.
const UNREADABLE: u32 = 0xb8f5;

/// What one slot of an inventory's equipped bag holds, for the equipment
/// Load.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EquipmentView {
    /// The inventory (the agent's inventory).
    pub inventory: u16,
    /// By equip slot.
    pub slots: [Option<Equipped>; codec::EQUIP_SLOT_LIMIT as usize],
}

/// What the dialogs read of the character, per call.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Character {
    /// The observer flag.
    pub observer: bool,
    /// The dialog's agent.
    pub agent: u32,
    /// The controlled agent.
    pub controlled: u32,
    /// The instance type (0: an outpost).
    pub map: u32,
    /// The prebuilt flag.
    pub prebuilt: bool,
    /// The agent's primary.
    pub primary: u8,
    /// The secondary profession bits of `agent`.
    pub secondary_bits: u32,
    /// The controlled agent's own primary and secondary bits.
    pub own: (u8, u32),
}

impl Character {
    /// The controlled character, with its own professions: Code's and Save's
    /// own data is for it, whoever the dialog was opened on.
    fn player(self) -> Self {
        let (primary, secondary_bits) = self.own;
        Self {
            agent: self.controlled,
            primary,
            secondary_bits,
            ..self
        }
    }
}

/// The data a Code or Save dialog opens on.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Own<'a> {
    /// Its agent's: this skill build, or its equipment, asked for.
    Agent(Option<SkillTemplate>),
    /// A template's (Code only); nothing is asked for.
    Given {
        /// Its code.
        code: &'a [u16],
        /// Its name.
        name: &'a [u16],
    },
}

/// What a template's Load changes on the sheet (the host applies it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SheetChange {
    /// The agent.
    pub agent: u32,
    /// The secondary, when the template sets it.
    pub secondary: Option<u8>,
    /// The attribute ranks.
    pub attributes: Vec<(u32, u32)>,
    /// The bar.
    pub bar: [u32; codec::BAR],
}

/// What Manage's page that is not shown keeps.
#[derive(Debug, Default)]
struct HiddenPage {
    /// Its directory below its type's root.
    sub: Vec<String>,
    /// Its chosen row.
    chosen: Option<Entry>,
    /// How far its list is scrolled.
    pos: i32,
}

/// The open dialog and its data.
#[derive(Debug, Default)]
pub(crate) struct TemplatesHost {
    dialog: Option<TemplatesDialog>,
    /// The directory below the type's root (in Manage the shown page's).
    sub: Vec<String>,
    /// Manage's other page.
    hidden: HiddenPage,
    /// The store's root in a test, in place of the profile.
    #[cfg(test)]
    root: Option<PathBuf>,
    /// The Code / Save dialog's skill data.
    skill: Option<SkillTemplate>,
    /// The skill template the summary shows, its bar as shown
    /// ([`Self::shown_bar`]).
    shown_skill: Option<SkillTemplate>,
    /// The map shows skills as their `PvP` versions.
    pvp_versions: bool,
    /// The session's map.
    mission: Option<u32>,
    /// The summary's icon under the pointer: its skill, the rank the
    /// template gives the skill's attribute, the icon on the screen.
    hovered_skill: Option<(SkillId, i32, Rect)>,
    /// The preferred bars' codes (decoded at a
    /// load, with the skill table).
    preferred: Vec<Vec<u16>>,
    /// The Code / Save dialog's equipment data.
    equip: Option<EquipTemplate>,
    /// An equipment Save / Code waits for `348` on this inventory.
    awaiting: Option<u16>,
    /// The name edit's default (`0xac80` / `0xea33` with the agent's name),
    /// filled when it resolves.
    default_name: Option<StringKey>,
    /// The default name and the summary's header, composed, waiting for
    /// the string service.
    pending_name: Option<WireText>,
    pending_header: Option<WireText>,
    /// The summary's attribute line, waiting for the string service
    /// (`Some(None)` clears it).
    #[allow(
        clippy::option_option,
        reason = "outer: whether a change waits; inner: the line or a clear"
    )]
    pending_attributes: Option<Option<WireText>>,
    /// The open dialog's agent has been named ([`Self::name_agent`]).
    named: bool,
    /// The controlled agent at the open.
    controlled: u32,
    /// The Code dialog was opened on given data: its summary has no agent,
    /// so no profession is ever red in it, not even for a code typed later.
    given: bool,
    /// The given template's name, the summary's heading: a name typed later
    /// does not change it.
    given_name: Vec<u16>,
    /// Load's `CanApply` message, its button's tip, waiting for the string
    /// service.
    message: Option<WireText>,
    /// The controlled character's equipment (the Inventory's).
    equipment: Option<EquipmentView>,
    /// An equipment template's pieces in the summary.
    preview: Preview,
    orders: Vec<WorldRequest>,
    /// Send to chat's `[name;code]` texts for the chat's edit.
    chat_texts: Vec<Vec<u16>>,
    /// The skill table, for the summary bar's icons.
    data: SkillData,
    /// Manage's rename dialog, while open.
    rename: Option<RenameDialog>,
    /// Its title, waiting for the string service.
    pending_rename_title: Option<WireText>,
    /// The rename's chat lines since the last call, coded.
    lines: Vec<Vec<u16>>,
}

impl TemplatesHost {
    /// Whether a dialog is open.
    pub(crate) fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    /// The open dialog's type, and whether a skill bar / equipment decoded.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> Option<(u32, bool, bool)> {
        let d = self.dialog.as_ref()?;
        Some((d.template_type, self.skill.is_some(), self.equip.is_some()))
    }

    /// The open dialog's agent (0: none, a Save over given data).
    pub(crate) fn agent(&self) -> Option<u32> {
        self.dialog.as_ref().map(|d| d.agent).filter(|&a| a != 0)
    }

    /// The skill table the summary bar's icons come from.
    pub(crate) fn set_data(&mut self, data: SkillData) {
        self.data = data;
    }

    /// The storage menu's pick (`value`) for `template_type`: opens its
    /// dialog. A Load in an explorable area is refused
    /// (instance type 1). `own` is what Code and Save open on, `name` the
    /// agent's coded name.
    pub(crate) fn open(
        &mut self,
        tree: &mut Tree,
        value: u32,
        template_type: u32,
        who: Character,
        own: Own<'_>,
        name: Option<&WireText>,
    ) {
        let Some(dialog) = Dialog::from_menu_value(value) else {
            return;
        };
        if dialog == Dialog::Load && who.map == TEMPLATE_DISABLE_MAP {
            eden_base::report::ui_demo_report(&format_args!(
                "templates: Load refused outside an outpost"
            ));
            return;
        }
        self.close(tree);
        let agent = who.agent;
        let d = TemplatesDialog::open(tree, dialog, template_type, agent);
        self.dialog = Some(d);
        self.sub.clear();
        self.hidden = HiddenPage::default();
        self.skill = None;
        self.equip = None;
        self.awaiting = None;
        self.default_name = None;
        self.pending_name = None;
        self.pending_header = None;
        self.pending_attributes = None;
        self.named = false;
        self.controlled = who.controlled;
        self.given = matches!(own, Own::Given { .. });
        self.given_name = match own {
            Own::Given { name, .. } => name.to_vec(),
            Own::Agent(_) => Vec::new(),
        };
        if let Some(name) = name {
            self.name_agent(agent, name);
        }
        if matches!(dialog, Dialog::Code | Dialog::Save) {
            match own {
                Own::Agent(build) if template_type == TYPE_SKILL => self.skill = build,
                Own::Agent(_) => self.ask_equipment(),
                Own::Given { .. } => {}
            }
        }
        self.refresh(tree);
        self.update_own(tree, who);
        if let Own::Given { code, name } = own {
            self.show_code(tree, code, name, who);
        }
        eden_base::report::ui_demo_report(&format_args!(
            "templates: {dialog:?} dialog opened (type {template_type}, agent {agent})"
        ));
    }

    /// The equipment spec request: `CtoS 133`, the dialog waits for `348`.
    fn ask_equipment(&mut self) {
        if let Some(e) = self.equipment {
            self.awaiting = Some(e.inventory);
            self.send(GameOrder::PvpEquipSpecRequest {
                inventory: e.inventory,
            });
        }
    }

    /// `agent`'s coded name, at the open or when it arrives later: the
    /// header and the default name of a dialog open for it, once.
    /// The Code header names any agent; the default name fills the name only
    /// for the controlled agent (assumed: the Save dialog does the same). A
    /// dialog on given data is no agent's.
    pub(crate) fn name_agent(&mut self, agent: u32, name: &WireText) {
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        if self.named || self.given || d.agent != agent {
            return;
        }
        self.named = true;
        let equipment = usize::from(d.template_type == TYPE_EQUIPMENT);
        if d.dialog == Dialog::Code {
            self.pending_header = SUMMARY_HEADER
                .get(equipment)
                .and_then(|&id| names::naming(id, name, None));
        }
        if matches!(d.dialog, Dialog::Code | Dialog::Save) && agent == self.controlled {
            self.pending_name = DEFAULT_NAME
                .get(equipment)
                .and_then(|&id| names::naming(id, name, None));
        }
    }

    /// The type of the open dialog, in Manage the shown page's.
    fn template_type(&self) -> u32 {
        self.dialog.as_ref().map_or(TYPE_SKILL, |d| d.template_type)
    }

    /// Where the store's directories are.
    #[cfg_attr(
        not(test),
        allow(clippy::unused_self, reason = "a test's own root is in `self`")
    )]
    fn store_root(&self) -> Option<PathBuf> {
        #[cfg(test)]
        if self.root.is_some() {
            return self.root.clone();
        }
        eden_base::profile::data_file("")
    }

    /// Manage's other tab was pressed: its page comes back with the folder,
    /// the chosen row and the scroll it had, the left page's are kept. The
    /// list is read again.
    fn turn_page(
        &mut self,
        tree: &mut Tree,
        data: &SkillData,
        who: Character,
        names: &dyn Fn(u32) -> Option<WireText>,
    ) {
        // The rename belongs to the page left: its file is not here.
        self.close_rename(tree);
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        let left = HiddenPage {
            sub: std::mem::take(&mut self.sub),
            chosen: d.chosen().cloned(),
            pos: d.list_pos(tree),
        };
        let page = std::mem::replace(&mut self.hidden, left);
        self.sub = page.sub;
        self.refresh(tree);
        if let Some(d) = self.dialog.as_mut() {
            if let Some(entry) = &page.chosen {
                d.choose(tree, entry);
            }
            d.set_list_pos(tree, page.pos);
        }
        self.update_chosen(tree, data, who, names);
    }

    /// Closes Manage's rename dialog.
    fn close_rename(&mut self, tree: &mut Tree) {
        if let Some(r) = self.rename.take() {
            r.close(tree);
        }
        self.pending_rename_title = None;
    }

    /// The store directory shown, made when missing.
    fn directory(&self) -> Option<PathBuf> {
        let mut dir = self.store_root()?;
        let i = usize::from(self.template_type() == TYPE_EQUIPMENT);
        for part in STORE_DIRS.get(i)?.split('/') {
            dir.push(part);
        }
        for s in &self.sub {
            dir.push(s);
        }
        Some(dir)
    }

    /// Re-reads the directory into the list: `..` below the root, the
    /// directories, then the `.txt` templates, each by name.
    fn refresh(&mut self, tree: &mut Tree) {
        if self
            .dialog
            .as_ref()
            .is_none_or(|d| d.dialog == Dialog::Code)
        {
            return;
        }
        let mut dirs = Vec::new();
        let mut files = Vec::new();
        if let Some(dir) = self.directory() {
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(read) = std::fs::read_dir(&dir) {
                for e in read.flatten() {
                    let path = e.path();
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    let name: Vec<u16> = stem.encode_utf16().collect();
                    if path.is_dir() {
                        dirs.push(name);
                    } else if path
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case(apply::FILE_EXTENSION))
                    {
                        files.push(name);
                    }
                }
            }
        }
        let key = |n: &Vec<u16>| String::from_utf16_lossy(n).to_lowercase();
        dirs.sort_by_key(key);
        files.sort_by_key(key);
        let mut entries = Vec::new();
        if !self.sub.is_empty() {
            entries.push(Entry {
                name: PARENT.encode_utf16().collect(),
                directory: true,
            });
        }
        entries.extend(dirs.into_iter().map(|name| Entry {
            name,
            directory: true,
        }));
        entries.extend(files.into_iter().map(|name| Entry {
            name,
            directory: false,
        }));
        let Some(d) = self.dialog.as_mut() else {
            return;
        };
        d.set_entries(tree, entries);
        d.set_error(tree, None);
        d.set_load_tip(tree, None);
        // Manage's Delete waits for a chosen template, as Load does.
        d.set_action_enabled(tree, d.dialog == Dialog::Save);
        d.set_load_enabled(tree, false);
        // Save's preview is its own data's, whatever the list shows.
        if d.dialog != Dialog::Save {
            self.preview.clear();
        }
        self.message = None;
        self.show_skill(tree, None, &SkillData::default(), None, None);
    }

    /// The summary on the skill template `t`, named `name`: its professions
    /// (judged for `judged`), its attribute line and its bar; `None` empties
    /// it.
    fn show_skill(
        &mut self,
        tree: &mut Tree,
        t: Option<SkillTemplate>,
        data: &SkillData,
        judged: Option<Character>,
        name: Option<&[u16]>,
    ) {
        self.shown_skill = t.map(|t| SkillTemplate {
            skills: self.shown_bar(&t.skills, data),
            ..t
        });
        self.pending_attributes = Some(t.and_then(|t| attributes(&t, data)));
        if let Some(d) = self.dialog.as_ref() {
            let professions = t.and_then(|t| skill_summary(&t, data, judged));
            d.set_summary(tree, professions, name);
            let bar = self.shown_skill.map(|t| summary_bar(&t.skills, data));
            d.set_summary_bar(tree, bar);
        }
    }

    /// The skills the summary shows for a template's `bar`: on a `PvP` map
    /// their `PvP` versions ([`template_row`]). The template keeps its own.
    fn shown_bar(&self, bar: &[u32; codec::BAR], data: &SkillData) -> [u32; codec::BAR] {
        if !self.pvp_versions {
            return *bar;
        }
        bar.map(|s| template_row(data, SkillId(s), self.mission).0)
    }

    /// Whether the map shows `PvP` versions
    /// (`eden_client::skills_window::lists_pvp_versions`); a template already
    /// shown stays as it is.
    pub(super) const fn set_pvp_versions(&mut self, on: bool) {
        self.pvp_versions = on;
    }

    /// The session's map.
    pub(super) const fn set_mission(&mut self, mission: Option<u32>) {
        self.mission = mission;
    }

    /// The chosen file's code, read from disk.
    fn chosen_code(&self) -> Option<Vec<u16>> {
        let d = self.dialog.as_ref()?;
        let e = d.chosen().filter(|e| !e.directory)?;
        let mut path = self.directory()?;
        path.push(format!(
            "{}.{}",
            String::from_utf16_lossy(&e.name),
            apply::FILE_EXTENSION
        ));
        let bytes = std::fs::read(path).ok()?;
        Some(bytes.iter().map(|&b| u16::from(b)).collect())
    }

    /// A notify for the open dialog; `Some` hands it back. `data` is the
    /// skill table, `who` the character a Load applies to. A skill Load's
    /// sheet change comes back as `Ok(Some)`.
    #[allow(clippy::too_many_lines, reason = "one arm per dialog action")]
    pub(crate) fn notify(
        &mut self,
        tree: &mut Tree,
        notify: Notify,
        data: &SkillData,
        who: Character,
        names: &dyn Fn(u32) -> Option<WireText>,
    ) -> Result<Option<SheetChange>, Notify> {
        let notify = match self.rename_notify(tree, notify) {
            Ok(()) => return Ok(None),
            Err(n) => n,
        };
        let Some(d) = self.dialog.as_mut() else {
            return Err(notify);
        };
        let dialog = d.dialog;
        match d.notify(tree, notify) {
            TemplatesNotify::Pass(n) => Err(n),
            TemplatesNotify::Consumed => Ok(None),
            TemplatesNotify::Closed => {
                self.close(tree);
                Ok(None)
            }
            TemplatesNotify::Page => {
                self.turn_page(tree, data, who, names);
                Ok(None)
            }
            TemplatesNotify::Chosen(_) => {
                self.update_chosen(tree, data, who, names);
                Ok(None)
            }
            TemplatesNotify::Open => {
                if let Some(e) = d.chosen().filter(|e| e.directory) {
                    let name = String::from_utf16_lossy(&e.name);
                    if name == PARENT {
                        self.sub.pop();
                    } else {
                        self.sub.push(name);
                    }
                }
                // Its file is in the folder left.
                self.close_rename(tree);
                self.refresh(tree);
                Ok(None)
            }
            TemplatesNotify::FolderAction => {
                self.refresh(tree);
                Ok(None)
            }
            TemplatesNotify::Edited => {
                if dialog == Dialog::Code {
                    self.set_data_from_code(tree, data, who);
                }
                Ok(None)
            }
            TemplatesNotify::Load => {
                let code = if dialog == Dialog::Code {
                    Some(d.code(tree))
                } else {
                    self.chosen_code()
                };
                // Code's Load applies to the controlled agent.
                let target = if dialog == Dialog::Code {
                    who.player()
                } else {
                    who
                };
                let (loaded, change) = code.map_or((false, None), |c| self.load(&c, data, target));
                if !loaded {
                    eden_base::report::ui_demo_report(&format_args!(
                        "templates: load refused (CanApply)"
                    ));
                }
                // The Load dialog closes (the selected template loads, then
                // the frame is destroyed); the Code dialog stays.
                if dialog == Dialog::Load {
                    self.close(tree);
                }
                Ok(change)
            }
            TemplatesNotify::Save => {
                if dialog == Dialog::Code {
                    self.code_to_save(tree, data, who);
                } else {
                    self.save(tree);
                }
                Ok(None)
            }
            TemplatesNotify::Send => {
                self.send_to_chat(tree);
                Ok(None)
            }
            TemplatesNotify::Delete => {
                if let Some(e) = d.chosen().filter(|e| !e.directory) {
                    let file = format!(
                        "{}.{}",
                        String::from_utf16_lossy(&e.name),
                        apply::FILE_EXTENSION
                    );
                    if let Some(mut path) = self.directory() {
                        path.push(file);
                        let gone = std::fs::remove_file(&path).is_ok();
                        eden_base::report::ui_demo_report(&format_args!(
                            "templates: delete {}",
                            if gone { "done" } else { "failed" }
                        ));
                    }
                }
                self.refresh(tree);
                Ok(None)
            }
            TemplatesNotify::Rename => {
                self.open_rename(tree);
                Ok(None)
            }
        }
    }

    /// Manage's Rename: the rename dialog for the chosen template, titled
    /// with its name (only with a template chosen).
    fn open_rename(&mut self, tree: &mut Tree) {
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        let Some(old) = d.chosen().filter(|e| !e.directory).map(|e| e.name.clone()) else {
            return;
        };
        let window = d.window();
        if let Some(r) = self.rename.take() {
            r.close(tree);
        }
        self.rename = Some(RenameDialog::open(tree, window, &old));
        self.pending_rename_title =
            guild_window::coded_wire(RENAME_TITLE, &[(TITLE_NAME_TAG, Arg::Literal(&old))]);
    }

    /// The shot page's Manage dialog: its first template chosen and the
    /// rename dialog open over it with `typed` in the name.
    pub(crate) fn shot_rename(
        &mut self,
        tree: &mut Tree,
        data: &SkillData,
        who: Character,
        names: &dyn Fn(u32) -> Option<WireText>,
        typed: &[u16],
    ) {
        /// The old name when the store holds no template, invented.
        const SHOT_OLD: &str = "Synthetic Template";
        self.shot_choose_first(tree, data, who, names);
        self.open_rename(tree);
        if self.rename.is_none()
            && let Some(window) = self.dialog.as_ref().map(TemplatesDialog::window)
        {
            let old: Vec<u16> = SHOT_OLD.encode_utf16().collect();
            self.rename = Some(RenameDialog::open(tree, window, &old));
            self.pending_rename_title =
                guild_window::coded_wire(RENAME_TITLE, &[(TITLE_NAME_TAG, Arg::Literal(&old))]);
        }
        if let Some(r) = self.rename.as_ref() {
            r.set_name(tree, typed);
        }
    }

    /// The rename dialog's notifies: `Ok` when it took one. Rename moves
    /// the file ([`rename_file`]), queues the chat line (the renamed one,
    /// else the refusal), closes the dialog and re-reads the list.
    fn rename_notify(&mut self, tree: &mut Tree, notify: Notify) -> Result<(), Notify> {
        let Some(r) = self.rename.as_mut() else {
            return Err(notify);
        };
        match r.notify(tree, notify) {
            RenameNotify::Pass(n) => return Err(n),
            RenameNotify::Consumed => return Ok(()),
            RenameNotify::Closed => {}
            RenameNotify::Rename(typed) => {
                let old = r.old().to_vec();
                let renamed = self
                    .directory()
                    .and_then(|dir| rename_file(&dir, &old, &typed));
                eden_base::report::ui_demo_report(&format_args!(
                    "templates: rename {}",
                    if renamed.is_some() { "done" } else { "refused" }
                ));
                let kind = Arg::Table(
                    TYPE_NAME
                        .get(usize::from(self.template_type() == TYPE_EQUIPMENT))
                        .copied()
                        .unwrap_or(0),
                );
                let line = match &renamed {
                    Some(new) => guild_window::coded(
                        RENAMED,
                        &[
                            (TAG_TYPE, kind),
                            (TAG_OLD, Arg::Literal(&old)),
                            (TAG_NEW, Arg::Literal(new)),
                        ],
                    ),
                    None => guild_window::coded(
                        RENAME_REFUSED,
                        &[(TAG_TYPE, kind), (TAG_OLD, Arg::Literal(&old))],
                    ),
                };
                self.lines.extend(line);
            }
        }
        self.close_rename(tree);
        self.refresh(tree);
        Ok(())
    }

    /// The rename's chat lines since the last call (coded).
    pub(crate) fn take_lines(&mut self) -> Vec<Vec<u16>> {
        std::mem::take(&mut self.lines)
    }

    /// A row chosen: the summary names it and, for a template, says whether
    /// it applies.
    fn update_chosen(
        &mut self,
        tree: &mut Tree,
        data: &SkillData,
        who: Character,
        names: &dyn Fn(u32) -> Option<WireText>,
    ) {
        let code = self.chosen_code();
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        let name = d.chosen().map(|e| e.name.clone());
        if let Some(name) = name.as_ref().filter(|_| d.dialog == Dialog::Save) {
            d.set_name(tree, name);
        }
        let template = code.is_some();
        let decoded = code.map_or((None, None), |c| self.decode(&c, data));
        let (skill, equip) = decoded;
        let unreadable = template && skill.is_none() && equip.is_none();
        self.message = None;
        let (may, message) = self.verdict(decoded, data, who, names);
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        match d.dialog {
            Dialog::Load => {
                self.message = message;
                d.set_load_enabled(tree, may);
                d.set_load_tip(tree, None);
                self.preview.show(equip.as_ref(), equip_target(who));
            }
            Dialog::Manage => {
                d.set_action_enabled(tree, d.chosen().is_some_and(|e| !e.directory));
            }
            _ => {}
        }
        d.set_error(tree, unreadable.then_some(StringKey::Id(UNREADABLE)));
        self.show_skill(tree, skill, data, self.judged(who), name.as_deref());
    }

    /// The summary for the dialog's own data (Code, Save): the professions,
    /// the bar, the attribute line; an equipment template's preview.
    fn show_own(&mut self, tree: &mut Tree, who: Character) {
        let data = self.data.clone();
        let name = Some(self.given_name.clone()).filter(|n| !n.is_empty());
        self.show_skill(tree, self.skill, &data, self.judged(who), name.as_deref());
        self.preview
            .show(self.equip.as_ref(), equip_target(who.player()));
    }

    /// Whom a skill summary's professions are judged for: Load's agent, and
    /// Code's unless it was opened on given data. Save's summary never gets
    /// an agent, and the client's Manage has no summary.
    fn judged(&self, who: Character) -> Option<Character> {
        match self.dialog.as_ref()?.dialog {
            Dialog::Load => Some(who),
            Dialog::Code => (!self.given).then_some(who),
            Dialog::Save | Dialog::Manage => None,
        }
    }

    /// `code` as the open dialog's type; neither when it does not decode.
    fn decode(&self, code: &[u16], data: &SkillData) -> Decoded {
        if self.template_type() == TYPE_SKILL {
            (codec::decode_skill(code, data).ok(), None)
        } else {
            (None, codec::decode_equip(code).ok())
        }
    }

    /// Whether a decoded template may apply to `who`, and the client's
    /// message when it may not. An equipment template applies to nobody
    /// before the client's item tables are read.
    fn verdict(
        &self,
        (skill, equip): Decoded,
        data: &SkillData,
        who: Character,
        names: &dyn Fn(u32) -> Option<WireText>,
    ) -> (bool, Option<WireText>) {
        let (ok, message) = if let Some(t) = skill {
            let err = apply::skills_can_apply(&skill_target(who), &t, data);
            let message = apply::can_apply_message(
                err,
                u8::try_from(t.primary).unwrap_or(0),
                u8::try_from(t.secondary).unwrap_or(0),
                who.primary,
                0,
            );
            (err == 0, message)
        } else if let Some((t, tables)) = equip.zip(self.preview.tables()) {
            let (ok, err, profession) = apply::equipment_can_apply(&equip_target(who), &t, tables);
            let message = apply::can_apply_message(err, profession, 0, who.primary, 0);
            (ok, message.filter(|_| !ok))
        } else {
            (false, None)
        };
        let text = message.and_then(|m| apply::message_text(&m, names(who.agent).as_ref()));
        (ok, text)
    }

    /// Code's buttons from its data: Load when it may apply to the controlled
    /// character, Save and Send to chat with data. Code never says why Load is
    /// grey.
    fn code_buttons(&self, tree: &mut Tree, data: &SkillData, who: Character) {
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        let own = (self.skill, self.equip);
        let (may, _) = self.verdict(own, data, who.player(), &|_| None);
        d.set_load_enabled(tree, may);
        d.set_action_enabled(tree, own.0.is_some() || own.1.is_some());
    }

    /// A template applied (after its can-apply test): the orders in one tick; a
    /// skill Load's sheet change.
    fn load(
        &mut self,
        code: &[u16],
        data: &SkillData,
        who: Character,
    ) -> (bool, Option<SheetChange>) {
        if self.template_type() == TYPE_SKILL {
            let change = self.load_skills(code, data, who);
            (change.is_some(), change)
        } else {
            (self.load_equipment(code, who), None)
        }
    }

    /// The skill template apply: `65` (when needed), `16`, `93` (also the
    /// Builds windows' Load, `crate::skills_feed`).
    pub(super) fn load_skills(
        &mut self,
        code: &[u16],
        data: &SkillData,
        who: Character,
    ) -> Option<SheetChange> {
        let t = codec::decode_skill(code, data).ok()?;
        if apply::skills_can_apply(&skill_target(who), &t, data) != 0 {
            return None;
        }
        let mut a = apply::skills_apply(&t, data);
        // `GetPreferredSkillOrder` rewrites the
        // bar's order when a preferred bar holds the same skills.
        let preferred: Vec<[u32; codec::BAR]> = self
            .preferred
            .iter()
            .filter_map(|c| codec::decode_skill(c, data).ok().map(|p| p.skills))
            .collect();
        if let Some(order) = eden_client::template::preferred_order(&a.bar, &preferred) {
            a.bar = order;
        }
        if let Some(profession) = a.secondary {
            self.send(GameOrder::SetProfessionSecondary {
                agent: who.agent,
                profession,
            });
        }
        let mut attributes = [0; ATTRIB_SET_ALL];
        let mut ranks = [0; ATTRIB_SET_ALL];
        for ((ao, ro), &(at, r)) in attributes
            .iter_mut()
            .zip(ranks.iter_mut())
            .zip(&a.attributes)
        {
            *ao = at;
            *ro = r;
        }
        self.send(GameOrder::AttribSetAll {
            agent: who.agent,
            count: u8::try_from(a.attributes.len().min(ATTRIB_SET_ALL)).unwrap_or(0),
            attributes,
            ranks,
        });
        self.send(GameOrder::SkillSetHotKeys {
            agent: who.agent,
            count: u8::try_from(codec::BAR).unwrap_or(0),
            skills: a.bar,
        });
        eden_base::report::ui_demo_report(&format_args!(
            "templates: skill template loaded on agent {} (CtoS 65/16/93 sent)",
            who.agent
        ));
        Some(SheetChange {
            agent: who.agent,
            secondary: a.secondary,
            attributes: a.attributes,
            bar: a.bar,
        })
    }

    /// The preferred bars' codes.
    pub(super) fn set_preferred_orders(&mut self, codes: Vec<Vec<u16>>) {
        self.preferred = codes;
    }

    /// The equipment template apply: `134` per item; `false` when it may not
    /// apply.
    fn load_equipment(&mut self, code: &[u16], who: Character) -> bool {
        let (Ok(t), Some(tables)) = (codec::decode_equip(code), self.preview.tables()) else {
            return false;
        };
        let (ok, ..) = apply::equipment_can_apply(&equip_target(who), &t, tables);
        if !ok {
            return false;
        }
        let view = self.equipment;
        let controlled = who.agent == who.controlled;
        let creates = apply::equipment_apply(&t, controlled, |slot| {
            let mut e = view?.slots.get(usize::try_from(slot).ok()?).copied()??;
            // The client's pvp item index is 0 for a row without a model.
            if tables.item(e.pvp_index).is_none_or(|d| d.model_file == 0) {
                e.pvp_index = 0;
            }
            Some(e)
        });
        let inventory = view.map_or(0, |v| v.inventory);
        let n = creates.len();
        for c in creates {
            let mut unlocks = [0u16; PVP_ITEM_PARTS];
            let count = usize::try_from(c.mod_count)
                .unwrap_or(0)
                .min(codec::EQUIP_MODS);
            for (u, &m) in unlocks.iter_mut().zip(c.mods.iter().take(count)) {
                *u = u16::try_from(m).unwrap_or(0);
            }
            self.send(GameOrder::PvpItemCreate {
                inventory,
                item: u16::try_from(c.item).unwrap_or(0),
                count: u8::try_from(count).unwrap_or(0),
                unlocks,
                color: u8::try_from(c.color).unwrap_or(0),
                slot: u8::try_from(c.slot).unwrap_or(0),
                flag: c.flag,
            });
        }
        eden_base::report::ui_demo_report(&format_args!(
            "templates: equipment template loaded ({n} CtoS 134)"
        ));
        true
    }

    /// Save: the name cleaned as the client's skill save cleans it, the code written to
    /// `<dir>/<name>.txt`, the dialog closed.
    fn save(&mut self, tree: &mut Tree) {
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        let typed = d.name(tree);
        let Some(name) = apply::clean_name(&typed) else {
            eden_base::report::ui_demo_report(&format_args!(
                "templates: save refused (no usable name)"
            ));
            return;
        };
        let Some(code) = self.code() else {
            eden_base::report::ui_demo_report(&format_args!(
                "templates: save refused (no data yet)"
            ));
            return;
        };
        let Some(mut path) = self.directory() else {
            return;
        };
        let _ = std::fs::create_dir_all(&path);
        path.push(format!(
            "{}.{}",
            String::from_utf16_lossy(&name),
            apply::FILE_EXTENSION
        ));
        let bytes: Vec<u8> = code
            .iter()
            .map(|&u| u8::try_from(u).unwrap_or(b'?'))
            .collect();
        let written = write_file(&path, &bytes);
        eden_base::report::ui_demo_report(&format_args!(
            "templates: save {}",
            if written { "written" } else { "failed" }
        ));
        if written {
            self.close(tree);
        }
    }

    /// The dialog's data as a code.
    fn code(&self) -> Option<Vec<u16>> {
        if self.template_type() == TYPE_SKILL {
            self.skill.as_ref().map(codec::encode_skill)
        } else {
            self.equip.as_ref().map(codec::encode_equip)
        }
    }

    /// Code's Save: the Save dialog over the code's data.
    fn code_to_save(&mut self, tree: &mut Tree, data: &SkillData, who: Character) {
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        let code = d.code(tree);
        let name = d.name(tree);
        let template_type = d.template_type;
        let (skill, equip) = self.decode(&code, data);
        if skill.is_none() && equip.is_none() {
            return;
        }
        self.close(tree);
        let d = TemplatesDialog::open(tree, Dialog::Save, template_type, 0);
        d.set_name(tree, &name);
        self.dialog = Some(d);
        self.skill = skill;
        self.equip = equip;
        self.refresh(tree);
        self.update_own(tree, who);
    }

    /// Code's Send to chat: `[%s;%s]` with name and code, put into the chat's
    /// message edit (`ChatHost::add_text`). Nothing is sent; the player sends it
    /// with Enter.
    fn send_to_chat(&mut self, tree: &mut Tree) {
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        self.chat_texts
            .push(apply::chat_text(&d.name(tree), &d.code(tree)));
        eden_base::report::ui_demo_report(&format_args!("templates: into the chat edit"));
    }

    /// The Send to chat texts since the last call, for the chat's edit.
    pub(crate) fn take_chat_texts(&mut self) -> Vec<Vec<u16>> {
        std::mem::take(&mut self.chat_texts)
    }

    /// The dialog's own data shown: Code's code from it and its buttons, Code's
    /// and Save's summary.
    fn update_own(&mut self, tree: &mut Tree, who: Character) {
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        match d.dialog {
            Dialog::Code => {
                if let Some(code) = self.code() {
                    d.set_code(tree, &code);
                }
                self.code_buttons(tree, &self.data, who);
            }
            Dialog::Save => {}
            Dialog::Load | Dialog::Manage => return,
        }
        self.show_own(tree, who);
    }

    /// Whether an equipment dialog waits for the client's item tables.
    pub(crate) fn wants_pvp_tables(&self) -> bool {
        self.is_open() && self.template_type() == TYPE_EQUIPMENT && self.preview.wants_tables()
    }

    /// The client's item tables (`None`: they do not read): what is shown
    /// is judged again.
    pub(crate) fn set_pvp_tables(
        &mut self,
        tree: &mut Tree,
        tables: Option<Arc<PvpCatalogue>>,
        who: Character,
        names: &dyn Fn(u32) -> Option<WireText>,
    ) {
        self.preview.set_tables(tables);
        if self.template_type() != TYPE_EQUIPMENT {
            return;
        }
        match self.dialog.as_ref().map(|d| d.dialog) {
            Some(Dialog::Load) => {
                let data = self.data.clone();
                self.update_chosen(tree, &data, who, names);
            }
            Some(Dialog::Code) => {
                self.code_buttons(tree, &self.data, who);
                self.show_own(tree, who);
            }
            Some(Dialog::Save) => self.show_own(tree, who),
            Some(Dialog::Manage) | None => {}
        }
    }

    /// The open Code dialog on `code` and
    /// `name` (GWToolbox `Build::View`: `kOpenTemplate` with them; a chat
    /// template link's click): both boxes filled, the code decoded by the
    /// dialog's type into the summary and the buttons.
    fn show_code(&mut self, tree: &mut Tree, code: &[u16], name: &[u16], who: Character) {
        let Some(d) = self.dialog.as_ref().filter(|d| d.dialog == Dialog::Code) else {
            return;
        };
        d.set_code(tree, code);
        d.set_name(tree, name);
        self.pending_name = None;
        self.awaiting = None;
        (self.skill, self.equip) = self.decode(code, &self.data);
        self.code_buttons(tree, &self.data, who);
        self.show_own(tree, who);
    }

    /// The Code dialog's typed code: decoded, the buttons and summary follow.
    /// From then on the client takes no `348` for the dialog.
    fn set_data_from_code(&mut self, tree: &mut Tree, data: &SkillData, who: Character) {
        let Some(d) = self.dialog.as_ref() else {
            return;
        };
        let code = d.code(tree);
        self.awaiting = None;
        (self.skill, self.equip) = self.decode(&code, data);
        self.code_buttons(tree, data, who);
        self.show_own(tree, who);
    }

    /// `348 PvpEquipSpec` on the awaited inventory: the dialog's data.
    pub(crate) fn equip_spec(
        &mut self,
        tree: &mut Tree,
        inventory: u16,
        entries: &[SpecEntry],
        who: Character,
    ) {
        if self.awaiting != Some(inventory) {
            return;
        }
        self.awaiting = None;
        self.equip = Some(apply::equip_template_of(entries));
        self.update_own(tree, who);
        eden_base::report::ui_demo_report(&format_args!(
            "templates: 348 PvpEquipSpec arrived ({} entries)",
            entries.len()
        ));
    }

    /// The shot page's Load dialog: its first template chosen.
    pub(crate) fn shot_choose_first(
        &mut self,
        tree: &mut Tree,
        data: &SkillData,
        who: Character,
        names: &dyn Fn(u32) -> Option<WireText>,
    ) {
        if let Some(d) = self.dialog.as_mut() {
            d.choose_first_template(tree);
        }
        self.update_chosen(tree, data, who, names);
    }

    /// The equipment the next equipment Load reads (the Inventory's).
    pub(crate) fn set_equipment(&mut self, view: Option<EquipmentView>) {
        self.equipment = view;
    }

    /// Each frame: the name edit's default once its string resolves, a
    /// queued message through the string service, and the preview.
    pub(crate) fn compose(
        &mut self,
        tree: &mut Tree,
        strings: &mut Strings,
        service: &mut StringService,
    ) {
        let Some(d) = self.dialog.as_ref() else {
            self.preview.release(service);
            self.hovered_skill = None;
            return;
        };
        // A grip drag lays the dialog out again.
        d.follow_resize(tree);
        self.preview.place(tree, d, equip::warning(service));
        self.preview.hover(tree, d, &self.data, service);
        let slot = self
            .shown_skill
            .and_then(|t| Some((t, d.hovered_slot(tree)?)));
        self.hovered_skill = slot.and_then(|(t, (slot, rect))| {
            let skill = *t.skills.get(slot).filter(|&&s| s != 0)?;
            Some((SkillId(skill), template_rank(&t, skill, &self.data), rect))
        });
        if let Some(text) = self.message.take() {
            let key = StringKey::Wire(service.submit_wire(text));
            d.set_load_tip(tree, Some(key));
        }
        if let Some(text) = self.pending_header.take() {
            let key = StringKey::Wire(service.submit_wire(text));
            d.set_header(tree, Some(key));
        }
        if let Some(line) = self.pending_attributes.take() {
            let key = line.map(|text| StringKey::Wire(service.submit_wire(text)));
            d.set_attributes(tree, key);
        }
        if let Some(text) = self.pending_name.take() {
            self.default_name = Some(StringKey::Wire(service.submit_wire(text)));
        }
        if let (Some(text), Some(r)) = (self.pending_rename_title.take(), self.rename.as_ref()) {
            r.set_title(tree, StringKey::Wire(service.submit_wire(text)));
        }
        self.fill_name(tree, strings);
    }

    /// The summary's icon under the pointer: its skill, the template's rank
    /// of the skill's attribute, the icon on the screen.
    pub(crate) const fn hovered_skill(&self) -> Option<(SkillId, i32, Rect)> {
        self.hovered_skill
    }

    /// The tip of the preview's hovered piece.
    pub(crate) fn paint_tip(&mut self, tree: &Tree, out: &mut DrawList, res: &mut Resources) {
        self.preview.paint_tip(tree, out, res);
    }

    /// Each frame: the open dialogs' buttons as wide as their labels.
    pub(crate) fn fit_buttons(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(d) = self.dialog.as_mut() {
            d.fit_buttons(tree, res);
        }
        if let Some(r) = self.rename.as_mut() {
            r.fit_buttons(tree, res);
        }
    }

    /// The default name into an empty name edit once it resolved, its coded
    /// name's literal filled in (the literal is a slot, not a text run); `true`
    /// when it was filled.
    pub(crate) fn fill_name(&mut self, tree: &mut Tree, strings: &mut Strings) -> bool {
        let (Some(key), Some(d)) = (self.default_name, self.dialog.as_ref()) else {
            return false;
        };
        let StringState::Ready(text) = strings.get(key) else {
            return false;
        };
        self.default_name = None;
        if !d.name(tree).is_empty() {
            return false;
        }
        d.set_name_resolved(tree, &text);
        true
    }

    /// Queues an order.
    #[allow(
        clippy::large_types_passed_by_value,
        reason = "moved into the queue; GameOrder carries the guild MOTD buffer"
    )]
    fn send(&mut self, command: GameOrder) {
        tracing::info!(?command, "templates: order sent");
        eden_base::report::ui_demo_report(&format_args!("templates: {command:?} sent"));
        self.orders.push(WorldRequest::game(command));
    }

    /// The orders since the last call.
    pub(crate) fn take_requests(&mut self) -> Vec<WorldRequest> {
        std::mem::take(&mut self.orders)
    }

    /// Closes the dialog.
    pub(crate) fn close(&mut self, tree: &mut Tree) {
        self.close_rename(tree);
        if let Some(d) = self.dialog.take() {
            d.close(tree);
        }
        self.preview.reset();
        self.awaiting = None;
        self.message = None;
    }
}

/// A code decoded as the dialog's type: a skill bar or equipment.
type Decoded = (Option<SkillTemplate>, Option<EquipTemplate>);

/// The professions line the summary shows for a skill template: string `0x2ff`
/// (primary/secondary) when the template needs its secondary (a skill on the
/// bar requires it), else the primary's name alone.
/// Each name `judged` cannot apply is shown as an error: another primary; a
/// secondary that is locked or whose chapter is missing. `None` judges nothing.
fn skill_summary(
    t: &SkillTemplate,
    data: &SkillData,
    judged: Option<Character>,
) -> Option<StringKey> {
    /// `%str1%/%str2%`.
    const PROFESSION_PAIR: u32 = 0x2ff;
    let name = |p: u32| eden_client::labels::profession_string_id(u8::try_from(p).ok()?);
    let primary = name(t.primary)?;
    let secondary = apply::requires_secondary(t, data)
        .then(|| name(t.secondary))
        .flatten();
    let err = judged.map_or(0, |who| {
        apply::skills_can_apply(&skill_target(who), t, data)
    });
    let warned = [
        err & error::PRIMARY != 0,
        err & (error::SECONDARY_LOCKED | error::CHAPTER_PVM | error::CHAPTER_PVP) != 0,
    ];
    if warned != [false; 2] {
        return Some(StringKey::Warned {
            id: secondary.map(|_| PROFESSION_PAIR),
            strs: [primary, secondary.unwrap_or(primary)],
            warned,
        });
    }
    match secondary {
        Some(secondary) => StringKey::nested(PROFESSION_PAIR, &[primary, secondary]),
        None => Some(StringKey::Id(primary)),
    }
}

/// The rank `t` itself gives `skill`'s attribute, 0 when it gives none: what
/// the summary's skill tips describe the skill at.
fn template_rank(t: &SkillTemplate, skill: u32, data: &SkillData) -> i32 {
    let attribute = data.get(SkillId(skill)).map(|r| u32::from(r.attribute));
    t.attribute_pairs()
        .find(|&(a, _)| Some(a) == attribute)
        .map_or(0, |(_, rank)| i32::try_from(rank).unwrap_or(0))
}

/// The summary's attribute line of `t` (`apply::attribute_line`).
fn attributes(t: &SkillTemplate, data: &SkillData) -> Option<WireText> {
    apply::attribute_line(t, |a| data.attribute_name_id(u8::try_from(a).ok()?))
}

/// The summary bar of the shown `skills` (each slot's skill → its icon; an
/// empty slot draws empty).
fn summary_bar(skills: &[u32; codec::BAR], data: &SkillData) -> [SummarySkill; 8] {
    use eden_client::skillbar::SkillRows;
    let mut out = [SummarySkill::default(); 8];
    for (slot, &s) in out.iter_mut().zip(skills) {
        let id = eden_client::skill::SkillId(s);
        if s != 0 {
            let row = data.row(id);
            *slot = SummarySkill {
                icon: data.icon_file(id, false, false),
                elite: row.is_some_and(|r| r.is_elite()),
                combo: row
                    .map(|r| eden_client::skillbar::view::provided_combo(&r))
                    .filter(|&k| k != eden_client::skillbar::view::NO_COMBO),
            };
        }
    }
    out
}

/// The inputs of the skill template's can-apply test (no chapter masks in Eden).
fn skill_target(who: Character) -> SkillTarget {
    SkillTarget {
        observer: who.observer,
        map: who.map,
        primary: who.primary,
        controlled: who.agent == who.controlled,
        secondary_bits: who.secondary_bits,
        chapter: None,
    }
}

/// The inputs of the equipment template's can-apply test.
fn equip_target(who: Character) -> EquipTarget {
    EquipTarget {
        observer: who.observer,
        controlled: who.agent == who.controlled,
        prebuilt: who.prebuilt,
        map: who.map,
        primary: who.primary,
    }
}

/// The rename's file move in `dir`: `<old>.txt` to `<new>.txt`, `new` the
/// typed name cleaned as Save cleans it; `None`, and no file touched, when
/// nothing is left of it, it is a device name, the old file is gone, or
/// another file has the new name (a change of case only is the same file).
pub(super) fn rename_file(dir: &Path, old: &[u16], typed: &[u16]) -> Option<Vec<u16>> {
    let new = apply::clean_name(typed)?;
    let stem = String::from_utf16_lossy(&new);
    if apply::is_device_name(&stem) {
        return None;
    }
    let path = |name: &str| dir.join(format!("{name}.{}", apply::FILE_EXTENSION));
    let from = path(&String::from_utf16_lossy(old));
    let to = path(&stem);
    if !from.is_file() {
        return None;
    }
    if to.exists() {
        let same = std::fs::canonicalize(&from).ok()? == std::fs::canonicalize(&to).ok()?;
        if !same {
            return None;
        }
    }
    std::fs::rename(&from, &to).ok()?;
    Some(new)
}

/// Writes `bytes` to `path`, whole or not at all.
fn write_file(path: &Path, bytes: &[u8]) -> bool {
    eden_client::setup::settings::write_atomic(path, bytes).is_ok()
}

/// A `348` entry as the template's item (`{slot, item, modCount, mods[3],
/// color}`: the wire's `u8, u16, u8, u16 ×4`, the fourth `u16` the colour).
pub fn spec_entry(e: &eden_link::game::PvpSpecEntry) -> SpecEntry {
    let [m0, m1, m2, color] = e.words;
    EquipItem {
        slot: u32::from(e.a),
        item: u32::from(e.b),
        mod_count: u32::from(e.c),
        mods: [u32::from(m0), u32::from(m1), u32::from(m2)],
        color: u32::from(color),
    }
}

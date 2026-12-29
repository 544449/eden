//! Skill templates against the sheets: what a loaded one changes and what a saved one holds.

use eden_client::skill::SkillData;
use eden_client::skillbar::SkillId;
use eden_client::skills_window::SkillsWindowCommand;
use eden_client::ui_strings::StringService;
use eden_ui::game::widgets::tooltip::TipPlacement;
use eden_ui::game::{DrawList, Notify, Resources, Tree};

use super::{EquipmentView, MOCK_AGENT, SkillsHost, templates};

/// [`SkillsHost::code_icons`] over `data` (the Hero Builds editor's
/// shot has the table and no host).
pub fn code_icons_in(data: &SkillData, code: &str) -> [Option<(Option<u32>, bool)>; 8] {
    use eden_client::skillbar::SkillRows;
    let mut out = [None; 8];
    let units: Vec<u16> = code.encode_utf16().collect();
    let Ok(t) = eden_client::template::decode_skill(&units, data) else {
        return out;
    };
    for (slot, &s) in out.iter_mut().zip(&t.skills) {
        if s != 0 {
            let id = eden_client::skill::SkillId(s);
            let elite = data.row(id).is_some_and(|r| r.is_elite());
            *slot = Some((data.icon_file(id, false, false), elite));
        }
    }
    out
}

impl SkillsHost {
    /// The posse's bars as templates
    /// (GWToolbox's `GetSkillTemplate`: professions, bought ranks, the bar),
    /// the controlled agent first; an agent without a sheet is left out.
    pub fn posse_templates(&self) -> Vec<(u32, eden_client::template::SkillTemplate)> {
        let mut out = Vec::new();
        for &agent in &self.posse {
            let Some(sheet) = self.sheets.get(&agent) else {
                continue;
            };
            let mut t = eden_client::template::SkillTemplate {
                primary: u32::from(sheet.primary),
                secondary: u32::from(sheet.secondary),
                ..Default::default()
            };
            let levels = sheet.levels.iter().filter(|&(_, &r)| r != 0);
            for ((ao, ro), (&a, &r)) in t.attributes.iter_mut().zip(t.ranks.iter_mut()).zip(levels)
            {
                *ao = u32::from(a);
                *ro = r;
                t.attribute_count = t.attribute_count.saturating_add(1);
            }
            let bar = self.bars.get(&agent).map_or(sheet.bar, |b| b.0);
            for (slot, s) in t.skills.iter_mut().zip(bar) {
                *slot = s.0;
            }
            out.push((agent, t));
        }
        out
    }

    /// The chat lines of the window and of the template rename:
    /// `(channel, coded text)`.
    pub fn take_lines(&mut self) -> Vec<(u8, Vec<u16>)> {
        (self.templates.take_lines().into_iter())
            .chain(self.lines.drain(..))
            .map(|units| (super::LINE_COMM, units))
            .collect()
    }

    /// (whether the player is prebuilt, the mission map) for the
    /// Inventory's `SaveLoad` button.
    pub fn template_context(&self) -> (bool, Option<u32>) {
        (self.prebuilt, self.mission_map)
    }

    /// `agent`'s current level in `attribute` (the bought
    /// rank plus what equipment adds, GWCA `Attribute::level`), `None` before
    /// its `58`.
    pub fn attribute_level(&self, agent: u32, attribute: u8) -> Option<u32> {
        let sheet = self.sheets.get(&agent)?;
        let base = sheet.levels.get(&attribute).copied().unwrap_or(0);
        let bonus = sheet.bonus.get(&attribute).copied().unwrap_or(0);
        Some(base.saturating_add(bonus))
    }

    /// What the template dialogs read of `agent`.
    pub(super) fn template_character(&mut self, agent: u32) -> templates::Character {
        let controlled = self.posse.first().copied().unwrap_or(MOCK_AGENT);
        let map = self.mission_map.unwrap_or(0);
        let (prebuilt, observer) = (self.prebuilt, self.observer);
        let mut professions = |a| {
            let sheet = self.sheet_for(a);
            (sheet.primary, sheet.unlocked)
        };
        let own = professions(controlled);
        let (primary, secondary_bits) = professions(agent);
        templates::Character {
            observer,
            agent,
            controlled,
            map,
            prebuilt,
            primary,
            secondary_bits,
            own,
        }
    }

    /// The storage menu's pick `value` for `template_type` (the Skills
    /// window's button: skills; the Inventory's `SaveLoad`: equipment).
    /// `code`'s bar as icons (`Build::Decode`, then
    /// `GetSkillImage`): each slot's icon file and elite flag, `None` for an
    /// empty slot or a code that does not decode.
    pub fn code_icons(&self, code: &str) -> [Option<(Option<u32>, bool)>; 8] {
        self.data
            .as_ref()
            .map_or([None; 8], |data| code_icons_in(data, code))
    }

    /// `GetSkillTemplate` + `EncodeSkillTemplate` for
    /// `agent`'s sheet (the template dialog's build); `None` without a sheet.
    pub fn template_code(&mut self, agent: u32) -> Option<String> {
        if !self.sheets.contains_key(&agent) {
            return None;
        }
        let table = self.data.clone().unwrap_or_default();
        let sheet = self.sheet_for(agent);
        let build = eden_client::template::apply::skill_template_of(
            sheet.primary,
            sheet.secondary,
            sheet.levels.iter().map(|(&a, &r)| (u32::from(a), r)),
            sheet.bar.map(|s| s.0),
            &table,
        );
        let code = eden_client::template::encode_skill(&build);
        (!code.is_empty()).then(|| String::from_utf16_lossy(&code))
    }

    pub fn open_templates(&mut self, tree: &mut Tree, value: u32, template_type: u32) {
        self.open_templates_on(tree, value, template_type, None);
    }

    /// [`Self::open_templates`], a Code dialog on a template's `(code,
    /// name)` when `given`, else on the agent's own.
    fn open_templates_on(
        &mut self,
        tree: &mut Tree,
        value: u32,
        template_type: u32,
        given: Option<(&[u16], &[u16])>,
    ) {
        let table = self.data.clone().unwrap_or_default();
        let agent = if template_type == eden_ui::game::templates::TYPE_SKILL {
            self.shown
                .unwrap_or_else(|| self.posse.first().copied().unwrap_or(MOCK_AGENT))
        } else {
            self.posse.first().copied().unwrap_or(MOCK_AGENT)
        };
        let who = self.template_character(agent);
        let sheet = self.sheet_for(agent);
        let build = eden_client::template::apply::skill_template_of(
            sheet.primary,
            sheet.secondary,
            sheet.levels.iter().map(|(&a, &r)| (u32::from(a), r)),
            sheet.bar.map(|s| s.0),
            &table,
        );
        self.templates.set_data(table);
        let own = match given {
            Some((code, name)) => templates::Own::Given { code, name },
            None => templates::Own::Agent(Some(build)),
        };
        let name = self.wires.get(&agent);
        self.templates
            .open(tree, value, template_type, who, own, name);
    }

    /// A Hero Builds build's "View build":
    /// the Code dialog (storage menu value 0) on its code and name.
    pub fn view_template(&mut self, tree: &mut Tree, code: &str, name: &str) {
        self.show_template(tree, eden_ui::game::templates::TYPE_SKILL, code, name);
    }

    /// The client's template code show (a chat template link's click, or
    /// "View build"): the open Code dialog closed, the Code dialog of
    /// `template_type` opened on `code` and `name`.
    pub fn show_template(&mut self, tree: &mut Tree, template_type: u32, code: &str, name: &str) {
        let code: Vec<u16> = code.encode_utf16().collect();
        let name: Vec<u16> = name.encode_utf16().collect();
        self.open_templates_on(tree, 0, template_type, Some((&code, &name)));
    }

    /// What the open template dialog reads of its agent.
    pub(super) fn dialog_character(&mut self) -> templates::Character {
        let controlled = self.posse.first().copied().unwrap_or(MOCK_AGENT);
        let agent = self.templates.agent().unwrap_or(controlled);
        self.template_character(agent)
    }

    /// The template dialogs' notify; a skill Load also changes the sheet
    /// (as the window's raise and lower do).
    pub(super) fn template_notify(&mut self, tree: &mut Tree, notify: Notify) -> Option<Notify> {
        if !self.templates.is_open() {
            return Some(notify);
        }
        let table = self.data.clone().unwrap_or_default();
        let who = self.dialog_character();
        let wires = &self.wires;
        let names = |a: u32| wires.get(&a).cloned();
        match self.templates.notify(tree, notify, &table, who, &names) {
            Err(n) => Some(n),
            Ok(Some(change)) => {
                self.apply_sheet_change(&table, &change);
                None
            }
            Ok(None) => None,
        }
    }

    /// `agent`'s secondary becomes `profession`.
    pub(super) fn pick_secondary(
        &mut self,
        table: &SkillData,
        agent: u32,
        profession: u8,
    ) -> Option<SkillsWindowCommand> {
        // The sheet first: making it may take the link's learned set.
        let _ = self.sheet_for(agent);
        let linked = self.linked.contains(&agent);
        self.sheet_for(agent)
            .set_secondary(table, profession, linked)
    }

    /// A skill Load's sheet change (as the window's raise and lower do).
    fn apply_sheet_change(&mut self, table: &SkillData, change: &templates::SheetChange) {
        if let Some(p) = change.secondary {
            let _ = self.pick_secondary(table, change.agent, p);
        }
        let sheet = self.sheet_for(change.agent);
        sheet.levels = change
            .attributes
            .iter()
            .filter_map(|&(a, r)| Some((u8::try_from(a).ok()?, r)))
            .collect();
        for (slot, &s) in sheet.bar.iter_mut().zip(&change.bar) {
            *slot = SkillId(s);
        }
        self.applied = None;
        self.dirty = true;
    }

    /// GWToolbox's `Build::Load` (`LoadSkillTemplate`, the
    /// client's own template load) of `code` onto `agent`: the Templates
    /// window's Load (`CtoS 65` when needed, `16`, `93`) and its sheet
    /// change; `false` when it may not apply (the client's can-apply test for a skill template).
    /// The preferred bars' build codes
    /// (`preferred_skill_order_builds`), applied to every skill template load.
    pub fn set_preferred_orders(&mut self, codes: Vec<Vec<u16>>) {
        self.templates.set_preferred_orders(codes);
    }

    pub fn load_skill_code(&mut self, agent: u32, code: &[u16]) -> bool {
        let Some(table) = self.data.clone() else {
            return false;
        };
        let who = self.template_character(agent);
        let Some(change) = self.templates.load_skills(code, &table, who) else {
            return false;
        };
        self.apply_sheet_change(&table, &change);
        true
    }

    /// `348 PvpEquipSpec` for an equipment dialog waiting on `inventory`.
    pub fn equip_spec(
        &mut self,
        tree: &mut Tree,
        inventory: u16,
        entries: &[eden_client::template::apply::SpecEntry],
    ) {
        let who = self.dialog_character();
        self.templates.equip_spec(tree, inventory, entries, who);
    }

    /// The client's `PvP` item tables for the equipment templates (`None`:
    /// they do not read).
    pub(super) fn set_pvp_tables(
        &mut self,
        tree: &mut Tree,
        tables: Option<std::sync::Arc<eden_client::pvp_catalogue::PvpCatalogue>>,
    ) {
        let who = self.dialog_character();
        let wires = &self.wires;
        let names = |a: u32| wires.get(&a).cloned();
        self.templates.set_pvp_tables(tree, tables, who, &names);
    }

    /// The tip of an equipment template's hovered piece, or of a skill
    /// template's hovered icon: the skill at the template's own rank.
    pub fn paint_template_tip(&mut self, tree: &Tree, out: &mut DrawList, res: &mut Resources) {
        if let Some((skill, rank, icon)) = self.templates.hovered_skill() {
            let place = TipPlacement::default();
            self.paint_rank_tip(tree, (skill, rank), icon, &place, || None, out, res);
        }
        self.templates.paint_tip(tree, out, res);
    }

    /// The controlled character's equipment, for an equipment Load.
    pub fn set_equipment(&mut self, view: Option<EquipmentView>) {
        self.templates.set_equipment(view);
    }

    /// After the strings land: the template dialogs' buttons and Code's
    /// summary fitted to what landed.
    pub fn fit_templates(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.templates.fit_buttons(tree, res);
    }

    /// Each frame with the string service: the template dialogs' strings,
    /// then their buttons fitted to the labels. The first equipment dialog
    /// reads the client's item tables here.
    pub fn compose_templates(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        if self.templates.wants_pvp_tables() {
            self.set_pvp_tables(tree, templates::equip::load_tables());
        }
        self.templates.compose(tree, res.strings(), service);
        self.templates.fit_buttons(tree, res);
    }

    /// The template dialog's default name, once its string resolved (the
    /// shot's late pass); `true` when it was filled.
    pub fn fill_template_name(
        &mut self,
        tree: &mut Tree,
        strings: &mut eden_ui::game::strings::Strings,
    ) -> bool {
        self.templates.fill_name(tree, strings)
    }
}

//! The offline shot and bench pages.

use eden_client::keybinds::KeyBinds;
use eden_client::player_stats::STATS as STATS_COUNT;
use eden_client::skill::SkillData;
use eden_client::skillbar::edit::FROM_SKILL_LIST;
use eden_client::skills_window::{GroupKey, TOGGLE_ACTION};
use eden_ui::game::Tree;

use super::{Carry, MOCK_AGENT, SkillsHost, SkillsOpen};

impl SkillsHost {
    /// The `hero_window` shot page: the window on the mock party's player.
    /// The mobile page is [`Self::open_shot`]'s, with the numbers set here.
    pub fn open_hero_shot(&mut self, tree: &mut Tree, posse: (Option<u32>, Vec<u32>)) {
        self.close(tree);
        let player = posse.0;
        let professions = eden_client::session::flow::mock::MOCK_PLAYER_PROFESSIONS;
        self.set_posse(posse.0, posse.1, |a| {
            (Some(a) == player).then_some(professions)
        });
        // Invented for the picture (no HUD feed on a shot page): level 20,
        // 900 XP into it, and some faction (a non-zero earned Kurzick total
        // shows every row).
        let mut values = [0; STATS_COUNT];
        let xp = eden_client::player_stats::level_start(20).saturating_add(900);
        for (stat, v) in [
            (0, xp),
            (9, 20),
            (0xd, 3),
            (1, 1_250),
            (2, 4_000),
            (3, 600),
            (5, 80),
            (0xb, 2_340),
        ] {
            if let (Some(slot), Ok(v)) = (values.get_mut(stat), i32::try_from(v)) {
                *slot = v;
            }
        }
        self.hero_stats.values = values;
        // Invented maxima (`234`–`237`) and account data (`48`), so the bars
        // read `n / max` and the account page has its name and stat.
        self.hero_stats.faction_max = [10_000, 10_000, 10_000, 5_000];
        let account: Vec<u16> = "Qz Acct".encode_utf16().collect();
        self.set_account(Some(&account), Some([0, 0, 0, 0, 0, 42]));
        let open = SkillsOpen {
            pinning: true,
            binds: None,
        };
        if !tree.is_mobile() {
            self.toggle_hero(tree, open);
        }
    }

    /// The shot page: the window on the mock party's player (`posse`, the
    /// party feed's), its first two groups (in key order) open, and once the
    /// entries exist the second one carried over the first, so the carry
    /// draws. `binds` name the key.
    pub fn open_shot(
        &mut self,
        tree: &mut Tree,
        data: Option<SkillData>,
        posse: (Option<u32>, Vec<u32>),
        professions: impl Fn(u32) -> Option<(u8, u8)>,
        binds: Option<&KeyBinds>,
    ) {
        self.close(tree);
        self.data = data;
        self.sheets.clear();
        self.titles.clear();
        self.skills_closed = false;
        self.set_posse(posse.0, posse.1, professions);
        let open = SkillsOpen {
            pinning: true,
            binds,
        };
        let _ = self.key(tree, TOGGLE_ACTION, posse.0, open, || None);
        // The groups in key order: open the first two.
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        let table = self.data.clone().unwrap_or_default();
        let keys: Vec<GroupKey> = self
            .sheet_for(agent)
            .groups(&table)
            .into_iter()
            .map(|g| g.key)
            .take(2)
            .collect();
        let memory = self.groups_open.entry(agent).or_default();
        for key in keys {
            if !memory.is_open(key) {
                memory.toggle(key);
            }
        }
        self.shot_carry = true;
    }

    /// The `skills_templates` shot pages: the window and its templates Code
    /// dialog (menu value 0) over the shown sheet, or the Load dialog
    /// (value 1) with its first entry chosen.
    pub fn shot_templates(&mut self, tree: &mut Tree, load: bool) {
        self.shot_carry = false;
        self.open_templates(tree, u32::from(load), eden_ui::game::templates::TYPE_SKILL);
        if load {
            let table = self.data.clone().unwrap_or_default();
            let agent = self.shown.unwrap_or(MOCK_AGENT);
            let who = self.template_character(agent);
            let wires = &self.wires;
            let names = |a: u32| wires.get(&a).cloned();
            self.templates.shot_choose_first(tree, &table, who, &names);
        }
    }

    /// The `skills_templates_rename` shot page: the Manage dialog (value 2)
    /// with its first template chosen and the rename dialog over it.
    pub fn shot_template_rename(&mut self, tree: &mut Tree) {
        /// The typed name, invented.
        const TYPED: &str = "Synthetic Build";
        /// The storage menu's Manage value (`templates::Dialog::from_menu_value`).
        const MANAGE: u32 = 2;
        self.shot_carry = false;
        self.open_templates(tree, MANAGE, eden_ui::game::templates::TYPE_SKILL);
        let table = self.data.clone().unwrap_or_default();
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        let who = self.template_character(agent);
        let wires = &self.wires;
        let names = |a: u32| wires.get(&a).cloned();
        let typed: Vec<u16> = TYPED.encode_utf16().collect();
        self.templates
            .shot_rename(tree, &table, who, &names, &typed);
    }

    /// The `skills_menu` shot page: the window with its sort menu open.
    pub fn shot_menu(&mut self) {
        self.shot_carry = false;
        self.shot_menu = true;
    }

    /// The `skills_sort` shot page: the list grouped by warm-up (method 7,
    /// mixed-number names), every group closed so the headers show.
    pub fn shot_sort(&mut self) {
        self.shot_carry = false;
        self.sort_method = eden_client::skills_window::grouping::sort::WARMUP;
        let agent = self.shown.unwrap_or(MOCK_AGENT);
        let table = self.data.clone().unwrap_or_default();
        let (sort, describe) = (self.sort_method, self.describe);
        let keys: Vec<GroupKey> = self
            .sheet_for(agent)
            .groups_by(&table, sort, describe)
            .into_iter()
            .map(|g| g.key)
            .collect();
        let memory = self.groups_open.entry(agent).or_default();
        for key in keys {
            if memory.is_open(key) {
                memory.toggle(key);
            }
        }
        self.dirty = true;
    }

    /// The `skills_described` shot page: the grip pressed, the described
    /// bar shown.
    pub fn shot_described(&mut self) {
        self.shot_carry = false;
        self.skills_closed = true;
        self.dirty = true;
    }

    /// The shot's carry: once the page has entries, the second one is
    /// picked and released (its icon then follows the pointer, which rests
    /// on the first entry).
    pub(super) fn shot_carry(&mut self, tree: &mut Tree) {
        let Some(w) = self.window.as_ref() else {
            return;
        };
        let Some((_, skill)) = w.skill_frames().nth(1) else {
            return;
        };
        let first = w
            .skill_frames()
            .next()
            .and_then(|(id, _)| tree.abs_rect(id));
        self.shot_carry = false;
        self.carry = Some(Carry {
            skill,
            held: false,
            from: FROM_SKILL_LIST,
        });
        if let Some(r) = first {
            let k = tree.scale().px_per_unit;
            let _ = tree.input(eden_ui::game::GameInput::PointerMoved([
                (r.x + r.w * 0.6) * k,
                (r.y + r.h * 0.5) * k,
            ]));
        }
    }

    /// A shot page's end: the window and its template dialogs closed.
    pub fn close_shot(&mut self, tree: &mut Tree) {
        self.close(tree);
        self.templates.close(tree);
    }
}

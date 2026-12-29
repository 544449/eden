//! The in-game composite shot's windows (`crate::ingame_shot`): every window
//! the world's game content can open, open at once at its default place, from
//! the same invented views the single-window shot pages use
//! (`WorldUi::shot_page`, `hud::shot`). The world map and the Options window
//! are left out (the Options window is the second picture's,
//! [`WorldUi::open_ingame_options`]).
//!
//! **Invented**: the effect monitor's buffs (the exe's first skill ids on agent
//! [`ME`], timed), the skillbar, party, HUD and doll views of the shot pages,
//! and the demo inventory (`inventory_feed::demo`). No tooltip is hovered.
//!
//! Eden-original; no reference-project provenance.

use eden_client::agent_model::AgentKind;
use eden_client::skill::SkillData;
use eden_link::game::{BuffAgentId, BuffMessage};
use eden_ui::game::party::{self, PartyWindow};
use eden_ui::game::skillbar::demo::SkillbarDemo;
use eden_ui::game::{Resources, Tree};

use super::WorldUi;
use super::hud::shot::HudShot;

/// The HUD shot pages opened together: the target bar and its skill
/// monitor, the experience bar and clock, the mission panels, the quest
/// log, the weapon bar, the upkeep monitor, the Bundle button and two hero
/// command panels. The drop prompts and `hud_strings` are dialogs and a
/// string probe, not HUD.
const HUD_PAGES: [&str; 8] = [
    "hud_target",
    "hud_status",
    "hud_mission",
    "hud_quest_log",
    "hud_weapon_bar",
    "hud_upkeep",
    "hud_bundle",
    "hud_heroes",
];

/// The controlled agent the effect monitor shows.
const ME: u32 = 1;
/// The effect monitor's buffs: the exe's first skill ids, each timed.
const EFFECT_SKILLS: [u16; 3] = [1, 2, 3];
/// The timed buffs' duration, seconds.
const EFFECT_SECONDS: f32 = 30.0;
/// The Inventory doll's appearance word (the doll shot page's).
const DOLL_APPEARANCE: u32 = 0x10_0000;
/// The second picture's Options tab (Eden's shot knob; default General).
const OPTIONS_TAB_ENV: &str = "EDEN_UI_INGAME_OPTIONS_TAB";

/// The device-pixel centre of `r` (frame units).
fn device_centre(tree: &Tree, r: eden_ui::game::Rect) -> [f32; 2] {
    let d = tree.scale().to_device(r);
    [d.x + d.w * 0.5, d.y + d.h * 0.5]
}

/// The HUD windows the composite opened; kept for the shot's life.
#[derive(Debug, Default)]
pub struct IngameWindows {
    hud: Vec<HudShot>,
}

impl WorldUi {
    /// Opens every in-game window at once (module docs).
    pub fn open_ingame(&mut self, tree: &mut Tree, _res: &mut Resources) -> IngameWindows {
        let mut windows = IngameWindows::default();
        for page in HUD_PAGES {
            let mut shot = HudShot::default();
            shot.open(tree, self.forms.as_ref(), page);
            windows.hud.push(shot);
        }
        // The skillbar from the exe beside `EDEN_GAME_DAT` (the invented rows
        // without it), no slot hovered.
        let real = eden_base::game_exe::program().and_then(|exe| SkillData::from_exe(&exe).ok());
        self.skillbar = Some(match real {
            Some(data) => SkillbarDemo::open_real(tree, data, None),
            None => SkillbarDemo::open(tree),
        });
        let party = PartyWindow::open(tree, &party::demo_view());
        party.layout(tree);
        self.party = Some(party);
        // The effect monitor on the controlled agent.
        let rows = self.skill_host.table();
        self.effect_host.set_controlled(tree, Some(ME), rows);
        let buffs: Vec<BuffMessage> = (1..)
            .zip(EFFECT_SKILLS)
            .map(|(buff_id, skill)| BuffMessage::TargetAddTimed {
                agent: BuffAgentId(ME),
                skill,
                level: 0,
                buff_id,
                duration: EFFECT_SECONDS,
            })
            .collect();
        let rows = self.skill_host.table();
        self.effect_host.pump(tree, &buffs, rows);
        // The Inventory Bags window and the Inventory dialog with its doll,
        // over the demo inventory (`inventory_feed::demo`).
        self.inventory_host.fill_demo(tree, self.forms.as_ref());
        self.inventory_host.toggle(tree);
        if !self.inventory_host.equipment_open() {
            self.inventory_host
                .toggle_equipment(tree, self.forms.as_ref());
        }
        self.set_doll_subject(Some(
            AgentKind::Player {
                appearance: DOLL_APPEARANCE,
                worn: Vec::new(),
            }
            .into(),
        ));
        windows
    }

    /// The device point at the middle of the Start menu's button (the
    /// `EDEN_UI_INGAME_STARTMENU` shot presses it), once the button exists;
    /// the viewer's binds are taken first, so the rows name their keys.
    pub fn start_menu_button_point(&mut self, tree: &Tree) -> Option<[f32; 2]> {
        if self.binds.is_none() {
            self.set_binds(eden_world::agent_view::input::key_binds());
        }
        let r = self.start_menu.button_rect(tree)?;
        Some(device_centre(tree, r))
    }

    /// The device point over the open Start menu's `row`-th row from its top
    /// (the shot hovers it).
    pub fn start_menu_row_point(&self, tree: &Tree, row: u8) -> Option<[f32; 2]> {
        use eden_ui::game::start_menu::{MENU_BORDER, ROW_HEIGHT};
        let m = self.start_menu.menu_rect(tree)?;
        let y = m.y + MENU_BORDER[1] + ROW_HEIGHT * f32::from(row);
        let r = eden_ui::game::Rect::new(m.x + MENU_BORDER[0], y, m.w * 0.5, ROW_HEIGHT);
        Some(device_centre(tree, r))
    }

    /// The device point over the effect monitor's first icon (the
    /// `EDEN_UI_INGAME_EFFECT_TIP` shot hovers it, for its tip).
    #[allow(clippy::many_single_char_names, reason = "rect maths")]
    pub fn effect_tip_point(&self, tree: &Tree) -> Option<[f32; 2]> {
        let m = tree.abs_rect(self.effect_host.monitor_frame()?)?;
        let centre = [m.x + m.w * 0.5, m.y + m.h * 0.5];
        let bits = eden_client::effects::anchor(centre, tree.scale().screen);
        let [x, y, w, h] = *eden_client::effects::grid(m.w, m.h, 1, bits).first()?;
        let r = eden_ui::game::Rect::new(m.x + x, m.y + y, w, h);
        Some(device_centre(tree, r))
    }

    /// The effect monitor's icons at rest, for a picture.
    pub fn end_effect_pops(&self, tree: &mut Tree) {
        self.effect_host.end_pops(tree);
    }

    /// The Options window on its General tab (or [`OPTIONS_TAB_ENV`]'s), for
    /// the second picture: on the Interface tab (4) the composite's windows
    /// carry their customize-mode handles.
    pub fn open_ingame_options(&mut self, tree: &mut Tree) {
        if self.binds.is_none() {
            self.set_binds(eden_world::agent_view::input::key_binds());
        }
        let tab = std::env::var(OPTIONS_TAB_ENV)
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0);
        self.options.open(tree, self.forms.as_ref(), false, tab);
    }
}

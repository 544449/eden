//! Target, cast bar, status, mission, quests, weapons and upkeep pages.

use eden_client::agent_text::filter::Relation;
use eden_client::buffs::{AgentId, BuffEvent, BuffId, BuffStore};
use eden_client::casting::EntrySkin;
use eden_client::player_stats::{ClockReading, level_start, text as stat_text, xp_bar, xp_label};
use eden_client::quest_log::{GroupKey, QuestTag, text as qtext};
use eden_client::skillbar::SkillId;
use eden_client::skillbar::SkillRows as _;
use eden_client::target_bar::{self, TargetFacts, TargetKind, status};
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_ui::game::game_clock::ClockWindow;
use eden_ui::game::inventory::SlotItem;
use eden_ui::game::mission::{
    CLOCK_GAME, CLOCK_PARTY_WAIT, CLOCK_REDIRECT, ClockButton, ClockPress, ClockView, Panel,
    PanelWindow, Row, ScoreView,
};
use eden_ui::game::party::profession_tag;
use eden_ui::game::quest_log::{ListLine, QuestLogView, QuestLogWindow, SummaryLine};
use eden_ui::game::skill_monitor::{MonitorWindow, RowView};
use eden_ui::game::target::{TargetView, TargetWindow};
use eden_ui::game::upkeep::UpkeepUi;
use eden_ui::game::weapon_bar::{SlotView, WeaponBarWindow};
use eden_ui::game::xp_bar::{XpBar, XpView};
use eden_ui::game::{GameInput, Tree};

use super::super::super::{VIEWER_MAP, VIEWER_MISSION_FLAGS};
use super::{
    BOW, FOCUS, FOE_COMBO, FOE_TOKEN, HudShot, LEVEL, LONG_PARAGRAPH, ME, Opened, QUESTS, SHIELD,
    SKILLS, SWORD, TARGET, WAND, XP_INTO_LEVEL, hover, long_name, name, named,
};

/// The target bar's view of a character with `relation`, `token` and
/// `status`, at `fraction` health.
pub(super) fn target_view(
    relation: Relation,
    token: u32,
    status: Option<u32>,
    fraction: f32,
) -> TargetView {
    let facts = TargetFacts {
        kind: TargetKind::Character,
        relation: Some(relation),
        team_token: token,
        player: relation == Relation::Ally,
        status,
    };
    // The dagger combo dot on the foe only (Eden's live bar carries none yet).
    let combo = if relation == Relation::Enemy {
        FOE_COMBO
    } else {
        0
    };
    TargetView {
        agent: TARGET,
        backdrop: target_bar::backdrop(&facts, VIEWER_MAP, VIEWER_MISSION_FLAGS),
        fill: super::super::bar_fill(status, fraction),
        tag: profession_tag(1, 6, 20),
        // A player's longest name (the overflow census).
        name: long_name(),
        dots: Some(target_bar::dots(status.unwrap_or(0), combo)),
        dead: status.is_some_and(|s| s & status::DEAD != 0),
    }
}

/// The first set of [`HudShot::weapons`].
pub(crate) const fn active_weapons() -> SlotView {
    SlotView {
        enabled: true,
        items: [item(SWORD), item(SHIELD)],
        hotkey: None,
    }
}

/// An item image for a model.
#[allow(
    clippy::unnecessary_wraps,
    reason = "fed to `map` beside optional slots"
)]
pub(super) const fn item((file_id, material): (u32, u8)) -> Option<SlotItem> {
    Some(SlotItem {
        file_id,
        quantity: 1,
        flags: 0,
        color: 0,
        material,
        highlight: None,
        rarity_border: false,
    })
}

/// The shot's score values: a score box's value is a number on the wire (a
/// sentence in the large style ran far past its 150-wide box).
const SHOT_SCORE_LARGE: u32 = 12;

/// See [`SHOT_SCORE_LARGE`].
const SHOT_SCORE: u32 = 3;

/// An invented score value `n` as its text.
fn shot_score(n: u32) -> StringKey {
    StringKey::Eden {
        text: eden_client::eden_text::EdenText::ObsNumber,
        num: Some(n),
    }
}

impl HudShot {
    /// The page's skill monitor row under the pointer
    /// (`MonitorWindow::hovered`).
    pub(crate) fn monitor_tip(&self, tree: &mut Tree) -> Option<(SkillId, eden_ui::game::Rect)> {
        self.opened.iter().find_map(|w| match w {
            Opened::Monitor(m) => m.hovered(tree),
            _ => None,
        })
    }

    /// A hexed, conditioned, enchanted foe at 62 %, a combo dot, and one
    /// monitor row casting.
    pub(super) fn target(&mut self, tree: &mut Tree) {
        let word = status::HEXED | status::CONDITIONED | status::ENCHANTED | status::WEAPON_SPELL;
        let view = target_view(Relation::Enemy, FOE_TOKEN, Some(word), 0.62);
        self.opened
            .push(Opened::Target(TargetWindow::open(tree, &view)));
        let Some(data) = self.skills() else {
            return;
        };
        // A warmup row casting, then an instant row (drawn half a row right
        // and up).
        let view_of = |skill: SkillId, fraction, skin, boost_row| {
            let row = data.row(skill);
            RowView {
                skill,
                icon: data.icon_file(skill, false, false),
                border_cell: eden_client::skillbar::view::border_cell(row.as_ref()),
                name: row.map_or(0, |r| r.name),
                fraction,
                skin,
                alpha: 1.0,
                boost_row,
                // The executed row at its flash's peak.
                flash: if boost_row {
                    eden_client::casting::FLASH_PEAK
                } else {
                    0.0
                },
            }
        };
        let rows = [
            view_of(SkillId(SKILLS[0]), 0.4, EntrySkin::Casting, false),
            view_of(SkillId(SKILLS[1]), 1.0, EntrySkin::Executed, true),
        ];
        let monitor = MonitorWindow::open(tree);
        monitor.sync(tree, &rows);
        self.opened.push(Opened::Monitor(monitor));
    }

    /// The cast bar with one row 40 % cast (**invented**
    /// skill and moment), at its default place.
    pub(super) fn cast_bar(&mut self, tree: &mut Tree) {
        let Some(data) = self.skills() else {
            return;
        };
        let skill = SkillId(SKILLS[0]);
        let row = data.row(skill);
        let rows = [RowView {
            skill,
            icon: data.icon_file(skill, false, false),
            border_cell: eden_client::skillbar::view::border_cell(row.as_ref()),
            name: row.map_or(0, |r| r.name),
            fraction: 0.4,
            skin: EntrySkin::Casting,
            alpha: 1.0,
            boost_row: false,
            flash: 0.0,
        }];
        let w = eden_ui::game::skill_warmup::WarmupWindow::open(tree);
        w.sync(tree, &rows);
        self.opened.push(Opened::CastBar(w));
    }

    /// The experience bar with the level-up button, and the clock in
    /// 12-hour mode.
    #[allow(
        clippy::items_after_statements,
        reason = "each widget's imports sit with it"
    )]
    pub(super) fn status(&mut self, tree: &mut Tree) {
        let xp = level_start(LEVEL).saturating_add(XP_INTO_LEVEL);
        let view = XpView {
            bar: xp_bar(xp),
            level: LEVEL,
            label: xp_label(xp, LEVEL, true),
            level_up: true,
            agent: Some(ME),
        };
        let xp = XpBar::open(tree, &view);
        // Hovered: its experience tooltip.
        if let Some(r) = tree.abs_rect(xp.bar) {
            hover(tree, r);
        }
        self.opened.push(Opened::Xp(xp));
        let clock = ClockWindow::open(tree);
        let reading = ClockReading {
            hour: "3".to_owned(),
            minute: "42".to_owned(),
            am_pm: stat_text::AM_PM.get(1).copied(),
        };
        clock.set(tree, Some(&reading));
        self.opened.push(Opened::Clock(clock));
        // The HUD stat bars: health 288/480 with three regen pips, energy
        // 10/25 with four (`hud::stats`; the mock flow's numbers).
        use eden_client::agent_stats::AgentHealth;
        use eden_ui::game::stat_globe::{Stat, StatView, StatWindow};
        let health = AgentHealth {
            cur: 0.6,
            rate: 0.0125,
            max: 480,
            ..AgentHealth::default()
        };
        let energy = AgentHealth {
            cur: 0.4,
            rate: 0.0533,
            max: 25,
            ..AgentHealth::default()
        };
        for (stat, view) in [
            (Stat::Health, StatView::health(Some(&health))),
            (Stat::Energy, StatView::energy(true, Some(&energy), false)),
        ] {
            let w = StatWindow::open(tree, stat);
            w.sync(tree, Some(ME), view);
            self.opened.push(Opened::Stat(w));
        }
    }

    /// The pieces of the mobile interface's HUD the other hosts do not own.
    pub(crate) fn mobile(&mut self, tree: &mut Tree, forms: Option<&UiForms>, outpost: bool) {
        self.close(tree);
        self.status(tree);
        self.opened
            .push(Opened::Compass(eden_ui::game::compass::Compass::open(tree)));
        self.weapons(tree);
        self.target(tree);
        if outpost {
            let label = eden_ui::game::party::text::ENTER_MISSION;
            let f = eden_ui::game::party::mission_frame::MissionFrame::open(tree, forms, label);
            self.opened.push(Opened::MissionFrame(f));
        } else {
            self.upkeep(tree);
            self.mission(tree);
        }
        let tracker = eden_ui::game::quest_log::TaskTracker::open(tree);
        let task = eden_ui::game::quest_log::Task {
            text: named(qtext::TASK_QUEST, &[2, 3]),
            status: None,
            pictures: [eden_client::quest_log::TASK_PICTURE; 2],
        };
        tracker.update(tree, Some(task));
        self.opened.push(Opened::Tracker(tracker));
        let _ = tree.input(GameInput::PointerLeft);
    }

    /// [`Self::status`] and the compass, the bars and the compass under
    /// saved rows other than their defaults (frame units): each takes its
    /// row's size at every interface size.
    pub(super) fn status_rows(&mut self, tree: &mut Tree) {
        use eden_ui::game::Rect;
        use eden_ui::game::layout::{self, hud};
        self.status(tree);
        self.opened
            .push(Opened::Compass(eden_ui::game::compass::Compass::open(tree)));
        let before = tree.placements().clone();
        let screen = tree.scale().screen;
        let mut file = before.clone();
        let rows = [
            (
                hud::COMPASS,
                Rect::new(screen[0] - 210.0, 0.0, 200.0, 220.0),
            ),
            (
                hud::STAT_HEALTH,
                Rect::new(screen[0] * 0.5 - 270.0, screen[1] - 60.0, 260.0, 20.0),
            ),
            (
                hud::STAT_ENERGY,
                Rect::new(screen[0] * 0.5 + 10.0, screen[1] - 60.0, 260.0, 20.0),
            ),
        ];
        for (key, rect) in rows {
            file.rows
                .insert(key, layout::to_placement(rect, screen, true));
        }
        tree.apply_placements(&file);
        self.opened.push(Opened::Rows(Box::new(before)));
    }

    /// The three mission panels: two blurb lines, a status clock and a
    /// score, two progress bars.
    pub(super) fn mission(&mut self, tree: &mut Tree) {
        const WHITE: u32 = 0xffff_ffff;
        let text = |id| Row::Text {
            key: StringKey::Id(id),
            colour: WHITE,
        };
        let panels = [
            // A heading entry and a bulleted one (the entry frame).
            (
                Panel::Blurb,
                vec![
                    Row::Blurb {
                        key: StringKey::Id(qtext::MISSION_GOALS),
                        heading: true,
                    },
                    Row::Blurb {
                        key: StringKey::Id(qtext::CONFIRM),
                        heading: false,
                    },
                ],
            ),
            (
                Panel::Status,
                vec![
                    // The game clock over the score manager.
                    Row::Clock(ClockView {
                        child: CLOCK_GAME,
                        label: Some(StringKey::Id(qtext::MISSION_GOALS)),
                        digits: Some("4:59".to_owned()),
                        framed: true,
                        buttons: Vec::new(),
                    }),
                    // Two score boxes (positions 1 and 2 of the three-way
                    // row): icon 2, label, large value, a clock, the
                    // highlight overlay; and a plain one.
                    Row::Score(ScoreView {
                        pos: 1,
                        icon: 2,
                        icon_colour: 1,
                        label: Some((StringKey::Id(qtext::PRIMARY_HEADING), WHITE)),
                        value: Some((shot_score(SHOT_SCORE_LARGE), 0xffff_d24f)),
                        large: true,
                        highlight: true,
                        clock: Some("01:23".to_owned()),
                    }),
                    Row::Score(ScoreView {
                        pos: 2,
                        icon: 5,
                        icon_colour: 2,
                        label: Some((StringKey::Id(qtext::PRIMARY_HEADING), WHITE)),
                        value: Some((shot_score(SHOT_SCORE), WHITE)),
                        large: false,
                        highlight: false,
                        clock: None,
                    }),
                ],
            ),
            (
                Panel::Progress,
                vec![
                    text(qtext::PRIMARY_HEADING),
                    Row::Bar {
                        fraction: 0.6,
                        colour: 0xff40_c040,
                    },
                    Row::Bar {
                        fraction: 0.3,
                        colour: 0xffc0_4040,
                    },
                ],
            ),
        ];
        for (which, rows) in panels {
            let mut w = PanelWindow::open(tree, which);
            w.sync(tree, rows, 1.0);
            self.opened.push(Opened::Panel(w));
        }
    }

    /// The party's countdown to a mission with its Cancel button, or a
    /// `tournament`'s waiting clock with every button it can have.
    pub(super) fn countdown(&mut self, tree: &mut Tree, tournament: bool) {
        /// "Starting mission in:".
        const STARTING_IN: u32 = 0x4cf;
        let (child, label, digits, presses) = if tournament {
            (
                CLOCK_PARTY_WAIT,
                eden_client::auto_tourn::text::TITLE,
                "12:34",
                &[
                    ClockPress::Information,
                    ClockPress::Enter,
                    ClockPress::Cancel,
                ][..],
            )
        } else {
            (
                CLOCK_REDIRECT,
                STARTING_IN,
                "00:05",
                &[ClockPress::Cancel][..],
            )
        };
        let clock = ClockView {
            child,
            label: Some(StringKey::Id(label)),
            digits: Some(digits.to_owned()),
            framed: true,
            buttons: presses
                .iter()
                .map(|&press| ClockButton {
                    press,
                    enabled: true,
                })
                .collect(),
        };
        let mut w = PanelWindow::open(tree, Panel::Status);
        w.sync(tree, vec![Row::Clock(clock)], 1.0);
        self.opened.push(Opened::Panel(w));
    }

    /// The quest log: a primary group of two quests, the mission row, the
    /// first quest chosen; `confirm`: its abandon confirm open.
    pub(super) fn quests(&mut self, tree: &mut Tree, confirm: bool) {
        let [first, second] = QUESTS;
        let view = QuestLogView {
            lines: vec![
                ListLine::Heading {
                    key: StringKey::Id(qtext::MISSION_GOALS),
                    group: GroupKey::Mission,
                    collapsed: false,
                },
                ListLine::Row {
                    tag: QuestTag::Mission,
                    name: StringKey::Id(eden_ui::game::quest_log::MISSION_ROW),
                    guide: false,
                },
                ListLine::Heading {
                    key: StringKey::Id(qtext::PRIMARY_HEADING),
                    group: GroupKey::Primary,
                    collapsed: false,
                },
                ListLine::Row {
                    tag: QuestTag::Quest(first),
                    name: name(2),
                    guide: false,
                },
                ListLine::Row {
                    tag: QuestTag::Quest(second),
                    name: name(3),
                    guide: false,
                },
                // A collapsed location group: its heading only.
                ListLine::Heading {
                    key: name(4),
                    group: GroupKey::Location(Vec::new()),
                    collapsed: true,
                },
            ],
            chosen: Some(QuestTag::Quest(first)),
            // The challenge summary frame's order: (no status), a blank line,
            // the cream "given by" stand-in, a blank line, the description
            // stand-in: a short line, then two paragraphs (a real
            // description runs longer than the pane; the overflow census).
            summary: vec![
                SummaryLine {
                    key: name(2),
                    done: false,
                    steps: false,
                    cream: true,
                    gap_before: true,
                    goal: None,
                },
                SummaryLine {
                    key: StringKey::Id(qtext::CONFIRM),
                    done: false,
                    steps: false,
                    cream: false,
                    gap_before: true,
                    goal: None,
                },
                SummaryLine {
                    key: StringKey::Id(LONG_PARAGRAPH),
                    done: false,
                    steps: false,
                    cream: false,
                    gap_before: true,
                    goal: None,
                },
                SummaryLine {
                    key: StringKey::Id(LONG_PARAGRAPH),
                    done: false,
                    steps: false,
                    cream: false,
                    gap_before: true,
                    goal: None,
                },
            ],
            abandon: (true, true),
        };
        let mut w = QuestLogWindow::open(tree, &view);
        if confirm {
            w.open_confirm(tree);
        }
        self.opened.push(Opened::Quests(w));
    }

    /// The task tracker twice: a map's name and a long paragraph beside its
    /// picture, at its place; a short one with the quest's stand-in on the
    /// right half of the screen.
    pub(super) fn trackers(&mut self, tree: &mut Tree) {
        use eden_client::quest_log::TASK_PICTURE;
        use eden_ui::game::quest_log::{TRACKER_SIZE, Task, TaskTracker};
        const MAP: u16 = 10;
        let missions = eden_base::game_tables::exe_tables().0;
        let map = missions.name_id(MAP).unwrap_or(0);
        let [w, h] = TRACKER_SIZE;
        let right = eden_ui::game::Rect::new(tree.scale().screen[0] - w - 20.0, 150.0, w, h);
        for (body, picture, place) in [
            (qtext::CONFIRM, missions.thumbnail(MAP).unwrap_or(0), None),
            (0x18, TASK_PICTURE, Some(right)),
        ] {
            let tracker = TaskTracker::open(tree);
            if let Some(place) = place {
                tree.set_rect(tracker.window, place);
            }
            let text = StringKey::nested(qtext::TASK_QUEST, &[map, body]);
            let task = text.map(|text| Task {
                text,
                status: None,
                pictures: [picture; 2],
            });
            tracker.update(tree, task);
            self.opened.push(Opened::Tracker(tracker));
        }
    }

    /// Three sets (sword + shield active, bow, wand + focus), slot 4 off.
    pub(super) fn weapons(&mut self, tree: &mut Tree) {
        let slots = [
            // The client's default binds: F1..F3 (key code `0x20..0x22`).
            SlotView {
                enabled: true,
                items: [item(SWORD), item(SHIELD)],
                hotkey: Some(0x20),
            },
            SlotView {
                enabled: true,
                items: [item(BOW), None],
                hotkey: Some(0x21),
            },
            SlotView {
                enabled: true,
                items: [item(WAND), item(FOCUS)],
                hotkey: Some(0x22),
            },
            SlotView::default(),
        ];
        let w = WeaponBarWindow::open(tree);
        w.sync(tree, slots, 0);
        self.opened.push(Opened::Weapons(w));
    }

    /// The upkeep monitor at its bottom-centre place, three upkeeps on the
    /// controlled agent's allies.
    pub(super) fn upkeep(&mut self, tree: &mut Tree) {
        let skills = self.skills().unwrap_or_default();
        let root = tree.root();
        let rect = eden_feeds::effect_feed::upkeep_rect(tree.rect(root).unwrap_or_default());
        let ui = UpkeepUi::open(tree, root, rect, skills);
        if tree.is_mobile() {
            tree.set_hud_key(ui.frame, eden_ui::game::layout::hud::SKILL_UPKEEP);
            ui.relayout(tree);
        }
        let mut store = BuffStore::new();
        for (buff, (skill, target)) in (1..).zip(SKILLS.into_iter().zip([ME, TARGET, TARGET])) {
            let _ = store.apply(BuffEvent::SourceAdd {
                target: AgentId(target),
                agent: AgentId(ME),
                skill: SkillId(skill),
                value: 0,
                buff_id: BuffId(buff),
            });
        }
        ui.set_agent(tree, Some(AgentId(ME)), &store);
        // The tip of the upkeep on the target: hovered.
        ui.name_targets(tree, |agent| (agent.0 == TARGET).then(|| name(1)));
        if let Some(r) = ui.icon_rect(tree, 1) {
            hover(tree, r);
        }
        self.opened.push(Opened::Upkeep(ui));
    }
}

//! The toolbox windows' pages.

use eden_client::skillbar::SkillId;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::Language;
use eden_ui::game::Tree;

use super::{HudShot, ListPage, Opened};

/// Invented leaderboard rows (no real guild names): the
/// longest rank / faction texts and a 32-unit name with its tag, and an
/// outpost by name id.
pub(super) fn faction_rows() -> Vec<eden_ui::game::faction_leaderboard_window::LeaderboardRow> {
    let row = |rank: u32, luxon: bool, faction: u32, name: &str| {
        eden_ui::game::faction_leaderboard_window::LeaderboardRow {
            rank: rank.to_string(),
            allegiance: eden_client::qol::faction_leaderboard::Entry {
                allegiance: u32::from(luxon),
                ..Default::default()
            }
            .allegiance_name(),
            faction: faction.to_string(),
            outpost: eden_base::game_tables::exe_tables()
                .0
                .name_id(213)
                .ok_or_else(|| "Map 213".to_owned()),
            guild: format!("{name} [ABCD]"),
        }
    };
    vec![
        row(1, true, 1_234_567, "The Invented Long Guild Name Here"),
        row(2, false, 987_654, "Second Example"),
        row(15, true, 12_000, "Third"),
    ]
}

impl HudShot {
    /// The target bar with GWToolbox's Health and Distance widgets
    /// shown (English headers; the target bar's 62 % of an invented 480 and
    /// an invented 1012 units, Earshot).
    pub(super) fn qol(&mut self, tree: &mut Tree) {
        use eden_client::eden_text::{EdenText, resolve};
        use eden_client::qol::widgets;
        use eden_ui::game::line_widget::{DISTANCE_RECT, HEALTH_RECT, LineWidget};
        const FRACTION: f32 = 0.62;
        const MAX: u32 = 480;
        const UNITS: f32 = 1012.0;
        self.target(tree);
        let english = Language(0);
        let mut health = LineWidget::new(HEALTH_RECT, "QolHealth");
        health.set(
            tree,
            &[
                resolve(EdenText::QolHealthHeader, None, english),
                widgets::health_percent(FRACTION),
                widgets::health_points(FRACTION, MAX),
            ],
        );
        let mut distance = LineWidget::new(DISTANCE_RECT, "QolDistance");
        distance.set(
            tree,
            &[
                resolve(EdenText::QolDistanceHeader, None, english),
                widgets::distance_percent(UNITS),
                widgets::distance_units(UNITS),
            ],
        );
        self.opened.push(Opened::Qol(health));
        self.opened.push(Opened::Qol(distance));
        // The Clock widget at an invented 13:05:09, 12 h with seconds, and
        // the Notepad with an invented note.
        let clock_prefs = eden_client::qol::clock::ClockPrefs {
            shown: true,
            h24: false,
            seconds: true,
        };
        let am_pm = [
            resolve(EdenText::QolClockAm, None, english),
            resolve(EdenText::QolClockPm, None, english),
        ];
        // At GWToolbox's first place and size.
        let clock = eden_ui::game::clock_widget::ClockWidget::open(
            tree,
            eden_ui::game::clock_widget::DEFAULT_PLACE,
        );
        clock.set(
            tree,
            &eden_client::qol::clock::clock_text(
                (13, 5, 9),
                clock_prefs,
                [am_pm[0].as_str(), am_pm[1].as_str()],
            ),
            eden_ui::game::clock_widget::DEFAULT_TEXT_PX,
        );
        self.opened.push(Opened::QolClock(clock));
        // The Server Info widget, a TEST-NET-1 address over
        // an invented instance's district entry (Europe, district 4).
        let here = eden_client::qol::party_search::Here {
            region: 2,
            language: 3,
            district: 4,
            max_party_size: 8,
        };
        let mut server = LineWidget::new(
            eden_ui::game::line_widget::SERVER_INFO_RECT,
            "QolServerInfo",
        );
        server.set_texts_then_keys(
            tree,
            &[eden_client::qol::server_info::ServerHost([192, 0, 2, 10]).line()],
            &eden_client::qol::server_info::region_key(&here)
                .into_iter()
                .collect::<Vec<_>>(),
        );
        self.opened.push(Opened::Qol(server));
        // Three invented tabs, the second shown with its rename box, the
        // third not saved yet.
        let mut notes = eden_client::qol::notepad::Notes::default();
        notes.add("", None);
        notes.add("Shopping", None);
        notes.add("Runs", None);
        if let Some(tab) = notes.tabs.get_mut(1) {
            tab.text = "Buy 5 lockpicks before the dungeon."
                .encode_utf16()
                .collect();
        }
        let title = resolve(EdenText::QolNotepadTitle, None, english);
        let mut pad = eden_ui::game::notepad::NotepadWindow::open(tree, &title, notes, 1);
        pad.set_unsaved(&[2]);
        pad.rename_active(tree);
        self.opened.push(Opened::Notepad(pad));
    }

    /// The demo skill bar with the effect monitor on at GWToolbox's defaults
    /// (**invented** effects: slot 0 8 s of 10, slot 3 4 s of 16, slot 5 0.8 s
    /// of 5; each bar painted by its time left, `effect_progress_bar_color`).
    pub(super) fn skillbar_effects(&mut self, tree: &mut Tree) {
        use eden_ui::game::skillbar_effects::{
            EffectBox, EffectMonitorPrefs, EffectMonitorView, SkillbarEffects, SlotEffects,
        };
        let demo = eden_ui::game::skillbar::demo::SkillbarDemo::open(tree);
        let prefs = eden_client::options::OptionsPrefs::default();
        let mut monitor = EffectMonitorPrefs::from_prefs(&prefs);
        monitor.shown = true;
        monitor.bar_by_uptime = true;
        let effect = |left: u32, of: u32| {
            #[allow(clippy::cast_precision_loss, reason = "invented ms")]
            let progress = left as f32 / of as f32;
            vec![EffectBox {
                progress,
                remaining_ms: left,
            }]
        };
        let slots: [SlotEffects; 8] = std::array::from_fn(|i| SlotEffects {
            slot: demo
                .ui
                .slots
                .get(i)
                .and_then(|&n| tree.abs_rect(n))
                .unwrap_or_default(),
            effects: match i {
                0 => effect(8000, 10_000),
                3 => effect(4000, 16_000),
                5 => effect(800, 5000),
                _ => Vec::new(),
            },
        });
        let m = SkillbarEffects::open(tree);
        m.set(
            tree,
            EffectMonitorView {
                slots,
                prefs: monitor,
                timers: prefs.timers(),
            },
        );
        self.opened.push(Opened::SkillbarDemo(Box::new(demo)));
        self.opened.push(Opened::SkillbarEffects(m));
    }

    /// The Skill Monitor widget right of the demo party window
    /// (`super::super::skill_history::shot_view`, invented uses).
    pub(super) fn skill_monitor(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        let mut view = eden_ui::game::party::demo_view();
        let mut next = 1;
        for p in &mut view.players {
            for bar in std::iter::once(&mut p.bar).chain(p.heroes.iter_mut()) {
                bar.agent = Some(next);
                next = next.wrapping_add(1);
            }
        }
        let party = eden_ui::game::party::PartyWindow::open_placed(tree, &view, forms);
        party.layout(tree);
        let bars = party.bar_rects(tree);
        self.opened.push(Opened::Party(Box::new(party)));
        let table = self.skills();
        let screen = tree.scale().screen[0];
        if let Some(v) = super::super::skill_history::shot_view(&bars, screen, table.as_ref()) {
            let w = eden_ui::game::skill_history::SkillHistoryWidget::open(tree);
            w.set(tree, v);
            self.opened.push(Opened::SkillHistory(w));
        }
    }

    /// List window `page` opened as its host
    /// opens it (its key, no saved row: the default size) over **invented**
    /// rows shaped as its host's, one name and one value too long for their
    /// columns (cut, the window not grown).
    pub(super) fn list_long(&mut self, tree: &mut Tree, page: ListPage) {
        use eden_client::eden_text::{EdenText, resolve};
        use eden_ui::game::list_window::{ListRow, ListWindow, Piece};
        use eden_ui::game::party::bar::BarFill;
        use eden_ui::game::toolbox::key;
        const LONG: &str = "An Invented Very Long Name That Runs Past Its Column";
        let line = |text: &str, columns: [&str; 2]| ListRow {
            agent: None,
            selected: false,
            bar: None,
            health: None,
            text: vec![Piece::Plain(text.to_owned())],
            colour: [0xff; 4],
            pips: 0,
            columns: columns.map(str::to_owned),
        };
        let member = |agent, text: &str, columns| ListRow {
            agent: Some(agent),
            health: Some(BarFill::Stat {
                fraction: 0.6,
                status: 0,
                combo: 0,
            }),
            ..line(text, columns)
        };
        let observer = || {
            vec![
                member(11, LONG, ["", ""]),
                line("Opponents:", ["Dmg+", "Dmg-"]),
                line(LONG, ["123456789", "987654321"]),
                line("Skills used:", ["", ""]),
                line("Healing Breeze", ["2", "0"]),
            ]
        };
        let (title, name, key, rows) = match page {
            ListPage::ObserverPlayer => (
                EdenText::OptionsObserverPlayerWindow,
                "QolObserverPlayer",
                key::OBSERVER_PLAYER,
                observer(),
            ),
            ListPage::ObserverTarget => (
                EdenText::OptionsObserverTargetWindow,
                "QolObserverTarget",
                key::OBSERVER_TARGET,
                observer(),
            ),
            ListPage::TargetInfo => (
                EdenText::OptionsTargetInfoWindow,
                "QolTargetInfo",
                key::TARGET_INFO,
                vec![
                    line(LONG, ["", ""]),
                    line("Agent ID: 123", ["", ""]),
                    line("Model ID: 4567", ["", ""]),
                    line("Level: 20", ["", ""]),
                    line("Allegiance: Enemy", ["", ""]),
                    line("", ["", ""]),
                    line("No target info", ["", ""]),
                ],
            ),
            ListPage::Duping => (
                EdenText::OptionsDupingWindow,
                "QolDuping",
                key::DUPING,
                vec![
                    line(LONG, ["", ""]),
                    line("Souls", ["", ""]),
                    member(21, ">>", ["12", "0:34"]),
                    member(22, "", ["123456789", "12:34:56"]),
                ],
            ),
        };
        let title = resolve(title, None, eden_client::ui_strings::Language::ENGLISH);
        let mut w = ListWindow::open(tree, &title, name, key);
        w.set(tree, rows);
        self.opened.push(Opened::QolList(w));
    }

    /// The Target Info window with an **invented** foe's wiki rows and its
    /// "View More on Guild Wars Wiki" button.
    pub(super) fn target_info_wiki(&mut self, tree: &mut Tree) {
        use eden_client::eden_text::{EdenText, resolve};
        let title = resolve(
            EdenText::OptionsTargetInfoWindow,
            None,
            eden_client::ui_strings::Language::ENGLISH,
        );
        let local = super::super::target_info::Local {
            agent: 123,
            level: 20,
            ..Default::default()
        };
        let w = super::super::target_info::shot_window(tree, &title, &local);
        self.opened.push(Opened::QolList(w));
    }

    /// The Enemy Window (**invented** rows: names, levels, casts,
    /// regeneration and marks; the plain names stand in for coded ones) and
    /// the Bonds widget beside the demo party window (**invented**: the
    /// player's Protective Bond and Life Bond columns, Life Bond on the
    /// second bar and Protective Bond on the third).
    #[allow(clippy::too_many_lines, reason = "one invented page, window by window")]
    pub(super) fn qol_lists(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        use eden_client::eden_text::{EdenText, resolve};
        use eden_client::qol::{bonds, enemies};
        use eden_client::ui_strings::Language;
        use eden_ui::game::bonds::BondsGrid;
        use eden_ui::game::list_window::{ListRow, ListWindow, Piece};
        const LIFE_BOND: u32 = 241;
        const PROTECTIVE_BOND: u32 = 263;
        let english = Language(0);
        let lvl = |n| format!("{} ", resolve(EdenText::QolEnemyLevel, Some(n), english));
        let row =
            |agent, hp: f32, _casting: bool, text: Vec<Piece>, status, pips, since: &str| ListRow {
                agent: Some(agent),
                selected: agent == 2,
                bar: None,
                health: Some(eden_ui::game::party::bar::BarFill::Stat {
                    fraction: hp,
                    status,
                    combo: 0,
                }),
                text,
                colour: enemies::NAME_COLOUR,
                pips,
                columns: [String::new(), since.to_owned()],
            };
        let plain = |s: &str| Piece::Plain(s.to_owned());
        let rows = vec![
            row(
                1,
                0.35,
                true,
                vec![
                    plain(&lvl(24)),
                    plain("Mursaat Elementalist"),
                    plain(" - Meteor Shower"),
                ],
                enemies::status::ENCHANTED,
                0,
                "0:01",
            ),
            row(
                2,
                0.8,
                false,
                vec![plain(&lvl(20)), plain("Stone Summit Heretic")],
                enemies::status::HEXED | enemies::status::CONDITIONED,
                2,
                "0:12",
            ),
            row(
                3,
                1.0,
                false,
                vec![plain(&lvl(20)), plain("Frost Wurm")],
                0,
                0,
                "-",
            ),
        ];
        // The Bonds widget beside the demo party window's bars.
        let mut view = eden_ui::game::party::demo_view();
        let mut next = 1;
        for p in &mut view.players {
            for bar in std::iter::once(&mut p.bar).chain(p.heroes.iter_mut()) {
                bar.agent = Some(next);
                next = next.wrapping_add(1);
            }
        }
        let party = eden_ui::game::party::PartyWindow::open_placed(tree, &view, forms);
        party.layout(tree);
        let bars = party.bar_rects(tree);
        self.opened.push(Opened::Party(Box::new(party)));
        // The Enemy Window after the party window,
        // as in the game (it opens clear of it).
        let title = resolve(EdenText::OptionsEnemyWindow, None, english);
        let mut w = ListWindow::open_enemies(tree, &title, "QolEnemies");
        w.set(tree, rows);
        self.opened.push(Opened::QolList(w));
        let prefs = bonds::BondPrefs {
            shown: true,
            ..bonds::BondPrefs::default()
        };
        let buff = |buff_id, skill, target| bonds::Buff {
            buff_id,
            skill,
            target,
        };
        let buffs = [buff(1, LIFE_BOND, 2), buff(2, PROTECTIVE_BOND, 3)];
        let table = self.skills();
        let icon = |skill: u32| {
            let id = SkillId(skill);
            (
                table
                    .as_ref()
                    .and_then(|t| t.icon_file_id(id, false, false)),
                0,
            )
        };
        let (grid_view, _) = super::super::qol::bonds_view(
            prefs,
            &bars,
            &[PROTECTIVE_BOND, LIFE_BOND],
            &buffs,
            icon,
        );
        let grid = BondsGrid::open(tree);
        grid.set(tree, grid_view, true);
        self.opened.push(Opened::Bonds(grid));
        // The Exploitable Corpses widget (an invented count, 3).
        let mut corpses = eden_ui::game::line_widget::LineWidget::new(
            eden_ui::game::line_widget::CORPSES_RECT,
            "QolCorpses",
        );
        corpses.set(tree, &[resolve(EdenText::QolCorpseMany, Some(3), english)]);
        self.opened.push(Opened::Qol(corpses));
    }
}

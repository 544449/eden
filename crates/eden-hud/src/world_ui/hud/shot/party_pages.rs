//! The party's pages: allies, minions, effects, observed parties.

use eden_client::target_bar::status;
use eden_client::ui_forms::UiForms;
use eden_ui::game::Tree;

use super::{HudShot, Opened, long_name, name};

impl HudShot {
    /// The observer's parties HUD (**invented**): two parties of three and
    /// two, profession names standing in for the members' and the headers'
    /// names, one bar poisoned at 40 %, one dead.
    pub(super) fn observed_parties(&mut self, tree: &mut Tree) {
        use eden_ui::game::observed_parties::{ObservedPartiesHud, PanelView};
        use eden_ui::game::party::bar::status::{DEAD, POISONED};
        use eden_ui::game::party::{BarFill, BarView};
        let bar = |profession: u8, fraction: f32, status: u32| BarView {
            fill: BarFill::Stat {
                fraction,
                status,
                combo: 0,
            },
            tag: None,
            name: name(profession),
            agent: Some(u32::from(profession)),
            absent: false,
        };
        let parties = [
            PanelView {
                party: 1,
                // A long guild / party name (the overflow census).
                header: Some(long_name()),
                // Blue (1) and red (2) teams.
                colour: 1,
                // A GvG team's eight players, its
                // Guild Lord and a bodyguard (ten rows);
                // the last two under the "Allies" header.
                bars: (1..=8u8)
                    .map(|p| match p {
                        3 => bar(3, 0.4, POISONED),
                        _ => bar(p, 1.0 - f32::from(p) * 0.05, 0),
                    })
                    .collect(),
                sections: [Vec::new(), vec![bar(9, 0.55, 0), bar(10, 0.5, 0)]],
            },
            PanelView {
                party: 2,
                header: Some(name(6)),
                colour: 2,
                bars: vec![bar(6, 0.0, DEAD), bar(5, 0.6, 0)],
                // Collapsed below.
                sections: [vec![bar(2, 0.7, 0)], vec![bar(9, 0.5, 0)]],
            },
        ];
        let mut hud = ObservedPartiesHud::open(tree);
        hud.sync(tree, &parties);
        // The second team's lists as a press on their headers leaves them.
        let second = tree.children(hud.frame).get(1).copied();
        for id in second.map_or_else(Vec::new, |p| tree.children(p).to_vec()) {
            hud.on_notify(tree, eden_ui::game::Notify::Activated(id));
        }
        self.opened.push(Opened::Observed(hud));
        // The auto-viewpoint box beside it, ticked, its countdown running.
        let auto = eden_ui::game::observe_auto::ObserveAuto::open(tree, true, true);
        auto.set_countdown(tree, Some(10));
        self.opened.push(Opened::ObserveAuto(auto));
    }

    /// The party window in an explorable area with a pet and two allies under
    /// their headers (`party::demo_allies_view`). The party window on the
    /// mobile interface in an explorable area: its roster's minion frame under
    /// the pets and allies (the minion list's **invented** rows).
    pub(super) fn party_window_minions(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        tree.set_mobile_places(&[]);
        let view = eden_ui::game::party::PartyView {
            explorable: true,
            signals: false,
            minions: eden_ui::game::party_minions::demo_view().sections,
            ..eden_ui::game::party::demo_allies_view()
        };
        let party = eden_ui::game::party::PartyWindow::open_placed(tree, &view, forms);
        party.layout(tree);
        self.opened.push(Opened::MobileParty(Box::new(party)));
    }

    pub(super) fn party_allies(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        let view = eden_ui::game::party::demo_allies_view();
        let party = eden_ui::game::party::PartyWindow::open_placed(tree, &view, forms);
        party.layout(tree);
        self.opened.push(Opened::Party(Box::new(party)));
    }

    /// The party window with status dots (**invented** statuses over
    /// `demo_view`): the player enchanted, the hero hexed (a degeneration
    /// hex), a second hero deep-wounded and conditioned, the other player
    /// bleeding, enchanted and weapon-spelled, and the player's dagger combo
    /// on them at state 2 (the combo dot, 164481 cell 1). A third player is
    /// not connected, their hero out of view.
    pub(super) fn party_effects(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        use eden_ui::game::party::{BarFill, BarView, PartyWindow, demo_view};
        let mut view = demo_view();
        let set = |bar: &mut BarView, fraction: f32, status: u32| {
            bar.fill = BarFill::Stat {
                fraction,
                status,
                combo: 0,
            };
        };
        let mut hero = None;
        if let Some(me) = view.players.first_mut() {
            set(&mut me.bar, 0.9, status::ENCHANTED);
            if let Some(h) = me.heroes.first_mut() {
                set(h, 0.6, status::HEXED | status::DEGEN_HEX);
                let mut deep = *h;
                set(&mut deep, 0.7, status::DEEP_WOUND | status::CONDITIONED);
                hero = Some(deep);
            }
            me.heroes.extend(hero);
        }
        if let Some(other) = view.players.get_mut(1) {
            set(
                &mut other.bar,
                0.5,
                status::CONDITIONED | status::BLEEDING | status::ENCHANTED | status::WEAPON_SPELL,
            );
            if let BarFill::Stat { combo, .. } = &mut other.bar.fill {
                *combo = 2;
            }
            // A third player who lost the connection, their hero out of view.
            let mut gone = other.clone();
            gone.player = 5;
            gone.bar.fill = BarFill::NotConnected;
            gone.heroes
                .extend(hero.map(|h| BarView { absent: true, ..h }));
            view.players.push(gone);
        }
        let w = PartyWindow::open_placed(tree, &view, forms);
        w.layout(tree);
        self.opened.push(Opened::Party(Box::new(w)));
    }

    /// The party window while observing (**invented**): two parties, the
    /// first picked (colour 2: the red tint), profession names standing in
    /// for the headers, members and allies.
    pub(super) fn observe_switch(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        use eden_ui::game::party::observe::{ObserveWindow, SwitchTab, TabFace};
        use eden_ui::game::party::{BarFill, BarView};
        let tab = |profession: u8, colour: u32| SwitchTab {
            party: u32::from(profession),
            label: Some(name(profession)),
            face: TabFace::Tabard {
                colour,
                tabard: None,
            },
        };
        let bar = |p: u8| BarView {
            fill: BarFill::Stat {
                fraction: 1.0,
                status: 0,
                combo: 0,
            },
            tag: None,
            name: name(p),
            agent: Some(u32::from(p)),
            absent: false,
        };
        let bars: Vec<BarView> = (1..=4u8).map(bar).collect();
        // Two **invented** allies (a Guild Lord and a
        // bodyguard's stand-ins) under the "Allies" header.
        let allies = vec![bar(5), bar(6)];
        let mut w = ObserveWindow::open(tree, forms);
        w.sync_tabs(tree, &[tab(1, 2), tab(2, 1)]);
        w.sync_roster(tree, &bars, &[Vec::new(), allies]);
        self.opened.push(Opened::ObserveSwitch(Box::new(w)));
    }

    /// The friends and observer windows' pages; `hud_friends_rename` adds
    /// the rename dialog over the friends window, its error row shown with
    /// the raw `0x2cb` template (an invented name).
    pub(super) fn open_social(&mut self, tree: &mut Tree, forms: Option<&UiForms>, page: &str) {
        if page.starts_with("hud_friends") {
            let w = eden_ui::game::friends_window::FriendsWindow::open(
                tree,
                &super::super::friends::shot_view(),
            );
            w.layout(tree, forms);
            self.opened.push(Opened::Friends(Box::new(w)));
            if page == "hud_friends_rename" {
                let name: Vec<u16> = "Qz Acct".encode_utf16().collect();
                let mut d = eden_ui::game::friends_window::rename::RenameDialog::open(tree, &name);
                d.show_error(
                    tree,
                    Some(eden_client::ui_strings::StringKey::Id(
                        eden_client::friends::rename::INVALID_TEXT,
                    )),
                );
                self.opened.push(Opened::Rename(Box::new(d)));
            }
        } else {
            let mut w = eden_ui::game::observer_window::ObserverWindow::open(
                tree,
                &super::super::observer::shot_view(),
            );
            // The card shows the chosen game's tabards and texts.
            w.select(tree, super::super::observer::SHOT_GAME);
            w.set_card_time(tree, super::super::observer::shot_time());
            w.layout(tree, forms, None);
            self.opened.push(Opened::Observer(Box::new(w)));
        }
    }
}

//! The party window while observing (`eden_ui::game::party::observe`): the
//! switch's tabs are the teams'
//! first parties (the team-party table's, `super::observed`), the roster is
//! the picked party's bars (`PartyHost::party_bars`).
//!
//! Only while observing: the observe window takes the place of the own-party window, which does
//! not open then (`PartyHost::view` needs the player in a party). Each tab's face is the party's
//! colour and cape (the party colour / the party tabard, the team-party table's `429` / `430`) as
//! `eden_client::tabard::ObserveTabFace` composes it. Assumed: the tabs are kept in party-id
//! order. A window's "New Party Window" button spawns another window (`observe::spawn_rect`) while
//! the windows stay under the team count (one tab per team), on a party no other window shows;
//! each window picks its own party. `OpenParty` (P) is the party toggle: it hides or shows every
//! window together ([`ObserveSwitchHost::toggle`]). The tabs come from the team-party table, which
//! the item feed's split hands the HUD (`WorldUi::pump_items`). Nothing is sent and no sound
//! plays.
//!
//! Eden-original glue; the rules are the client's (module above).

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringService;
use eden_ui::game::party::BarView;
use eden_ui::game::party::observe::{self, ObserveNotify, ObserveWindow, SwitchTab, TabFace};
use eden_ui::game::text::LabelText;
use eden_ui::game::{Notify, Resources, Tree};

use super::observed::TeamPartyRow;
use super::wire_pool::WirePool;

/// `OpenParty` (`0xbf`, P): the game view's party toggle, the
/// action the title's hotkey names.
pub(crate) const TOGGLE_PARTY: u16 = observe::TITLE_HOTKEY_ACTION;

/// The windows and their tabs' headers.
#[derive(Debug, Default)]
pub(crate) struct ObserveSwitchHost {
    /// The first window.
    window: Option<ObserveWindow>,
    /// The spawned ones (`observe::SPAWN_CODE`), oldest first.
    spawned: Vec<ObserveWindow>,
    /// The team count: one tab per team.
    teams: usize,
    /// The party toggle's hidden flag (kept across instances).
    hidden: bool,
    wires: WirePool,
}

impl ObserveSwitchHost {
    /// One frame: shut unless `observing`; else, in every window, the tabs
    /// for `parties` (each team's first party and its header) and its
    /// selected party's `bars`. Laid out every frame (a drag may resize a
    /// window).
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        forms: Option<&UiForms>,
        observing: bool,
        parties: Vec<TeamPartyRow>,
        bars: impl Fn(u32) -> Option<(Vec<BarView>, [Vec<BarView>; 2])>,
    ) {
        if !observing {
            // The first window shares its saved layout row with the own-party
            // window; it is left shown (the hidden flag itself is kept). Its
            // show and hide are the frame's alone: the row's visible bit is not
            // a dialog's open state.
            if let Some(first) = &self.window {
                tree.set_shown(first.window, true);
            }
            for window in self.window.take().into_iter().chain(self.spawned.drain(..)) {
                window.close(tree);
            }
            self.wires.sweep(service);
            return;
        }
        if self.window.is_none() {
            let window = ObserveWindow::open(tree, forms);
            tree.set_shown(window.window, !self.hidden);
            self.window = Some(window);
        }
        self.teams = parties.len();
        let wires = &mut self.wires;
        let tabs: Vec<SwitchTab> = parties
            .into_iter()
            .map(|row| SwitchTab {
                party: row.party,
                label: wires.key(service, row.header),
                face: TabFace::Tabard {
                    colour: row.colour,
                    tabard: row.tabard,
                },
            })
            .collect();
        wires.sweep(service);
        for window in self.window.iter_mut().chain(self.spawned.iter_mut()) {
            window.sync_tabs(tree, &tabs);
            // The team agents under their headers, as the HUD
            // panels (`PartyHost::party_roster`).
            let (players, sections) = window.selected().and_then(&bars).unwrap_or_default();
            window.sync_roster(tree, &players, &sections);
        }
    }

    /// The manual target on every window's roster (the party
    /// window's selected bar while observing).
    pub(crate) fn set_selected(&self, tree: &mut Tree, agent: Option<u32>) {
        for window in self.window.iter().chain(self.spawned.iter()) {
            window.set_selected(tree, agent);
        }
    }

    /// The game view's party toggle while observing: the
    /// hidden flag flips, and the first window and every spawned one are
    /// shown or hidden with it; shown with none open, the first is created
    /// (here at the next [`Self::frame`]). No pref is written: the flag is
    /// session memory. `true`: taken.
    pub(crate) fn toggle(&mut self, tree: &mut Tree) -> bool {
        self.hidden = !self.hidden;
        for window in self.windows() {
            tree.set_shown(window.window, !self.hidden);
        }
        true
    }

    /// Every open window, the first one first.
    fn windows(&self) -> impl Iterator<Item = &ObserveWindow> {
        self.window.iter().chain(self.spawned.iter())
    }

    /// The first party after `from`, in the tabs' order and around, that no
    /// window on screen shows. Unlike the client, whose new window shows the
    /// spawner's party again.
    fn unopened(&self, from: u32) -> Option<u32> {
        let parties = self.windows().next()?.parties();
        let start = parties
            .iter()
            .position(|&p| p == from)
            .map_or(0, |i| i.saturating_add(1));
        let first = self.window.iter().filter(|_| !self.hidden);
        let open: Vec<u32> = first
            .chain(&self.spawned)
            .filter_map(ObserveWindow::selected)
            .collect();
        let after = parties.iter().skip(start).chain(parties.iter().take(start));
        after.copied().find(|p| !open.contains(p))
    }

    /// The title's hotkey (`observe::TITLE_HOTKEY_ACTION`'s key, given only on
    /// an explorable instance), one label per window.
    pub(crate) fn set_hotkey(&self, tree: &mut Tree, key: impl Fn() -> Option<LabelText>) {
        for window in self.windows() {
            window.set_hotkey(tree, key());
        }
    }

    /// The tabs' faces rendered and staged with the UI's art (once each).
    pub(crate) fn stage(&mut self, tree: &mut Tree, res: &mut Resources) {
        for window in self.window.iter_mut().chain(self.spawned.iter_mut()) {
            window.stage(tree, res);
        }
    }

    /// A notify for a window: a tab picks its party (the roster follows at
    /// the next frame); the new-window button spawns a window (while under
    /// the team count). `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        // A close while observing: the first window sets the hidden flag and
        // hides (it is kept, so the party toggle shows it again); a spawned one
        // goes and counts down.
        if let Some(first) = self.window.as_ref().filter(|w| w.closes(notify)) {
            self.hidden = true;
            tree.set_shown(first.window, false);
            return true;
        }
        if let Some(i) = self.spawned.iter().position(|w| w.closes(notify)) {
            self.spawned.remove(i).close(tree);
            return true;
        }
        let press = self.windows().find_map(|w| {
            let ObserveNotify::NewWindow { rect, party } = w.new_window_press(tree, notify)? else {
                return None;
            };
            Some((w.window, rect, party))
        });
        if let Some((spawner, rect, party)) = press {
            // On a party window spawn, the first counts while it exists and the
            // hidden flag is clear.
            let first_shown = self.window.is_some() && !self.hidden;
            if observe::may_spawn(self.spawned.len(), first_shown, self.teams) {
                let party = self.unopened(party).unwrap_or(party);
                let spawned = self
                    .windows()
                    .find(|w| w.window == spawner)
                    .map(|w| w.spawn(tree, rect, party));
                self.spawned.extend(spawned);
            }
            return true;
        }
        for window in self.window.iter_mut().chain(self.spawned.iter_mut()) {
            match window.notify(tree, notify) {
                ObserveNotify::Selected(_)
                | ObserveNotify::Consumed
                | ObserveNotify::NewWindow { .. } => return true,
                ObserveNotify::Pass(_) => {}
            }
        }
        false
    }

    /// The open window's parties and selection (tests).
    #[cfg(test)]
    pub(crate) fn shown(&self) -> Option<(Vec<u32>, Option<u32>)> {
        self.window.as_ref().map(|w| (w.parties(), w.selected()))
    }
}

#[cfg(test)]
mod tests {
    use eden_client::ui_strings::StringService;
    use eden_ui::game::party::{BarFill, BarView};
    use eden_ui::game::{Notify, Tree};

    use eden_ui::game::party::observe;

    use super::{ObserveSwitchHost, TeamPartyRow};

    fn row(party: u32, header: Option<Vec<u16>>) -> TeamPartyRow {
        TeamPartyRow {
            party,
            header,
            colour: 0,
            tabard: None,
        }
    }

    fn tree() -> Tree {
        eden_ui::game::test_support::tree([1024, 768])
    }

    fn bar(agent: u32) -> BarView {
        BarView {
            fill: BarFill::Placeholder,
            tag: None,
            name: eden_client::ui_strings::StringKey::Id(0),
            agent: Some(agent),
            absent: false,
        }
    }

    fn bars(party: u32) -> Option<(Vec<BarView>, [Vec<BarView>; 2])> {
        let n: u32 = if party == 5 { 2 } else { 3 };
        let bars = (0..n).map(bar).collect();
        (party != 0).then_some((bars, [Vec::new(), Vec::new()]))
    }

    /// **The observer's party window puts a team's Guild Lord and bodyguards
    /// under its "Allies" header, and pets under "Pets"**, after the players,
    /// as the observed parties' HUD panels (`party::allies::shown_sections`,
    /// one rule); an empty section shows no header. Fails if an ally rides
    /// among the players or a header shows for an empty list.
    #[test]
    fn the_party_window_lists_allies_under_their_header() {
        use eden_ui::game::party::allies::text;
        let mut t = tree();
        let mut service = StringService::unavailable();
        let mut host = ObserveSwitchHost::default();
        let roster = |party: u32| {
            (party == 5).then(|| (vec![bar(1), bar(2)], [Vec::new(), vec![bar(9), bar(10)]]))
        };
        host.frame(&mut t, &mut service, None, true, vec![row(5, None)], roster);
        let w = host.window.as_ref().expect("the window");
        let (view, players) = w.roster();
        let players = players.to_vec();
        assert_eq!(players.len(), 2, "the players only");
        let children = t.children(view).to_vec();
        let last_player = t.rect(players[1]).expect("placed");
        let mut headers = Vec::new();
        let mut member_bars = Vec::new();
        for id in children {
            let shown = t.visible(id) && t.rect(id).is_some_and(|r| r.h > 0.0);
            let r = t.rect(id).unwrap_or_default();
            if let Some(h) = t.control_mut::<eden_ui::game::skills_window::parts::GroupHeader>(id) {
                if shown {
                    headers.push((r, format!("{:?}", h.name)));
                }
            } else if t
                .control_mut::<eden_ui::game::party::MemberBar>(id)
                .is_some()
                && !players.contains(&id)
            {
                member_bars.push(r);
            }
        }
        assert_eq!(headers.len(), 1, "Allies only: no pets");
        let (header, name) = &headers[0];
        assert!(
            name.contains(&format!("Id({})", text::ALLIES)),
            "the Allies header: {name}"
        );
        assert!(
            header.y >= last_player.y + last_player.h - 0.01,
            "after the players"
        );
        assert_eq!(member_bars.len(), 2, "the two allies");
        assert!(
            member_bars
                .iter()
                .all(|b| b.y >= header.y + header.h - 0.01),
            "under it"
        );
    }

    /// Observing opens the window with a tab per party, the first picked;
    /// a tab press picks another; not observing closes it.
    #[test]
    fn observing_opens_the_switch_and_a_tab_picks_the_roster() {
        let mut t = tree();
        let mut service = StringService::unavailable();
        let mut host = ObserveSwitchHost::default();
        host.frame(&mut t, &mut service, None, false, vec![row(5, None)], bars);
        assert_eq!(host.shown(), None, "not observing: no window");
        let parties = || vec![row(5, None), row(9, Some(vec![0x108, 0x107, 0x41, 0x1]))];
        host.frame(&mut t, &mut service, None, true, parties(), bars);
        assert_eq!(host.shown(), Some((vec![5, 9], Some(5))));
        let tab = host.window.as_ref().map(|w| {
            let root = t.root();
            let party = t.find_child_by_name(root, "Party").unwrap_or(w.window);
            (party, w.window)
        });
        let (named, window) = tab.unwrap();
        assert_eq!(named, window, "named Party");
        // The second tab's code is `party + 1`.
        let second = t
            .children(window)
            .iter()
            .copied()
            .find(|&c| t.code(c) == Some(10))
            .unwrap();
        assert!(host.on_notify(&mut t, Notify::CheckedOn(second)));
        host.frame(&mut t, &mut service, None, true, parties(), bars);
        assert_eq!(host.shown(), Some((vec![5, 9], Some(9))));
        assert!(!host.on_notify(&mut t, Notify::Activated(window)));

        // The new-window button spawns a window on the party not shown yet;
        // two teams cap it at one spawned window beside the first.
        let new_window = t.child(window, observe::NEW_WINDOW_CODE).unwrap();
        assert!(host.on_notify(&mut t, Notify::Activated(new_window)));
        assert_eq!(host.spawned.len(), 1);
        assert!(host.on_notify(&mut t, Notify::Activated(new_window)));
        assert_eq!(host.spawned.len(), 1, "capped at the team count");
        host.frame(&mut t, &mut service, None, true, parties(), bars);
        let spawned = &host.spawned[0];
        assert_eq!(spawned.selected(), Some(5));
        assert_eq!(t.code(spawned.window), Some(observe::SPAWN_CODE));
        // Its own tabs pick for it alone.
        let second_tab = t
            .children(spawned.window)
            .iter()
            .copied()
            .find(|&c| t.code(c) == Some(10))
            .unwrap();
        assert!(host.on_notify(&mut t, Notify::Activated(second_tab)));
        assert_eq!(host.spawned[0].selected(), Some(9));
        assert_eq!(host.shown(), Some((vec![5, 9], Some(9))));

        host.frame(&mut t, &mut service, None, false, parties(), bars);
        assert_eq!(host.shown(), None);
        assert!(host.spawned.is_empty());
    }

    /// Each new window opens on the next party that no window shows, also after
    /// one was closed or the first hidden.
    /// Fails when the new window keeps the spawner's party.
    #[test]
    fn a_new_window_opens_on_a_party_not_shown_yet() {
        let mut t = tree();
        let mut service = StringService::unavailable();
        let mut host = ObserveSwitchHost::default();
        let parties = || vec![row(5, None), row(9, None), row(11, None)];
        host.frame(&mut t, &mut service, None, true, parties(), bars);
        let first = host.window.as_ref().map(|w| w.window).unwrap();
        let button = t.child(first, observe::NEW_WINDOW_CODE).unwrap();
        let picked = |host: &ObserveSwitchHost| -> Vec<Option<u32>> {
            host.spawned
                .iter()
                .map(super::ObserveWindow::selected)
                .collect()
        };
        assert!(host.on_notify(&mut t, Notify::Activated(button)));
        assert!(host.on_notify(&mut t, Notify::Activated(button)));
        assert_eq!(picked(&host), [Some(9), Some(11)]);
        host.frame(&mut t, &mut service, None, true, parties(), bars);
        assert_eq!(picked(&host), [Some(9), Some(11)], "kept");

        let ninth = host.spawned[0].window;
        assert!(host.on_notify(&mut t, Notify::CloseClicked(ninth)));
        assert!(host.on_notify(&mut t, Notify::Activated(button)));
        assert_eq!(picked(&host), [Some(11), Some(9)]);

        // The first window's party is free while it is hidden.
        host.frame(&mut t, &mut service, None, true, parties(), bars);
        assert!(host.on_notify(&mut t, Notify::CloseClicked(first)));
        let spawned = host.spawned[1].window;
        let button = t.child(spawned, observe::NEW_WINDOW_CODE).unwrap();
        assert!(host.on_notify(&mut t, Notify::Activated(button)));
        assert_eq!(picked(&host), [Some(11), Some(9), Some(5)]);
    }

    /// The party close while
    /// observing: a spawned window's close box removes it and counts it down
    /// (a new one may spawn again); the first's hides it under the hidden
    /// flag, and the party toggle shows it again.
    /// Fails when the host ignores `CloseClicked`.
    #[test]
    fn closing_counts_a_spawned_window_down_and_hides_the_first() {
        let mut t = tree();
        let mut service = StringService::unavailable();
        let mut host = ObserveSwitchHost::default();
        let parties = || vec![row(5, None), row(9, None), row(11, None)];
        host.frame(&mut t, &mut service, None, true, parties(), bars);
        let first = host.window.as_ref().map(|w| w.window).unwrap();
        let new_window = t.child(first, observe::NEW_WINDOW_CODE).unwrap();
        assert!(host.on_notify(&mut t, Notify::Activated(new_window)));
        let spawned = host.spawned[0].window;
        assert!(host.on_notify(&mut t, Notify::CloseClicked(spawned)));
        assert!(host.spawned.is_empty(), "counted down");
        assert!(t.rect(spawned).is_none(), "removed");
        assert!(host.on_notify(&mut t, Notify::Activated(new_window)));
        assert_eq!(host.spawned.len(), 1, "a new one spawns again");
        assert!(host.on_notify(&mut t, Notify::CloseClicked(first)));
        assert!(!t.visible(first), "the first hides");
        assert!(host.window.is_some(), "and is kept");
        assert!(host.toggle(&mut t));
        assert!(t.visible(first), "the toggle shows it again");
    }

    /// The party toggle while observing: every window hides together and
    /// shows again; hidden, the first does not count against the spawn cap;
    /// the flag outlives the instance, so the next observe join opens the first
    /// window hidden. Fails when `toggle` leaves the spawned windows.
    #[test]
    fn the_party_toggle_hides_and_shows_every_window() {
        let mut t = tree();
        let mut service = StringService::unavailable();
        let mut host = ObserveSwitchHost::default();
        let parties = || vec![row(5, None), row(9, None), row(11, None)];
        host.frame(&mut t, &mut service, None, true, parties(), bars);
        let first = host.window.as_ref().map(|w| w.window).unwrap();
        let new_window = t.child(first, observe::NEW_WINDOW_CODE).unwrap();
        assert!(host.on_notify(&mut t, Notify::Activated(new_window)));
        let spawned = host.spawned[0].window;
        assert!(t.visible(first) && t.visible(spawned));

        assert!(host.toggle(&mut t));
        assert!(!t.visible(first) && !t.visible(spawned), "both hidden");
        assert!(host.toggle(&mut t));
        assert!(t.visible(first) && t.visible(spawned), "both shown");

        host.toggle(&mut t);
        host.frame(&mut t, &mut service, None, false, parties(), bars);
        host.frame(&mut t, &mut service, None, true, parties(), bars);
        let first = host.window.as_ref().map(|w| w.window).unwrap();
        assert!(!t.visible(first), "reopened hidden");
        host.toggle(&mut t);
        assert!(t.visible(first));
    }
}

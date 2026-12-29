//! GWToolbox's Duping window on the world UI
//! (`eden_client::qol::duping`), drawn as the Enemy window is (the qol list
//! window, `eden_ui::game::list_window`): the counters line, then each kind's
//! label row and its tormentors' rows — the health bar, the regeneration
//! pips over it, the dupe count and the time since the last dupe. A row's
//! click selects its agent (the list window's path); the close box turns
//! `EdenDupingWindow` off.
//!
//! Layout (GWToolbox-only window): GWToolbox's table (Selection | HP | Regen |
//! Dupe Count | Last Duped) maps onto the list window's bar, the text over it
//! (the pips) and its two columns; its section titles are label rows.
//!
//! Eden-original glue; the rules are `eden_client::qol::duping`'s.

use std::time::Instant;

use eden_client::agent_stats::STATUS_DEAD;
use eden_client::agent_text::filter::{MissionMap, Relation};
use eden_client::eden_text::template;
use eden_client::options::{EdenPref, OptionsPrefs, PrefId};
use eden_client::qol::duping::{self, DupingPrefs, DupingTracker, Kind};
use eden_ui::game::Tree;
use eden_ui::game::list_window::{ListRow, ListWindow, Piece};

use super::super::TagView;

/// The window's frame name.
const FRAME_NAME: &str = "QolDuping";
/// The label rows' colour (white).
const LABEL_COLOUR: [u8; 4] = [255; 4];
/// A recent dupe's column colour, `ARGB(205, 102, 153, 230)` (the list
/// window colours a row's text: used for the row).
const RECENT_COLOUR: [u8; 4] = [102, 153, 230, 205];

/// The tracker, the window and its clock.
#[derive(Debug, Default)]
pub(crate) struct DupingHost {
    tracker: DupingTracker,
    window: Option<ListWindow>,
    epoch: Option<Instant>,
    /// A test's clock, ms.
    #[cfg(test)]
    now_at: Option<u64>,
}

impl DupingHost {
    fn now_ms(&mut self) -> u64 {
        #[cfg(test)]
        if let Some(t) = self.now_at {
            return t;
        }
        let epoch = *self.epoch.get_or_insert_with(Instant::now);
        u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// The settings out of the Options prefs.
fn prefs_of(p: &OptionsPrefs) -> DupingPrefs {
    let get = |e| p.get(PrefId::Eden(e));
    DupingPrefs {
        shown: get(EdenPref::DupingWindow) != 0,
        hide_when_nothing: get(EdenPref::DupingHideEmpty) != 0,
        range: get(EdenPref::DupingRange),
        counters: [
            get(EdenPref::DupingShowSouls) != 0,
            get(EdenPref::DupingShowWaters) != 0,
            get(EdenPref::DupingShowMinds) != 0,
        ],
        thresholds: [
            get(EdenPref::DupingSoulsPercent),
            get(EdenPref::DupingWatersPercent),
            get(EdenPref::DupingMindsPercent),
        ],
    }
}

/// A label row (no agent, no bar).
fn label_row(text: String) -> ListRow {
    ListRow {
        agent: None,
        selected: false,
        bar: None,
        health: None,
        text: vec![Piece::Plain(text)],
        colour: LABEL_COLOUR,
        pips: 0,
        columns: [String::new(), String::new()],
    }
}

impl super::super::WorldUi {
    /// `DupingWindow::Draw`, each frame after the name tags (`view`: the
    /// drawn agents).
    #[allow(
        clippy::too_many_lines,
        reason = "`DupingWindow::Draw`, section by section"
    )]
    pub(in crate::world_ui) fn duping_frame(&mut self, tree: &mut Tree, view: Option<&TagView>) {
        let prefs = prefs_of(self.options.prefs());
        if !prefs.shown {
            if let Some(w) = self.duping.window.take() {
                w.close(tree);
            }
            return;
        }
        let in_doa = self.alcohol.mission() == Some(duping::DOMAIN_OF_ANGUISH)
            && self.name_context.map == Some(MissionMap::Explorable);
        // `GetObservingAgent()`: the controlled agent, else the offline set's.
        let me = self
            .party_host
            .controlled()
            .or_else(|| view.and_then(|v| v.own));
        let at = me.and_then(|id| {
            view.and_then(|v| v.agents.iter().find(|a| a.id == id))
                .map(|a| [a.position[0], a.position[1]])
        });
        let hard = self.party_host.hard_mode();
        let seen: Option<Vec<duping::Seen>> = at.zip(view).map(|(at, view)| {
            view.agents
                .iter()
                .map(|a| {
                    let health = self
                        .party_host
                        .stats()
                        .get(a.id)
                        .copied()
                        .unwrap_or_default();
                    let model = self
                        .name_context
                        .identities
                        .get(&a.id)
                        .map_or(0, |i| i.model_id);
                    let [dx, dy] = [a.position[0] - at[0], a.position[1] - at[1]];
                    duping::Seen {
                        agent: a.id,
                        model,
                        enemy: self.agent_types.get(&a.id).and_then(|t| t.ty.relation)
                            == Some(Relation::Enemy),
                        alive: health.status & STATUS_DEAD == 0,
                        hp: health.fraction(),
                        pips: eden_client::qol::enemies::regen_pips(
                            duping::max_hp(model, health.max, hard),
                            health.rate,
                        )
                        .unwrap_or(0),
                        casting: self.hud.casts.current(a.id).map(|s| s.0),
                        distance_sq: dx * dx + dy * dy,
                    }
                })
                .collect()
        });
        let now = self.duping.now_ms();
        self.duping
            .tracker
            .update(now, in_doa, seen.as_deref(), &prefs);
        if self.duping.tracker.hidden(&prefs, in_doa) {
            if let Some(w) = self.duping.window.take() {
                w.close(tree);
            }
            return;
        }
        let selected =
            |agent: u32| view.is_some_and(|v| v.agents.iter().any(|a| a.id == agent && a.selected));
        let language = self.chat_language();
        let tracker = &self.duping.tracker;
        let mut rows = Vec::new();
        if let Some(line) = duping::counters_line(&prefs, tracker.counts(), language) {
            rows.push(label_row(line));
        }
        for kind in Kind::ALL {
            let list = tracker.rows(kind);
            if list.is_empty() {
                continue;
            }
            rows.push(label_row(template(kind.label(), language).to_owned()));
            for d in list {
                let health = self
                    .party_host
                    .stats()
                    .get(d.agent)
                    .copied()
                    .unwrap_or_default();
                rows.push(ListRow {
                    agent: Some(d.agent),
                    selected: selected(d.agent),
                    bar: None,
                    health: Some(eden_ui::game::party::bar::BarFill::Stat {
                        fraction: d.hp,
                        status: health.status,
                        combo: 0,
                    }),
                    text: vec![Piece::Plain(
                        if d.pips > 0 && d.pips <= eden_client::qol::enemies::MAX_PIPS {
                            eden_client::qol::enemies::pips_text(d.pips)
                        } else {
                            String::new()
                        },
                    )],
                    colour: if duping::recent(d, now) {
                        RECENT_COLOUR
                    } else {
                        LABEL_COLOUR
                    },
                    pips: 0,
                    columns: [d.count.to_string(), duping::since_text(d, now)],
                });
            }
        }
        if self.duping.window.is_none() {
            // Assumed: GWToolbox's English name (the window's title).
            let language = eden_client::ui_strings::Language::ENGLISH;
            let title = eden_client::eden_text::resolve(
                eden_client::eden_text::EdenText::OptionsDupingWindow,
                None,
                language,
            );
            self.duping.window = Some(ListWindow::open(
                tree,
                &title,
                FRAME_NAME,
                eden_ui::game::toolbox::key::DUPING,
            ));
        }
        let closed = self.duping.window.as_mut().is_some_and(|w| {
            w.set(tree, rows);
            w.take_closed(tree)
        });
        if closed {
            self.options
                .set_pref(PrefId::Eden(EdenPref::DupingWindow), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::options::{EdenPref, PrefId};
    use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};

    use super::super::super::WorldUi;
    use super::FRAME_NAME;

    /// The window follows its switch; with "hide when there is nothing to
    /// show" (on) it stays closed outside the Domain of Anguish; off, it
    /// opens anywhere. Fails when the hide test is dropped.
    #[test]
    fn the_duping_window_follows_its_switches() {
        let res = eden_ui::game::test_support::resources();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut ui = WorldUi::default();
        ui.duping.now_at = Some(0);
        let root = tree.root();
        ui.duping_frame(&mut tree, None);
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None, "off");
        ui.options.set_pref(PrefId::Eden(EdenPref::DupingWindow), 1);
        ui.duping_frame(&mut tree, None);
        assert!(ui.duping.window.is_none(), "not in the Domain of Anguish");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::DupingHideEmpty), 0);
        ui.duping_frame(&mut tree, None);
        assert!(ui.duping.window.is_some(), "shown anywhere");
    }
}

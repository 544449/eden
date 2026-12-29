//! The Score Chart: the link's `191` / `193` /
//! `194` into `eden_client::score_keeper::ScoreKeeper`, projected as
//! `eden_ui::game::score_chart::ScoreView` in the window toggled by the bound
//! action `0xbd` (`O`) and the Start menu's Score Chart item.
//!
//! The window re-reads the keeper when a series starts, when a slice is added
//! and on a new score from its drop list. The score chosen is the session's
//! (0 at start).
//!
//! Assumed: the key opens the window whenever pressed (the Start menu's item is
//! enabled by a score team); the keeper is forgotten at each map load. No
//! sends, no sounds.
//!
//! Eden-original glue; the rules are `eden_client::score_keeper`'s.

use eden_client::score_keeper::{SAMPLE_WORDS, ScoreKeeper};
use eden_link::game::{CharacterMisc, ItemMessage, WordList};
use eden_ui::game::Notify;
use eden_ui::game::Tree;
use eden_ui::game::score_chart::{
    ScoreChartNotify, ScoreChartWindow, ScoreView, Series, TOGGLE_ACTION,
};
use eden_ui::game::text::LabelText;

/// The bound action (`0xbd`, `O`).
pub(crate) const TOGGLE_SCORE_CHART: u16 = TOGGLE_ACTION;
/// The colour table's colour for a team the table has no row for (white).
const NO_COLOUR: u32 = 0xffff_ffff;

/// The keeper, the window and the chosen score.
#[derive(Debug, Default)]
pub(crate) struct ScoreChartHost {
    keeper: ScoreKeeper,
    window: Option<ScoreChartWindow>,
    /// The chosen score.
    score: u32,
    /// The keeper or the score changed since the window last read them.
    dirty: bool,
    hotkey: Option<LabelText>,
}

impl ScoreChartHost {
    /// The item feed's `191`, `193` and `194`.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        let ItemMessage::Service(c) = m else {
            return;
        };
        match c {
            CharacterMisc::Words {
                list: WordList::ScoreData,
                words,
            } => self.keeper.on_data(words),
            CharacterMisc::ScoreTeam {
                values: [a, b],
                update,
            } => {
                let change = if *update {
                    self.keeper.on_team_update(*a, *b)
                } else {
                    self.keeper.on_team_init(*a, *b)
                };
                if change.is_some() {
                    self.dirty = true;
                } else {
                    tracing::debug!(a, b, update, "score chart: a score team message refused");
                }
            }
            _ => {}
        }
    }

    /// A new map: the history forgotten.
    pub(crate) fn reset(&mut self) {
        self.keeper.reset();
        self.dirty = true;
    }

    /// There is a score team.
    pub(crate) fn any_team(&self) -> bool {
        self.keeper.any_team()
    }

    /// The title hotkey's label, set at open.
    pub(crate) fn set_hotkey(&mut self, key: Option<LabelText>) {
        self.hotkey = key;
    }

    /// The bound action: toggles the window. `true` when it was the toggle.
    pub(crate) fn key(&mut self, tree: &mut Tree, action: u16) -> bool {
        if action != TOGGLE_SCORE_CHART {
            return false;
        }
        if let Some(w) = self.window.take() {
            w.close(tree);
        } else {
            let w = ScoreChartWindow::open(tree, self.score);
            w.set_hotkey(tree, self.hotkey.clone());
            self.window = Some(w);
            self.dirty = true;
        }
        true
    }

    /// The window lays out again from the forms file.
    pub(crate) fn layout(&self, tree: &mut Tree, forms: Option<&eden_client::ui_forms::UiForms>) {
        if let Some(w) = &self.window {
            w.layout(tree, forms);
        }
    }

    /// A notify for the window. `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            ScoreChartNotify::Pass(_) => false,
            ScoreChartNotify::Consumed => true,
            ScoreChartNotify::Closed => {
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
                true
            }
            ScoreChartNotify::Score(s) => {
                self.score = s;
                self.dirty = true;
                true
            }
        }
    }

    /// One frame: the window reads the keeper again when it changed.
    pub(crate) fn frame(&mut self, tree: &mut Tree) {
        let Some(w) = &self.window else {
            return;
        };
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        w.set_view(tree, self.view());
    }

    /// Each team's line of the chosen score.
    fn view(&self) -> ScoreView {
        let field = usize::try_from(self.score).unwrap_or(SAMPLE_WORDS);
        ScoreView {
            series: self
                .keeper
                .teams()
                .into_iter()
                .map(|team| Series {
                    colour: eden_client::observer::team_colour(team).unwrap_or(NO_COLOUR),
                    values: self.keeper.history(team, field),
                })
                .collect(),
            slices: self.keeper.slices(),
        }
    }
}

/// The shot page's invented history (`hud::shot`, OURS): two teams (colours
/// 1 and 2) over 300 slices (10 minutes), so the chart has scrolled.
pub(super) fn shot_view() -> ScoreView {
    /// The shot's slices.
    const SLICES: u32 = 300;
    let wave = |phase: u32, slope: u32| {
        (0..SLICES)
            .map(|i| {
                let tri = (i.wrapping_mul(slope).wrapping_add(phase)) % 200;
                if tri < 100 {
                    tri.saturating_mul(2).saturating_add(40)
                } else {
                    440u32.saturating_sub(tri.saturating_mul(2))
                }
            })
            .collect()
    };
    ScoreView {
        series: [(1, 0, 3), (2, 70, 2)]
            .into_iter()
            .map(|(team, phase, slope)| Series {
                colour: eden_client::observer::team_colour(team).unwrap_or(NO_COLOUR),
                values: wave(phase, slope),
            })
            .collect(),
        slices: SLICES,
    }
}

#[cfg(test)]
mod tests {
    use eden_link::game::{CharacterMisc, ItemMessage, WordList};

    use super::{ScoreChartHost, TOGGLE_SCORE_CHART};
    use crate::world_ui::test_support::stepped_1280x720 as tree;

    /// `O` toggles the window; `191` + `194` give two teams' lines of the
    /// chosen score.
    #[test]
    fn the_key_opens_the_chart_on_the_feed() {
        let mut tree = tree();
        let mut host = ScoreChartHost::default();
        host.pump(&ItemMessage::Service(CharacterMisc::Words {
            list: WordList::ScoreData,
            words: vec![0xff, 0xdb, 0, 0xf4, 0xdb, 0],
        }));
        host.pump(&ItemMessage::Service(CharacterMisc::ScoreTeam {
            values: [0, 6],
            update: true,
        }));
        assert!(host.any_team());
        assert!(host.key(&mut tree, TOGGLE_SCORE_CHART));
        assert!(host.window.is_some());
        let view = host.view();
        assert_eq!(view.series.len(), 2);
        assert_eq!(view.series[1].values, [0xf4]);
        assert!(host.key(&mut tree, TOGGLE_SCORE_CHART));
        assert!(host.window.is_none());
    }
}

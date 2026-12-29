//! GWToolbox's Skill Monitor widget in the world (`eden_client::skill_history`,
//! `eden_ui::game::skill_history`): the cast feed's skill uses and the
//! interrupt notify recorded per caster, drawn beside (or over) the party
//! window's bars while `EdenSkillMonitorWidget` is on. **OURS**; nothing is
//! sent.
//!
//! Inputs: the bars are `PartyHost::bar_rects` (the party window's members)
//! and, with `show_non_party_members`, `PartyHost::ally_bar_rects` (the
//! roster's allies section; pets never, as
//! GWToolbox's `Draw` 256-259);
//! the instance type the name context's; a skill's icon its skill
//! table row's.
//!
//! Eden-original glue; the rules are `eden_client::skill_history`'s.

use eden_client::casting::SkillUsage;
use eden_client::skill::{SkillData, SkillId};
use eden_client::skill_history::{self as sh, MonitorPrefs, SkillHistory};
use eden_client::skillbar::SkillRows;
use eden_link::game::ItemMessage;
use eden_ui::game::skill_history::{HistoryCell, HistoryView, SkillHistoryWidget};
use eden_ui::game::{Rect, Tree};

/// `GenericValueID::interrupted` (35): character notify 0x23.
const NOTIFY_INTERRUPTED: u32 = 0x23;

/// The history and the widget.
#[derive(Debug, Default)]
pub(crate) struct SkillHistoryHost {
    history: SkillHistory,
    widget: Option<SkillHistoryWidget>,
}

impl SkillHistoryHost {
    /// A map load ([`SkillHistory::clear`]).
    pub(crate) fn map_loaded(&mut self) {
        self.history.clear();
    }

    /// `OnGenericValue`: an item-feed notify.
    pub(crate) fn item(&mut self, m: &ItemMessage) {
        if let &ItemMessage::AgentNotify {
            id: NOTIFY_INTERRUPTED,
            agent,
            float: false,
            ..
        } = m
        {
            self.history.interrupted(agent);
        }
    }

    /// `OnPostUIMessage`: one of the cast feed's uses at `now`.
    pub(super) fn apply(&mut self, usage: SkillUsage, now: f64, rows: &dyn SkillRows) {
        self.history
            .apply(usage, now, |s| rows.row(s).map_or(0.0, |r| r.activation));
    }
}

/// `Draw`'s layout over the party bars (agent, absolute rect, in window
/// order) on a `screen` that wide: `None` without bars. The history's order
/// follows the column to the other side: what is next to the party window
/// stays next to it.
pub(super) fn history_view(
    prefs: &MonitorPrefs,
    bars: &[(u32, Rect)],
    history: &SkillHistory,
    (now, screen): (f64, f32),
    icon: impl Fn(SkillId) -> (Option<u32>, u32),
) -> Option<HistoryView> {
    let (_, first) = bars.first()?;
    let fold = |f: fn(f32, f32) -> f32, init, g: fn(&Rect) -> f32| {
        bars.iter().map(|(_, r)| g(r)).fold(init, f)
    };
    let left = fold(f32::min, f32::INFINITY, |r| r.x);
    let right = fold(f32::max, f32::NEG_INFINITY, |r| r.x + r.w);
    let top = fold(f32::min, f32::INFINITY, |r| r.y);
    let bottom = fold(f32::max, f32::NEG_INFINITY, |r| r.y + r.h);
    // `img_size`: the first bar's height; the column `history_length` wide.
    let size = first.h;
    #[allow(clippy::cast_precision_loss, reason = "at most 25 icons")]
    let width = size * prefs.length as f32;
    let (x, turned) = sh::window_x(prefs.overlay, prefs.offset, [left, right], width, screen);
    let x0 = x.min(left);
    let x1 = (x + width).max(right);
    let rect = Rect::new(x0, top, x1 - x0, bottom - top);
    let rel = |r: Rect| Rect::new(r.x - rect.x, r.y - rect.y, r.w, r.h);
    let mut view = HistoryView {
        rect,
        background: prefs.background,
        #[allow(clippy::cast_precision_loss, reason = "at most 10 px")]
        border: prefs.border as f32,
        cast_colour: prefs.indicator,
        ..HistoryView::default()
    };
    for &(agent, bar) in bars {
        view.bands.push(rel(Rect::new(x, bar.y, width, bar.h)));
        for (i, a) in history.rows(agent).iter().enumerate() {
            let (icon, border_cell) = icon(a.skill);
            view.cells.push(HistoryCell {
                rect: rel(Rect::new(
                    sh::slot_x(prefs.flip != turned, x, width, size, i),
                    bar.y,
                    size,
                    size,
                )),
                icon,
                border_cell,
                status: prefs.colour(a.status),
            });
            if let Some(share) = sh::cast_fraction(a, now, prefs) {
                #[allow(clippy::cast_precision_loss, reason = "at most 50 px")]
                let h = prefs.indicator_height as f32;
                view.casts
                    .push(rel(Rect::new(bar.x, bar.y + bar.h - h, bar.w * share, h)));
            }
        }
    }
    Some(view)
}

/// A skill's icon file and border cell, the effect monitor's
/// ([`eden_client::effects::icon_art`]).
fn skill_icon(rows: &dyn SkillRows, skill: SkillId, hd_ui: bool) -> (Option<u32>, u32) {
    eden_client::effects::icon_art(rows, skill, rows.row(skill).as_ref(), hd_ui)
}

impl crate::world_ui::WorldUi {
    /// `Update` and `Draw`, each frame: hidden without the switch, in an
    /// outpost with `hide_in_outpost`, or without the party window's bars.
    pub(in crate::world_ui) fn skill_history_frame(&mut self, tree: &mut Tree, outpost: bool) {
        let prefs = MonitorPrefs::from_prefs(self.options.prefs());
        let now = self.hud.now();
        self.hud
            .skill_history
            .history
            .update(now, prefs.length, prefs.timeout_ms);
        let mut bars = self.party_host.bar_rects(tree);
        // `show_non_party_members` adds the allies.
        if prefs.show_allies {
            bars.extend(self.party_host.ally_bar_rects(tree));
        }
        let rows = self.skill_host.table();
        let hd_ui = self.options.prefs().flag(eden_client::options::flag::HD_UI);
        let screen = tree.scale().screen[0];
        let view = (prefs.shown && !(prefs.hide_in_outpost && outpost))
            .then(|| {
                let history = &self.hud.skill_history.history;
                history_view(&prefs, &bars, history, (now, screen), |s| {
                    skill_icon(rows, s, hd_ui)
                })
            })
            .flatten();
        let host = &mut self.hud.skill_history;
        match view {
            Some(v) => host
                .widget
                .get_or_insert_with(|| SkillHistoryWidget::open(tree))
                .set(tree, v),
            None => {
                if let Some(w) = host.widget.take() {
                    w.close(tree);
                }
            }
        }
    }
}

/// The `hud_skill_monitor` shot page's widget over `bars` (**invented**: four
/// members' Fireball, Healing Breeze, Mind Blast and Meteor Shower in each
/// outcome, one still casting).
pub(super) fn shot_view(
    bars: &[(u32, Rect)],
    screen: f32,
    data: Option<&SkillData>,
) -> Option<HistoryView> {
    let options = eden_client::options::OptionsPrefs::default();
    let hd_ui = options.flag(eden_client::options::flag::HD_UI);
    let mut prefs = MonitorPrefs::from_prefs(&options);
    prefs.shown = true;
    let mut history = SkillHistory::default();
    let table = |_| 2.0;
    let skills = [SkillId(185), SkillId(288), SkillId(1083), SkillId(192)];
    for (n, &(agent, _)) in bars.iter().enumerate().take(4) {
        for (i, &skill) in skills.iter().enumerate().take(n.saturating_add(1)) {
            history.apply(
                SkillUsage::Warmup {
                    agent,
                    skill,
                    duration: 2.0,
                },
                0.0,
                table,
            );
            match i.saturating_add(n).rem_euclid(3) {
                0 => history.apply(SkillUsage::Executed { agent, skill }, 0.0, table),
                1 => {
                    history.interrupted(agent);
                    history.apply(SkillUsage::Interrupted { agent, skill }, 0.0, table);
                }
                _ if i < n => history.apply(SkillUsage::Interrupted { agent, skill }, 0.0, table),
                _ => {}
            }
        }
    }
    history_view(&prefs, bars, &history, (1.2, screen), |s| {
        data.map_or((None, 0), |d| skill_icon(d, s, hd_ui))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(agent: u32, y: f32) -> (u32, Rect) {
        (agent, Rect::new(400.0, y, 200.0, 20.0))
    }

    /// GWToolbox's defaults: the column right of the party window (offset
    /// -1), the oldest at its right edge, one band per bar, the casting entry's
    /// bar along the caster's health bar.
    ///
    /// Fails without the cast bar (`cast_fraction`).
    #[test]
    fn the_widget_lays_out_beside_the_party_bars() {
        let mut prefs = MonitorPrefs::from_prefs(&eden_client::options::OptionsPrefs::default());
        prefs.shown = true;
        let mut h = SkillHistory::default();
        let t = |_| 2.0;
        h.apply(
            SkillUsage::Used {
                agent: 1,
                skill: SkillId(5),
            },
            0.0,
            t,
        );
        h.apply(
            SkillUsage::Warmup {
                agent: 1,
                skill: SkillId(6),
                duration: 2.0,
            },
            0.0,
            t,
        );
        let bars = [bar(1, 100.0), bar(2, 120.0)];
        let v = history_view(&prefs, &bars, &h, (1.0, 1280.0), |_| (None, 0)).expect("a view");
        assert_eq!(v.rect.x, 400.0, "starts at the bars");
        assert_eq!(v.bands.len(), 2);
        // The column at 601 (right + |-1|), 100 wide (5 × 20).
        assert_eq!(v.bands[0], Rect::new(201.0, 0.0, 100.0, 20.0));
        assert_eq!(
            v.cells[0].rect.x,
            201.0 + 80.0,
            "the oldest at the right edge"
        );
        assert_eq!(v.cells[1].rect.x, 201.0 + 60.0);
        assert_eq!(v.cells[1].status, prefs.colour(sh::Status::Casting));
        assert_eq!(
            v.casts,
            [Rect::new(0.0, 17.0, 100.0, 3.0)],
            "half of 200 px"
        );
        assert!(history_view(&prefs, &[], &h, (1.0, 1280.0), |_| (None, 0)).is_none());

        // No room on the right: mirrored, left of the bars.
        let v = history_view(&prefs, &bars, &h, (1.0, 700.0), |_| (None, 0)).expect("a view");
        assert_eq!(v.rect.x, 299.0);
        assert_eq!(v.bands[0], Rect::new(0.0, 0.0, 100.0, 20.0));
        assert_eq!(v.cells[0].rect.x, 0.0, "the oldest at the far edge");
        assert_eq!(v.cells[1].rect.x, 20.0);
    }

    /// The skills look as they do on the effect monitor: the HD picture while
    /// `HdUi` is on, and the border of the skill's kind.
    ///
    /// Fails on `icon_file(.., false, ..)`, or the skill bar's border.
    #[test]
    fn the_icons_are_the_effect_monitors() {
        use eden_client::skillbar::SkillRow;
        struct Rows;
        impl SkillRows for Rows {
            fn row(&self, skill: SkillId) -> Option<SkillRow> {
                Some(SkillRow {
                    // A hex; an elite enchantment.
                    kind: if skill.0 == 1 { 4 } else { 6 },
                    flags: if skill.0 == 1 { 0 } else { 4 },
                    ..SkillRow::default()
                })
            }
            fn icon_file(&self, skill: SkillId, hd_ui: bool, _: bool) -> Option<u32> {
                Some(skill.0 + if hd_ui { 200 } else { 100 })
            }
        }
        assert_eq!(skill_icon(&Rows, SkillId(1), true), (Some(201), 8));
        assert_eq!(skill_icon(&Rows, SkillId(1), false), (Some(101), 8));
        assert_eq!(skill_icon(&Rows, SkillId(2), true), (Some(202), 7));

        // The monitor's own, live with the option.
        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut host = eden_feeds::effect_feed::EffectHost::default();
        for on in [true, false] {
            host.set_hd_ui(&mut tree, on, &Rows);
            host.watch(&[7], &Rows);
            assert_eq!(host.watched(7).map(|l| l.hd_ui), Some(on));
        }
    }
}

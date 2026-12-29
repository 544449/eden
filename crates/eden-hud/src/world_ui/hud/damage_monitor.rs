//! The damage monitor: the hits the floaters' feed records
//! (`super::super::floats::Hit`, filtered by
//! `eden_client::damage_monitor::raises`) into
//! `eden_client::damage_monitor`'s rows, drawn by
//! `eden_ui::game::damage_monitor`.
//!
//! The window opens with the HUD and stays (the client creates it with the
//! Game view); a map load empties it. Observing, it takes its observer row.
//!
//! Eden-original glue; the rules are `eden_client::damage_monitor`'s.

use eden_client::damage_monitor::{DamageMonitor, row_height};
use eden_client::skillbar::{SkillId, SkillRows};
use eden_ui::game::damage_monitor::{DamageWindow, RowView};
use eden_ui::game::widgets::tooltip::TipPlacement;
use eden_ui::game::{Rect, Tree};

/// The monitor's rows and window.
#[derive(Debug, Default)]
pub(crate) struct DamageHost {
    monitor: DamageMonitor,
    window: Option<DamageWindow>,
    /// Hits since the last frame (damage, skill).
    pending: Vec<(i32, u32)>,
    /// The last frame's time, seconds.
    last: Option<f64>,
    /// The hovered icon's tip this frame: skill, icon rect, place.
    tip: Option<(SkillId, Rect, TipPlacement)>,
}

impl DamageHost {
    /// One hit for the next frame.
    pub(crate) fn hit(&mut self, damage: i32, skill: u32) {
        self.pending.push((damage, skill));
    }

    /// A map load: every row goes.
    pub(crate) fn clear(&mut self) {
        self.monitor.clear();
        self.pending.clear();
    }

    /// The hovered icon's skill tip (the last frame's).
    pub(crate) const fn tip(&self) -> Option<(SkillId, Rect, TipPlacement)> {
        self.tip
    }

    /// Whether a row still shows.
    pub(crate) fn animating(&self) -> bool {
        self.monitor.animating()
    }

    /// One frame at `now`: the hits, the ages, the rows drawn. `dead`: the
    /// player's agent is dead and not observing.
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        now: f64,
        dead: bool,
        observing: bool,
        rows: &dyn SkillRows,
    ) {
        self.tip = None;
        let window = self.window.get_or_insert_with(|| {
            let w = DamageWindow::open(tree);
            if observing {
                tree.set_hud_key(
                    w.frame,
                    eden_ui::game::layout::hud::observer::DAMAGE_MONITOR,
                );
            }
            w
        });
        let Some((height, text_h)) = window.metrics(tree) else {
            return;
        };
        let row_h = row_height(text_h);
        self.monitor.fit(height, row_h);
        for (damage, skill) in self.pending.drain(..) {
            self.monitor.hit(damage, skill, height, row_h);
        }
        #[allow(clippy::cast_possible_truncation, reason = "a frame's seconds")]
        let dt = self.last.map_or(0.0, |t| (now - t).max(0.0) as f32);
        self.last = Some(now);
        let held = window.held(tree);
        self.monitor.tick(dt, dead, held);
        let view: Vec<RowView> = self
            .monitor
            .rows()
            .iter()
            .map(|r| {
                let row = rows.row(SkillId(r.skill));
                RowView {
                    skill: r.skill,
                    icon: rows.icon_file(SkillId(r.skill), false, false),
                    border_cell: eden_client::skillbar::view::border_cell(row.as_ref()),
                    name: row.map_or(0, |s| s.name),
                    hits: r.hits,
                    alpha: r.alpha(),
                }
            })
            .collect();
        window.sync(tree, &view);
        self.tip = window
            .tip(tree)
            .map(|(skill, icon, place)| (SkillId(skill), icon, place));
    }

    /// The shot page: `rows` (skill, hits, alpha) shown as they are.
    pub(crate) fn shot(
        tree: &mut Tree,
        rows: &dyn SkillRows,
        shown: &[(u32, u32, f32)],
    ) -> DamageWindow {
        let w = DamageWindow::open(tree);
        let view: Vec<RowView> = shown
            .iter()
            .map(|&(skill, hits, alpha)| {
                let row = rows.row(SkillId(skill));
                RowView {
                    skill,
                    icon: rows.icon_file(SkillId(skill), false, false),
                    border_cell: eden_client::skillbar::view::border_cell(row.as_ref()),
                    name: row.map_or(0, |s| s.name),
                    hits,
                    alpha,
                }
            })
            .collect();
        w.sync(tree, &view);
        w
    }
}

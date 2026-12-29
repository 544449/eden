//! The effect monitor: the effect list and its icons, drawing an
//! `eden_client::effects::EffectList` the host keeps.
//!
//! One frame draws every icon in the client's grid
//! (`eden_client::effects::grid`, anchored away from the nearest screen
//! corner): each the skill bar's icon control ([`draw_skill_icon`]) in the
//! border for its skill type, at the icon's alpha (the blink, the 0.25 dim at
//! expiry).
//!
//! A timed icon carries a bar (a white rectangle tinted by skill type, 3 device
//! pixels high) 0.85 of the icon wide, centred, `0.04·h` from the edge snapped
//! to whole pixels, filled `remaining / total`. A press on an icon picks the
//! source of its highest-level buff, if it has one.
//!
//! The upkeep monitor (`SkillUpkeep`) is the same list over the controlled
//! agent's maintained buffs; Eden draws it with [`super::upkeep::UpkeepUi`] (its
//! order, pop and clicks), not here.
//!
//! Eden's divergences, recorded: the icons are drawn by the list frame, not
//! one by one. The bar sits near the icon's BOTTOM. Pending: the
//! link-modifier click (`CtoS` `0x22`; the stat icons' own alert too), the
//! windows' layout-file placement (the default HUD rects).
//!
//! The hard-mode buff ([`HARD_MODE_SKILL`]) has an icon of its own, not a
//! skill's: a picture of two cells ([`HARD_MODE_ART`]), the first while the
//! map's task ([`HardModeTask`]: its foes, or in an outpost its mission) is
//! open; the number of foes killed while some are left; and the bar of a timed
//! icon as wide as the share killed, red while the task is open, else gold.
//! Once the last foe dies it pops again. **OURS**: GWToolbox's "killed/total"
//! takes the number's place while it is on ([`EffectMonitor::set_vanquish`]).
//!
//! **The pop.** An icon that appears, or that a refresh moves to the end of its
//! sort group, grows out of its place over its neighbours and falls back
//! ([`pop_scale`], a panel's row lower: [`pop_scale_nested`]), as the upkeep
//! icons do; at an agent's first list all of them at once. Its picture alone
//! plays it: a skill icon's bar and the whole of the hard-mode icon's are
//! hidden meanwhile, the morale's and the minions' text stays under it. A pop
//! that runs is not begun again. **OURS**: the countdown and the counts are
//! hidden with the bar.
//!
//! The morale icon shows while `156`'s percent is not 100: 32745 above, 32746
//! below ([`MORALE_ART`]), its `%+i%%` text (centred across, bottom, one line,
//! text style 8) over the picture, after the hard-mode icon and before every
//! other.
//!
//! The minion icon ([`MINION_ART`]) shows while the agent controls minions
//! (`147`), after the morale icon and before the others; the count is drawn
//! as the morale's percent is. Both pictures are 56 texels of a 64-texel file
//! under the border of a plain skill icon (`draw_stat`); their text is
//! text style 8 on the monitor, style 0 in a panel's row.
//!
//! The tips ([`EffectMonitor::hovered`], drawn by the host): a skill icon's
//! is the shared skill tip at the effect's rank;
//! the hard-mode icon's tells its task ([`HardModeTask::tip`]); the morale
//! icon's is the controlled agent's text tip [`MORALE_TIP`], and the minion
//! icon's another ([`MINION_TIP`] with the count). Both are cleared while the
//! option "No skill tips on effect monitors" is set — the upkeep monitor's
//! tip is not (`super::upkeep`). Each icon places its tip by the list's anchor
//! bits ([`tip_placement`]).
//!
//! **OURS**: GWToolbox's `EffectsMonitorWidget` countdown on each timed
//! icon ([`EffectMonitor::set_countdown`], `super::widgets::countdown`), an Eden
//! feature, not client behaviour.
//!
//! Source: the countdown is transcribed from GWToolbox++ (`super::widgets::countdown`).

use eden_client::effects::{
    ANCHOR_LOWER, ANCHOR_RIGHT, EffectList, HARD_MODE_SKILL, HardModeTask, anchor,
    expiration_colour, grid, icon_art, vanquish_label,
};
use eden_client::skill::SkillId;
use eden_client::skillbar::SkillRows;
use eden_client::ui_strings::StringKey;

use super::skillbar::slot::draw_skill_icon;
use super::text::LayoutFlags;
use super::upkeep::{POP_SECONDS, pop_alpha, pop_scale, pop_scale_nested};
use super::widgets::countdown::{self, Format, StepCache};
use super::widgets::tooltip::{TipPlacement, side};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, Tree,
    Unit,
};

/// The default HUD rect: `Effects`, `0,0 312x104` locked `lt` at
/// 1024 × 768.
pub const HUD_RECT: Rect = Rect::new(0.0, 0.0, 312.0, 104.0);

/// What one icon draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconModel {
    /// The effect's skill (its tip's).
    pub skill: SkillId,
    /// The tip's rank: the highest entry's level.
    pub rank: i32,
    /// The skill icon's file id.
    pub icon: Option<u32>,
    /// The border cell (`eden_client::effects::border_cell`).
    pub border_cell: u32,
    /// The skill image's alpha, `0..=1`.
    pub alpha: f32,
    /// The expiration bar: its fill `0..=1` and colour.
    pub bar: Option<(f32, [u8; 4])>,
    /// What a press picks.
    pub source: Option<u32>,
    /// Seconds left on a timed icon (GWToolbox's countdown, **OURS**).
    pub remaining: Option<f32>,
    /// Its last pop's number (`eden_client::effects::EffectIcon::popped`).
    pub popped: u32,
}

/// The expiration bar: 0.85 of the icon wide, centred.
const BAR_WIDTH: f32 = 0.85;
/// Its offset from the icon's edge, a share of the height.
const BAR_OFFSET: f32 = 0.04;
/// The bar's native height, device pixels.
const BAR_PIXELS: f32 = 3.0;

/// The bar over `cell`, filled `fill`: centred, its BOTTOM edge `0.04h` above
/// the icon's bottom, snapped to whole pixels. The bar's ground is black to the
/// whole pixel, the filled part inside it by a pixel on every side.
fn draw_bar(out: &mut DrawList, cell: Rect, fill: f32, colour: [u8; 4], scale: &super::UiScale) {
    let px = 1.0 / scale.px_per_unit.max(f32::EPSILON);
    // To a whole pixel, or the one-pixel rims are not even.
    let whole = |v: Unit| px * (v / px).round();
    let x = whole(cell.x + cell.w * (1.0 - BAR_WIDTH) * 0.5);
    let w = whole(cell.w * BAR_WIDTH);
    let h = px * BAR_PIXELS;
    let y = whole(cell.bottom()) - px * (cell.h * BAR_OFFSET / px).floor() - h;
    super::skin::solid(out, Rect::new(x, y, w, h), scale, [0, 0, 0, 0xff]);
    let filled = whole((w - 2.0 * px) * fill);
    let bar = Rect::new(x + px, y + px, filled, h - 2.0 * px);
    super::skin::solid(out, bar, scale, colour);
}

/// The hard-mode icon's picture: two cells, the task open and not.
pub const HARD_MODE_ART: u32 = 293_028;
/// A cell of it, texels.
const HARD_MODE_CELL: [u32; 2] = [56, 56];
/// The whole of it, texels.
const HARD_MODE_SHEET: [u32; 2] = [128, 64];
/// The hard-mode bar's colour while the task is open.
const TASK_OPEN: [u8; 4] = [0xcc, 0x00, 0x00, 0xff];
/// And otherwise.
const TASK_DONE: [u8; 4] = [0xcc, 0xaa, 0x00, 0xff];
/// The right edge of the number of foes killed, a share of the icon's width.
const KILLED_RIGHT: f32 = 0.89;
/// Its bottom edge above the icon's, a share of the height.
const KILLED_BOTTOM: f32 = 0.125;
/// Its text cache key band (OURS).
const KILLED_TEXT_KEY: u32 = 0x2000_0000;

/// The morale icon's two images: the boost (32745) and the penalty (32746).
/// Above 100 shows the boost; the text is `"%+i%%"` of `percent − 100`.
pub const MORALE_ART: [u32; 2] = [32_745, 32_746];
/// No morale: there is no icon.
pub const MORALE_NONE: u32 = 100;
/// The text cache key band for the morale label (OURS).
const MORALE_TEXT_KEY: u32 = 0x4000_0000;
/// The minion icon's picture.
pub const MINION_ART: u32 = 193_167;
/// The text cache key band for the minion count (OURS).
const MINION_TEXT_KEY: u32 = 0x6000_0000;
/// The morale and minion texts' style on the monitor; in a panel's row it is
/// the default one.
const STAT_TEXT_STYLE: u32 = 8;
/// The part of a stat picture's file that is drawn, texels.
const STAT_CELL: [u32; 2] = [56, 56];
/// The whole file.
const STAT_SHEET: [u32; 2] = [64, 64];
/// The borders the client lays over a composed icon: 4 × 2 cells, the first
/// the plain skill border.
pub const ICON_OVERLAYS: u32 = 104_946;
/// Its size, texels.
const OVERLAY_SHEET: [u32; 2] = [256, 128];
/// The stat text's layout: centred across, at the bottom of the icon, one
/// line.
const STAT_TEXT_FLAGS: LayoutFlags =
    LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::BOTTOM | LayoutFlags::NO_WRAP);

/// The list frame: its icons in display order.
#[derive(Debug, Default)]
pub struct EffectListFrame {
    icons: Vec<IconModel>,
    /// The agent's morale percent when not 100.
    morale: Option<u32>,
    /// How many minions the agent controls; 0 has no icon.
    minions: u32,
    /// The last pops' numbers of the morale icon and of the minion icon.
    stat_popped: [u32; 2],
    /// Every cell's last pop.
    pops: Vec<Pop>,
    /// The monitor's own list, whose stat texts are the larger style.
    monitor: bool,
    /// GWToolbox's duration countdown, when on (**OURS**).
    countdown: Option<Format>,
    /// The countdown's colours.
    colours: countdown::OverlayColours,
    /// GWToolbox's `BountyKillTrackerWidget` counts, by
    /// skill id, and their text size (px); empty when off.
    /// And their colours.
    kills: Vec<(SkillId, u32)>,
    kills_px: u32,
    kills_colours: countdown::OverlayColours,
    /// The foes killed on this map and those left.
    vanquish: (u32, u32),
    /// What hard mode has to be done on this map.
    hard_mode: HardModeTask,
    /// The text size (px) of GWToolbox's vanquish counter; `None` while off.
    counter_px: Option<u32>,
    steps: StepCache,
    /// The anchor bits the last draw laid the grid out by: the hit test
    /// ([`Control::hit_test`]) has no screen to work them out. `None`
    /// before the first draw.
    drawn_anchor: std::cell::Cell<Option<u32>>,
}

/// Which cell of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CellKey {
    /// A skill's icon.
    Skill(SkillId),
    /// The morale icon.
    Morale,
    /// The minion icon.
    Minions,
}

/// A cell's last pop.
#[derive(Clone, Copy, Debug)]
struct Pop {
    cell: CellKey,
    /// Its number in the list: another is another pop.
    number: u32,
    /// Seconds into it; `None` once it is over.
    at: Option<f32>,
}

/// One cell of the list.
#[derive(Clone, Copy, Debug)]
enum Entry<'a> {
    /// An effect's icon.
    Icon(&'a IconModel),
    /// The morale icon, with the percent.
    Morale(u32),
    /// The minion icon, with the count.
    Minions(u32),
}

impl Entry<'_> {
    /// Which cell it is.
    const fn cell(self) -> CellKey {
        match self {
            Self::Icon(m) => CellKey::Skill(m.skill),
            Self::Morale(_) => CellKey::Morale,
            Self::Minions(_) => CellKey::Minions,
        }
    }
}

impl EffectListFrame {
    /// The cells in display order: the hard-mode icon, the morale icon, the
    /// minion icon, the others.
    fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        let hard = |i: &&IconModel| i.skill == HARD_MODE_SKILL;
        let first = self.icons.iter().take_while(hard);
        let rest = self.icons.iter().skip_while(hard);
        first
            .map(Entry::Icon)
            .chain(self.morale.map(Entry::Morale))
            .chain((self.minions != 0).then_some(Entry::Minions(self.minions)))
            .chain(rest.map(Entry::Icon))
    }

    /// The pops brought level with the list's icons: one begins where the
    /// number is another, unless one runs there.
    fn follow_pops(&mut self) {
        let [morale, minions] = self.stat_popped;
        let now: Vec<(CellKey, u32)> = self
            .entries()
            .map(|e| match e {
                Entry::Icon(m) => (e.cell(), m.popped),
                Entry::Morale(_) => (e.cell(), morale),
                Entry::Minions(_) => (e.cell(), minions),
            })
            .collect();
        let old = std::mem::take(&mut self.pops);
        self.pops = now
            .into_iter()
            .map(|(cell, number)| {
                let last = old.iter().find(|p| p.cell == cell);
                let at = match last {
                    Some(p) if p.number == number => p.at,
                    Some(p) => p.at.or(Some(0.0)),
                    None => Some(0.0),
                };
                Pop { cell, number, at }
            })
            .collect();
    }

    /// The foes killed on this map, those left, and the map's task. The
    /// hard-mode icon pops when the last foe is killed.
    fn set_foes(&mut self, counts: (u32, u32), task: HardModeTask) {
        let done = counts.0 != 0 && counts.1 == 0;
        if done && counts != self.vanquish {
            let hard = CellKey::Skill(HARD_MODE_SKILL);
            if let Some(p) = self.pops.iter_mut().find(|p| p.cell == hard) {
                p.at = p.at.or(Some(0.0));
            }
        }
        self.vanquish = counts;
        self.hard_mode = task;
    }

    /// `cell`'s picture `at` seconds into its pop: where it is, and its tint.
    fn popping(&self, cell: Rect, at: f32) -> (Rect, [u8; 4]) {
        let scale = if self.monitor {
            pop_scale(at)
        } else {
            pop_scale_nested(at)
        };
        let [w, h] = [cell.w * scale, cell.h * scale];
        let x = cell.x + (cell.w - w) * 0.5;
        let y = cell.y + (cell.h - h) * 0.5;
        let tint = [0xff, 0xff, 0xff, alpha_byte(pop_alpha(at))];
        (Rect::new(x, y, w, h), tint)
    }

    /// The hard-mode icon (module docs), its number or GWToolbox's counter
    /// above its bar; its picture alone `at` seconds into a pop.
    fn draw_hard_mode(
        &self,
        view: &FrameView<'_>,
        cell: Rect,
        tint: [u8; 4],
        at: Option<f32>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let (killed, left) = self.vanquish;
        let open = self.hard_mode.open(left);
        let picture = super::skin::ImageCell {
            index: u32::from(!open),
            cell: HARD_MODE_CELL,
            sheet: HARD_MODE_SHEET,
        };
        let (rect, tint) = at.map_or((cell, tint), |at| self.popping(cell, at));
        super::skin::image(
            out,
            res,
            HARD_MODE_ART,
            Some(picture),
            rect,
            view.scale,
            tint,
            super::Blend::Alpha,
        );
        if at.is_some() {
            return;
        }
        let above = Rect::new(cell.x, cell.y, cell.w, cell.h * (1.0 - KILLED_BOTTOM));
        let counter = self.counter_px.zip(vanquish_label(killed, left));
        if let Some((px, label)) = counter {
            countdown::draw_effect(
                out,
                res,
                view,
                above,
                &(label, KILLED_TEXT_KEY | killed),
                px,
                Some(&self.colours),
                &self.steps,
            );
        } else if left != 0 {
            let rich = eden_client::ui_art::RichText::from_text(&killed.to_string());
            let mut req = super::text::TextRequest {
                text: &rich,
                rect: above,
                style: super::text::DEFAULT_STYLE,
                extra_effects: super::text::effect::OUTLINE,
                colour: Some([0xff; 4]),
                flags: LayoutFlags(LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &[],
                frame: view.id,
                generation: KILLED_TEXT_KEY | killed,
            };
            let [w, h] = super::text::measure(res, &req, view.scale);
            req.rect = Rect::new(cell.x + cell.w * KILLED_RIGHT - w, above.bottom() - h, w, h);
            let _ = super::text::frame_text(out, res, &req, view);
        }
        let total = f64::from(killed) + f64::from(left);
        if total > 0.0 {
            #[allow(clippy::cast_possible_truncation, reason = "a share, 0..=1")]
            let share = (f64::from(killed) / total) as f32;
            let colour = if open { TASK_OPEN } else { TASK_DONE };
            draw_bar(out, cell, share, colour, view.scale);
        }
    }

    /// The morale or minion icon: the picture `art`, the plain skill border
    /// over it, and `text` with its cache key, centred at the bottom on one
    /// line; `at` seconds into a pop the picture is over the text.
    #[allow(clippy::too_many_arguments, reason = "one drawing call")]
    fn draw_stat(
        &self,
        view: &FrameView<'_>,
        cell: Rect,
        art: u32,
        text: &(String, u32),
        at: Option<f32>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        if at.is_some() {
            self.draw_stat_text(view, cell, text, out, res);
        }
        let (rect, tint) = at.map_or((cell, [0xff; 4]), |at| self.popping(cell, at));
        for (file, sheet) in [(art, STAT_SHEET), (ICON_OVERLAYS, OVERLAY_SHEET)] {
            let part = super::skin::ImageCell {
                index: 0,
                cell: STAT_CELL,
                sheet,
            };
            super::skin::image(
                out,
                res,
                file,
                Some(part),
                rect,
                view.scale,
                tint,
                super::Blend::Alpha,
            );
        }
        if at.is_none() {
            self.draw_stat_text(view, cell, text, out, res);
        }
    }

    /// A stat icon's text.
    fn draw_stat_text(
        &self,
        view: &FrameView<'_>,
        cell: Rect,
        text: &(String, u32),
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let rich = eden_client::ui_art::RichText::from_text(&text.0);
        let req = super::text::TextRequest {
            text: &rich,
            rect: cell,
            style: if self.monitor {
                STAT_TEXT_STYLE
            } else {
                super::text::DEFAULT_STYLE
            },
            extra_effects: 0,
            colour: None,
            flags: STAT_TEXT_FLAGS,
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: text.1,
        };
        let _ = super::text::frame_text(out, res, &req, view);
    }

    /// How many icons it draws (the morale and minion icons included).
    #[must_use]
    pub fn len(&self) -> usize {
        self.icons
            .len()
            .saturating_add(usize::from(self.morale.is_some()))
            .saturating_add(usize::from(self.minions != 0))
    }

    /// Whether it draws nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether frame-local `local` in a `size` frame is on a cell: only the
    /// icons take the pointer; the list's empty rest lets a press reach the
    /// world. Before the first draw the grid's side is not known: the whole
    /// frame.
    fn on_cell(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        let Some(bits) = self.drawn_anchor.get() else {
            return true;
        };
        grid(size[0], size[1], self.len(), bits)
            .into_iter()
            .any(|[x, y, w, h]| Rect::new(x, y, w, h).hit(local))
    }

    /// The icon under `local` (frame-local), in a `w`×`h` frame.
    fn icon_at(&self, view: &FrameView<'_>, local: [Unit; 2]) -> Option<&IconModel> {
        let r = view.rect;
        let centre = [r.x + r.w / 2.0, r.y + r.h / 2.0];
        let bits = anchor(centre, view.scale.screen);
        let (entry, _) = self
            .entries()
            .zip(grid(r.w, r.h, self.len(), bits))
            .find(|(_, [x, y, w, h])| Rect::new(*x, *y, *w, *h).hit(local))?;
        match entry {
            Entry::Icon(icon) => Some(icon),
            Entry::Morale(_) | Entry::Minions(_) => None,
        }
    }

    /// The tip of the cell under `p` (absolute) in the frame at `r` on a
    /// `screen`: a stat icon's or a skill icon's, with the cell
    /// (absolute) and the placement every icon takes from the anchor bits.
    #[allow(clippy::many_single_char_names, reason = "rect maths")]
    fn tip_at(&self, r: Rect, screen: [Unit; 2], p: [Unit; 2]) -> Option<HoveredEffect> {
        let centre = [r.x + r.w / 2.0, r.y + r.h / 2.0];
        let bits = anchor(centre, screen);
        let placement = tip_placement(bits, r.w < r.h);
        let local = [p[0] - r.x, p[1] - r.y];
        let (entry, [x, y, w, h]) = self
            .entries()
            .zip(grid(r.w, r.h, self.len(), bits))
            .find(|(_, [x, y, w, h])| Rect::new(*x, *y, *w, *h).hit(local))?;
        let cell = Rect::new(r.x + x, r.y + y, w, h);
        Some(match entry {
            Entry::Morale(percent) => HoveredEffect::Stat {
                text: StringKey::Id(if percent <= MORALE_NONE {
                    MORALE_TIP[1]
                } else {
                    MORALE_TIP[0]
                }),
                cell,
                placement,
            },
            Entry::Minions(count) => HoveredEffect::Stat {
                text: StringKey::numbered(MINION_TIP, &[count])?,
                cell,
                placement,
            },
            Entry::Icon(m) if m.skill == HARD_MODE_SKILL => HoveredEffect::Stat {
                text: self.hard_mode.tip(self.vanquish.0, self.vanquish.1)?,
                cell,
                placement,
            },
            Entry::Icon(m) => HoveredEffect::Skill {
                skill: m.skill,
                rank: m.rank,
                cell,
                placement,
            },
        })
    }
}

/// The morale tip's text for the controlled agent: a boost
/// (`percent > 100`) `0xc545`, a penalty `0xc547`. Another agent's would be
/// `0xc544` / `0xc546` with its name (`%str10%`), which the monitor never
/// shows.
pub const MORALE_TIP: [u32; 2] = [0xc545, 0xc547];
/// The minion tip's text for the controlled agent, the count its `%num1%`.
/// Another agent's would be `0xc542` with its name.
pub const MINION_TIP: u32 = 0xc543;

/// What the pointer is over on the monitor, for its tip (module docs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HoveredEffect {
    /// A skill icon: the skill tip at `rank`.
    Skill {
        /// The effect's skill.
        skill: SkillId,
        /// The tip's rank.
        rank: i32,
        /// The icon's cell, absolute frame units: the tip's owner.
        cell: Rect,
        /// The tip's placement ([`tip_placement`]).
        placement: TipPlacement,
    },
    /// The hard-mode, the morale or the minion icon: the text tip `text`.
    Stat {
        /// The client string ([`HardModeTask::tip`], [`MORALE_TIP`],
        /// [`MINION_TIP`]).
        text: StringKey,
        /// The icon's cell, absolute frame units.
        cell: Rect,
        /// The tip's placement.
        placement: TipPlacement,
    },
}

/// The tip placement (skill, upkeep and stat icons): the list's anchor bits
/// into the tip's anchor and pivot ([`side`] bits). A row (`vertical` false):
/// the tip's side edge on the icon's same side edge — the left edges in the
/// screen's right half, else the right edges — and the tip above the icon in
/// the lower half, else below. A column: the tip beside the icon, away from the
/// right-half edge, tops (lower half) or bottoms level.
pub fn tip_placement(bits: u32, vertical: bool) -> TipPlacement {
    let right = bits & ANCHOR_RIGHT != 0;
    let lower = bits & ANCHOR_LOWER != 0;
    let (ax, px) = match (vertical, right) {
        (false, true) => (side::LEFT, side::LEFT),
        (false, false) => (side::RIGHT, side::RIGHT),
        (true, true) => (side::LEFT, side::RIGHT),
        (true, false) => (side::RIGHT, side::LEFT),
    };
    let (ay, py) = match (vertical, lower) {
        (false, true) => (side::TOP, side::BOTTOM),
        (false, false) => (side::BOTTOM, side::TOP),
        (true, true) => (side::TOP, side::TOP),
        (true, false) => (side::BOTTOM, side::BOTTOM),
    };
    TipPlacement {
        anchor: ax | ay,
        pivot: px | py,
        offset: [0.0, 0.0],
    }
}

impl Control for EffectListFrame {
    fn kind(&self) -> &'static str {
        "effect_list"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let centre = [r.x + r.w / 2.0, r.y + r.h / 2.0];
        let screen = view.scale.screen;
        let bits = anchor(centre, screen);
        self.drawn_anchor.set(Some(bits));
        // The last to pop is over the others.
        let mut cells: Vec<_> = self
            .entries()
            .zip(grid(r.w, r.h, self.len(), bits))
            .map(|(e, cell)| (self.pops.iter().find(|p| p.cell == e.cell()), e, cell))
            .collect();
        cells.sort_by_key(|(pop, ..)| pop.map_or(0, |p| p.number));
        for (pop, entry, [x, y, w, h]) in cells {
            let cell = Rect::new(r.x + x, r.y + y, w, h);
            let at = pop.and_then(|p| p.at);
            let m = match entry {
                Entry::Icon(m) => m,
                Entry::Morale(percent) => {
                    // `%+i%%`: the boost or penalty over 100.
                    let delta = i64::from(percent).saturating_sub(i64::from(MORALE_NONE));
                    #[allow(
                        clippy::indexing_slicing,
                        reason = "a bool index into the 2-entry table"
                    )]
                    let art = MORALE_ART[usize::from(percent < MORALE_NONE)];
                    let text = (format!("{delta:+}%"), MORALE_TEXT_KEY | percent);
                    self.draw_stat(view, cell, art, &text, at, out, res);
                    continue;
                }
                Entry::Minions(count) => {
                    let text = (count.to_string(), MINION_TEXT_KEY | count);
                    self.draw_stat(view, cell, MINION_ART, &text, at, out, res);
                    continue;
                }
            };
            let tint = [0xff, 0xff, 0xff, alpha_byte(m.alpha)];
            if m.skill == HARD_MODE_SKILL {
                self.draw_hard_mode(view, cell, tint, at, out, res);
                continue;
            }
            if let Some(at) = at {
                let (rect, tint) = self.popping(cell, at);
                draw_skill_icon(m.icon, m.border_cell, rect, tint, out, res, view.scale);
                continue;
            }
            draw_skill_icon(m.icon, m.border_cell, cell, tint, out, res, view.scale);
            if let Some((fill, colour)) = m.bar {
                draw_bar(out, cell, fill, colour, view.scale);
            }
            if let Some((label, px)) = self
                .countdown
                .zip(m.remaining)
                .and_then(|(f, s)| Some((f.text(countdown::ms_of(s))?, f.text_px)))
            {
                countdown::draw_effect(
                    out,
                    res,
                    view,
                    cell,
                    &label,
                    px,
                    Some(&self.colours),
                    &self.steps,
                );
            }
            // `DrawTextOverlay` on the bounty's icon: the count at its
            // bottom-right over a box, shrunk while wider than the icon, as the
            // countdown's.
            if let Some(&(_, n)) = self.kills.iter().find(|(s, _)| *s == m.skill) {
                let label = (n.to_string(), n);
                countdown::draw_effect(
                    out,
                    res,
                    view,
                    cell,
                    &label,
                    self.kills_px,
                    Some(&self.kills_colours),
                    &self.steps,
                );
            }
        }
    }

    fn hit_test(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        self.on_cell(local, size)
    }

    /// The pops run, and end at [`POP_SECONDS`].
    fn advance(&mut self, _view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        for p in &mut self.pops {
            p.at = p.at.map(|t| t + dt.max(0.0)).filter(|&t| t < POP_SECONDS);
        }
        None
    }

    fn next_tick(&self) -> Option<f32> {
        self.pops.iter().any(|p| p.at.is_some()).then_some(0.0)
    }

    /// A press on an icon picks its source.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press(local) = ev else {
            return None;
        };
        let agent = self.icon_at(view, local)?.source?;
        Some(Notify::SelectAgent { agent })
    }
}

/// An alpha `0..=1` as the tint's byte.
fn alpha_byte(alpha: f32) -> u8 {
    /// The byte's full scale.
    const FULL: f32 = 255.0;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255"
    )]
    let byte = (alpha.clamp(0.0, 1.0) * FULL).round() as u8;
    byte
}

/// A nested effect row's native size for `icons` icons of side `icon`,
/// given its owner's `width` and no height: square cells of `icon` (no wider
/// than `width`, at least 1), as many to a line as fit; as wide as the icons
/// of the longest line, as tall as the lines; nothing while empty.
#[must_use]
pub fn row_size(icons: usize, width: Unit, icon: Unit) -> [Unit; 2] {
    let cell = width.min(icon).max(1.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a frame's width over a cell: a small whole count"
    )]
    let per_line = ((width / cell).floor().max(1.0) as usize).max(1);
    let lines = icons.div_ceil(per_line);
    #[allow(clippy::cast_precision_loss, reason = "a handful of icons")]
    let size = [icons.min(per_line) as Unit * cell, lines as Unit * cell];
    size
}

/// Re-projects `list` into the effect list frame `frame` (the monitor's, or
/// another frame of the same class: a pet panel's row).
pub fn sync_list(tree: &mut Tree, frame: FrameId, list: &EffectList, rows: &dyn SkillRows) {
    let icons = list
        .icons()
        .iter()
        .map(|i| {
            let row = rows.row(i.skill);
            let (icon, border_cell) = icon_art(rows, i.skill, row.as_ref(), list.hd_ui);
            IconModel {
                skill: i.skill,
                rank: i.rank,
                icon,
                border_cell,
                alpha: i.alpha,
                bar: i.bar().map(|f| (f, expiration_colour(row.as_ref()))),
                source: i.source().map(|a| a.0),
                remaining: i.remaining(),
                popped: i.popped(),
            }
        })
        .collect();
    if let Some(f) = tree.control_mut::<EffectListFrame>(frame) {
        f.icons = icons;
        f.morale = list.morale;
        f.minions = list.minions;
        f.stat_popped = list.stat_popped();
        f.follow_pops();
        f.set_foes(list.vanquish, list.hard_mode);
    }
}

/// Ends the pops of the effect list `frame`: a still picture has no clock.
pub fn end_pops(tree: &mut Tree, frame: FrameId) {
    if let Some(f) = tree.control_mut::<EffectListFrame>(frame) {
        for p in &mut f.pops {
            p.at = None;
        }
    }
}

/// The open monitor.
#[derive(Debug)]
pub struct EffectMonitor {
    /// The list frame.
    pub frame: FrameId,
}

impl EffectMonitor {
    /// Opens the monitor at its HUD rect under the root.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let frame = tree.add(
            root,
            FrameSpec::new(
                HUD_RECT,
                Box::new(EffectListFrame {
                    monitor: true,
                    ..EffectListFrame::default()
                }),
            ),
        );
        tree.set_identity(frame, None, Some("Effects"));
        // Its saved row.
        tree.set_hud_key(frame, super::layout::hud::EFFECTS);
        Self { frame }
    }

    /// Re-projects `list` (the skill table names each icon's art).
    pub fn sync(&self, tree: &mut Tree, list: &EffectList, rows: &dyn SkillRows) {
        sync_list(tree, self.frame, list, rows);
    }

    /// The tip the pointer asks for: the monitor's frame is the one under
    /// it. `no_tips` ("No skill tips on effect monitors"): every icon's tip
    /// cleared.
    pub fn hovered(&self, tree: &mut Tree, no_tips: bool) -> Option<HoveredEffect> {
        if no_tips || tree.hovered() != Some(self.frame) {
            return None;
        }
        let p = tree.pointer()?;
        let r = tree.abs_rect(self.frame)?;
        let screen = tree.scale().screen;
        tree.control_mut::<EffectListFrame>(self.frame)?
            .tip_at(r, screen, p)
    }

    /// GWToolbox's duration countdown (`EffectsMonitorWidget`, **OURS**):
    /// `None` off; in `colours` (its "Text
    /// color", "Text shadow", "Effect duration background"), the vanquish
    /// counter's too.
    pub fn set_countdown(
        &self,
        tree: &mut Tree,
        format: Option<Format>,
        colours: countdown::OverlayColours,
    ) {
        if let Some(frame) = tree.control_mut::<EffectListFrame>(self.frame) {
            frame.countdown = format;
            frame.colours = colours;
        }
    }

    /// The bounty kill counts to draw on their icons
    /// (GWToolbox's `BountyKillTrackerWidget`), `text_px` tall in
    /// `colours`; empty draws none.
    pub fn set_kills(
        &self,
        tree: &mut Tree,
        kills: Vec<(SkillId, u32)>,
        text_px: u32,
        colours: countdown::OverlayColours,
    ) {
        if let Some(frame) = tree.control_mut::<EffectListFrame>(self.frame) {
            frame.kills = kills;
            frame.kills_px = text_px;
            frame.kills_colours = colours;
        }
    }

    /// The foes killed on this map and those left, and the map's `task`, for
    /// the hard-mode icon. `counter_px` puts GWToolbox's "killed/total"
    /// (`eden_client::effects::vanquish_label`), so many px tall, in the place
    /// of the client's number (**OURS**).
    pub fn set_vanquish(
        &self,
        tree: &mut Tree,
        counts: (u32, u32),
        task: HardModeTask,
        counter_px: Option<u32>,
    ) {
        if let Some(frame) = tree.control_mut::<EffectListFrame>(self.frame) {
            frame.set_foes(counts, task);
            frame.counter_px = counter_px;
        }
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

/// `[GmView] SkillUpkeep`'s size (`304,658,416,32,b`; the upkeep monitor is
/// [`super::upkeep::UpkeepUi`]).
pub const UPKEEP_SIZE: [Unit; 2] = [416.0, 32.0];
/// Its top's distance from the screen's bottom (768 − 658).
pub const UPKEEP_FROM_BOTTOM: Unit = 110.0;

/// The cell side the monitor draws at (for a caller sizing it).
pub const CELL: Unit = eden_client::effects::ICON_SIZE;

#[cfg(test)]
mod hard_mode_tests;
#[cfg(test)]
mod pop_tests;
#[cfg(test)]
mod stat_tests;

#[cfg(test)]
mod side_tests {
    #![allow(clippy::float_cmp, reason = "whole units, compared exactly")]

    use super::super::layout::{FramePosition, frame_flags};
    use super::super::scale::{ScaleInputs, UiScaleLevel};
    use super::{EffectListFrame, EffectMonitor, HoveredEffect, IconModel};
    use crate::game::{GameInput, Rect, Tree, UiScale};

    /// The first icon's cell with the monitor at `x` (units), the pointer
    /// walked over every cell of its top row.
    fn first_cell(tree: &mut Tree, m: &EffectMonitor, x: f32) -> Option<Rect> {
        let screen = tree.scale().screen;
        let r = tree.abs_rect(m.frame)?;
        let at = Rect::new(x, 100.0, r.w, r.h);
        tree.set_position(
            m.frame,
            FramePosition::from_rect(at, screen, frame_flags::LEFT | frame_flags::TOP),
        );
        let r = tree.abs_rect(m.frame)?;
        let k = tree.scale().px_per_unit;
        let cell = super::CELL;
        let mut cx = r.x + cell / 2.0;
        while cx < r.right() {
            let _ = tree.input(GameInput::PointerMoved([cx * k, (r.y + cell / 2.0) * k]));
            if let Some(HoveredEffect::Skill { skill, cell, .. }) = m.hovered(tree, false)
                && skill.0 == 1
            {
                return Some(cell);
            }
            cx += cell;
        }
        None
    }

    /// Only the icons take the pointer once drawn: a press on the list's
    /// empty rest reaches what lies under it (the world). The frame on the
    /// right half grows from its right edge, so its left end is empty.
    /// Fails if `hit_test` stays the whole frame.
    #[test]
    fn only_the_icons_take_the_pointer() {
        use super::Control;
        let scale = *crate::game::test_support::tree([1600, 900]).scale();
        let mut res = crate::game::test_support::resources();
        let frame = EffectListFrame {
            icons: vec![IconModel {
                skill: eden_client::skill::SkillId(1),
                rank: 0,
                icon: None,
                border_cell: 0,
                alpha: 1.0,
                bar: None,
                source: None,
                remaining: None,
                popped: 0,
            }],
            ..EffectListFrame::default()
        };
        let size = [super::HUD_RECT.w, super::HUD_RECT.h];
        assert!(frame.hit_test([2.0, 2.0], size), "before a draw: the frame");
        let at = Rect::new(1200.0, 700.0, size[0], size[1]);
        let view = crate::game::FrameView::new(crate::game::FrameId(1), at, &scale);
        let mut out = crate::game::DrawList::new(scale.to_device(at));
        frame.draw(&view, &mut out, &mut res);
        assert!(!frame.hit_test([2.0, 2.0], size), "the empty left end");
        assert!(
            frame.hit_test([size[0] - 2.0, size[1] - 2.0], size),
            "the icon"
        );
    }

    /// The monitor justifies its icons by the screen half its centre is on:
    /// the first icon at the left edge in the left half, at the right edge
    /// in the right half, at two interface sizes.
    #[test]
    fn icons_grow_from_the_side_of_the_screen() {
        for level in [UiScaleLevel::Normal, UiScaleLevel::Level4] {
            let mut tree = Tree::new(UiScale::new(
                ScaleInputs::desktop(level),
                &crate::game::test_support::heights(),
                [1600, 900],
            ));
            let m = EffectMonitor::open(&mut tree);
            let icon = |skill| IconModel {
                skill: eden_client::skill::SkillId(skill),
                rank: 0,
                icon: None,
                border_cell: 0,
                alpha: 1.0,
                bar: None,
                source: None,
                remaining: None,
                popped: 0,
            };
            if let Some(f) = tree.control_mut::<EffectListFrame>(m.frame) {
                f.icons = vec![icon(1), icon(2), icon(3)];
            }
            let screen = tree.scale().screen;
            let w = super::HUD_RECT.w;
            let left = first_cell(&mut tree, &m, 10.0).expect("left: the first icon");
            assert_eq!(left.x, 10.0, "{level:?} left half: from the left edge");
            let x = screen[0] - w - 10.0;
            let right = first_cell(&mut tree, &m, x).expect("right: the first icon");
            assert_eq!(
                right.right(),
                x + w,
                "{level:?} right half: from the right edge"
            );
        }
    }
}

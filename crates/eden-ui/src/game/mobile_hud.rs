//! The mobile interface's HUD placement: where each HUD piece goes when the
//! "Use Mobile Interface" option was on at the map load. The pieces are placed
//! anew on every HUD resize, not by the forms file.
//!
//! The sums here have `y` up from the bottom left, and [`Area::flip`] turns
//! each rect once.

pub mod flags;
pub mod menu;
pub mod stick;
pub mod stick_frame;
pub mod thumbs;

use super::layout::hud;
use super::{Rect, Unit, WindowKey};

/// The margin around the screen and between the groups, a share of the width.
pub const MARGIN: f32 = 0.014_648_437_5;
/// The bottom centre column's width, a share of the width.
const COLUMN: f32 = 0.22;
/// The column's first row: its height above the bottom edge.
const COLUMN_BOTTOM: Unit = 4.0;
/// The inset of the bars from the column's sides.
const BAR_INSET: Unit = 5.0;
/// The height of the experience, health and energy bars.
const BAR_HEIGHT: Unit = 20.0;
/// The step from one row of bars to the next.
const BAR_STEP: Unit = 25.0;
/// The gap above the target and above the skill monitor.
const COLUMN_GAP: Unit = 5.0;
/// The target's height.
const TARGET_HEIGHT: Unit = 32.0;
/// The skill monitor's height.
const MONITOR_HEIGHT: Unit = 40.0;
/// The upkeep's height: two rows of 52 with 4 between.
const UPKEEP_HEIGHT: Unit = 108.0;
/// The action cluster's share of the height, less one margin.
const CLUSTER_HEIGHT: f32 = 0.5;
/// The most the action cluster may measure, inches.
const CLUSTER_MAX_INCHES: f32 = 3.0;
/// The cluster's height in steps: the unit of the pieces around it.
const CLUSTER_STEPS: f32 = 10.0;
/// The party list's width in steps, in an outpost and elsewhere.
const PARTY_STEPS: [f32; 2] = [9.5, 7.75];
/// The label and autorun buttons' side, steps.
const BUTTON_STEPS: f32 = 2.0;
/// The weapon sets' width and height, steps.
const WEAPON_STEPS: [f32; 2] = [10.0, 2.5];
/// The chat's inset from the margins.
const CHAT_INSET: Unit = 5.0;
/// The compass's height: the smaller of these shares of the width and height.
const COMPASS_SHARE: [f32; 2] = [0.25, 0.45];
/// The most the compass may measure, inches.
const COMPASS_MAX_INCHES: f32 = 2.25;
/// How far the compass reaches past the left edge, a share of its height.
const COMPASS_OVERHANG: f32 = 0.1;
/// The mission progress' height.
const PROGRESS_HEIGHT: Unit = 48.0;
/// The menu button's side.
const MENU_SIDE: Unit = 48.0;
/// An NPC dialogue's height, a share of the height (110 of 768).
const DIALOGUE: f32 = 0.143_229_17;
/// The second dialogue's drop below the menu button, in dialogue heights.
const DIALOGUE_DROP: f32 = 1.2;
/// The effects' inset from the top and from the party list.
const EFFECTS_INSET: Unit = 20.0;
/// The effects' height.
const EFFECTS_HEIGHT: Unit = 51.2;
/// The effects' left edge past the margin, a share of the height.
const EFFECTS_LEFT: f32 = 0.25;
/// The Enter Mission button's width, a share of the width.
const MISSION_WIDTH: f32 = 0.16;
/// The hint's size.
const HINT_SIZE: [Unit; 2] = [250.0, 200.0];
/// The Enter Mission frame's row in the window table.
pub const PARTY_MISSION: WindowKey = WindowKey(0x15);

/// What the placement depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobileInput {
    /// The HUD's size, frame units.
    pub size: [Unit; 2],
    /// Frame units in one inch of the screen.
    pub units_per_inch: Unit,
    /// The map is an outpost.
    pub outpost: bool,
    /// The party list is open.
    pub party: bool,
    /// The action cluster form's width over its height; `None` without one.
    pub cluster_aspect: Option<f32>,
    /// The compass's width over its height.
    pub compass_aspect: f32,
    /// The task tracker's own size.
    pub tracker: [Unit; 2],
    /// The Enter Mission button's own height.
    pub mission_height: Unit,
}

/// Where everything goes, top-down frame units.
#[derive(Clone, Debug, PartialEq)]
pub struct MobilePlaces {
    /// The pieces with a row in the window table.
    pub keyed: Vec<(WindowKey, Rect)>,
    /// The action cluster.
    pub cluster: Option<Rect>,
    /// The four weapon sets, side by side.
    pub weapons: Rect,
    /// The autorun button.
    pub autorun: Rect,
    /// The name label button.
    pub labels: Rect,
    /// The menu button.
    pub menu: Rect,
}

/// The HUD's area: sums with `y` up from the bottom left.
#[derive(Clone, Copy)]
struct Area {
    width: Unit,
    height: Unit,
}

impl Area {
    /// The top-down rect of the bottom-up `pos` with `size`.
    fn flip(self, pos: [Unit; 2], size: [Unit; 2]) -> Rect {
        let [w, h] = size;
        Rect::new(pos[0], self.height - pos[1] - h, w.max(0.0), h.max(0.0))
    }

    /// The margin on every side.
    fn margin(self) -> Unit {
        self.width * MARGIN
    }

    /// The right margin's edge.
    fn right(self) -> Unit {
        self.width - self.margin()
    }

    /// The top margin's edge.
    fn top(self) -> Unit {
        self.height - self.margin()
    }

    /// The bottom centre column's left and right edges.
    fn column(self) -> [Unit; 2] {
        let column = self.width * COLUMN;
        let left = (self.width - column) * 0.5;
        [left, left + column]
    }
}

/// Every piece's place (module docs).
#[must_use]
pub fn place(input: &MobileInput) -> MobilePlaces {
    let [width, height] = input.size;
    let area = Area { width, height };
    let mut keyed = vec![(
        hud::HINT,
        area.flip(
            [(width - HINT_SIZE[0]) * 0.5, area.top() - HINT_SIZE[1]],
            HINT_SIZE,
        ),
    )];
    column(area, &mut keyed);

    // The right side: the cluster, the party list above it.
    let margin = area.margin();
    let cluster = cluster_size(area, input);
    let space = height * CLUSTER_HEIGHT - margin;
    let step = cluster.map_or(space, |[_, high]| high) / CLUSTER_STEPS;
    let party_left = if input.party {
        let [outpost, elsewhere] = PARTY_STEPS;
        let wide = step * if input.outpost { outpost } else { elsewhere };
        let bottom = margin + cluster.map_or(0.0, |[_, high]| high) + margin;
        let left = area.right() - step * 0.5 - wide;
        keyed.push((
            super::party::WINDOW_KEY,
            area.flip([left, bottom], [wide, area.top() - bottom]),
        ));
        left
    } else {
        area.right()
    };

    let compass_right = left_side(area, input, &mut keyed);
    top_side(area, input, [compass_right, party_left], &mut keyed);

    // The buttons over the bottom left corner, and the menu's.
    let side = [step * BUTTON_STEPS; 2];
    MobilePlaces {
        keyed,
        cluster: cluster.map(|size| area.flip([area.right() - size[0], margin], size)),
        weapons: area.flip(
            [margin, margin + side[1] * 2.0],
            WEAPON_STEPS.map(|n| step * n),
        ),
        autorun: area.flip([margin, margin + side[1]], side),
        labels: area.flip([margin, margin], side),
        menu: area.flip([compass_right, area.top() - MENU_SIDE], [MENU_SIDE; 2]),
    }
}

/// The bottom centre column, upwards.
fn column(area: Area, keyed: &mut Vec<(WindowKey, Rect)>) {
    let [left, right] = area.column();
    let half = (right - left) * 0.5;
    let mut y = COLUMN_BOTTOM;
    keyed.push((
        hud::LEVEL_PROGRESS,
        area.flip(
            [left + BAR_INSET, y],
            [right - left - 2.0 * BAR_INSET, BAR_HEIGHT],
        ),
    ));
    y += BAR_STEP;
    let bar = [half - BAR_INSET, BAR_HEIGHT];
    keyed.push((hud::STAT_HEALTH, area.flip([left + BAR_INSET, y], bar)));
    keyed.push((hud::STAT_ENERGY, area.flip([left + half, y], bar)));
    y += BAR_STEP;
    for (key, height) in [
        (hud::TARGET, TARGET_HEIGHT),
        (hud::SKILL_MONITOR, MONITOR_HEIGHT),
        (hud::SKILL_UPKEEP, UPKEEP_HEIGHT),
    ] {
        keyed.push((key, area.flip([left, y], [right - left, height])));
        y += height + COLUMN_GAP;
    }
}

/// The action cluster's size: the largest of its form's shape right of the
/// column, no higher than its inches.
fn cluster_size(area: Area, input: &MobileInput) -> Option<[Unit; 2]> {
    let aspect = input.cluster_aspect?;
    let [_, column] = area.column();
    let margin = area.margin();
    let space = [
        area.right() - (column + margin),
        area.height * CLUSTER_HEIGHT - margin,
    ];
    let wide = space[0].min(space[1] * aspect);
    let high = wide / aspect;
    let cap = CLUSTER_MAX_INCHES * input.units_per_inch;
    let k = if high > cap { cap / high } else { 1.0 };
    Some([wide * k, high * k])
}

/// The left side: the chat under the buttons, the compass on top and the
/// mission's pieces under it. Returns the compass's right edge.
fn left_side(area: Area, input: &MobileInput, keyed: &mut Vec<(WindowKey, Rect)>) -> Unit {
    let (margin, top) = (area.margin(), area.top());
    let [column, column_right] = area.column();
    keyed.push((
        super::chat::PREF_WINDOW,
        area.flip(
            [margin + CHAT_INSET; 2],
            [
                column_right - margin - CHAT_INSET,
                top - margin - CHAT_INSET,
            ],
        ),
    ));
    let compass = (area.width * COMPASS_SHARE[0])
        .min(area.height * COMPASS_SHARE[1])
        .min(COMPASS_MAX_INCHES * input.units_per_inch);
    let wide = compass * input.compass_aspect;
    let left = -compass * COMPASS_OVERHANG;
    keyed.push((
        hud::COMPASS,
        area.flip([left, top - compass], [wide, compass]),
    ));
    let below = top - compass - margin;
    keyed.push((
        hud::TASK_TRACKER,
        area.flip([0.0, below - input.tracker[1]], input.tracker),
    ));
    keyed.push((
        hud::MISSION_PROGRESS,
        area.flip(
            [margin, below - PROGRESS_HEIGHT],
            [column - 2.0 * margin, PROGRESS_HEIGHT],
        ),
    ));
    left + wide
}

/// The top, between the compass's right edge and the party list's left one:
/// the talk under the menu button, Enter Mission and the effects.
fn top_side(
    area: Area,
    input: &MobileInput,
    [compass, party]: [Unit; 2],
    keyed: &mut Vec<(WindowKey, Rect)>,
) {
    let (margin, top) = (area.margin(), area.top());
    let menu = top - MENU_SIDE;
    let talk = area.height * DIALOGUE;
    let size = [party - (talk + compass), talk];
    keyed.push((hud::NPC_DIALOGUE_1, area.flip([compass, menu - talk], size)));
    keyed.push((
        hud::NPC_DIALOGUE_2,
        area.flip([compass + talk, menu - talk * DIALOGUE_DROP], size),
    ));
    let mission = area.width * MISSION_WIDTH;
    keyed.push((
        PARTY_MISSION,
        area.flip(
            [
                (margin + area.right() - mission) * 0.5,
                top - input.mission_height,
            ],
            [mission, input.mission_height],
        ),
    ));
    let effects = margin + area.height * EFFECTS_LEFT;
    keyed.push((
        hud::EFFECTS,
        area.flip(
            [effects, top - EFFECTS_INSET - EFFECTS_HEIGHT],
            [party - EFFECTS_INSET - effects, EFFECTS_HEIGHT],
        ),
    ));
}

#[cfg(test)]
mod tests;

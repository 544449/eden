//! The damage monitor's rules: the skills that hurt the player, one row per
//! skill. `eden_ui::game::damage_monitor` draws the rows.
//!
//! A hit (the visible-health adjust's damage message) carries the points
//! lost and the skill. A row of that skill takes it (its damage adds up, its
//! hit count rises and it shows again); else the first freed row takes it;
//! else a new row, while one more still fits the window's height; else the
//! oldest row. A row shows for 4.75 s after its last hit, then fades over
//! 0.25 s; below 5 % opacity its skill is cleared and the row is free (it
//! keeps its place, unseen). While the player is dead the rows do not start
//! fading, and a row whose icon is under the pointer neither.

/// Seconds a row shows after its last hit.
pub const ROW_LIFE: f32 = 4.75;
/// The fade's length, seconds.
pub const FADE: f32 = 0.25;
/// Below this opacity a faded row is free.
pub const FREE_ALPHA: f32 = 0.05;
/// The skill icon's side.
pub const ICON: f32 = 32.0;

/// A row's height: the icon and half the frame's text height.
#[must_use]
pub fn row_height(text_h: f32) -> f32 {
    text_h * 0.5 + ICON
}

/// Whether the visible-health adjust raises a damage message: the player's
/// agent is the victim or the source (a floater was raised), the points are
/// not positive, a spell adjust's fraction is not positive (a heal), and the
/// victim is not an enemy.
#[must_use]
pub fn raises(points: i32, heal_adjust: bool, victim_enemy: bool) -> bool {
    points <= 0 && !heal_adjust && !victim_enemy
}

/// One row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// The skill (0: the row is free).
    pub skill: u32,
    /// The damage taken from it, summed (kept, not drawn).
    pub damage: i32,
    /// The hits (the "xN" label shows from 2).
    pub hits: u32,
    /// Seconds since the last hit.
    pub age: f32,
    /// Seconds into the fade (`None`: not fading).
    pub fading: Option<f32>,
}

impl Row {
    const fn new(skill: u32, damage: i32) -> Self {
        Self {
            skill,
            damage,
            hits: 1,
            age: 0.0,
            fading: None,
        }
    }

    /// The row's opacity.
    #[must_use]
    pub fn alpha(&self) -> f32 {
        self.fading
            .map_or(1.0, |t| (1.0 - t / FADE).clamp(0.0, 1.0))
    }

    /// Whether the "xN" label shows.
    #[must_use]
    pub const fn count_shown(&self) -> bool {
        self.hits > 1
    }

    /// The hit's info: the new damage, shown again at full opacity.
    fn set_info(&mut self, skill: u32, damage: i32) {
        self.skill = skill;
        self.damage = damage;
        self.age = 0.0;
        self.fading = None;
    }
}

/// The monitor's rows, top first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DamageMonitor {
    rows: Vec<Row>,
}

impl DamageMonitor {
    /// The rows, top first.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Whether any row still shows.
    #[must_use]
    pub fn animating(&self) -> bool {
        self.rows.iter().any(|r| r.skill != 0)
    }

    /// One hit: `damage` points from `skill` (0: ignored), the window
    /// `height` high, rows `row_h` high.
    pub fn hit(&mut self, damage: i32, skill: u32, height: f32, row_h: f32) {
        if skill == 0 {
            return;
        }
        if let Some(r) = self.rows.iter_mut().find(|r| r.skill == skill) {
            let sum = r.damage.saturating_add(damage);
            r.set_info(skill, sum);
            r.hits = r.hits.saturating_add(1);
            return;
        }
        let free = self.rows.iter().position(|r| r.skill == 0);
        #[allow(clippy::cast_precision_loss, reason = "a handful of rows")]
        let fits = self.rows.len().saturating_add(1) as f32 * row_h <= height;
        let index = match free {
            Some(i) => i,
            None if fits => {
                self.rows.push(Row::new(skill, damage));
                return;
            }
            None => {
                // The oldest: the first of the greatest age above 0.
                let mut best = (None, 0.0);
                for (i, r) in self.rows.iter().enumerate() {
                    if r.age > best.1 {
                        best = (Some(i), r.age);
                    }
                }
                match best.0 {
                    Some(i) => i,
                    None if self.rows.is_empty() => return,
                    None => 0,
                }
            }
        };
        if let Some(r) = self.rows.get_mut(index) {
            r.hits = 1;
            r.set_info(skill, damage);
        }
    }

    /// `dt` seconds on. `dead`: the player's agent is dead (outside
    /// observer mode); `held`: the row whose icon is under the pointer.
    pub fn tick(&mut self, dt: f32, dead: bool, held: Option<usize>) {
        for (i, r) in self.rows.iter_mut().enumerate() {
            r.age += dt;
            // A started fade runs on.
            if let Some(t) = r.fading.as_mut() {
                *t += dt;
            }
            if dead || held == Some(i) {
                continue;
            }
            if r.age > ROW_LIFE {
                r.fading.get_or_insert(0.0);
                if r.alpha() < FREE_ALPHA {
                    r.skill = 0;
                }
            }
        }
    }

    /// The window resized: the rows that no longer fit go.
    pub fn fit(&mut self, height: f32, row_h: f32) {
        if row_h <= 0.0 {
            return;
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a handful of rows"
        )]
        let keep = (height / row_h).max(0.0) as usize;
        self.rows.truncate(keep);
    }

    /// A map change: every row goes.
    pub fn clear(&mut self) {
        self.rows.clear();
    }
}

#[cfg(test)]
mod tests;

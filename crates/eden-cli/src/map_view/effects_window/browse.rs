//! The Effects window's browsing comfort (OURS): favourites (a star per
//! row, a "favourites" chip; kept in the profile root as
//! [`FILE`]), the last [`RECENT`] played (kept there too), and back /
//! forward over the selections of this session.
//!
//! The file is plain lines: `fav <key>` and `recent <key>`, a key being
//! `effect <id>`, `aura <id>`, `model <id>` or `skill <id>`. A line that will
//! not read is skipped.

use std::collections::{BTreeSet, VecDeque};

use eden_client::effect_index::{EffectIndex, EffectKind};

use crate::agent_view::viewer_play::ViewerEffect;
use crate::saved_file::{Held, Saved, lenient, write};

/// The file in the profile root.
pub(super) const FILE: &str = "effects-viewer.txt";
/// The most bytes read of it.
const MAX_FILE_BYTES: u64 = 1 << 20;
/// The recent list's length.
pub(super) const RECENT: usize = 20;
/// The history's length.
const HISTORY: usize = 100;

/// A filled star's colour (OURS: gold); an empty one is outlined grey.
const STAR_GOLD: egui::Color32 = egui::Color32::from_rgb(255, 200, 60);

/// A star toggle of `size` points: filled when `starred`. Painted (Eden's
/// fonts have no star glyph).
#[allow(clippy::arithmetic_side_effects, reason = "egui vectors, ten points")]
pub(super) fn star(ui: &mut egui::Ui, size: egui::Vec2, starred: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let centre = rect.center();
    let outer = rect.width().min(rect.height()) * 0.42;
    let points: Vec<egui::Pos2> = (0..10_u8)
        .map(|k| {
            let r = if k % 2 == 0 { outer } else { outer * 0.45 };
            let angle = f32::from(k) * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
            centre + egui::vec2(angle.cos(), angle.sin()) * r
        })
        .collect();
    let colour = match (starred, response.hovered()) {
        (true, _) => STAR_GOLD,
        (false, true) => egui::Color32::LIGHT_GRAY,
        (false, false) => egui::Color32::GRAY,
    };
    if starred {
        // Not convex: a fan of triangles from the centre.
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(centre, colour);
        for p in &points {
            mesh.colored_vertex(*p, colour);
        }
        for k in 0..10_u32 {
            mesh.add_triangle(0, 1 + k, 1 + (k + 1) % 10);
        }
        ui.painter().add(mesh);
    }
    let outline = egui::epaint::PathShape::closed_line(points, egui::Stroke::new(1.0, colour));
    ui.painter().add(outline);
    response
}

/// A row of either list, as the file keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Key {
    /// An effect-table row, an aura or a model, by kind and id.
    Entry(EffectKind, u32),
    /// A skill.
    Skill(u32),
}

impl Key {
    /// Its words in the file.
    pub(super) fn text(self) -> String {
        match self {
            Self::Entry(kind, id) => format!("{} {id}", kind.as_str()),
            Self::Skill(id) => format!("skill {id}"),
        }
    }

    /// From its words.
    pub(super) fn parse(text: &str) -> Option<Self> {
        let (word, id) = text.trim().split_once(' ')?;
        let id = id.trim().parse().ok()?;
        Some(match word {
            "effect" => Self::Entry(EffectKind::Effect, id),
            "aura" => Self::Entry(EffectKind::Aura, id),
            "model" => Self::Entry(EffectKind::Model, id),
            "skill" => Self::Skill(id),
            _ => return None,
        })
    }

    /// What a play of `effect` played (`None`: a ground copy is the
    /// effect's row).
    pub(super) const fn of_play(effect: ViewerEffect) -> Self {
        match effect {
            ViewerEffect::Effect(id) | ViewerEffect::Ground(id) => {
                Self::Entry(EffectKind::Effect, id)
            }
            ViewerEffect::Aura(id) => Self::Entry(EffectKind::Aura, id),
            ViewerEffect::Model(id) => Self::Entry(EffectKind::Model, id),
            ViewerEffect::Skill(id) => Self::Skill(id),
        }
    }

    /// Row `entry`'s key.
    pub(super) fn of_entry(index: &EffectIndex, entry: usize) -> Option<Self> {
        index
            .entries()
            .get(entry)
            .map(|e| Self::Entry(e.kind, e.id))
    }

    /// Its row in `index` (`None`: a skill, or not there).
    pub(super) fn entry(self, index: &EffectIndex) -> Option<usize> {
        let Self::Entry(kind, id) = self else {
            return None;
        };
        index
            .entries()
            .iter()
            .position(|e| e.kind == kind && e.id == id)
    }

    /// Its label in a menu.
    pub(super) fn label(self, index: &EffectIndex) -> String {
        match self {
            Self::Skill(id) => index.skill_name(id).map_or_else(
                || format!("skill {id}"),
                |name| format!("{name} (skill {id})"),
            ),
            Self::Entry(..) => {
                let user = self
                    .entry(index)
                    .and_then(|e| super::users(index, e).into_iter().next())
                    .map_or_else(String::new, |u| format!(": {u}"));
                format!("{}{user}", self.text())
            }
        }
    }
}

/// Favourites, recent plays and the selection history.
#[derive(Debug, Default)]
pub(super) struct Browse {
    /// Read from the file once.
    loaded: bool,
    /// Whether the file did not read: then not saved over.
    held: Held,
    /// The starred rows.
    pub(super) favourites: BTreeSet<Key>,
    /// The last plays, newest first.
    pub(super) recent: VecDeque<Key>,
    /// The selections, oldest first, and where back / forward stands.
    history: Vec<Key>,
    at: usize,
    /// Favourites only in the list.
    pub(super) only_favourites: bool,
}

impl Browse {
    /// From the file's text.
    pub(super) fn from_text(text: &str) -> Self {
        let mut out = Self {
            loaded: true,
            ..Self::default()
        };
        for line in text.lines() {
            let Some((what, key)) = line.trim().split_once(' ') else {
                continue;
            };
            match (what, Key::parse(key)) {
                ("fav", Some(key)) => {
                    out.favourites.insert(key);
                }
                ("recent", Some(key)) if out.recent.len() < RECENT => out.recent.push_back(key),
                _ => {}
            }
        }
        out
    }

    /// The file's text.
    pub(super) fn to_text(&self) -> String {
        let favs = self
            .favourites
            .iter()
            .map(|k| format!("fav {}\n", k.text()));
        let recent = self.recent.iter().map(|k| format!("recent {}\n", k.text()));
        favs.chain(recent).collect()
    }

    /// Reads the file once (no profile, or no file: empty).
    pub(super) fn load(&mut self) {
        if self.loaded {
            return;
        }
        let mut held = Held::default();
        let read = crate::launcher::profile::data_file(FILE)
            .and_then(|path| held.load(&path, MAX_FILE_BYTES, lenient(Self::from_text)))
            .unwrap_or_default();
        *self = Self {
            loaded: true,
            held,
            only_favourites: self.only_favourites,
            ..read
        };
    }

    /// Writes the file. Once a held one reads, its rows come in beside this
    /// session's.
    fn save(&mut self) {
        let Some(path) = crate::launcher::profile::data_file(FILE) else {
            return;
        };
        match self
            .held
            .before_save(&path, MAX_FILE_BYTES, lenient(Self::from_text))
        {
            Saved::Unreadable(_) => return,
            Saved::Loaded(on_disk) => {
                self.favourites.extend(on_disk.favourites);
                self.recent.extend(on_disk.recent);
                self.recent.truncate(RECENT);
            }
            Saved::Absent => {}
        }
        write(&path, &self.to_text());
    }

    /// Stars or unstars `key`, then saves.
    pub(super) fn toggle(&mut self, key: Key) {
        if !self.favourites.remove(&key) {
            self.favourites.insert(key);
        }
        self.save();
    }

    /// Puts `key` first among the recent plays (once), then saves.
    pub(super) fn played(&mut self, key: Key) {
        if self.recent.front() == Some(&key) {
            return;
        }
        self.recent.retain(|&k| k != key);
        self.recent.push_front(key);
        self.recent.truncate(RECENT);
        self.save();
    }

    /// Notes the selection `key` (a new one drops what was forward of it).
    pub(super) fn selected(&mut self, key: Key) {
        if self.history.get(self.at) == Some(&key) {
            return;
        }
        if !self.history.is_empty() {
            self.history.truncate(self.at.saturating_add(1));
        }
        self.history.push(key);
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
        self.at = self.history.len().saturating_sub(1);
    }

    /// Whether back / forward can move.
    pub(super) const fn can_go(&self) -> (bool, bool) {
        (self.at > 0, self.at < self.history.len().saturating_sub(1))
    }

    /// One selection back (`-1`) or forward (`1`); the key to select.
    pub(super) fn go(&mut self, step: isize) -> Option<Key> {
        let to = self.at.checked_add_signed(step)?;
        let key = *self.history.get(to)?;
        self.at = to;
        Some(key)
    }
}

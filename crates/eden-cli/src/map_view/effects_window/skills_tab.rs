//! The Effects window's Skills tab: the skills with an effect word (id,
//! name, profession, activation, the roles set), searched by name or id; a
//! row click plays the skill's composite (`effect_index::compose`), and the
//! right column shows its timeline. Each row starts with the skill's icon
//! (its table's icon file, decoded a few a frame and kept). OURS.

use eden_client::effect_index::compose::{Composite, SkillListing, SkillShape};
use eden_client::effect_index::{EffectIndex, Query, SkillRole};

/// The list's columns: title and width, points.
pub(super) const COLUMNS: [(&str, f32); 5] = [
    ("id", 56.0),
    ("name", 200.0),
    ("prof", 40.0),
    ("act", 44.0),
    ("roles", 200.0),
];

/// Icons decoded per frame at most (the rest come on the next frames).
pub(super) const ICON_BUDGET: usize = 6;

/// The skill icons as egui textures, by icon file (`None`: it would not
/// decode).
#[derive(Default)]
pub(super) struct Icons(std::collections::BTreeMap<u32, Option<egui::TextureHandle>>);

impl std::fmt::Debug for Icons {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Icons({})", self.0.len())
    }
}

impl Icons {
    /// Icon file `file`'s texture, decoded now while `budget` lasts (`0`:
    /// none; else `None` until it is decoded).
    pub(super) fn icon(
        &mut self,
        ctx: &egui::Context,
        file: u32,
        budget: &mut usize,
    ) -> Option<egui::TextureId> {
        if file == 0 {
            return None;
        }
        if let Some(known) = self.0.get(&file) {
            return known.as_ref().map(egui::TextureHandle::id);
        }
        if *budget == 0 {
            ctx.request_repaint();
            return None;
        }
        *budget = budget.saturating_sub(1);
        let handle = crate::agent_view::api::decode_ui_texture(file).map(|(size, rgba)| {
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
            ctx.load_texture(
                format!("skill-icon-{file}"),
                image,
                egui::TextureOptions::LINEAR,
            )
        });
        let id = handle.as_ref().map(egui::TextureHandle::id);
        self.0.insert(file, handle);
        id
    }
}

/// How the list is drawn: the selection, the row height, and the
/// width past the starting one the name column takes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shown {
    pub(super) selected: Option<u32>,
    pub(super) height: f32,
    pub(super) extra: f32,
}

/// Profession acronyms by the record's byte ("-": none).
const PROFESSIONS: [&str; 11] = ["-", "W", "R", "Mo", "N", "Me", "E", "A", "Rt", "P", "D"];

/// A role's short label.
pub(super) const fn role_short(role: SkillRole) -> &'static str {
    match role {
        SkillRole::CasterOverhead => "co",
        SkillRole::CasterBody => "cb",
        SkillRole::TargetBody => "tb",
        SkillRole::TargetOverhead => "to",
        SkillRole::Projectile1 => "p1",
        SkillRole::Projectile2 => "p2",
    }
}

/// The roles set in `shape`, short, in the record's order.
#[allow(clippy::indexing_slicing, reason = "role indexes its table")]
pub(super) fn roles_text(shape: &SkillShape) -> String {
    SkillRole::ALL
        .into_iter()
        .filter(|&role| shape.effects[role as usize] != 0)
        .map(role_short)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The skills `query` finds: by id (`s<id>`, decimal or hex prefix) or by
/// name; a map finds none.
pub(super) fn rows(index: &EffectIndex, query: &Query) -> Vec<usize> {
    let skills = index.skills();
    let keep = |s: &SkillListing| match query {
        Query::All => true,
        Query::Skill(id) => s.id == *id,
        Query::Decimal(digits) => s.id.to_string().starts_with(digits.as_str()),
        Query::Hex(digits) => format!("{:x}", s.id).starts_with(digits.as_str()),
        Query::Text(text) => index
            .skill_name(s.id)
            .is_some_and(|name| name.to_lowercase().contains(text.as_str())),
        Query::Map(_) | Query::Invalid => false,
    };
    (0..skills.len())
        .filter(|&i| skills.get(i).is_some_and(keep))
        .collect()
}

/// Row `at`'s cells.
pub(super) fn cells(index: &EffectIndex, at: usize) -> [String; 5] {
    let Some(s) = index.skills().get(at) else {
        return Default::default();
    };
    [
        s.id.to_string(),
        index.skill_name(s.id).unwrap_or("").to_owned(),
        PROFESSIONS
            .get(usize::from(s.profession))
            .copied()
            .unwrap_or("?")
            .to_owned(),
        format!("{:.2}", s.shape.activation),
        roles_text(&s.shape),
    ]
}

/// Draws the rows; the skill id clicked, if any.
#[allow(clippy::arithmetic_side_effects, reason = "small constant")]
pub(super) fn list(
    ui: &mut egui::Ui,
    index: &EffectIndex,
    rows: &[usize],
    shown: Shown,
    icons: &mut Icons,
) -> Option<u32> {
    let Shown {
        selected,
        height,
        extra,
    } = shown;
    let mut widths = COLUMNS.map(|(_, w)| w);
    widths[1] += extra;
    egui::Grid::new("effects-skills-header")
        .num_columns(COLUMNS.len() + 1)
        .show(ui, |ui| {
            ui.add_sized([height, height], egui::Label::new(""));
            for ((title, _), width) in COLUMNS.iter().zip(widths) {
                let title = egui::Label::new(egui::RichText::new(*title).strong());
                ui.add_sized([width, height], title);
            }
            ui.end_row();
        });
    let mut clicked = None;
    let mut budget = ICON_BUDGET;
    egui::ScrollArea::vertical()
        .id_salt("effects-skills")
        .max_height(ui.available_height())
        .show_rows(ui, height, rows.len(), |ui, range| {
            egui::Grid::new("effects-skills-rows")
                .num_columns(COLUMNS.len() + 1)
                .striped(true)
                .show(ui, |ui| {
                    for &at in rows.get(range).unwrap_or_default() {
                        let skill = index.skills().get(at);
                        let id = skill.map(|s| s.id);
                        let on = id.is_some() && id == selected;
                        let file = skill.map_or(0, |s| s.icon);
                        let size = egui::vec2(height, height);
                        match icons.icon(ui.ctx(), file, &mut budget) {
                            Some(texture) => {
                                ui.add(egui::Image::new((texture, size)));
                            }
                            None => {
                                ui.allocate_exact_size(size, egui::Sense::hover());
                            }
                        }
                        for (cell, &width) in cells(index, at).iter().zip(&widths) {
                            let button = egui::Button::selectable(on, cell.as_str()).truncate();
                            if ui.add_sized([width, height], button).clicked() {
                                clicked = id;
                            }
                        }
                        ui.end_row();
                    }
                });
        });
    clicked
}

/// The timeline lines of `composite`: one per event, then the stage.
pub(super) fn timeline_lines(composite: &Composite) -> Vec<String> {
    let mut lines: Vec<String> = composite
        .events
        .iter()
        .map(|e| {
            format!(
                "{:>5.2} s {:<15} {} 0x{:X}",
                e.start,
                e.role.as_str(),
                e.effect,
                e.effect
            )
        })
        .collect();
    lines.push(if composite.target {
        let flight = if composite.flight > 0.0 {
            format!(", flight {:.2} s", composite.flight)
        } else {
            String::new()
        };
        format!(
            "target at {:.0}{flight}, hit {:.2} s",
            composite.distance, composite.impact
        )
    } else if composite.area_point {
        format!("no target side; the area at {:.0}", composite.distance)
    } else {
        "no target side: the caster only".to_owned()
    });
    if composite.aoe_range > 0.0 {
        lines.push(format!("area radius {:.0}", composite.aoe_range));
    }
    lines
}

/// Draws the selected skill's timeline.
pub(super) fn timeline(ui: &mut egui::Ui, index: &EffectIndex, id: u32, composite: &Composite) {
    let name = index.skill_name(id).unwrap_or("(unnamed)");
    ui.strong(format!("{name}  s{id}"));
    for line in timeline_lines(composite) {
        ui.monospace(line);
    }
}

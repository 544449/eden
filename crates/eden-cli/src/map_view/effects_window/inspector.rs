//! The Effects window's inspector (read-only): the selected row's ids and
//! file, who uses it (skills by name and role, weapons, maps: a click opens
//! the map) and its structure (clouds with their emitters, lightning) as the
//! file stores it (`eden_client::effect_index::structure`). OURS.

use eden_client::effect_index::structure::{BoltInfo, CloudInfo, EmitterInfo, Structure};
use eden_client::effect_index::{EffectIndex, EffectKind};

use super::super::list::MapList;
use super::Action;

/// The inspector's width, points.
pub(super) const WIDTH: f32 = 300.0;

/// One cloud's line.
pub(super) fn cloud_line(index: usize, c: &CloudInfo) -> String {
    let flipbook = c
        .flipbook
        .map_or_else(String::new, |(x, y)| format!(", flipbook {x}x{y}"));
    format!(
        "cloud {index}: life {:.2}-{:.2} s, size {:.0}, drag {:.2}{flipbook}, flags {:#x}",
        c.lifetime.min, c.lifetime.max, c.scale, c.drag, c.flags
    )
}

/// One emitter's line.
pub(super) fn emitter_line(e: &EmitterInfo) -> String {
    let rate = if e.period > 0.0 { 1.0 / e.period } else { 0.0 };
    format!(
        "emitter at point {}: {:?}, {rate:.0}/s, spread {:.0}-{:.0}, speed {:.0}-{:.0}",
        e.action_point, e.shape, e.spread.min, e.spread.max, e.speed.min, e.speed.max
    )
}

/// One lightning record's line.
pub(super) fn bolt_line(index: usize, b: &BoltInfo) -> String {
    format!(
        "lightning {index}: life {:.2}-{:.2} s, {} segments, width {:.0}, amplitude {:.0}, \
         {} sources, {} targets",
        b.lifetime.0,
        b.lifetime.1,
        b.segments,
        b.half_width * 2.0,
        b.amplitude,
        b.sources,
        b.targets
    )
}

/// Draws the inspector for `entry`, its file's `structure` when read, with
/// the `authoring` view (what is playing) above who uses it.
pub(super) fn show(
    ui: &mut egui::Ui,
    (index, entry, structure): (
        &EffectIndex,
        Option<usize>,
        Option<&Result<Structure, String>>,
    ),
    list: &MapList,
    authoring: &mut dyn FnMut(&mut egui::Ui, &mut Vec<Action>),
    actions: &mut Vec<Action>,
) {
    let Some(e) = entry.and_then(|entry| index.entries().get(entry)) else {
        ui.weak("select a row");
        return;
    };
    ui.strong(format!("{} {} (0x{:X})", e.kind.as_str(), e.id, e.id));
    ui.horizontal(|ui| {
        ui.label(format!("file {}", e.file));
        if ui.small_button("copy").clicked() {
            ui.ctx().copy_text(e.file.to_string());
        }
        if e.tame_file != 0 {
            ui.label(format!("tame {}", e.tame_file));
        }
    });
    if let Some(m) = index.emitters_of(e.file) {
        let vertices = if m.vertex_only() {
            " - all on a parent's vertices: nothing shows on the dummy"
        } else {
            ""
        };
        ui.label(format!(
            "{} clouds, {} emitters, {} lightning{vertices}",
            m.clouds, m.emitters, m.bolts
        ));
    }
    egui::CollapsingHeader::new("Authoring")
        .default_open(true)
        .show(ui, |ui| authoring(ui, actions));
    egui::CollapsingHeader::new("Used by")
        .default_open(true)
        .show(ui, |ui| used_by(ui, index, e, list, actions));
    egui::CollapsingHeader::new("Structure")
        .default_open(true)
        .show(ui, |ui| match structure {
            None => {
                ui.weak("reading...");
            }
            Some(Err(why)) => {
                ui.weak(why.as_str());
            }
            Some(Ok(s)) if s.clouds.is_empty() && s.bolts.is_empty() => {
                ui.weak("no clouds, no lightning (a mesh, or nothing)");
            }
            Some(Ok(s)) => {
                for (i, cloud) in s.clouds.iter().enumerate() {
                    ui.label(cloud_line(i, cloud));
                    ui.indent(("effects-cloud", i), |ui| {
                        for emitter in &cloud.emitters {
                            ui.small(emitter_line(emitter));
                        }
                    });
                }
                for (i, bolt) in s.bolts.iter().enumerate() {
                    ui.label(bolt_line(i, bolt));
                }
            }
        });
}

fn used_by(
    ui: &mut egui::Ui,
    index: &EffectIndex,
    e: &eden_client::effect_index::EffectEntry,
    list: &MapList,
    actions: &mut Vec<Action>,
) {
    let mut any = false;
    if e.kind == EffectKind::Effect {
        for u in index.skill_uses(e.id) {
            any = true;
            let name = index.skill_name(u.skill.0).unwrap_or("(unnamed)");
            ui.label(format!("{name}  s{}  {}", u.skill.0, u.role.as_str()));
        }
    }
    for file in [e.file, e.tame_file].into_iter().filter(|&f| f != 0) {
        for item in index.items_of(file) {
            any = true;
            ui.label(format!("weapon: {item}"));
        }
        for &(map, count) in index.maps_of(file) {
            any = true;
            let text = format!("{}  x{count}", list.map_label(map));
            if ui.link(text).on_hover_text("open this map").clicked() {
                actions.push(Action::OpenMap(map));
            }
        }
    }
    if !any {
        ui.weak(if index.has_uses() {
            "no skill, weapon or map names it"
        } else {
            "no skill names it (the census is still reading)"
        });
    }
}

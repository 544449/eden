//! The triage report's agent half (`crate::triage`): each drawn agent the
//! cursor ray crosses, its parts' draw states, and every live particle sprite
//! of an agent the ray passes through.

use std::fmt::Write as _;

use eden_client::agent_model::{AgentKind, AgentModel};
use eden_client::day_night::lights::Bearer;

use super::MapAgents;

/// How many agents and how many particle clouds the report lists.
const MAX_ROWS: usize = 8;

/// `kind` in the report's words.
fn kind_words(kind: Option<&AgentKind>) -> String {
    match kind {
        Some(AgentKind::Npc { model_file_id }) => {
            format!("NPC model {model_file_id} (0x{model_file_id:X})")
        }
        Some(AgentKind::CompositeNpc {
            skeleton_file_id, ..
        }) => format!("composite NPC, skeleton {skeleton_file_id} (0x{skeleton_file_id:X})"),
        Some(AgentKind::Player { appearance, worn }) => {
            format!(
                "player, appearance 0x{appearance:08X}, worn [{}]",
                worn_words(worn)
            )
        }
        Some(AgentKind::GroundItem(item)) => format!(
            "ground item, file {} (0x{:X}), flags 0x{:08X}",
            item.file_id, item.file_id, item.flags
        ),
        None => "kind not recorded".to_owned(),
    }
}

/// A player's drawn pieces: composite item id, then `color/material` when
/// dyed (an Armory preview included), so a report names the armour.
fn worn_words(worn: &[eden_client::agent_model::dress::Worn]) -> String {
    worn.iter()
        .map(|piece| match piece.dye {
            Some(dye) => format!(
                "0x{:X} dye 0x{:04X}/{}",
                piece.item_id, dye.color, dye.material
            ),
            None => format!("0x{:X}", piece.item_id),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Part `i`'s texture source: the composite blit slot it samples when the
/// model has that atlas, its own base texture file otherwise.
fn texture_words(model: &AgentModel, i: usize) -> String {
    let Some((.., slot, base, _)) = model.part(i) else {
        return "no part".to_owned();
    };
    let filled = slot.filter(|&s| model.atlases().iter().any(|a| a.slot() == s));
    let base = base.map_or_else(|| "none".to_owned(), |id| format!("{id} (0x{id:X})"));
    match (slot, filled) {
        (Some(s), Some(_)) => format!("composite blit slot {s} (base {base})"),
        (Some(s), None) => format!("blit slot {s} EMPTY, base {base}"),
        (None, _) => format!("base {base}"),
    }
}

/// Each pass-0 stage of `stages`: `COLOROP` (`D3DTEXTUREOP`) and its two
/// args, what it samples (a composite blit slot, a `.dat` file, the white
/// texture, nothing) and its texcoord (a generated one is an env/gloss
/// layer), so a report names the layer that shines.
fn stage_words(stages: &eden_client::part_stages::PartStages) -> String {
    stages
        .stages
        .iter()
        .enumerate()
        .map(|(k, stage)| {
            let texture = match (stage.blit, stage.slot) {
                (Some(blit), _) => format!("blit {blit}"),
                (None, Some(slot)) => match stages.textures.get(usize::from(slot)) {
                    Some(Some(id)) => format!("file {id}"),
                    Some(None) => "white".to_owned(),
                    None => format!("slot {slot} unset"),
                },
                (None, None) => "none".to_owned(),
            };
            format!(
                "s{k} op {} ({:?}, {:?}) {texture} {:?}",
                stage.colour.d3d_op,
                stage.colour.arg1.source,
                stage.colour.arg2.source,
                stage.tex_coord
            )
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Part `i`'s `DX9S` technique, when it has one: pass 0's own blend and
/// alpha test, which replace the material row's on a translated draw (the
/// row's "blend none" is not what such a part draws with).
fn dx9s_words(model: &AgentModel, i: usize) -> String {
    let Some(technique) = model.part_dx9s(i) else {
        return String::new();
    };
    let pass = technique.passes.first().map_or_else(
        || "no pass".to_owned(),
        |p| {
            format!(
                "pass 0 blend {:?}, alpha test {:?}",
                p.state.blend, p.state.alpha_test
            )
        },
    );
    let composited = if technique.blits.iter().any(Option::is_some) {
        ", composite blit layers"
    } else {
        ""
    };
    format!(", DX9S technique ({pass}{composited})")
}

/// Part `i` of `model`: its draw state, alpha test and later passes.
fn part_line(model: &AgentModel, i: usize, mod2x: bool) -> String {
    let state = model.part_state(i).map_or_else(
        || "no state".to_owned(),
        |s| eden_mapdraw::part_draw::draw_state_words(&s),
    );
    let test = model.part(i).and_then(|p| p.7).map_or_else(
        || "none".to_owned(),
        |(geq, reference)| format!("{} {reference:.3}", if geq { "GEQUAL" } else { "LEQUAL" }),
    );
    let passes = match model.part_stages(i, mod2x) {
        Some(Ok(stages)) => format!(
            "{} stage(s) [{}], {} later pass(es){}",
            stages.stages.len(),
            stage_words(stages),
            stages.later.len(),
            dx9s_words(model, i)
        ),
        Some(Err(refusal)) => format!("stages refused ({refusal:?})"),
        None => "no stages".to_owned(),
    };
    let texture = texture_words(model, i);
    format!("      part {i}: {state}; alpha test {test}; {passes}; texture {texture}")
}

impl MapAgents {
    /// Whose the light of drawn agent `id` is and what gives it, for a
    /// report. No names.
    pub fn light_source(&self, id: u32) -> String {
        let Some(inner) = self.inner.as_ref() else {
            return "not known".to_owned();
        };
        let live = inner.live.borrow();
        let whose = |agent: u32| {
            let gadget = live.gadgets.iter().any(|&(gadget, _)| gadget == agent);
            match super::glows::bearer_of(agent, live.player_id(), gadget) {
                Bearer::Nobody => format!("gadget {agent}"),
                Bearer::Player => "the player".to_owned(),
                Bearer::Other => format!("agent {agent}"),
            }
        };
        if let Some(ghost) = live.ghost_of(id) {
            let file = ghost.model_file_id;
            let on = ghost.following().map_or_else(
                || "at a place".to_owned(),
                |(agent, _)| format!("on {}", whose(agent)),
            );
            return format!("model {file} (0x{file:X}), {on}");
        }
        if let Some((agent, link)) = super::link_of(id) {
            let mut links = live.links.iter();
            let file = links.find(|&&(a, l, ..)| (a, l) == (agent, link));
            let file = file.map_or_else(
                || "model not known".to_owned(),
                |&(.., file, _)| format!("model {file} (0x{file:X})"),
            );
            return format!("{file}, item at link {link} of {}", whose(agent));
        }
        // What a player wears is said where the cursor is, not here.
        match live.kinds.get(&id) {
            Some(AgentKind::Player { .. }) => format!("worn by {}", whose(id)),
            kind => format!("{}, {}", whose(id), kind_words(kind)),
        }
    }

    /// The triage lines for the ray `(eye, unit dir)`: agents whose posed
    /// box it crosses (nearest first), then their particle clouds it passes
    /// through. Empty with no agents or no ray.
    #[allow(
        clippy::redundant_closure_for_method_calls,
        reason = "the stages type is not named here"
    )]
    pub fn triage_lines(&self, ray: Option<([f32; 3], [f32; 3])>) -> Vec<String> {
        let (Some(inner), Some((eye, dir))) = (self.inner.as_ref(), ray) else {
            return Vec::new();
        };
        let live = inner.live.borrow();
        let mod2x = live.stages.as_ref().is_some_and(|s| s.mod2x());
        let mut crossed: Vec<(f32, u32, usize)> = live
            .world
            .agents()
            .filter_map(|(id, index)| {
                let pose = live.world.pose(id)?;
                let (enter, _) =
                    eden_mapdraw::ray::ray_box(eye, dir, pose.bounds.0, pose.bounds.1)?;
                Some((enter, id, index))
            })
            .collect();
        crossed.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        for &(distance, id, index) in crossed.iter().take(MAX_ROWS) {
            // A linked item says whose and which model
            // (it has no kind of its own).
            let linked = super::link_of(id).and_then(|(agent, link)| {
                let &(.., file, dye) = live
                    .links
                    .iter()
                    .find(|&&(a, l, ..)| (a, l) == (agent, link))?;
                // Which of its sequences it plays (a dragon
                // sword's clouds show in sequence 0 only).
                let (parent, tick) = live.world.link_clock(id).unwrap_or((None, None));
                // Its dye (blit 1 recoloured unless identity).
                Some(format!(
                    "linked item of agent {agent}, link {link}, model {file} (0x{file:X}), \
                     agent sequence {parent:#x?}, own tick {tick:?}, dye {dye:?}"
                ))
            });
            let mut row = format!(
                "agent {id}: {}, box entered {distance:.1} from the eye{}",
                linked.unwrap_or_else(|| kind_words(live.kinds.get(&id))),
                if live.hover_drawn == Some(id) {
                    "; HOVERED (effect 5 drawn)"
                } else {
                    ""
                }
            );
            if let Some(model) = live.world.model(index) {
                let _ = write!(
                    row,
                    "; {} part(s), {} cloud(s), {} lightning(s)",
                    model.len(),
                    model.clouds().len(),
                    model.lightnings().len()
                );
                out.push(row);
                for i in 0..model.len() {
                    out.push(part_line(model, i, mod2x));
                }
            } else {
                out.push(row);
            }
        }
        let mut clouds = 0_usize;
        for (id, index) in live.world.agents() {
            let Some(model) = live.world.model(index) else {
                continue;
            };
            for draw in live.world.cloud_draws(id) {
                let near = draw
                    .sprites
                    .iter()
                    .filter_map(|s| eden_mapdraw::ray::ray_sprite(eye, dir, s.centre, s.size))
                    .fold(None, |best: Option<f32>, t| {
                        Some(best.map_or(t, |b| b.min(t)))
                    });
                let (Some(t), true) = (near, clouds < MAX_ROWS) else {
                    continue;
                };
                clouds = clouds.saturating_add(1);
                let look = model.clouds().get(draw.cloud).map(|c| &c.look);
                out.push(format!(
                    "particles: agent {id} cloud {}, {} live sprite(s), nearest crossed {t:.1} \
                     from the eye; {}; alpha test {:?}",
                    draw.cloud,
                    draw.sprites.len(),
                    look.map_or_else(
                        || "no look".to_owned(),
                        |l| eden_mapdraw::part_draw::draw_state_words(&l.state)
                    ),
                    look.map(|l| l.alpha_test),
                ));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_model::dress::piece;

    use super::worn_words;

    #[test]
    fn worn_pieces_name_item_and_dye() {
        let undyed = eden_client::agent_model::dress::Worn {
            item_id: 0x4c,
            dye: None,
        };
        assert_eq!(
            worn_words(&[piece(0x97f, 0x5, 0), undyed]),
            "0x97F dye 0x0005/0, 0x4C"
        );
        assert_eq!(worn_words(&[]), "");
    }
}

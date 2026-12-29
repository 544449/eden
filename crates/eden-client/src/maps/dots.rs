//! The compass's agent dots and target ring:
//! Seven gather passes in a fixed order, each a type-test mask
//! ([`char_test_type`]), the dot's size, sprite half and dim style, the
//! consider colour, and the ring on the active target.
//!
//! | Rule | Source | Status |
//! |---|---|---|
//! | Seven passes, masks and styles in [`PASSES`] order; later passes draw on top | | |
//! | The viewpoint agent is dropped iff the arrow is shown (locked and a viewpoint) | | |
//! | Cull `dx² + dy² <= 0.16503906` keeps the rim (`world_to_compass`) | | |
//! | Dot: half-size `min(w, h)·6/256`; texture 50465, `v ∈ [0, 0.484375]`, `u` half 0 / 0.5 by `style & 2`; `style & 1` halves RGB; material op 7 | | |
//! | Colour: the consider colour `(agent, 0)` | [`consider_colour`] (the team arm not done) | |
//! | Ring: on the active target when it passes a gather pass; 50466, a `±0.5` model scaled by 3 × the half-size (so 1.5 × the dot's half-size), `u` 0 / 0.5 by `style & 2`, scaled `(0.5, 0.5)`; material op 4 | | |
//!
//! **What Eden feeds it:** the session's relation
//! (the agent's relation over its record), class flags and the
//! own/dead status bits, as the name tags read them (`eden-cli`'s
//! `world_ui::name_tags::char_type`); quest status does not exist yet
//! (`agent_text::filter`'s module docs).
//!
//! Source: GWCA is named only as the flags the client's passes replace.

use crate::maps::transform::{CompassBasis, CompassCanvas, GamePos, world_to_compass};

use crate::agent_text::filter::{CharType, MissionMap, char_test_type, consider_colour};

/// The dot sheet.
pub const DOT_TEXTURE: u32 = 50_465;
/// The target ring.
pub const RING_TEXTURE: u32 = 50_466;
/// The dot's half-size per canvas side (`6/256`).
pub const DOT_HALF: f32 = 6.0 / 256.0;
/// The ring's size over the dot's half-size (a scale of `3 · half` on the ring
/// model).
pub const RING_SCALE: f32 = 3.0;
/// The ring model's half-extent before that scale: the target model builds it
/// with the rectangle `{−0.5, −0.5, 0.5, 0.5}`, so the drawn ring's half-size
/// is `RING_SCALE · RING_MODEL_HALF` = 1.5 dot half-sizes.
pub const RING_MODEL_HALF: f32 = 0.5;
/// The dot sprite's `v` extent.
pub const DOT_V: f32 = 0.484_375;
/// The dot's material op (alpha).
pub const DOT_OP: u32 = 7;
/// The ring's material op (add, alpha-weighted).
pub const RING_OP: u32 = 4;
/// The ring model's colour, `0xAARRGGBB`: yellow, set once and never changed.
pub const RING_COLOUR: u32 = 0xffff_ff00;

/// `style & 1`: halve R, G and B.
pub const STYLE_DIM: u32 = 1;
/// `style & 2`: the second sprite (`u` from 0.5).
pub const STYLE_ALT: u32 = 2;

/// The seven passes `(mask, style)`, bottom to top.
pub const PASSES: [(u32, u32); 7] = [
    (0x00FC_0008, STYLE_DIM),
    (0x0014_0900, STYLE_DIM),
    (0x0004_0001, STYLE_DIM),
    (0x0001_F8D0, STYLE_ALT),
    (0x0001_F808, 0),
    (0x0005_F900, 0),
    (0x0000_0801, 0),
];

/// One agent as the dots read it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DotAgent {
    /// Its id.
    pub id: u32,
    /// The agent's position, game units.
    pub pos: GamePos,
    /// What the type test and the consider colour read.
    pub ty: CharType,
    /// Its player's party size, which the consider colour reads in an
    /// outpost; `None`: [`DotFrame::party_size`].
    pub party_size: Option<u32>,
}

/// One dot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    /// The canvas position (`u, v` in `0..1`, `v` up).
    pub pos: CompassCanvas,
    /// The dot's style.
    pub style: u32,
    /// `0xAARRGGBB` after the dim.
    pub colour: u32,
}

/// The ring, when shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetRing {
    /// The target's canvas position.
    pub pos: CompassCanvas,
    /// The style of the pass that drew the target (its `u` half).
    pub style: u32,
}

/// One frame's inputs beyond the agents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DotFrame {
    /// The compass origin.
    pub origin: GamePos,
    /// The basis.
    pub basis: CompassBasis,
    /// The viewpoint agent.
    pub viewpoint: Option<u32>,
    /// Pref flag `0x5c`.
    pub rotation_locked: bool,
    /// The selected target (in observer mode the viewpoint).
    pub target: Option<u32>,
    /// The map type.
    pub map: MissionMap,
    /// The party size the consider colour reads in an outpost.
    pub party_size: u32,
    /// GWToolbox's "Show hidden NPCs"
    /// (`AgentAppearanceWindow::show_hidden_npcs`, off): living characters
    /// no pass draws (minipets, invisible NPCs) drawn too, dim, last.
    pub show_hidden: bool,
}

/// The dots in draw order, and the ring.
#[must_use]
pub fn gather(agents: &[DotAgent], frame: &DotFrame) -> (Vec<Dot>, Option<TargetRing>) {
    gather_by(agents, frame, |_| None)
}

/// What GWToolbox's Agent Appearance rules read
/// of a compass agent: a player or an NPC, its relation as the allegiance,
/// dead / quest / targeted / own bits. The
/// caller's `(identifier, profession)` (GWToolbox `RefreshMatches`: `player_number`,
/// `GetAgentProfession`; 0 = none). Not set: boss, combat and weapon.
/// `enc_name`, the agent's encoded name as
/// [`crate::qol::agent_appearance::enc_name_hash`] (0: not known).
#[must_use]
pub fn appearance_key(
    agent: &DotAgent,
    target: Option<u32>,
    (identifier, profession, enc_name): (u32, u8, u64),
) -> crate::qol::agent_appearance::MatchKey {
    use crate::agent_text::filter::status;
    use crate::qol::agent_appearance::{AgentType, MatchKey, flag, relation};
    let st = agent.ty.status;
    MatchKey {
        kind: if agent.ty.player {
            AgentType::Player
        } else {
            AgentType::Npc
        },
        identifier,
        allegiance: agent.ty.relation.map(|r| r as u8),
        profession,
        flags: (if st & status::DEAD != 0 {
            flag::DEAD
        } else {
            0
        }) | (if st & status::QUEST != 0 {
            flag::QUEST
        } else {
            0
        }) | (if Some(agent.id) == target {
            flag::TARGETED
        } else {
            0
        }),
        relations: if st & status::OWN != 0 {
            relation::ME
        } else {
            0
        },
        enc_name,
    }
}

/// [`gather`] with `colour` replacing an agent's consider colour when it
/// answers (the pass's dim still applies).
#[must_use]
pub fn gather_by(
    agents: &[DotAgent],
    frame: &DotFrame,
    colour: impl Fn(&DotAgent) -> Option<u32>,
) -> (Vec<Dot>, Option<TargetRing>) {
    let drop_viewpoint = frame.rotation_locked && frame.viewpoint.is_some();
    let mut dots = Vec::new();
    let mut ring = None;
    for (mask, style) in PASSES {
        for agent in agents {
            if drop_viewpoint && Some(agent.id) == frame.viewpoint {
                continue;
            }
            if !char_test_type(mask, &agent.ty) {
                continue;
            }
            let Some(pos) = world_to_compass(frame.origin, frame.basis, agent.pos) else {
                continue;
            };
            let party_size = agent.party_size.unwrap_or(frame.party_size);
            let colour =
                colour(agent).unwrap_or_else(|| consider_colour(&agent.ty, frame.map, party_size));
            dots.push(Dot {
                pos,
                style,
                colour: if style & STYLE_DIM != 0 {
                    dim(colour)
                } else {
                    colour
                },
            });
            if Some(agent.id) == frame.target {
                ring = Some(TargetRing { pos, style });
            }
        }
    }
    if frame.show_hidden {
        hidden_dots(agents, frame, &mut dots);
    }
    (dots, ring)
}

/// "Show hidden NPCs" (`AgentRenderer.cpp` 148:
/// without it, an agent failing `GetAgentMatchesFlags` is skipped): each
/// living, not dead character no [`PASSES`] mask admits, dim in its
/// consider colour (Assumed: the client's passes stand in for GWCA's flags).
fn hidden_dots(agents: &[DotAgent], frame: &DotFrame, dots: &mut Vec<Dot>) {
    use crate::agent_text::filter::{LIVING_TYPE_WORD, status};
    let drop_viewpoint = frame.rotation_locked && frame.viewpoint.is_some();
    for agent in agents {
        let hidden = agent.ty.type_word == LIVING_TYPE_WORD
            && agent.ty.status & status::DEAD == 0
            && !(drop_viewpoint && Some(agent.id) == frame.viewpoint)
            && !PASSES
                .iter()
                .any(|&(mask, _)| char_test_type(mask, &agent.ty));
        if !hidden {
            continue;
        }
        let Some(pos) = world_to_compass(frame.origin, frame.basis, agent.pos) else {
            continue;
        };
        let party_size = agent.party_size.unwrap_or(frame.party_size);
        dots.push(Dot {
            pos,
            style: STYLE_DIM,
            colour: dim(consider_colour(&agent.ty, frame.map, party_size)),
        });
    }
}

/// `style & 1`: R, G and B halved, alpha kept.
#[must_use]
pub const fn dim(argb: u32) -> u32 {
    (argb & 0xFF00_0000) | ((argb >> 1) & 0x007F_7F7F)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_text::filter::{LIVING_TYPE_WORD, Relation};

    fn agent(id: u32, x: f32, relation: Option<Relation>, player: bool) -> DotAgent {
        DotAgent {
            id,
            pos: GamePos { x, y: 0.0 },
            ty: CharType {
                type_word: LIVING_TYPE_WORD,
                relation,
                player,
                ..CharType::default()
            },
            party_size: None,
        }
    }

    fn frame() -> DotFrame {
        DotFrame {
            origin: GamePos { x: 0.0, y: 0.0 },
            basis: CompassBasis { x: 0.0, y: 1.0 },
            viewpoint: Some(1),
            rotation_locked: false,
            target: Some(3),
            map: MissionMap::Explorable,
            party_size: 1,
            show_hidden: false,
        }
    }

    /// Foes draw under allies: pass 5 (foes) before pass 7 (allies).
    #[test]
    fn allies_draw_over_foes_and_the_rim_is_kept() {
        let agents = [
            agent(2, 100.0, Some(Relation::Ally), false),
            agent(3, 4500.0, Some(Relation::Enemy), false),
            agent(4, 4501.0, Some(Relation::Enemy), false),
        ];
        let (dots, ring) = gather(&agents, &frame());
        assert_eq!(dots.len(), 2, "the 4501 foe is culled, the rim kept");
        assert_eq!(dots[0].colour, 0xFFFF_0000, "the foe first");
        assert_eq!(dots[1].colour, 0xFF00_FF00, "the ally on top");
        assert!(ring.is_some(), "the target passed a pass");
    }

    /// With the seeded Agent Appearance rules the
    /// foe takes their enemy red (`0xFFF00000`) and the ally (an `Ally`
    /// relation, no quest) their green.
    #[test]
    fn the_appearance_rules_recolour_the_dots() {
        use crate::qol::agent_appearance::{Defaults, Rules, Shape, default_rules, resolve};
        let agents = [
            agent(2, 100.0, Some(Relation::Ally), false),
            agent(3, 4500.0, Some(Relation::Enemy), false),
        ];
        let rules = Rules::compile(default_rules(100.0), 0, false);
        let d = Defaults {
            shape: Shape::Tear,
            color: 0xFFFF_FFFF,
            agent_border: 0.0,
            target_border: 50.0,
            size: 100.0,
            damaged_modifier: 0x0050_5050,
            circle: crate::qol::agent_appearance::CircleStyle::default(),
        };
        let f = frame();
        let (dots, _) = gather_by(&agents, &f, |a| {
            let m = rules.matches(&appearance_key(a, f.target, (0, 0, 0)));
            Some(resolve(&m, &d, false, false).layers[0].color)
        });
        assert_eq!(dots[0].colour, 0xFFF0_0000, "the foe");
        assert_eq!(dots[1].colour, 0xFF00_B300, "the ally");
        assert_eq!(
            appearance_key(&agents[1], f.target, (0, 0, 0)).flags,
            crate::qol::agent_appearance::flag::TARGETED
        );
    }

    /// The key carries the identifier and
    /// profession and the encoded name, so the spirit
    /// rules (seeded by encoded name) match their spirit only. Catches the name
    /// dropped from the key or the rule's name not compared.
    #[test]
    fn the_key_carries_identifier_profession_and_name() {
        use crate::qol::agent_appearance::{Rules, SPIRITS, default_rules, enc_name_hash};
        let rules = Rules::compile(default_rules(100.0), 0, false);
        let spirit = agent(4, 100.0, Some(Relation::Enemy), false);
        let f = frame();
        let (name, _) = SPIRITS[0];
        let key = appearance_key(&spirit, f.target, (2927, 6, enc_name_hash(name)));
        assert_eq!((key.identifier, key.profession), (2927, 6));
        let is_spirit = |r: &&crate::qol::agent_appearance::Rule| r.enc_name == name;
        assert!(rules.matches(&key).iter().any(is_spirit), "the spirit rule");
        let plain = appearance_key(&spirit, f.target, (2927, 6, 0));
        assert!(!rules.matches(&plain).iter().any(is_spirit));
        let other = appearance_key(&spirit, f.target, (0, 0, enc_name_hash(&[0x815])));
        assert!(!rules.matches(&other).iter().any(is_spirit));
    }

    #[test]
    fn the_viewpoint_is_dropped_only_when_locked() {
        let agents = [agent(1, 0.0, Some(Relation::Ally), false)];
        assert_eq!(gather(&agents, &frame()).0.len(), 1);
        let locked = DotFrame {
            rotation_locked: true,
            ..frame()
        };
        assert_eq!(gather(&agents, &locked).0, []);
    }

    #[test]
    fn the_dim_halves_rgb_not_alpha() {
        assert_eq!(dim(0xFFA0_A0A0), 0xFF50_5050);
    }

    /// Catches "Show hidden NPCs" drawing nothing more, drawing a dead or an
    /// already drawn agent twice, or drawing hidden agents with the switch off.
    #[test]
    fn show_hidden_npcs_adds_the_agents_no_pass_draws() {
        use crate::agent_text::filter::class_flag;
        let mut hidden = agent(9, 100.0, Some(Relation::Npc), false);
        hidden.ty.class_flags |= class_flag::NEVER;
        let foe = agent(2, 200.0, Some(Relation::Enemy), false);
        let agents = [foe, hidden];
        let (off, _) = gather(&agents, &frame());
        let on_frame = DotFrame {
            show_hidden: true,
            ..frame()
        };
        let (on, _) = gather(&agents, &on_frame);
        assert_eq!(on.len(), off.len() + 1, "the hidden one added");
        assert_eq!(on.last().map(|d| d.style), Some(STYLE_DIM));
        let mut dead = agents;
        dead[1].ty.status |= crate::agent_text::filter::status::DEAD;
        assert_eq!(
            gather(&dead, &on_frame).0.len(),
            off.len(),
            "not a dead one"
        );
    }
}

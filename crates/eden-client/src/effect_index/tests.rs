#![allow(clippy::assert_is_empty, reason = "test fixtures")]

use super::*;

/// Effects 0..4 (effect 2 has no model), auras 0..2, two skills.
fn index() -> EffectIndex {
    EffectIndex::build(
        [(0, 0, 0), (1, 1100, 0), (2, 0, 0), (3, 0x26c0, 0x26c1)],
        [(0, 0, 0), (1, 39112, 0)],
        [
            (SkillId(10), [1, 0, 3, 0, 0, 0]),
            // 4 is the effect table's length: "none".
            (SkillId(11), [4, 3, 0, 0, 1, 0]),
        ],
    )
}

#[test]
fn records_without_a_model_are_left_out() {
    let index = index();
    let kept: Vec<(EffectKind, u32)> = index.entries().iter().map(|e| (e.kind, e.id)).collect();
    assert_eq!(
        kept,
        [
            (EffectKind::Effect, 1),
            (EffectKind::Effect, 3),
            (EffectKind::Aura, 1),
        ]
    );
    assert_eq!(index.entries()[1].tame_file, 0x26c1);
}

#[test]
fn skills_are_indexed_by_effect_and_role() {
    let index = index();
    assert_eq!(
        index.skill_uses(1),
        [
            SkillUse {
                skill: SkillId(10),
                role: SkillRole::CasterOverhead,
            },
            SkillUse {
                skill: SkillId(11),
                role: SkillRole::Projectile1,
            },
        ]
    );
    assert_eq!(index.skill_uses(3).len(), 2);
    assert!(index.skill_uses(4).is_empty(), "the table length is none");
    assert!(index.skill_uses(0).is_empty());
}

#[test]
fn queries_parse() {
    assert_eq!(Query::parse("  "), Query::All);
    assert_eq!(Query::parse("12"), Query::Decimal("12".into()));
    assert_eq!(Query::parse("0x26C"), Query::Hex("26c".into()));
    assert_eq!(Query::parse("0x"), Query::All);
    assert_eq!(Query::parse("s 0x0b"), Query::Skill(11));
    assert_eq!(Query::parse("s10"), Query::Skill(10));
    assert_eq!(Query::parse("0xzz"), Query::Invalid);
    assert_eq!(Query::parse("m13565"), Query::Map(13_565));
    assert_eq!(Query::parse(" Fiery "), Query::Text("fiery".into()));
    assert_eq!(
        Query::parse("searing"),
        Query::Text("searing".into()),
        "s, not a number"
    );
    assert_eq!(Query::parse("s12x"), Query::Invalid);
}

#[test]
fn search_matches_id_or_file_and_the_kind() {
    let index = index();
    let ids = |q: &str, kind| -> Vec<(EffectKind, u32)> {
        index
            .search(&Query::parse(q), kind, UsedBy::Any)
            .into_iter()
            .map(|i| (index.entries()[i].kind, index.entries()[i].id))
            .collect()
    };
    assert_eq!(ids("", KindFilter::All).len(), 3);
    // Effect 1 by id, aura 1 by id; file 1100 starts with "1" too.
    assert_eq!(
        ids("1", KindFilter::Only(EffectKind::Effect)),
        [(EffectKind::Effect, 1)]
    );
    assert_eq!(ids("39112", KindFilter::All), [(EffectKind::Aura, 1)]);
    assert_eq!(ids("0x26c", KindFilter::All), [(EffectKind::Effect, 3)]);
    assert_eq!(
        ids("s11", KindFilter::All),
        [(EffectKind::Effect, 1), (EffectKind::Effect, 3)]
    );
    assert!(ids("s11", KindFilter::Only(EffectKind::Aura)).is_empty());
    assert!(ids("fire", KindFilter::All).is_empty());
}

/// Prop 500 (two clouds) on maps 7 and 9, prop 501 (none) on map 7, the
/// tame file 0x26c1 on map 9, weapon 600 (one bolt) and weapon 1100 (a
/// table file).
fn uses() -> Uses {
    let one = |clouds, bolts| Emitters {
        clouds,
        bolts,
        ..Emitters::default()
    };
    Uses {
        maps: [
            (500, vec![(7, 3), (9, 1)]),
            (501, vec![(7, 1)]),
            (0x26c1, vec![(9, 2)]),
        ]
        .into(),
        items: [
            (600, vec!["Fiery Staff".to_owned()]),
            (1100, vec!["Plain Wand".to_owned()]),
        ]
        .into(),
        emitters: [
            (500, one(2, 0)),
            (501, one(0, 0)),
            (600, one(0, 1)),
            (1100, one(1, 0)),
            (0x26c1, one(1, 0)),
            // Aura 1's file: its clouds spawn on a parent's vertices only.
            (
                39112,
                Emitters {
                    clouds: 1,
                    bolts: 0,
                    emitters: 2,
                    vertex_emitters: 2,
                },
            ),
        ]
        .into(),
    }
}

#[test]
fn uses_add_models_with_emitters_not_in_a_table() {
    let index = index().with_uses(uses());
    let models: Vec<u32> = index
        .entries()
        .iter()
        .filter(|e| e.kind == EffectKind::Model)
        .map(|e| e.file)
        .collect();
    assert_eq!(
        models,
        [500, 600],
        "501 has no emitter, 1100 / 0x26c1 are table files"
    );
    assert!(index.has_uses());
    // Effects 1 and 3, aura 1: effect 3's file 0x26c0 was not read.
    assert_eq!(
        index.blank_counts(),
        BlankCounts {
            entries: 3,
            unread: 1,
            no_emitters: 0,
            vertex_only: 1,
        }
    );
    assert_eq!(index.maps_of(500), [(7, 3), (9, 1)]);
    assert_eq!(index.items_of(600), ["Fiery Staff".to_owned()]);
    assert_eq!(index.emitters_of(600).map(|e| e.bolts), Some(1));
    // Added twice: the models are not doubled.
    assert_eq!(
        index.clone().with_uses(uses()).entries().len(),
        index.entries().len()
    );
}

#[test]
fn used_by_and_the_map_and_text_queries() {
    let names = [
        (10, "Searing Flames".to_owned()),
        (11, "Fire Storm".to_owned()),
    ];
    let index = index().with_uses(uses()).with_skill_names(names.into());
    assert_eq!(index.skill_name(10), Some("Searing Flames"));
    assert_eq!(index.skill_name(12), None);
    let ids = |q: &str, by| -> Vec<(EffectKind, u32)> {
        index
            .search(&Query::parse(q), KindFilter::All, by)
            .into_iter()
            .map(|i| (index.entries()[i].kind, index.entries()[i].id))
            .collect()
    };
    assert_eq!(
        ids("", UsedBy::Skill),
        [(EffectKind::Effect, 1), (EffectKind::Effect, 3)]
    );
    // Effect 3 by its tame file.
    assert_eq!(
        ids("", UsedBy::Prop),
        [(EffectKind::Effect, 3), (EffectKind::Model, 500)]
    );
    assert_eq!(
        ids("", UsedBy::Item),
        [(EffectKind::Effect, 1), (EffectKind::Model, 600)]
    );
    assert_eq!(ids("m7", UsedBy::Any), [(EffectKind::Model, 500)]);
    assert_eq!(
        ids("m9", UsedBy::Any),
        [(EffectKind::Effect, 3), (EffectKind::Model, 500)]
    );
    // A weapon label, then skill names (s10 names effects 1 and 3, s11 1 and 3).
    assert_eq!(ids("fiery", UsedBy::Any), [(EffectKind::Model, 600)]);
    assert_eq!(
        ids("SEARING", UsedBy::Any),
        [(EffectKind::Effect, 1), (EffectKind::Effect, 3)]
    );
    assert_eq!(
        ids("storm", UsedBy::Skill),
        [(EffectKind::Effect, 1), (EffectKind::Effect, 3)]
    );
    assert!(ids("blizzard", UsedBy::Any).is_empty());
    assert!(ids("m8", UsedBy::Any).is_empty());
}

#[test]
fn census_joins_placements_and_weapons() {
    use crate::props::index::{MapPlacement, MapPlacements, PropIndex};
    let at = |model, instance| MapPlacement {
        model,
        instance,
        position: [0.0; 3],
        tag: None,
    };
    let mut props = PropIndex::default();
    props.insert(
        7,
        Ok(MapPlacements {
            placements: vec![at(500, 0), at(501, 1), at(500, 2)],
            unnamed: 0,
        }),
    );
    props.insert(
        9,
        Ok(MapPlacements {
            placements: vec![at(500, 0)],
            unnamed: 0,
        }),
    );
    props.insert(11, Err("no props chunk"));
    let placed = census::placed(&props, &[7, 9, 11]);
    assert_eq!(
        placed,
        [(500, vec![(7, 2), (9, 1)]), (501, vec![(7, 1)])].into()
    );

    let catalog = crate::armory::Catalog::labelled().expect("the labels parse");
    let weapons = census::weapons(&catalog);
    assert!(!weapons.is_empty());
    for (file, labels) in &weapons {
        assert!(catalog.pieces().iter().any(|p| {
            let labelled = p.label.as_ref().is_some_and(|l| labels.contains(l));
            p.model == *file && p.kind.is_weapon() && labelled
        }));
    }
}

#[test]
fn the_structure_groups_emitters_under_their_cloud() {
    use eden_assets::model::lightning_record::LightningRecord;
    use eden_assets::particles::{
        CloudRecord, EmitterOrder, EmitterRecord, EmitterShape, FlipBook, ParticleClouds, Range2f,
    };
    let span = |min, max| Range2f { min, max };
    let cloud = |scale, flipbook| CloudRecord {
        flags: 1,
        transform_index: -1,
        material_index: 0,
        scale_anim_id: 0,
        scale,
        unknown_14: 0,
        drag: 0.5,
        accel_a: [0.0; 3],
        accel_b: [0.0; 3],
        lifetime: span(0.4, 0.9),
        flipbook,
        emitter_count: 0,
        obstacle_count: 0,
    };
    let emitter = |point, shape| EmitterRecord {
        unknown_00: [0; 16],
        action_point_index: point,
        shape,
        raw_shape: 0,
        period: 0.025,
        spread: span(0.0, 15.0),
        base_velocity: [0.0; 3],
        emitter_velocity_scale: span(1.0, 1.0),
        speed: span(50.0, 60.0),
        random_velocity: span(0.0, 0.0),
        particle_mass: span(1.0, 1.0),
    };
    let flipbook = FlipBook {
        cell_x: 4,
        cell_y: 2,
        start: 0,
        count: 8,
        fps: 30.0,
    };
    // Emitters sorted by action point: the second belongs to cloud 0.
    let table = ParticleClouds {
        clouds: vec![cloud(30.0, None), cloud(8.0, Some(flipbook))],
        emitters: vec![
            emitter(1, EmitterShape::Disc),
            emitter(3, EmitterShape::Sphere),
        ],
        emitter_order: vec![
            EmitterOrder { cloud: 1, slot: 0 },
            EmitterOrder { cloud: 0, slot: 0 },
        ],
        obstacles: Vec::new(),
    };
    let bolt = LightningRecord {
        flags: 0,
        material_index: 0,
        lifetime: (0.1, 0.2),
        jitter_hz: 10.0,
        segments: 8,
        u_scroll_hz: 0.0,
        u_tile: 1.0,
        half_width: 4.0,
        amplitude: 12.0,
        sources: Vec::new(),
        targets: Vec::new(),
    };
    let s = structure::Structure::of(Some(&table), &[bolt]);
    assert_eq!(s.clouds.len(), 2);
    assert_eq!(s.clouds[0].emitters.len(), 1);
    assert_eq!(s.clouds[0].emitters[0].action_point, 3);
    assert_eq!(s.clouds[1].emitters[0].shape, EmitterShape::Disc);
    assert_eq!(s.clouds[1].flipbook, Some((4, 2)));
    assert_eq!(s.bolts[0].segments, 8);
    assert_eq!(
        structure::Structure::of(None, &[]),
        structure::Structure::default()
    );
}

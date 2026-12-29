mod enc_name_tests {
    use super::super::{
        AgentType, MatchKey, Rule, Rules, SPIRITS, enc_name_hash, enc_name_wire, format_enc_name,
        parse_enc_name,
    };

    /// The spirit rules' names (which
    /// decode to the spirits, `client_ids`) are valid coded strings for the
    /// service, ended once; a word that is no coded string is none. Catches the
    /// wire refused (the row would never decode) or a second terminator.
    #[test]
    fn an_encoded_name_goes_to_the_string_service_ended_once() {
        for (units, _) in SPIRITS {
            let wire = enc_name_wire(units).expect("a spirit's name is a coded string");
            assert_eq!(
                wire.enc_name_hash(),
                enc_name_hash(&[units, &[0_u16][..]].concat())
            );
        }
        assert!(enc_name_wire(&[]).is_none(), "no name");
    }

    /// (`3d274ecd3`): `ParseEncName` takes hex
    /// words split by whitespace (`0x` optional, at most `0xFFFF`), refuses
    /// anything else, and empty text is no name; the editor's text reads
    /// back; a rule with a name matches only that exact name. Catches a lenient
    /// parse, a prefix match, or the name ignored.
    #[test]
    fn an_encoded_name_parses_and_matches_exactly() {
        assert_eq!(parse_enc_name("0x815 0xAE2"), Some(vec![0x815, 0xAE2]));
        assert_eq!(parse_enc_name("  815	ae2 "), Some(vec![0x815, 0xAE2]));
        assert_eq!(parse_enc_name(""), Some(Vec::new()));
        for bad in ["0x10000", "0xZZ", "0x815,0xAE2", "-1"] {
            assert_eq!(parse_enc_name(bad), None, "{bad}");
        }
        assert_eq!(format_enc_name(&[0x815, 0xAE2]), "0x815 0xAE2");
        assert_eq!(enc_name_hash(&[]), 0);
        assert_ne!(enc_name_hash(&[0x815]), 0);
        assert_ne!(enc_name_hash(&[0x815]), enc_name_hash(&[0x815, 0xAE2]));
        let rules = Rules::compile(
            vec![Rule {
                enc_name: vec![0x815, 0xAE2],
                ..Rule::default()
            }],
            0,
            false,
        );
        let key = |units: &[u16]| MatchKey {
            kind: AgentType::Npc,
            enc_name: enc_name_hash(units),
            ..MatchKey::default()
        };
        assert_eq!(rules.matches(&key(&[0x815, 0xAE2])).len(), 1);
        assert!(rules.matches(&key(&[0x815])).is_empty(), "a prefix");
        assert!(rules.matches(&key(&[])).is_empty(), "no name known");
    }
}

mod bulk_tests {
    use super::super::{Rule, Shape, copy_bulk_fields, move_rule};

    /// The bulk copy takes the look and keeps what a rule matches and its
    /// Active; the drag rotates. Catches the match fields copied, Active
    /// copied, or a drag that swaps instead of shifting.
    #[test]
    #[allow(clippy::float_cmp, reason = "copied, not computed")]
    fn a_bulk_copy_takes_the_look_and_a_drag_shifts_the_rest() {
        let from = Rule {
            active: false,
            group: "G".to_owned(),
            layer: 3,
            color: 0xFF11_2233,
            override_color: true,
            shape: Shape::Star,
            override_shape: true,
            scale: 2.0,
            override_scale: true,
            match_name: "from".to_owned(),
            ..Rule::default()
        };
        let mut to = Rule {
            match_name: "to".to_owned(),
            identifier: 7,
            ..Rule::default()
        };
        copy_bulk_fields(&from, &mut to);
        assert!(to.active, "Active is the bulk Enable / Disable's");
        assert_eq!((to.match_name.as_str(), to.identifier), ("to", 7));
        assert_eq!((to.group.as_str(), to.layer), ("G", 3));
        assert_eq!((to.color, to.override_color), (0xFF11_2233, true));
        assert_eq!((to.shape, to.override_shape), (Shape::Star, true));
        assert_eq!((to.scale, to.override_scale), (2.0, true));
        let named = |n: &[&str]| -> Vec<Rule> {
            n.iter()
                .map(|s| Rule {
                    name: (*s).to_owned(),
                    ..Rule::default()
                })
                .collect()
        };
        let order = |r: &[Rule]| r.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        let mut rules = named(&["a", "b", "c", "d"]);
        move_rule(&mut rules, 0, 2);
        assert_eq!(order(&rules), ["b", "c", "a", "d"]);
        move_rule(&mut rules, 3, 0);
        assert_eq!(order(&rules), ["d", "b", "c", "a"]);
        move_rule(&mut rules, 1, 9);
        assert_eq!(order(&rules), ["d", "b", "c", "a"], "out of range");
    }
}

mod rule_tests {
    use super::super::{
        AgentType, Defaults, MatchKey, Rule, Rules, Shape, TargetState, Tri, flag, resolve,
    };

    const D: Defaults = Defaults {
        shape: Shape::Tear,
        color: 0xFFFF_FFFF,
        agent_border: 0.0,
        target_border: 50.0,
        size: 100.0,
        damaged_modifier: 0x0050_5050,
        circle: super::super::CircleStyle {
            filled: true,
            line_thickness: 5.0,
        },
    };

    fn npc(identifier: u32) -> MatchKey {
        MatchKey {
            kind: AgentType::Npc,
            identifier,
            allegiance: Some(3),
            ..MatchKey::default()
        }
    }

    /// Compile drops inactive / other-map / outpost-only rules; a match
    /// needs the identifier (on a one-type rule), allegiance and flags; a living-only rule never
    /// matches an item.
    #[test]
    fn rules_match_like_refresh_matches() {
        let rules = vec![
            Rule {
                identifier: 7,
                agent_types: super::super::type_bit(AgentType::Npc),
                ..Rule::default()
            },
            Rule {
                active: false,
                ..Rule::default()
            },
            Rule {
                map_ids: vec![99],
                ..Rule::default()
            },
            Rule {
                outpost_only: true,
                ..Rule::default()
            },
            Rule {
                agent_types: super::super::ALL_AGENT_TYPES,
                dead: Tri::Yes,
                ..Rule::default()
            },
        ];
        let r = Rules::compile(rules, 55, false);
        assert_eq!(r.matches(&npc(7)).len(), 1);
        assert_eq!(
            r.matches(&npc(8)),
            Vec::<&crate::qol::agent_appearance::Rule>::new()
        );
        let dead = MatchKey {
            flags: flag::DEAD,
            ..npc(8)
        };
        assert_eq!(r.matches(&dead).len(), 1, "the dead rule");
        let item = MatchKey {
            kind: AgentType::Item,
            flags: flag::DEAD,
            ..MatchKey::default()
        };
        assert!(r.matches(&item).is_empty(), "living-only");
    }

    /// `SeedDefaults`' rules resolve as
    /// GWToolbox draws them: a live enemy red (a boss of a profession its
    /// colour, bigger), a dead enemy dark red, an item a small quad, the
    /// player orange; the hidden spirits' rules inactive.
    #[test]
    fn the_seeded_rules_colour_the_usual_agents() {
        use super::super::{PROFESSION_COLORS, allegiance, default_rules, relation};
        let rules = default_rules(100.0);
        assert_eq!(
            rules.iter().filter(|r| !r.active).count(),
            2,
            "Frozen Soil, Symbiosis"
        );
        let r = Rules::compile(rules, 55, false);
        let colour = |key: MatchKey| resolve(&r.matches(&key), &D, false, false).layers[0];
        let enemy = MatchKey {
            allegiance: Some(allegiance::ENEMY),
            ..npc(1)
        };
        assert_eq!(colour(enemy).color, 0xFFF0_0000);
        let boss = MatchKey {
            profession: 6,
            flags: flag::BOSS,
            ..enemy
        };
        let b = colour(boss);
        assert_eq!(b.color, PROFESSION_COLORS[6]);
        assert_eq!(b.size, 125.0, "the boss rule's scale");
        let dead = MatchKey {
            flags: flag::DEAD,
            ..enemy
        };
        assert_eq!(
            colour(dead).color,
            0xFF78_0000,
            "the enemy red at brightness -0.5"
        );
        let item = MatchKey {
            kind: AgentType::Item,
            ..MatchKey::default()
        };
        assert_eq!((colour(item).shape, colour(item).size), (Shape::Quad, 25.0));
        let me = MatchKey {
            kind: AgentType::Player,
            relations: relation::ME,
            ..MatchKey::default()
        };
        assert_eq!(colour(me).color, 0xFFFF_8000);
    }

    /// `f286acaf6`'s fields: types and allegiances as masks (several per
    /// rule), Selectable (a non-selectable match makes its layer blind to the
    /// target and, on layer 0, the agent unselectable), the shape / scale
    /// overrides, the circle style riding with the shape, and brightness.
    /// Catches a mask read as one value, the target flags kept on a
    /// non-selectable layer, a scale or shape applied without its override, or
    /// brightness not applied.
    #[test]
    fn the_new_rule_fields_match_and_resolve_as_gwtoolbox() {
        use super::super::{CircleStyle, allegiance, allegiance_bit, apply_brightness, type_bit};
        let types = Rules::compile(
            vec![Rule {
                agent_types: type_bit(AgentType::Item) | type_bit(AgentType::Gadget),
                ..Rule::default()
            }],
            0,
            false,
        );
        let kind = |kind| MatchKey {
            kind,
            ..MatchKey::default()
        };
        assert_eq!(types.matches(&kind(AgentType::Item)).len(), 1);
        assert_eq!(types.matches(&kind(AgentType::Gadget)).len(), 1);
        assert_eq!(types.matches(&kind(AgentType::Npc)), Vec::<&Rule>::new());
        let both = Rules::compile(
            vec![Rule {
                allegiances: allegiance_bit(allegiance::ENEMY) | allegiance_bit(allegiance::ALLY),
                ..Rule::default()
            }],
            0,
            false,
        );
        let ally = MatchKey {
            allegiance: Some(allegiance::ALLY),
            ..npc(1)
        };
        let neutral = MatchKey {
            allegiance: Some(allegiance::NEUTRAL),
            ..npc(1)
        };
        assert_eq!(both.matches(&npc(1)).len(), 1, "enemy");
        assert_eq!(both.matches(&ally).len(), 1, "ally");
        assert_eq!(both.matches(&neutral), Vec::<&Rule>::new());
        // A non-selectable ring on layer 1; a "targeted" rule on layer 1 and 0.
        let ring = Rule {
            selectable: false,
            layer: 1,
            ..Rule::default()
        };
        let targeted = |layer| Rule {
            target: TargetState::Targeted,
            layer,
            ..Rule::default()
        };
        let r = Rules::compile(vec![ring.clone(), targeted(1), targeted(0)], 0, false);
        let key = MatchKey {
            flags: flag::TARGETED,
            ..npc(1)
        };
        let (m, selectable) = r.matches_selectable(&key);
        assert!(selectable, "layer 0 has no non-selectable rule");
        assert_eq!(
            m.iter().map(|r| r.layer).collect::<Vec<_>>(),
            [1, 0],
            "the ring, not layer 1's targeted rule; layer 0's targeted rule"
        );
        let on_0 = Rules::compile(vec![Rule { layer: 0, ..ring }], 0, false);
        assert!(!on_0.matches_selectable(&key).1, "not selectable");
        // Overrides: a scale or shape without its override is ignored.
        let unset = Rule {
            scale: 3.0,
            shape: Shape::Star,
            ..Rule::default()
        };
        let a = resolve(&[&unset], &D, false, false).layers[0];
        assert_eq!((a.size, a.shape), (100.0, Shape::Tear));
        let ring_style = CircleStyle {
            filled: false,
            line_thickness: 12.0,
        };
        let set = Rule {
            override_scale: true,
            override_shape: true,
            shape: Shape::Circle,
            circle: ring_style,
            ..unset
        };
        let b = resolve(&[&set], &D, false, false).layers[0];
        assert_eq!(
            (b.size, b.shape, b.circle),
            (300.0, Shape::Circle, ring_style)
        );
        // Brightness: -0.5 halves each channel, 0.5 goes half way to white.
        assert_eq!(apply_brightness(0x80F0_8040, -0.5), 0x8078_4020);
        assert_eq!(apply_brightness(0xFF00_0000, 0.5), 0xFF7F_7F7F);
        let dim = Rule {
            override_color: true,
            color: 0xFFF0_0000,
            override_brightness: true,
            brightness: -0.5,
            ..Rule::default()
        };
        assert_eq!(
            resolve(&[&dim], &D, false, false).layers[0].color,
            0xFF78_0000
        );
    }

    /// Layer 0 the defaults; the first rule setting a property wins it;
    /// `stop` ends its layer; layers 1-4 inherit layer 0; a damaged enemy
    /// darkens a rule's colour.
    #[test]
    fn appearance_resolves_by_layer() {
        let red = Rule {
            override_color: true,
            color: 0xFFFF_0000,
            stop: true,
            ..Rule::default()
        };
        let blue = Rule {
            override_color: true,
            color: 0xFF00_00FF,
            shape: Shape::Star,
            ..Rule::default()
        };
        let a = resolve(&[&red, &blue], &D, true, false);
        assert_eq!(a.layers[0].color, 0xFFFF_0000);
        assert_eq!(a.layers[0].shape, Shape::Tear, "stopped before blue");
        assert_eq!(a.layers[0].border_thickness, 50.0, "targeted");
        assert_eq!(a.layers[3], a.layers[0], "inherited");
        let b = resolve(&[&blue], &D, false, true);
        assert_eq!(b.layers[0].color, 0xFF00_00AF, "darkened by 0x50 a channel");
        let marked = Rule {
            target: TargetState::Marked,
            ..blue.clone()
        };
        assert_eq!(
            resolve(&[&marked], &D, false, true).layers[0].color,
            0xFF00_00FF
        );
    }

    /// The defaults block's prefs start at
    /// GWToolbox's values, and an edited one changes layer 0 of an agent no
    /// rule matches. Fails when `from_prefs` ignores the colour pref.
    #[test]
    fn appearance_defaults_are_gwtoolbox_and_edits_reach_layer_0() {
        use super::super::defaults::from_prefs;
        use crate::options::{EdenPref, OptionsPrefs, PrefId};
        let mut prefs = OptionsPrefs::new();
        assert_eq!(from_prefs(&prefs), D);
        assert_eq!(
            prefs.get(PrefId::Eden(EdenPref::AppearanceAgentModifier)),
            0x001E_1E1E
        );
        let before = resolve(&[], &from_prefs(&prefs), false, false).layers[0];
        for (pref, v) in [
            (EdenPref::AppearanceDefaultColour, 0xFF12_3456),
            (EdenPref::AppearanceDefaultSize, 150),
            (EdenPref::AppearanceDefaultShape, 4),
            (EdenPref::AppearanceAgentBorder, 7),
            (EdenPref::AppearanceTargetBorder, 9),
        ] {
            assert!(prefs.set(PrefId::Eden(pref), v), "{pref:?}");
        }
        let d = from_prefs(&prefs);
        let after = resolve(&[], &d, false, false).layers[0];
        assert_ne!(after, before);
        assert_eq!(
            (after.color, after.border_color, after.size, after.shape),
            (0xFF12_3456, 0xFF12_3456, 150.0, Shape::Star)
        );
        assert_eq!(after.border_thickness, 7.0);
        assert_eq!(
            resolve(&[], &d, true, false).layers[0].border_thickness,
            9.0
        );
        // A rule's scale multiplies the edited size.
        let half = Rule {
            scale: 0.5,
            override_scale: true,
            ..Rule::default()
        };
        assert_eq!(resolve(&[&half], &d, false, false).layers[0].size, 75.0);
    }

    /// The target readout as GWToolbox's window
    /// writes it, for a layer with and without a marker. Fails when the "No
    /// marker" line ignores `active_layers`.
    #[test]
    fn appearance_preview_reads_the_chosen_layer() {
        use super::super::preview_lines;
        use crate::ui_strings::Language;
        let en = Language::ENGLISH;
        assert_eq!(preview_lines(None, 0, 100.0, en), ["No target selected"]);
        let red = Rule {
            override_color: true,
            color: 0xFFFF_0000,
            override_text_color: true,
            color_text: 0x8000_FF00,
            ..Rule::default()
        };
        let a = resolve(&[&red], &D, true, false);
        assert_eq!(
            preview_lines(Some((42, 1, &a)), 0, 100.0, en),
            [
                "Target #42: 1 matching rules, 1 applied",
                "Size: 100.0 (1.00x)    Shape: Tear",
                "Marker: 0xFFFF0000 (100% alpha)",
                "Border: 0xFFFFFFFF (100% alpha)    Width: 50.0",
                "Name tag: 0x8000FF00 (50% alpha)",
            ]
        );
        let back = preview_lines(Some((42, 1, &a)), 4, 100.0, en);
        assert_eq!(back[1], "No marker in this layer.");
        assert_eq!(
            back[3], "Marker: 0xFFFF0000 (100% alpha)",
            "layer 5 inherits layer 1"
        );
        assert_eq!(
            preview_lines(Some((42, 1, &a)), 0, 100.0, Language(3)),
            [
                "Ziel #42 (passende Regeln: 1, angewendet: 1)",
                "Größe: 100.0 (1.00x)    Form: Träne",
                "Markierung: 0xFFFF0000 (100 % Alpha)",
                "Rand: 0xFFFFFFFF (100 % Alpha)    Stärke: 50.0",
                "Namensschild: 0x8000FF00 (50 % Alpha)",
            ]
        );
    }

    /// `ResolveAppearance`'s count: a rule that
    /// sets a property first, sets the name tag colour or stops its layer
    /// counts; one whose properties are all taken, or that sits in a stopped
    /// layer, does not. Fails when every match counts.
    #[test]
    fn appearance_applied_counts_like_gwtoolbox() {
        let colour = |c| Rule {
            override_color: true,
            color: c,
            ..Rule::default()
        };
        let red = colour(0xFFFF_0000);
        let blue = colour(0xFF00_00FF);
        assert_eq!(resolve(&[&red, &blue], &D, false, false).applied, 1);
        let stop = Rule {
            stop: true,
            ..Rule::default()
        };
        let tag = Rule {
            override_text_color: true,
            ..Rule::default()
        };
        assert_eq!(
            resolve(&[&stop, &red, &tag], &D, false, false).applied,
            2,
            "the stop and the tag; red is in a stopped layer"
        );
    }

    /// The client's combat-alert setters as cast views: a
    /// warmup or attack alerts its agent, a damage or miss the agent hit;
    /// others none. Fails when `Damage` alerts its source.
    #[test]
    fn appearance_combat_alerts_follow_alert_set() {
        use super::super::{ALERT_SECONDS, alerted_by};
        use crate::casting::CastView as V;
        assert_eq!(ALERT_SECONDS, 4.0);
        let attack = V::Attack {
            agent: 7,
            duration: 1.0,
            dual: false,
            skill: None,
        };
        assert_eq!(alerted_by(&attack), Some(7));
        let hit = V::Damage {
            agent: 9,
            source: 7,
            fraction: -0.1,
            kind: 0,
            contact: None,
        };
        assert_eq!(alerted_by(&hit), Some(9));
        assert_eq!(alerted_by(&V::AttackFizzle { agent: 7 }), None);
    }

    /// A status word with the death bit takes the agent
    /// out of combat (the alert cleared at death); one without, or another view,
    /// does not. Fails when `cleared_by` ignores the bit.
    #[test]
    fn combat_alert_clears_at_death() {
        use super::super::cleared_by;
        use crate::agent_model::death::STATUS_DEAD;
        use crate::casting::CastView as V;
        let status = |status| V::Status { agent: 7, status };
        assert_eq!(cleared_by(&status(STATUS_DEAD)), Some(7));
        assert_eq!(cleared_by(&status(0)), None);
        assert_eq!(cleared_by(&V::AttackFizzle { agent: 7 }), None);
    }
}

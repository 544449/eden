//! The Skills window's drag: released over a slot it drops (the client's
//! `92`), released elsewhere it ends with nothing sent.

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::skillbar::edit::FROM_SKILL_LIST;
use eden_client::skillbar::{SkillId, SkillbarCommand};
use eden_client::skills_window::TOGGLE_ACTION;
use eden_client::world::AgentId;
use eden_ui::game::{FaceHeights, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::{Carry, SkillsHost, SkillsOpen};
use crate::world_request::WorldRequest;

const AGENT: u32 = 11;

fn res() -> Resources {
    Resources::synthetic(FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    })
}

fn tree(res: &Resources) -> Tree {
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 800],
    ))
}

/// The window open in an outpost on `AGENT`, whose bar holds `bar` and who
/// has learned 5 and 9.
fn host(tree: &mut Tree, bar: [u32; 8]) -> SkillsHost {
    let mut host = SkillsHost::default();
    host.set_mission_map(Some(0));
    let open = SkillsOpen {
        pinning: true,
        binds: None,
    };
    assert!(host.key(tree, TOGGLE_ACTION, Some(AGENT), open, || None));
    let sheet = host.sheet_for(AGENT);
    sheet.bar = bar.map(SkillId);
    sheet.learned = [SkillId(5), SkillId(9)].into_iter().collect();
    host
}

fn set(hot_key: u8, skill: u32) -> WorldRequest {
    WorldRequest::Item(ItemOrder::Game(GameOrder::SkillSetHotKey {
        agent: AGENT,
        hot_key,
        skill,
        copy: 0,
    }))
}

/// A list skill released over a HUD slot of the same agent: `92`; one
/// already on the bar moves (its old slot cleared first).
#[test]
fn a_list_drag_released_on_the_hud_bar_places_and_moves() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut host = host(&mut tree, [5, 0, 0, 0, 0, 0, 0, 0]);
    for skill in [9, 5] {
        host.carry = Some(Carry {
            skill: SkillId(skill),
            held: true,
            from: FROM_SKILL_LIST,
        });
        let _ = host.frame(&mut tree, &mut res, Some((AGENT, 3)));
        assert_eq!(host.carry, None, "the release ends the drag");
    }
    assert_eq!(
        host.take_requests(),
        [set(3, 9), set(0, 0), set(3, 5)],
        "9 placed; 5 moved from slot 0"
    );
}

/// A slot released over a UI frame
/// that is no drag target (the skills window's own body) in an outpost still
/// leaves the bar: only drag targets count, and the world is under the window.
/// Fails when the world drop happens only where no frame at all lies under the
/// pointer.
#[test]
fn a_slot_released_over_a_window_body_still_leaves_the_bar() {
    use eden_ui::game::GameInput;
    let mut res = res();
    let mut tree = tree(&res);
    let mut host = host(&mut tree, [5, 9, 0, 0, 0, 0, 0, 0]);
    let _ = host.frame(&mut tree, &mut res, None);
    let w = host.window.as_ref().expect("open");
    let (slot, window) = (w.bar.slots[1], w.window);
    let r = tree.abs_rect(slot).expect("placed");
    let body = tree.abs_rect(window).expect("placed");
    let scale = *tree.scale();
    let at = |x: f32, y: f32| {
        let d = scale.to_device(eden_ui::game::Rect::new(x, y, 0.0, 0.0));
        [d.x, d.y]
    };
    for n in tree.input(GameInput::PointerButton {
        pos: at(r.x + r.w * 0.5, r.y + r.h * 0.5),
        primary: true,
        pressed: true,
    }) {
        let _ = host.on_notify(&mut tree, n);
    }
    assert!(host.carrying(), "the press starts the drag");
    let _ = host.frame(&mut tree, &mut res, None);
    // Just inside the window's top-left corner: its frames, no slot.
    let p = [body.x + 6.0, body.y + body.h - 6.0];
    assert!(tree.frame_under(p), "a frame is there");
    let inside = at(p[0], p[1]);
    for ev in [
        GameInput::PointerMoved(inside),
        GameInput::PointerButton {
            pos: inside,
            primary: true,
            pressed: false,
        },
    ] {
        for n in tree.input(ev) {
            let _ = host.on_notify(&mut tree, n);
        }
        let _ = host.frame(&mut tree, &mut res, None);
    }
    assert!(!host.carrying());
    assert_eq!(
        host.take_requests(),
        [WorldRequest::Skill(SkillbarCommand::SetHotKey {
            agent: AgentId(AGENT),
            hot_key: 1,
            skill: SkillId::NONE,
            copy: 0,
        })]
    );
}

/// Released over no slot (a click, or the window's own frames): the drag
/// ends and nothing is sent; another agent's bar refuses it.
#[test]
fn a_drag_released_off_a_slot_ends_with_nothing_sent() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut host = host(&mut tree, [5, 0, 0, 0, 0, 0, 0, 0]);
    for hud in [None, Some((AGENT + 1, 2))] {
        host.carry = Some(Carry {
            skill: SkillId(9),
            held: true,
            from: FROM_SKILL_LIST,
        });
        let _ = host.frame(&mut tree, &mut res, hud);
        assert_eq!(host.carry, None);
    }
    assert_eq!(host.take_requests(), []);
}

/// `409 MapData`'s seventh field set: a second elite dropped on the
/// player's bar keeps the first;
/// cleared, the first leaves.
#[test]
fn the_mission_bit_lets_the_players_bar_hold_two_elites() {
    use eden_client::skill::{SkillData, SkillFlags, SkillRecord};
    /// Skills 5 and 9 are elite.
    const ELITE: u32 = eden_client::skillbar::data::flag::ELITE;
    let records = (0..10)
        .map(|id| SkillRecord {
            id: SkillId(id),
            flags: SkillFlags(if id == 5 || id == 9 { ELITE } else { 0 }),
            ..SkillRecord::default()
        })
        .collect();
    let data = SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new());
    for (tail, sent) in [
        (Some(1), vec![set(3, 9)]),
        (Some(0), vec![set(0, 0), set(3, 9)]),
    ] {
        let mut res = res();
        let mut tree = tree(&res);
        let mut host = host(&mut tree, [5, 0, 0, 0, 0, 0, 0, 0]);
        host.data = Some(data.clone());
        host.set_mission_tail(tail);
        host.carry = Some(Carry {
            skill: SkillId(9),
            held: true,
            from: FROM_SKILL_LIST,
        });
        let _ = host.frame(&mut tree, &mut res, Some((AGENT, 3)));
        assert_eq!(host.take_requests(), sent, "tail {tail:?}");
    }
}

/// A build's Load (`SkillsHost::load_skill_code`) is the
/// Templates window's Load: `16` then `93` on the agent, for a code of the
/// agent's primary in an outpost; another primary or a code that does not
/// decode sends nothing. Fails when `load_skill_code` skips the can-apply
/// check.
#[test]
fn a_build_load_sends_the_template_loads_orders() {
    use eden_client::skill::{SkillData, SkillRecord};
    use eden_client::template::{SkillTemplate, encode_skill};
    let records = (0..10)
        .map(|id| SkillRecord {
            id: SkillId(id),
            // A templatable skill.
            equip_type: 1,
            ..SkillRecord::default()
        })
        .collect();
    let mut host = SkillsHost::default();
    host.set_mission_map(Some(0));
    host.set_posse(Some(AGENT), Vec::new(), |_| Some((1, 0)));
    host.data = Some(SkillData::from_parts(
        records,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    ));
    let code = |primary| {
        encode_skill(&SkillTemplate {
            primary,
            skills: [5, 9, 0, 0, 0, 0, 0, 0],
            ..SkillTemplate::default()
        })
    };
    assert!(!host.load_skill_code(AGENT, &code(2)), "another primary");
    assert!(!host.load_skill_code(AGENT, &[u16::from(b'!')]), "no code");
    assert_eq!(host.take_requests(), []);
    assert!(host.load_skill_code(AGENT, &code(1)));
    let sent = host.take_requests();
    assert!(matches!(
        sent.as_slice(),
        [
            WorldRequest::Item(ItemOrder::Game(GameOrder::AttribSetAll {
                agent: AGENT,
                ..
            })),
            WorldRequest::Item(ItemOrder::Game(GameOrder::SkillSetHotKeys {
                agent: AGENT,
                skills: [5, 9, 0, 0, 0, 0, 0, 0],
                ..
            })),
        ]
    ));
}

/// `220`'s copies and `221`'s count reach the player's
/// sheet (kept until it exists); `LimitSignetsOfCapture` caps Signet of Capture at 10 with the
/// switch on, not off. Fails when the switch is not applied.
#[test]
fn skill_counts_reach_the_sheet_and_the_limit_caps_the_signet() {
    use eden_client::skills_window::SIGNET_OF_CAPTURE;
    use eden_link::game::SkillId as WireSkill;
    use eden_link::game::SkillMessage;
    for (limit, want) in [(true, 10), (false, 25)] {
        let mut host = SkillsHost::default();
        host.set_limit_signets(limit);
        host.pump(&[
            SkillMessage::InventoryAdd {
                skill: WireSkill(SIGNET_OF_CAPTURE.0),
                copies: 25,
            },
            SkillMessage::InventoryCount {
                skill: WireSkill(7),
                count: 2,
            },
        ]);
        assert_eq!(host.copies.get(&SIGNET_OF_CAPTURE), Some(&want));
        assert_eq!(host.copies.get(&eden_client::skill::SkillId(7)), Some(&2));
    }
}

/// An attribute change goes out with the sequence its sheet gave it
/// (`CtoS 15` / `14 {agent, sequence, attribute}`; the sequences
/// themselves: `eden_client::skills_window::attrib_mods`
/// tests); a `54` or `248` for an agent with no sheet changes nothing.
/// Catches a constant id on the wire.
#[test]
fn attribute_changes_carry_the_sheets_sequence() {
    use eden_client::skills_window::SkillsWindowCommand as C;
    use eden_link::game::CharacterMisc as M;
    let mut host = SkillsHost::default();
    host.send(C::AttribInc {
        agent: AGENT,
        attribute: 3,
        sequence: 5,
    });
    host.send(C::AttribDec {
        agent: AGENT,
        attribute: 3,
        sequence: 6,
    });
    let sent: Vec<(bool, u32)> = host
        .take_requests()
        .into_iter()
        .filter_map(|r| match r {
            WorldRequest::Item(ItemOrder::Game(GameOrder::AttribInc { id, .. })) => {
                Some((true, id))
            }
            WorldRequest::Item(ItemOrder::Game(GameOrder::AttribDec { id, .. })) => {
                Some((false, id))
            }
            _ => None,
        })
        .collect();
    assert_eq!(sent, [(true, 5), (false, 6)]);
    host.pump_attrib(&M::AttribAck {
        agent: AGENT,
        sequence: 5,
    });
    host.pump_attrib(&M::UnreportAgent { agent: AGENT });
    assert!(host.sheets.is_empty(), "neither makes a sheet");
}

/// Agent ids are the instance's, so a second name for the same id replaces the
/// first for the header and the old wires are released. Fails when the first
/// name is kept.
#[test]
fn a_reused_agent_id_takes_its_new_name() {
    use eden_client::agent_text::names::literal_name;
    use eden_client::ui_strings::{StringKey, StringService};
    let mut service = StringService::unavailable();
    let mut host = SkillsHost::default();
    let (Some(old), Some(new)) = (literal_name("First"), literal_name("Second")) else {
        panic!("names validate");
    };
    host.name_agent(AGENT, &old, &mut service);
    let first = host.names.get(&AGENT).copied();
    host.name_agent(AGENT, &old, &mut service);
    assert_eq!(
        host.names.get(&AGENT).copied(),
        first,
        "the same name keeps its wire"
    );
    host.name_agent(AGENT, &new, &mut service);
    let second = host.names.get(&AGENT).copied();
    assert_ne!(second, first, "the new instance's name");
    assert_eq!(host.wires.get(&AGENT), Some(&new));
    let Some(StringKey::Wire(h)) = first else {
        panic!("a wire key");
    };
    assert!(
        service.wires() <= 3,
        "the first name's wires released: {} kept (handle {h:?})",
        service.wires()
    );
}

/// The join's `219` and the player's `58` reach the world UI on its first
/// frame, before the party names the player, and the table only with the first
/// K. The window lists the `219` set. Fails when the `219` set is kept for the
/// mock agent or the `58`-made sheet re-makes its set from the empty table.
#[test]
fn the_joins_skill_set_lists_when_it_lands_before_the_posse() {
    use eden_client::skill::{DescribeContext, SkillData, SkillRecord};
    use eden_link::game::{CharacterMisc, SkillBits, SkillMessage};
    const PLAYER: u32 = 53;
    let records = (0..10)
        .map(|id| SkillRecord {
            id: SkillId(id),
            ..SkillRecord::default()
        })
        .collect();
    let data = SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new());
    let res = res();
    let mut tree = tree(&res);
    let mut host = SkillsHost::default();
    host.pump(&[SkillMessage::CharacterLearned(
        SkillBits::from_words(vec![(1 << 3) | (1 << 7)]).expect("one word"),
    )]);
    host.pump_attrib(&CharacterMisc::Attribs {
        agent: PLAYER,
        words: Vec::new(),
    });
    host.set_posse(Some(PLAYER), Vec::new(), |_| Some((1, 0)));
    let open = SkillsOpen {
        pinning: true,
        binds: None,
    };
    assert!(host.key(&mut tree, TOGGLE_ACTION, Some(PLAYER), open, || {
        Some(data.clone())
    }));
    let sheet = host.sheets.get(&PLAYER).expect("the player's sheet");
    let want = [SkillId(3), SkillId(7)];
    assert!(sheet.learned.iter().eq(want.iter()), "{:?}", sheet.learned);
    let listed: Vec<SkillId> = sheet
        .groups_by(&data, 0, DescribeContext::default())
        .into_iter()
        .flat_map(|g| g.skills)
        .collect();
    assert_eq!(listed.len(), 2, "the list shows the set: {listed:?}");
    assert_eq!(host.player_learned(), Some(vec![3, 7]));
}

/// A second instance whose player has another agent id: its `219`, `218`
/// and `58` come before the player is named, and the window left open moves
/// to the new player with them, gives no order meanwhile, and keeps the old
/// agent nowhere. The same id in both instances works alike. **Fails if** the
/// old agents stay: the new `219` lands on the old sheet.
#[test]
fn a_new_instance_moves_the_skills_window_to_its_player() {
    use eden_link::game::{CharacterMisc, SkillBits, SkillMessage};
    const OLD: u32 = 53;
    let learned = |bits: u32| {
        SkillMessage::CharacterLearned(SkillBits::from_words(vec![bits]).expect("one word"))
    };
    for new in [71, OLD] {
        let res = res();
        let mut tree = tree(&res);
        let mut host = SkillsHost::default();
        host.pump(&[learned(1 << 3)]);
        host.set_posse(Some(OLD), vec![54], |_| Some((1, 0)));
        let open = SkillsOpen {
            pinning: true,
            binds: None,
        };
        assert!(host.key(&mut tree, TOGGLE_ACTION, Some(OLD), open, || None));
        assert_eq!(host.player_learned(), Some(vec![3]));

        host.instance_changed(&mut tree);
        host.set_posse(None, Vec::new(), |_| None);
        assert_eq!(host.shown, None);
        assert_eq!(host.player_learned(), None, "not the old instance's");
        host.pump(&[learned(1 << 7)]);
        host.pump_attrib(&CharacterMisc::Attribs {
            agent: new,
            words: Vec::new(),
        });
        assert_eq!(host.player_learned(), Some(vec![7]), "waiting");
        host.set_posse(Some(new), Vec::new(), |_| Some((2, 0)));
        assert_eq!(host.shown, Some(new), "the open window follows");
        assert!(host.is_open());
        assert_eq!(host.player_learned(), Some(vec![7]));
        assert_eq!(host.sheets.keys().copied().collect::<Vec<_>>(), [new]);
        assert_eq!(host.sheets.get(&new).map(|s| s.primary), Some(2));
    }
}

/// A closed window's posse scenes are kept: reopened on the same subject
/// the card shows at once, with no rebuild; reopened on another subject the
/// kept scene goes and the new one is built. (No archive: every build is
/// "nothing", which removes the slot, so a slot still held means no build.)
#[test]
fn a_reopened_window_keeps_its_posse_scenes() {
    use eden_client::agent_model::AgentKind;
    use eden_figures::ui_viewport_scene::doll_worker::DollWorker;
    use eden_ui::game::ViewportId;
    let Some(mut ui) = eden_mapdraw::gpu_test::or_skip("the posse dolls", || {
        eden_render::OffscreenUi::headless_with_viewports([64, 64])
    }) else {
        return;
    };
    let Some(viewports) = ui.viewports() else {
        panic!("an offscreen UI with viewports has viewports");
    };
    let id = ViewportId(7424);
    let npc = |file| {
        Some(AgentKind::Npc {
            model_file_id: file,
        })
    };
    let mut worker = DollWorker::new(None, |_| None);
    worker.wait_for_stills();
    let mut dolls = super::PosseDolls::default();
    let mut feed = |viewports: &mut eden_render::ui_viewport::UiViewports, subjects| {
        dolls.set_subjects(subjects);
        dolls
            .feed(viewports, &mut worker)
            .expect("no GPU condition");
        viewports.contains(id.0)
    };
    assert!(!feed(viewports, vec![(id, npc(1))]), "built: nothing");
    // Stands in for the scene that arrived.
    viewports.set_solid(id.0, [1.0; 4]);
    assert!(feed(viewports, Vec::new()), "closed: kept");
    assert!(
        feed(viewports, vec![(id, npc(1))]),
        "reopened: shown, not rebuilt"
    );
    assert!(feed(viewports, Vec::new()));
    assert!(
        !feed(viewports, vec![(id, npc(2))]),
        "another subject: rebuilt"
    );
}

/// Catches the Skills window listing nothing with no word on why when the skill
/// table is missing (a run with no game executable found).
#[test]
fn a_missing_skill_table_says_so_in_the_list_title() {
    let mut res = res();
    let mut tree = tree(&res);
    let host = host(&mut tree, [0; 8]);
    assert!(host.data.is_none());
    let sheet = host.sheets.get(&AGENT).expect("the sheet").clone();
    let table = eden_client::skill::SkillData::default();
    let (view, _) = host.view(&sheet, &table, res.strings());
    assert_eq!(
        view.skills_title,
        eden_client::ui_strings::StringKey::Eden {
            text: eden_client::eden_text::EdenText::SkillsNoTable,
            num: None
        }
    );
}

/// A chat template link's click: the Code dialog of the link's type, on its
/// code, decoded as that type; a second click on the other type replaces it.
/// **Fails if** an equipment link opens the skill dialog, its code is decoded
/// as a skill bar, or the player's own equipment is asked for.
#[test]
fn a_template_link_opens_the_code_dialog_of_its_type() {
    use eden_ui::game::templates::{TYPE_EQUIPMENT, TYPE_SKILL};
    let res = res();
    let mut tree = tree(&res);
    let mut host = host(&mut tree, [0; 8]);
    host.set_equipment(Some(super::EquipmentView::default()));
    host.show_template(&mut tree, TYPE_EQUIPMENT, "PkJA", "Gear");
    assert_eq!(host.templates.shown(), Some((TYPE_EQUIPMENT, false, true)));
    assert_eq!(host.templates.take_requests(), []);
    // No skill table here: the skill code opens the dialog undecoded.
    host.show_template(&mut tree, TYPE_SKILL, "OgkjYxXYpS8Weh/GDZ8G0GbGCAA", "Bar");
    assert_eq!(host.templates.shown(), Some((TYPE_SKILL, false, false)));
    // With the table, read while no window needed it: the bar is there.
    let records = (0..10)
        .map(|id| eden_client::skill::SkillRecord {
            id: SkillId(id),
            equip_type: 1,
            ..eden_client::skill::SkillRecord::default()
        })
        .collect();
    let table = eden_client::skill::SkillData::from_parts(records, vec![], vec![], vec![]);
    host.read_table(|| Some(table));
    let bar = eden_client::template::SkillTemplate {
        primary: 3,
        skills: [5, 9, 0, 0, 0, 0, 0, 2],
        ..eden_client::template::SkillTemplate::default()
    };
    let code = String::from_utf16_lossy(&eden_client::template::encode_skill(&bar));
    host.show_template(&mut tree, TYPE_SKILL, &code, "Bar");
    assert_eq!(host.templates.shown(), Some((TYPE_SKILL, true, false)));
}

/// A fast drag out of the window: a list skill pressed, then ONE big jump
/// out of the window and the release over a HUD slot within the same frame
/// (and, faster still, all three in one frame): the skill is placed.
#[test]
fn a_fast_drag_out_of_the_window_places_the_skill() {
    use eden_ui::game::GameInput;
    for one_frame in [false, true] {
        let mut res = res();
        let mut tree = tree(&res);
        let mut host = host(&mut tree, [0; 8]);
        let records = (0..10)
            .map(|id| eden_client::skill::SkillRecord {
                id: SkillId(id),
                ..eden_client::skill::SkillRecord::default()
            })
            .collect();
        host.data = Some(eden_client::skill::SkillData::from_parts(
            records,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ));
        host.dirty = true;
        let _ = host.frame(&mut tree, &mut res, None);
        // Every group open, so its entries are rows.
        let keys: Vec<_> = host.window.as_ref().expect("open").group_frames().collect();
        for (_, key) in keys {
            host.groups_open.entry(AGENT).or_default().toggle(key);
        }
        host.dirty = true;
        let _ = host.frame(&mut tree, &mut res, None);
        let w = host.window.as_ref().expect("open");
        let (entry, skill) = w.skill_frames().next().expect("a list entry");
        let r = tree.abs_rect(entry).expect("placed");
        let scale = *tree.scale();
        let at = |x: f32, y: f32| {
            let d = scale.to_device(eden_ui::game::Rect::new(x, y, 0.0, 0.0));
            [d.x, d.y]
        };
        let far = at(1270.0, 790.0);
        let feed = |tree: &mut Tree, host: &mut SkillsHost, ev| {
            for n in tree.input(ev) {
                let _ = host.on_notify(tree, n);
            }
        };
        feed(
            &mut tree,
            &mut host,
            GameInput::PointerButton {
                pos: at(r.x + r.w * 0.5, r.y + r.h * 0.5),
                primary: true,
                pressed: true,
            },
        );
        if !one_frame {
            let _ = host.frame(&mut tree, &mut res, None);
        }
        feed(&mut tree, &mut host, GameInput::PointerMoved(far));
        feed(
            &mut tree,
            &mut host,
            GameInput::PointerButton {
                pos: far,
                primary: true,
                pressed: false,
            },
        );
        // The HUD bar's slot 3 is under the release point.
        let _ = host.frame(&mut tree, &mut res, Some((AGENT, 3)));
        assert!(!host.carrying(), "one_frame {one_frame}");
        assert_eq!(
            host.take_requests(),
            [set(3, skill.0)],
            "one_frame {one_frame}"
        );
    }
}

/// A view waiting on names that never land (no string service here) is made
/// again once a second, not every frame (it sorted and compared the whole
/// list each frame); a change still makes it at once. Fails if a frame with
/// nothing landed re-makes it, or the retry or the change never comes.
#[test]
fn a_view_waiting_on_a_string_is_not_made_every_frame() {
    let mut res = res();
    let mut tree = tree(&res);
    let mut host = host(&mut tree, [5, 9, 0, 0, 0, 0, 0, 0]);
    let records = (0..10)
        .map(|id| eden_client::skill::SkillRecord {
            id: SkillId(id),
            ..eden_client::skill::SkillRecord::default()
        })
        .collect();
    host.data = Some(eden_client::skill::SkillData::from_parts(
        records,
        Vec::new(),
        Vec::new(),
        Vec::new(),
    ));
    host.dirty = true;
    let _ = host.frame(&mut tree, &mut res, None);
    let landings = res.strings().landings();
    assert_eq!(host.unsettled, Some((landings, 0)), "made, waiting");
    for frame in 1..super::view::UNSETTLED_RETRY {
        let _ = host.frame(&mut tree, &mut res, None);
        assert_eq!(host.unsettled, Some((landings, frame)), "not made again");
    }
    let _ = host.frame(&mut tree, &mut res, None);
    assert_eq!(host.unsettled, Some((landings, 0)), "the retry");
    let _ = host.frame(&mut tree, &mut res, None);
    host.dirty = true;
    let _ = host.frame(&mut tree, &mut res, None);
    assert_eq!(
        host.unsettled,
        Some((landings, 0)),
        "a change makes it at once"
    );
    assert!(!host.dirty);
}

/// Pref `HdUi` on: the window's bar, list and described bar draw each
/// skill's HD icon file (a skill with none keeps its plain one); off again,
/// the plain files.
#[test]
fn the_hd_icon_pref_picks_the_windows_hd_icon_files() {
    use eden_ui::game::skillbar::slot::SkillSlot;
    let mut res = res();
    let mut tree = tree(&res);
    let mut host = host(&mut tree, [5, 9, 0, 0, 0, 0, 0, 0]);
    let records = (0..10)
        .map(|id| eden_client::skill::SkillRecord {
            id: SkillId(id),
            icon_file_id: 1000 + id,
            // Skill 9 has no HD file.
            icon_file_id_hd: if id == 9 { 0 } else { 2000 + id },
            ..eden_client::skill::SkillRecord::default()
        })
        .collect();
    let data =
        eden_client::skill::SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new());
    host.data = Some(data.clone());
    host.dirty = true;
    let mut seen = |host: &mut SkillsHost, tree: &mut Tree, hd: bool| {
        host.set_hd_ui(hd);
        let _ = host.frame(tree, &mut res, None);
        let slots = host.window.as_ref().expect("open").bar.slots;
        let bar: Vec<Option<u32>> = slots
            .iter()
            .take(2)
            .map(|&f| {
                tree.control_mut::<SkillSlot>(f)
                    .and_then(|s| s.model().icon)
            })
            .collect();
        let sheet = host.sheets.get(&AGENT).expect("the sheet");
        let (view, _) = host.view(sheet, &data, res.strings());
        let mut list: Vec<Option<u32>> = view
            .groups
            .iter()
            .flat_map(|g| g.skills.iter().map(|s| s.icon))
            .collect();
        list.sort_unstable();
        let described: Vec<Option<u32>> = view.described.iter().take(2).map(|d| d.icon).collect();
        (bar, list, described)
    };
    let plain = vec![Some(1005), Some(1009)];
    let hd = vec![Some(2005), Some(1009)];
    let hd_sorted = vec![Some(1009), Some(2005)];
    let off = (plain.clone(), plain.clone(), plain.clone());
    assert_eq!(seen(&mut host, &mut tree, false), off, "off");
    assert_eq!(
        seen(&mut host, &mut tree, true),
        (hd.clone(), hd_sorted, hd),
        "on"
    );
    assert_eq!(seen(&mut host, &mut tree, false), off, "off again");
}

/// Manage's Rename moves `<old>.txt` to the cleaned new name; a name another
/// file has, nothing usable, or a device name changes no file.
#[test]
fn a_template_rename_never_overwrites_or_loses_a_file() {
    use super::templates::rename_file;
    let dir = std::env::temp_dir().join(format!("eden-template-rename-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let file = |name: &str| dir.join(format!("{name}.txt"));
    std::fs::write(file("Old"), b"OAcode").expect("old");
    std::fs::write(file("Taken"), b"OAother").expect("taken");
    assert_eq!(
        rename_file(&dir, &u("Old"), &u("Taken")),
        None,
        "another file's name"
    );
    assert_eq!(
        rename_file(&dir, &u("Old"), &u(" ...")),
        None,
        "nothing usable"
    );
    assert_eq!(
        rename_file(&dir, &u("Old"), &u("con")),
        None,
        "a device name"
    );
    assert_eq!(std::fs::read(file("Old")).expect("kept"), b"OAcode");
    assert_eq!(std::fs::read(file("Taken")).expect("kept"), b"OAother");
    assert_eq!(
        rename_file(&dir, &u("Old"), &u("New: one")),
        Some(u("New one"))
    );
    assert!(!file("Old").exists());
    assert_eq!(std::fs::read(file("New one")).expect("moved"), b"OAcode");
    assert_eq!(
        rename_file(&dir, &u("Gone"), &u("Other")),
        None,
        "no old file"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The window's slot 1 (skill 9) dragged by a finger to a device point, and
/// `end` there in the same frame.
fn finger_drag(
    to: impl Fn(&Tree, &SkillsHost) -> [f32; 2],
    end: impl Fn(&mut Tree, [f32; 2]),
) -> (Tree, SkillsHost) {
    use eden_ui::game::GameInput;
    let mut res = res();
    let mut tree = tree(&res);
    tree.set_touch_slop(Some(12.0));
    let mut host = host(&mut tree, [5, 9, 0, 0, 0, 0, 0, 0]);
    let _ = host.frame(&mut tree, &mut res, None);
    let from = slot_centre(&tree, &host, 1);
    for n in tree.input(GameInput::PointerButton {
        pos: from,
        primary: true,
        pressed: true,
    }) {
        let _ = host.on_notify(&mut tree, n);
    }
    assert!(host.carrying());
    let _ = host.frame(&mut tree, &mut res, None);
    let to = to(&tree, &host);
    tree.input(GameInput::PointerMoved(to));
    end(&mut tree, to);
    let _ = host.frame(&mut tree, &mut res, None);
    assert!(!host.carrying());
    (tree, host)
}

fn slot_centre(tree: &Tree, host: &SkillsHost, slot: usize) -> [f32; 2] {
    let slot = host.window.as_ref().expect("open").bar.slots[slot];
    let r = tree.abs_rect(slot).expect("placed");
    let mid = eden_ui::game::Rect::new(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, 0.0);
    let d = tree.scale().to_device(mid);
    [d.x, d.y]
}

/// A finger's lift: the release, and the pointer gone with it.
fn lift(tree: &mut Tree, pos: [f32; 2]) {
    use eden_ui::game::GameInput;
    tree.input(GameInput::PointerButton {
        pos,
        primary: true,
        pressed: false,
    });
    tree.input(GameInput::PointerLeft);
    assert_eq!(tree.pointer(), None);
}

/// A skill dragged by a finger drops where the finger lifts, though its
/// pointer is gone in the same frame: on another slot, and on the world.
/// Fails when `drag_point` asks the pointer alone.
#[test]
fn a_finger_drops_a_skill_where_it_lifts() {
    let (_, mut host) = finger_drag(|t, h| slot_centre(t, h, 3), lift);
    let sent = host.take_requests();
    assert!(
        matches!(
            sent[..],
            [WorldRequest::Skill(SkillbarCommand::SwapHotKeysBlank {
                empty_hot_key: 3,
                ..
            })]
        ),
        "{sent:?}"
    );
    let (_, mut host) = finger_drag(|_, _| [1270.0, 790.0], lift);
    assert_eq!(
        host.take_requests(),
        [WorldRequest::Skill(SkillbarCommand::SetHotKey {
            agent: AgentId(AGENT),
            hot_key: 1,
            skill: SkillId::NONE,
            copy: 0,
        })]
    );
}

/// The HUD bar's slot is looked for where the finger lifted.
#[test]
fn a_finished_drag_is_where_it_was_let_go() {
    use eden_ui::game::GameInput;
    let res = res();
    let mut tree = tree(&res);
    let mut host = host(&mut tree, [0; 8]);
    let at = slot_centre(&tree, &host, 2);
    tree.input(GameInput::PointerMoved(at));
    let here = tree.pointer();
    assert_eq!(host.drag_point(&tree), here, "no drag: the pointer");
    tree.input(GameInput::PointerButton {
        pos: at,
        primary: true,
        pressed: true,
    });
    host.carry = Some(Carry {
        skill: SkillId(9),
        held: true,
        from: FROM_SKILL_LIST,
    });
    lift(&mut tree, at);
    assert!(here.is_some());
    assert_eq!(host.drag_point(&tree), here);
}

/// A press taken back (the window loses the focus, the system takes the
/// finger) over the world leaves the skill on the bar.
/// Fails when `drag_point` asks the pointer alone (it is over the world).
#[test]
fn a_drag_taken_back_drops_nothing() {
    let (_, mut host) = finger_drag(
        |_, _| [1270.0, 790.0],
        |t, _| {
            t.cancel_pointer();
        },
    );
    assert_eq!(host.take_requests(), []);
}

/// Another secondary (a template's Load; the drop list's pick takes the same
/// way) keeps the learned set the link sent, and takes the old secondary's
/// skills off the bar. A sheet without one lists the new pair's skills.
/// **Fails if** the character seems to have learned every skill of both
/// professions.
#[test]
fn a_new_secondary_keeps_the_learned_set_of_the_link() {
    use eden_client::skill::{SkillData, SkillRecord};
    use eden_link::game::{SkillBits, SkillMessage};
    let records = (0..10_u8)
        .map(|id| SkillRecord {
            id: SkillId(u32::from(id)),
            // 0; 1, 4, 7 of profession 1; 2, 5, 8 of 2; 3, 6, 9 of 3.
            profession: if id == 0 { 0 } else { (id - 1) % 3 + 1 },
            ..SkillRecord::default()
        })
        .collect();
    let data = SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new());
    for linked in [true, false] {
        let mut host = SkillsHost {
            data: Some(data.clone()),
            ..SkillsHost::default()
        };
        if linked {
            // 1, 2 and 3: one of each profession.
            host.pump(&[SkillMessage::CharacterLearned(
                SkillBits::from_words(vec![0b1110]).expect("one word"),
            )]);
        }
        host.set_posse(Some(AGENT), Vec::new(), |_| Some((1, 2)));
        let sheet = host.sheet_for(AGENT);
        sheet.unlocked = 0b1110;
        sheet.bar = [1, 2, 0, 0, 0, 0, 0, 0].map(SkillId);
        assert!(host.pick_secondary(&data, AGENT, 3).is_some());
        let sheet = host.sheets.get(&AGENT).expect("the sheet");
        let learned: Vec<u32> = sheet.learned.iter().map(|s| s.0).collect();
        let want: &[u32] = if linked {
            &[1, 2, 3]
        } else {
            &[1, 3, 4, 6, 7, 9]
        };
        assert_eq!(learned, want, "linked {linked}");
        assert_eq!(sheet.bar[..2], [SkillId(1), SkillId(0)], "linked {linked}");
    }
}

/// A toggle bound to a key with no character of its own, F9, names it in the
/// window's title.
///
/// Fails when `hotkey_label` asks an empty key table (no key in the title).
#[test]
fn a_window_bound_to_f9_names_the_key_in_its_title() {
    use eden_client::keybinds::names::KEY_NAME_IDS;
    use eden_client::keybinds::{KeyBinds, KeySlot};
    use eden_client::ui_strings::StringKey;
    use eden_ui::game::text::LabelText;
    use eden_ui::game::widgets::window_frame::Window;

    /// F1 is `0x20`.
    const F9: u8 = 0x28;
    let res = res();
    let mut tree = tree(&res);
    let mut binds = KeyBinds::unbound();
    binds.set(KeySlot::new(F9).expect("a key slot"), TOGGLE_ACTION);
    let mut host = SkillsHost::default();
    host.set_mission_map(Some(0));
    let open = SkillsOpen {
        pinning: true,
        binds: Some(&binds),
    };
    assert!(host.key(&mut tree, TOGGLE_ACTION, Some(AGENT), open, || None));
    let window = host.window.as_ref().expect("open").window;
    let shown = tree
        .control_mut::<Window>(window)
        .and_then(|w| w.title_hotkey().cloned());
    let Some(LabelText::Client(slot)) = shown else {
        panic!("no key in the title: {shown:?}");
    };
    let id = KEY_NAME_IDS[usize::from(F9)];
    assert_eq!(Some(slot.key()), StringKey::numbered(id, &[9]));
}

/// The pool button's menu opened and its first entry clicked.
fn pick_whole_pool(host: &mut SkillsHost, tree: &mut Tree) {
    use eden_ui::game::{GameInput, Notify};
    let button = host.window.as_ref().expect("open").sealed;
    assert!(host.on_notify(tree, Notify::Activated(button)).is_none());
    let popup = tree.popup_of(button).expect("the menu");
    let r = tree.abs_rect(popup).expect("placed");
    let k = tree.scale().px_per_unit;
    for pressed in [true, false] {
        let notifies = tree.input(GameInput::PointerButton {
            pos: [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.25) * k],
            primary: true,
            pressed,
        });
        for n in notifies {
            let _ = host.on_notify(tree, n);
        }
    }
}

/// A sealed mission: opening the window says so in the chat, the list is the
/// day's pool (what the player can equip, or all of it once picked, and again
/// only the former in a window opened anew), and what is not accessible has
/// the lock. A hero keeps the learned skills. Fails if the learned skills are
/// listed, the lock is missing, or the hero's list follows the pool.
#[test]
fn a_sealed_mission_lists_the_pool_and_locks_the_rest() {
    use eden_client::skill::{SkillData, SkillFlags, SkillRecord};
    use eden_client::skillbar::view::MissionFacts;
    const ELITE: u32 = 4;
    const HERO: u32 = 12;
    let rec = |id: u32, profession: u8, flags: u32| SkillRecord {
        id: SkillId(id),
        profession,
        flags: SkillFlags(flags),
        ..SkillRecord::default()
    };
    let data = SkillData::from_parts(
        vec![
            rec(0, 0, 0),
            rec(1, 1, ELITE),
            rec(2, 2, 0),
            rec(3, 2, ELITE),
            rec(4, 3, 0),
            rec(5, 1, 0),
        ],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    let mut res = res();
    let mut tree = tree(&res);
    let mut host = SkillsHost {
        data: Some(data.clone()),
        ..SkillsHost::default()
    };
    host.set_mission_map(Some(0));
    host.set_place(MissionFacts {
        sealed: true,
        deck: Some(std::sync::Arc::new((1..=4).map(SkillId).collect())),
        primary: 1,
        ..MissionFacts::default()
    });
    let open = SkillsOpen {
        pinning: true,
        binds: None,
    };
    let toggle = |host: &mut SkillsHost, tree: &mut Tree| {
        assert!(host.key(tree, TOGGLE_ACTION, Some(AGENT), open, || None));
    };
    toggle(&mut host, &mut tree);
    host.set_posse(Some(AGENT), vec![HERO], |_| Some((1, 2)));
    for agent in [AGENT, HERO] {
        host.sheet_for(agent).learned = [SkillId(5)].into_iter().collect();
    }
    let note = eden_client::guild_window::coded(0x1_43b7, &[]).expect("a text");
    assert_eq!(host.take_lines(), [(10, note)]);

    let mut shown = |host: &mut SkillsHost, tree: &mut Tree, agent: u32| {
        host.dirty = true;
        let _ = host.frame(tree, &mut res, None);
        let sheet = host.sheets.get(&agent).expect("the sheet");
        let (view, _) = host.view(sheet, &data, res.strings());
        let mut skills: Vec<(u32, bool)> = (view.groups.iter())
            .flat_map(|g| g.skills.iter().map(|s| (s.skill.0, s.locked)))
            .collect();
        skills.sort_unstable();
        skills
    };
    let own = [(1, false), (2, false)];
    let all = [(1, false), (2, false), (3, true), (4, false)];
    assert_eq!(shown(&mut host, &mut tree, AGENT), own);
    pick_whole_pool(&mut host, &mut tree);
    assert_eq!(shown(&mut host, &mut tree, AGENT), all);
    toggle(&mut host, &mut tree);
    toggle(&mut host, &mut tree);
    assert_eq!(shown(&mut host, &mut tree, AGENT), own, "opened anew");

    host.shown = Some(HERO);
    assert_eq!(shown(&mut host, &mut tree, HERO), [(5, true)]);
}

/// A costume mission lists the bar it gave, under its own title, and says
/// that nothing can be equipped; elsewhere outside an outpost the bar has the
/// ordinary help, and in one none. Fails if the learned skills are listed.
#[test]
fn a_costume_mission_lists_its_bar() {
    use eden_client::skill::{SkillData, SkillRecord};
    use eden_client::skillbar::view::MissionFacts;
    use eden_client::skills_window::text;
    use eden_client::ui_strings::StringKey;
    let records = (0..6).map(|id| SkillRecord {
        id: SkillId(id),
        profession: 3,
        ..SkillRecord::default()
    });
    let data = SkillData::from_parts(records.collect(), Vec::new(), Vec::new(), Vec::new());
    let mut res = res();
    let mut tree = tree(&res);
    let mut host = SkillsHost {
        data: Some(data.clone()),
        ..SkillsHost::default()
    };
    let open = SkillsOpen {
        pinning: true,
        binds: None,
    };
    assert!(host.key(&mut tree, TOGGLE_ACTION, Some(AGENT), open, || None));
    host.set_posse(Some(AGENT), Vec::new(), |_| Some((1, 2)));
    let sheet = host.sheet_for(AGENT);
    sheet.learned = [SkillId(5)].into_iter().collect();
    sheet.bar = [3, 0, 2, 0, 0, 0, 0, 0].map(SkillId);
    let mut shown = |host: &mut SkillsHost, costume: bool, map: u32| {
        host.set_mission_map(Some(map));
        host.set_place(MissionFacts {
            costume,
            ..MissionFacts::default()
        });
        host.dirty = true;
        let _ = host.frame(&mut tree, &mut res, None);
        let sheet = host.sheets.get(&AGENT).expect("the sheet");
        let (view, _) = host.view(sheet, &data, res.strings());
        let mut skills: Vec<u32> = (view.groups.iter())
            .flat_map(|g| g.skills.iter().map(|s| s.skill.0))
            .collect();
        skills.sort_unstable();
        assert_eq!(view.costume_mission, costume);
        assert_eq!(view.title == StringKey::Id(text::COSTUME_TITLE), costume);
        (skills, view.bar_help)
    };
    let given = (vec![2, 3], Some(text::NOT_IN_COSTUME_MISSION));
    assert_eq!(shown(&mut host, true, 1), given);
    assert_eq!(
        shown(&mut host, false, 1),
        (Vec::new(), Some(text::NOT_IN_OUTPOST)),
        "another profession's skill is not listed"
    );
    assert_eq!(shown(&mut host, false, 0).1, None);
}

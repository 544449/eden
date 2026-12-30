use super::*;
use crate::world_ui::test_support::stepped_1280x800 as tree;

/// Skills 0..8, none elite, none aliased (the alias is past the table).
fn table() -> SkillData {
    use eden_client::skill::SkillRecord;
    let records = (0..8)
        .map(|id| SkillRecord {
            id: SkillId(id),
            pvp_alias: 999,
            ..SkillRecord::default()
        })
        .collect();
    SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new())
}

/// The skill feed's `224` (A and kind-2 B) and `225 {16}` fill the open
/// page; a list for another transaction does not.
/// Fails when `pump_skills` ignores `ListFinalize` (no rows).
#[test]
fn the_skill_feed_fills_the_open_page() {
    let mut tree = tree();
    let mut host = UnlockSkillHost::default();
    host.open();
    host.pump_skills(&[
        SkillMessage::List {
            kind: 0,
            skills: vec![5],
        },
        SkillMessage::List {
            kind: 2,
            skills: vec![6, 7],
        },
        SkillMessage::ListFinalize { transaction: 1 },
    ]);
    let entries = |h: &UnlockSkillHost| h.page.as_ref().map(|p| p.entries().len());
    assert_eq!(entries(&host), Some(0), "another transaction");
    host.pump_skills(&[
        SkillMessage::List {
            kind: 2,
            skills: vec![6, 7],
        },
        SkillMessage::ListFinalize {
            transaction: us::SERVICE,
        },
    ]);
    assert_eq!(entries(&host), Some(2));
    host.frame(&mut tree, None, StringKey::Id(3), None);
    assert!(host.window.is_some());
}

/// The skill feed is pumped before the item feed: a list whose page opens
/// later in the same frame fills it; an earlier frame's does not.
/// Fails when `open` leaves `early` alone (an empty page).
#[test]
fn a_list_pumped_before_its_page_fills_it() {
    let list = [
        SkillMessage::List {
            kind: 2,
            skills: vec![6, 7],
        },
        SkillMessage::ListFinalize {
            transaction: us::SERVICE,
        },
    ];
    let mut tree = tree();
    let entries = |h: &UnlockSkillHost| h.page.as_ref().map(|p| p.entries().len());
    let mut host = UnlockSkillHost::default();
    host.pump_skills(&list);
    host.open();
    assert_eq!(entries(&host), Some(2));
    host.pump_skills(&list);
    host.frame(&mut tree, None, StringKey::Id(3), None);
    host.open();
    assert_eq!(entries(&host), Some(0), "an earlier frame's list");
}

/// The dialog opens on the first service offered, whichever it is, and the
/// later ones only add tabs; one that offers heroes or items alone has its
/// window too. **Fails if** only `16` opens the window, or a later service
/// takes the page shown.
#[test]
fn the_first_service_opens_the_window_on_its_page() {
    use eden_client::inventory::naming::NoTables;
    use eden_link::game::{CharacterMisc, ItemMessage};
    let cases: [(&[u8], u8); 5] = [
        (&[14], 14),
        (&[15], 15),
        (&[14, 15, 16], 14),
        (&[15, 16], 15),
        (&[16, 14], 16),
    ];
    let mut tree = tree();
    let mut host = super::super::VendorHost::default();
    // One dialog after another over the same window.
    for (services, first) in cases {
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceBegin {
            agent: 3,
        }));
        for &transaction in services {
            host.pump(&ItemMessage::Service(CharacterMisc::ServiceBasic {
                transaction,
                value: 0,
            }));
        }
        host.frame(
            &mut tree,
            None,
            &mut StringService::unavailable(),
            &eden_feeds::inventory_feed::InventoryHost::default(),
            |_| None,
            &NoTables,
        );
        assert_eq!(host.unlock.shown_service(), first, "{services:?}");
        let w = host.unlock.window().expect("open");
        assert_eq!(w.tab_frames().len(), services.len(), "{services:?}");
        assert_eq!(w.hero_page().shown(&tree), first == 14, "{services:?}");
        assert_eq!(w.item_page().shown(&tree), first == 15, "{services:?}");
    }
}

/// The Priest's `196`, then `195 {14}`, `{15}`, `{16}`: three tabs, Unlock
/// Hero / Unlock Item / Unlock Skill, the first active; the order follows
/// arrival, and a `14` after `16` keeps the page. Fails when `14` / `15` are
/// left to the merchant session (no tabs; the page dropped).
#[test]
fn the_priest_s_services_are_the_dialog_s_tabs() {
    use eden_link::game::{CharacterMisc, ItemMessage};
    let basic = |transaction| {
        ItemMessage::Service(CharacterMisc::ServiceBasic {
            transaction,
            value: 0,
        })
    };
    let begin = ItemMessage::Service(CharacterMisc::ServiceBegin { agent: 3 });
    let mut host = super::super::VendorHost::default();
    for m in [&begin, &basic(14), &basic(15), &basic(16)] {
        host.pump(m);
    }
    let u = &host.unlock;
    let view = u.view(
        u.page.as_ref().expect("the page"),
        StringKey::Id(3),
        None,
        None,
    );
    assert_eq!(view.tabs, [0x8d6e, 0x42f, 0x435]);
    assert_eq!(view.active_tab, 0);

    for m in [&begin, &basic(16), &basic(14)] {
        host.pump(m);
    }
    let u = &host.unlock;
    assert!(u.is_open(), "a 14 after 16 keeps the page");
    let view = u.view(
        u.page.as_ref().expect("the page"),
        StringKey::Id(3),
        None,
        None,
    );
    assert_eq!(view.tabs, [0x435, 0x8d6e]);
    assert_eq!(view.active_tab, 0);
}

/// An unlocked row (list A) reads "(Unlocked)" and leaves
/// Unlock disabled however much faction there is; a locked one (list B)
/// shows its stats and enables Unlock when affordable. Fails when the view is
/// without `row_status`.
#[test]
fn an_unlocked_row_says_so_and_cannot_be_bought() {
    let mut host = UnlockSkillHost::default();
    host.set_inputs(Some(table()), 10_000, None);
    host.open();
    host.pump_skills(&[
        SkillMessage::List {
            kind: 0,
            skills: vec![5],
        },
        SkillMessage::List {
            kind: 2,
            skills: vec![6],
        },
        SkillMessage::ListFinalize {
            transaction: us::SERVICE,
        },
    ]);
    let view =
        |h: &UnlockSkillHost| h.view(h.page.as_ref().expect("page"), StringKey::Id(3), None, None);
    let statuses: Vec<(u32, Option<StringKey>)> = view(&host)
        .groups
        .iter()
        .flat_map(|g| g.rows.iter().map(|r| (r.skill.skill.0, r.status)))
        .collect();
    assert_eq!(statuses, [(5, Some(StringKey::Id(0x388))), (6, None)]);
    host.page.as_mut().expect("page").select(5);
    assert!(!view(&host).buy_enabled, "unlocked: Unlock disabled");
    // The card shows the selection and its tag.
    let card = view(&host).card.expect("a card");
    assert_eq!(
        (card.skill.skill.0, card.tag),
        (5, Some(StringKey::Id(0x388)))
    );
    host.page.as_mut().expect("page").select(6);
    assert!(view(&host).buy_enabled, "locked and affordable");
    let card = view(&host).card.expect("a card");
    assert_eq!((card.skill.skill.0, card.tag), (6, None));
}

/// **A closed group stays closed for its sort method, across a method switch
/// and a new dialog**, as the client keeps it. Fails on a host that clears the
/// closed groups on a sort pick.
#[test]
fn a_closed_group_is_kept_per_sort_method_and_across_dialogs() {
    use eden_client::skills_window::grouping::sort;
    let list = [
        SkillMessage::List {
            kind: 2,
            skills: vec![6],
        },
        SkillMessage::ListFinalize {
            transaction: us::SERVICE,
        },
    ];
    let mut host = UnlockSkillHost::default();
    host.set_inputs(Some(table()), 0, None);
    host.open();
    host.pump_skills(&list);
    let open = |h: &UnlockSkillHost| -> Vec<(u32, bool)> {
        h.view(h.page.as_ref().expect("page"), StringKey::Id(3), None, None)
            .groups
            .iter()
            .map(|g| (g.key, g.open))
            .collect()
    };
    let first = open(&host);
    assert!(first.iter().all(|&(_, o)| o), "{first:?}: open by default");
    let key = first[0].0;
    host.toggle_group(key);
    assert_eq!(open(&host)[0], (key, false));
    host.pick_sort(sort::ELITE);
    assert!(
        open(&host).iter().all(|&(_, o)| o),
        "another method's groups"
    );
    host.pick_sort(sort::ATTRIBUTE);
    assert_eq!(open(&host)[0], (key, false), "back to the method: closed");
    host.drop_page();
    host.open();
    host.pump_skills(&list);
    assert_eq!(open(&host)[0], (key, false), "a new dialog keeps it");
}

/// **A dropped page's composed group headings are released**
/// at the next frame with the string service. Fails on a host that keeps the
/// handles submitted.
#[test]
fn a_dropped_page_releases_its_heading_wires() {
    let mut service = StringService::unavailable();
    let wire = eden_client::guild_window::coded_wire(0x388, &[]).expect("a wire");
    let mut host = UnlockSkillHost::default();
    host.open();
    let handle = service.submit_wire(wire);
    host.group_wires.insert(vec![1], StringKey::Wire(handle));
    assert_eq!(service.wires(), 1);
    host.drop_page();
    assert!(host.group_wires.is_empty());
    host.release_stale(&mut service);
    assert_eq!(service.wires(), 0);
}

/// **The Priest window's title is the dialog's NPC**: the
/// `195 {16}` that opens the skill page closes the merchant pages but
/// keeps `196`'s agent, which `VendorHost::frame` names (else
/// text 3, the client's "NPC gone", the shots' "..." whose
/// invented agent has no name). Fails if `195 {16}` dropped the agent.
#[test]
fn the_priest_window_keeps_the_dialogs_npc_for_its_title() {
    use eden_link::game::{CharacterMisc, ItemMessage};
    let mut host = super::super::VendorHost::default();
    for m in [
        ItemMessage::Service(CharacterMisc::ServiceBegin { agent: 7 }),
        ItemMessage::Service(CharacterMisc::ServiceBasic {
            transaction: 14,
            value: 0,
        }),
        ItemMessage::Service(CharacterMisc::ServiceBasic {
            transaction: us::SERVICE,
            value: 0,
        }),
    ] {
        host.pump(&m);
    }
    assert!(host.unlock.is_open());
    assert_eq!(host.session.agent(), Some(7));
}

/// GWToolbox's `hide_known_skills` reaches a page
/// opened before or after the switch: list A (unlocked) is not added.
#[test]
fn hiding_known_skills_reaches_the_page() {
    let list = [
        SkillMessage::List {
            kind: 0,
            skills: vec![5],
        },
        SkillMessage::List {
            kind: 2,
            skills: vec![6, 7],
        },
        SkillMessage::ListFinalize {
            transaction: us::SERVICE,
        },
    ];
    let entries = |h: &UnlockSkillHost| h.page.as_ref().map(|p| p.entries().len());
    let mut host = UnlockSkillHost::default();
    host.open();
    host.set_hide_known(true);
    host.pump_skills(&list);
    assert_eq!(entries(&host), Some(2), "set on an open page");
    host.set_hide_known(false);
    host.open();
    host.pump_skills(&list);
    assert_eq!(entries(&host), Some(3));
    host.set_hide_known(true);
    host.open();
    host.pump_skills(&list);
    assert_eq!(entries(&host), Some(2), "a new page takes it");
}

/// `15` rows make a selected skill free at a zero balance (the free
/// text `0x438 {1, 0x81a}`, gold, Buy on, the Buy sent); a `28` not
/// silent marks its listed row unlocked, a silent one does not.
/// Fails when `pump_account` drops `AccountFeature` (Buy stays off).
#[test]
fn the_account_messages_free_and_mark_the_rows() {
    let mut host = UnlockSkillHost::default();
    host.set_inputs(Some(table()), 0, Some(1));
    host.open();
    host.pump_skills(&[
        SkillMessage::List {
            kind: 2,
            skills: vec![6, 7],
        },
        SkillMessage::ListFinalize {
            transaction: us::SERVICE,
        },
    ]);
    if let Some(p) = host.page.as_mut() {
        p.select(6);
    }
    let view = |h: &UnlockSkillHost| {
        h.page
            .as_ref()
            .map(|p| h.view(p, StringKey::Id(3), None, None))
            .expect("open")
    };
    assert!(!view(&host).buy_enabled, "1000 faction, none held");
    host.pump_account(&MiscMessage::AccountFeature {
        feature: 2,
        values: [3, 2],
    });
    let v = view(&host);
    assert!(v.buy_enabled, "one free use");
    assert_eq!(
        v.cost,
        Some(CostView {
            text: StringKey::nested_numbered(0x438, &[0x81a], 1).expect("key"),
            affordable: true,
        })
    );
    let mut tree = tree();
    host.frame(&mut tree, None, StringKey::Id(3), None);
    let buy = host
        .window
        .as_ref()
        .map(eden_ui::game::vendor::unlock_skill::UnlockSkillWindow::buy_button)
        .expect("open");
    assert!(host.on_notify(&mut tree, Notify::Activated(buy)));
    assert_eq!(
        host.take_orders(),
        [GameOrder::InteractResponse {
            option: 0x1000_0006
        }]
    );
    let flags = |h: &UnlockSkillHost, skill| {
        h.page
            .as_ref()
            .and_then(|p| p.entries().iter().find(|e| e.skill == skill))
            .map(|e| e.flags)
    };
    host.pump_account(&MiscMessage::SkillUnlocked {
        skill: 7,
        silent: 1,
    });
    assert_eq!(flags(&host, 7), Some(0), "silent");
    host.pump_account(&MiscMessage::SkillUnlocked {
        skill: 7,
        silent: 0,
    });
    assert_eq!(flags(&host, 7), Some(us::UNLOCKED));
}

/// The bought skill's `28` hands the selection to the next locked one, before
/// `204` or after, and from the end to the first; a closed group is passed
/// over, and a row picked meanwhile stays. Fails when `next_after` is left out,
/// or asked after the row moved to the end.
#[test]
fn an_unlocked_skill_hands_the_selection_on() {
    let mut tree = tree();
    let mut host = UnlockSkillHost::default();
    host.set_inputs(Some(table()), 10_000, Some(1));
    host.open();
    host.pump_skills(&[
        SkillMessage::List {
            kind: 2,
            skills: vec![2, 3, 4, 5],
        },
        SkillMessage::ListFinalize {
            transaction: us::SERVICE,
        },
    ]);
    let mut unlock = |from: u32, picked: Option<u32>, success_first: bool| {
        if let Some(p) = host.page.as_mut() {
            p.select(from);
        }
        host.dirty = true;
        host.frame(&mut tree, None, StringKey::Id(3), None);
        let buy = host.window.as_ref().expect("open").buy_button();
        assert!(host.on_notify(&mut tree, Notify::Activated(buy)));
        assert_eq!(host.take_orders().len(), 1, "skill {from}");
        if let Some(s) = picked {
            // What a row's click does.
            host.page.as_mut().expect("open").select(s);
            host.bought = None;
        }
        if success_first {
            host.on_success();
        }
        host.pump_account(&MiscMessage::SkillUnlocked {
            skill: u16::try_from(from).expect("small"),
            silent: 0,
        });
        host.on_success();
        host.frame(&mut tree, None, StringKey::Id(3), None);
        assert_eq!(host.reveal, None, "taken by the window");
        host.page.as_ref().and_then(UnlockSkillPage::selected)
    };
    assert_eq!(unlock(3, None, true), Some(4));
    assert_eq!(unlock(5, None, false), Some(2), "round to the first");
    assert_eq!(unlock(2, Some(3), true), Some(3), "the player's pick");
    assert_eq!(unlock(4, None, true), Some(4), "none left");
}

/// A profession click sends `CtoS 59 {0x10000000 | p << 16}`; Buy
/// with no table sends nothing; Exit closes and sends nothing.
#[test]
fn a_profession_click_sends_the_list_request() {
    let mut tree = tree();
    let mut host = UnlockSkillHost::default();
    host.set_inputs(None, 5_000, Some(1));
    host.open();
    host.pump_skills(&[
        SkillMessage::List {
            kind: 2,
            skills: vec![6],
        },
        SkillMessage::ListFinalize {
            transaction: us::SERVICE,
        },
    ]);
    if let Some(p) = host.page.as_mut() {
        p.select(6);
    }
    host.frame(&mut tree, None, StringKey::Id(3), None);
    let buy = host
        .window
        .as_ref()
        .map(eden_ui::game::vendor::unlock_skill::UnlockSkillWindow::buy_button)
        .expect("open");
    host.on_notify(&mut tree, Notify::Activated(buy));
    assert_eq!(host.take_orders(), Vec::<GameOrder>::new(), "no table");
    let window = host.window.as_ref().map(|w| w.window).expect("open");
    let monk = tree.child(window, us::FIRST_BUTTON_CODE + 2).expect("Monk");
    assert!(host.on_notify(&mut tree, Notify::Activated(monk)));
    assert_eq!(
        host.take_orders(),
        [GameOrder::InteractResponse {
            option: 0x1003_0000
        }]
    );
    assert!(host.on_notify(&mut tree, Notify::CloseClicked(window)));
    assert!(!host.is_open());
    assert_eq!(host.take_orders(), Vec::<GameOrder>::new());
}

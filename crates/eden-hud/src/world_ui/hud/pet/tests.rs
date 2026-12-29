#![allow(clippy::unwrap_used, reason = "test fixtures")]

use super::*;
use eden_ui::game::pet_panel::SLOTS;

/// A tree whose pet slot rows have their visible bit set for `open`.
fn tree_with(open: &[usize]) -> Tree {
    let mut tree = eden_ui::game::test_support::tree([1024, 768]);
    let mut file = tree.placements().clone();
    for slot in 0..SLOTS {
        if let Some(key) = slot_window(slot) {
            let row = eden_ui::game::WindowPlacement::reset(open.contains(&slot));
            file.rows.insert(key, row);
        }
    }
    tree.apply_placements(&file);
    tree
}

fn row(agent: u32, mode: u32, target: u32) -> PetRow {
    PetRow {
        pet: Pet {
            agent,
            mode,
            target,
        },
        slot: 0,
        name: None,
        number: 4,
        health: StatView::unavailable(),
        fight: FightNames::default(),
    }
}

/// The Fight tip names the pet with its own target (`0xdbde`), else a
/// hostile selection (`0xdbdd`), else the pet alone (`0xdbdf`); an agent
/// out of view is "(Unknown)" (`0x2c0`). Fails when the selection is named over
/// the pet's own target.
#[test]
fn the_fight_tip_names_the_pet_and_whom_it_attacks() {
    let pet = names::wire_name(&[0x8101, 0x730d]);
    let foe = names::wire_name(&[0x8102, 0x730e]);
    let unknown = names::hero_name(NO_NAME).unwrap();
    let with = |target| FightNames {
        pet: pet.clone(),
        target,
    };
    let p = pet.clone().unwrap();
    let f = foe.clone().unwrap();
    assert_eq!(
        fight_text(&with(FightTarget::Own(foe.clone()))),
        names::naming_two(0xdbde, &p, &f)
    );
    assert_eq!(
        fight_text(&with(FightTarget::Selected(foe.clone()))),
        names::naming_two(0xdbdd, &p, &f)
    );
    assert_eq!(
        fight_text(&with(FightTarget::Own(None))),
        names::naming_two(0xdbde, &p, &unknown)
    );
    assert_eq!(
        fight_text(&with(FightTarget::Nobody)),
        names::naming(0xdbdf, &p, None)
    );
    let nameless = FightNames::default();
    assert_eq!(fight_text(&nameless), names::naming(0xdbdf, &unknown, None));
}

/// No panel opens by itself while its slot's row is hidden; the pet button
/// opens it; Guard sends `22` (target 0) then `21` (mode 1); Fight with the
/// pet's own target selected releases it keeping the mode; the close box
/// closes it until the button opens it again; the pet leaving closes it.
/// Fails when the mode order is sent first, or the panel opens at first sight.
#[test]
fn the_pet_button_opens_the_panel_which_sends_the_clients_orders() {
    let mut tree = tree_with(&[]);
    let mut host = PetHost::default();
    let mut service = StringService::unavailable();
    host.frame(&mut tree, &mut service, &[row(40, 2, 0)], true);
    assert!(host.panel(40).is_none(), "no open by itself");
    host.toggle(40);
    host.frame(&mut tree, &mut service, &[row(40, 2, 0)], true);
    assert!(host.is_open(40));
    let guard = host.panel(40).unwrap().mode_button(1).unwrap();
    assert!(host.on_notify(&mut tree, Notify::Activated(guard), Some(77)));
    let game = |o: &ItemOrder| match o {
        ItemOrder::Game(g) => Some(*g),
        _ => None,
    };
    let sent: Vec<_> = host.take_orders().iter().filter_map(game).collect();
    assert_eq!(
        sent,
        [
            GameOrder::CommandAiPriorityTarget {
                agent: 40,
                target: 0
            },
            GameOrder::CommandAiMode { agent: 40, mode: 1 },
        ]
    );
    host.frame(&mut tree, &mut service, &[row(40, 0, 77)], true);
    let fight = host.panel(40).unwrap().mode_button(0).unwrap();
    assert!(host.on_notify(&mut tree, Notify::Activated(fight), Some(77)));
    let sent: Vec<_> = host.take_orders().iter().filter_map(game).collect();
    assert_eq!(
        sent,
        [
            GameOrder::CommandAiPriorityTarget {
                agent: 40,
                target: 0
            },
            GameOrder::CommandAiMode { agent: 40, mode: 0 },
        ]
    );
    let window = host.panel(40).unwrap().window;
    assert!(host.on_notify(&mut tree, Notify::CloseClicked(window), None));
    host.frame(&mut tree, &mut service, &[row(40, 0, 0)], true);
    assert!(host.panel(40).is_none(), "closed");
    host.toggle(40);
    host.frame(&mut tree, &mut service, &[row(40, 0, 0)], true);
    assert!(host.is_open(40), "the button reopens it");
    host.toggle(40);
    host.frame(&mut tree, &mut service, &[row(40, 0, 0)], true);
    assert!(!host.is_open(40), "and closes it");
    host.toggle(40);
    host.frame(&mut tree, &mut service, &[], true);
    assert!(host.panel(40).is_none() && host.dolls().is_empty());
    host.frame(&mut tree, &mut service, &[row(40, 0, 0)], true);
    assert!(host.panel(40).is_none(), "a pet back is seen anew");
}

/// A pet first seen opens its panel when its slot's row is visible, none
/// before the tree holds the account's rows; a hero's pet takes its hero
/// slot's dialog (code, name, doll), the player's and a hero's open side by
/// side. Fails when every panel is on slot 0.
#[test]
fn each_pet_takes_its_slots_dialog_and_opens_by_its_row() {
    let mut tree = tree_with(&[0, 3]);
    let mut host = PetHost::default();
    let mut service = StringService::unavailable();
    let hero_pet = PetRow {
        slot: 3,
        ..row(51, 1, 0)
    };
    let rows = [
        row(40, 1, 0),
        hero_pet.clone(),
        PetRow {
            slot: 1,
            ..row(52, 1, 0)
        },
    ];
    host.frame(&mut tree, &mut service, &rows, false);
    assert!(host.dolls().is_empty(), "not before the rows");
    host.frame(&mut tree, &mut service, &rows, true);
    assert!(host.is_open(40) && host.is_open(51) && !host.is_open(52));
    let mine = host.panel(40).unwrap();
    assert_eq!(tree.code(mine.window), Some(0x32));
    assert_eq!(tree.name(mine.window), Some("PetCommanderPlayer"));
    let hero = host.panel(51).unwrap();
    assert_eq!(tree.code(hero.window), Some(0x35));
    assert_eq!(tree.name(hero.window), Some("PetCommanderHero2"));
    assert_ne!(mine.doll(), hero.doll());
    assert_eq!(host.dolls().len(), 2);
}

/// The title is the "Pet N: name" template over the pet's coded name and
/// its number, one text kept while both stay and rebuilt when either
/// changes; with no name it still is the template. Fails when the name key is
/// passed through as the title.
#[test]
fn the_pet_title_numbers_the_pets_coded_name() {
    let mut service = StringService::unavailable();
    let mut held = None;
    let named = PetRow {
        name: Some(vec![0x8101, 0x730d]),
        ..row(40, 0, 0)
    };
    let first = title(&mut held, &mut service, &named);
    assert!(matches!(first, StringKey::Wire(_)));
    assert_eq!(title(&mut held, &mut service, &named), first, "kept");
    let other = PetRow {
        number: 5,
        ..named.clone()
    };
    assert_ne!(
        title(&mut held, &mut service, &other),
        first,
        "a new number"
    );
    let built = held.as_ref().map(|(b, _)| b.clone());
    assert_eq!(built, Some((Some(vec![0x8101, 0x730d]), 5)));
    let renamed = PetRow {
        name: Some(vec![0x8102, 0x730e]),
        ..other
    };
    assert_ne!(title(&mut held, &mut service, &renamed), first, "a rename");
    let unnamed = title(&mut held, &mut service, &row(40, 0, 0));
    assert!(matches!(unnamed, StringKey::Wire(_)), "the no-name string");
}

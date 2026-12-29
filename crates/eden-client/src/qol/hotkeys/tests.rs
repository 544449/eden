//! The hotkeys against GWToolbox's `HotkeysWindow` / `TBHotkey` rules.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::assert_is_empty,
    reason = "test fixtures"
)]

use super::*;

/// Two Eden key codes (any two: the rules never read a key's meaning).
const CTRL: u8 = 0x11;
const KEY_F: u8 = 0x46;
const KEY_G: u8 = 0x47;

fn chat(keys: &[u8], message: &str) -> Hotkey {
    let mut hk = Hotkey::new(Kind::SendChat {
        channel: '#',
        message: message.to_owned(),
    });
    hk.set_combo(keys.iter().copied());
    hk
}

fn here() -> Context {
    Context {
        instance: Some(Instance::Explorable),
        profession: 3,
        map: 55,
        pvp_character: false,
        player: 0,
        controller_mode: false,
    }
}

/// The hotkeys as the file gives them back, read without a note.
fn round_trip(hotkeys: &[Hotkey]) -> Vec<Hotkey> {
    let (back, notes) = decode(&encode(hotkeys));
    assert!(notes.is_empty(), "{notes:?}");
    back
}

/// `WndProc`: a combo fires on its last key's down once every key is held;
/// only the most specific of the matches fires (F alone and Ctrl+F both
/// match Ctrl+F: only Ctrl+F); a fired hotkey is latched until released;
/// a key-up hotkey fires on the release. Catches the least specific firing too,
/// a repeat refiring, or key-up ignored.
#[test]
fn the_most_specific_combo_fires_once_per_press() {
    let list = [chat(&[KEY_F], "f"), chat(&[CTRL, KEY_F], "ctrl f")];
    let mut m = Matcher::default();
    assert!(
        m.key(&list, &here(), CTRL, true).fired.is_empty(),
        "expected none"
    );
    assert_eq!(m.key(&list, &here(), KEY_F, true).fired, [1]);
    // A repeat: Ctrl+F is latched, so F alone is the most specific match
    // left (GWToolbox's `check_trigger` drops pressed hotkeys before it
    // counts keys) and fires; a second repeat fires nothing.
    assert_eq!(m.key(&list, &here(), KEY_F, true).fired, [0], "repeat");
    assert!(
        m.key(&list, &here(), KEY_F, true).fired.is_empty(),
        "latched"
    );
    let _ = m.key(&list, &here(), KEY_F, false);
    let _ = m.key(&list, &here(), CTRL, false);
    assert_eq!(m.key(&list, &here(), KEY_F, true).fired, [0], "F alone");
    let _ = m.key(&list, &here(), KEY_F, false);
    let mut up = chat(&[KEY_G], "up");
    up.key_up = true;
    let list = [up];
    assert!(
        m.key(&list, &here(), KEY_G, true).fired.is_empty(),
        "expected none"
    );
    assert_eq!(m.key(&list, &here(), KEY_G, false).fired, [0]);
}

/// `strict_key_combo`: exactly the held keys; `block_gw` swallows the
/// key-down only; `block_other_hotkeys_on_trigger` stops the later ones.
/// Catches a strict combo firing with extra keys held, a block on key-up, or
/// the others still firing.
#[test]
fn strict_block_and_block_others() {
    let mut strict = chat(&[KEY_F], "strict");
    strict.strict = true;
    strict.block_key = true;
    let list = [strict];
    let mut m = Matcher::default();
    let _ = m.key(&list, &here(), KEY_G, true);
    assert!(
        m.key(&list, &here(), KEY_F, true).fired.is_empty(),
        "G held"
    );
    let _ = m.key(&list, &here(), KEY_F, false);
    let _ = m.key(&list, &here(), KEY_G, false);
    let r = m.key(&list, &here(), KEY_F, true);
    assert_eq!((r.fired.as_slice(), r.block), (&[0][..], true));
    assert!(
        !m.key(&list, &here(), KEY_F, false).block,
        "a release never blocks"
    );
    let mut first = chat(&[KEY_G], "a");
    first.block_others = true;
    let list = [first, chat(&[KEY_G], "b")];
    assert_eq!(m.key(&list, &here(), KEY_G, true).fired, [0]);
}

/// `TBHotkey::IsValid`: inactive, a `PvP` character without its switch, the
/// wrong instance, profession or map: not valid. Catches any condition ignored.
#[test]
fn a_hotkey_is_valid_only_where_its_conditions_hold() {
    let at = here();
    let mut hk = chat(&[KEY_F], "x");
    assert!(hk.is_valid(&at));
    hk.instance = Instance::Outpost;
    assert!(!hk.is_valid(&at), "instance");
    hk.instance = Instance::Explorable;
    hk.professions[2] = true;
    assert!(!hk.is_valid(&at), "profession");
    hk.professions[3] = true;
    assert!(hk.is_valid(&at));
    hk.maps = vec![7];
    assert!(!hk.is_valid(&at), "map");
    hk.maps.push(55);
    assert!(hk.is_valid(&at));
    assert!(
        !hk.is_valid(&Context {
            pvp_character: true,
            ..at
        }),
        "PvP"
    );
    hk.on_pvp_character = true;
    assert!(hk.is_valid(&Context {
        pvp_character: true,
        ..at
    }));
    hk.active = false;
    assert!(!hk.is_valid(&at), "inactive");
}

/// The automatic triggers (automatic sends, own switch, default
/// off): nothing fires with the master switch off, even with a hotkey's
/// own trigger on; with it on, only the matching trigger fires. A new
/// hotkey has every trigger off. Catches an automatic send while off.
#[test]
fn nothing_fires_on_its_own_while_off() {
    let fresh = chat(&[KEY_F], "x");
    assert!(
        !fresh.on_explorable && !fresh.on_outpost && !fresh.on_gain_focus && !fresh.on_lose_focus
    );
    let mut on_map = chat(&[KEY_F], "map");
    on_map.on_explorable = true;
    let mut on_focus = chat(&[KEY_G], "focus");
    on_focus.on_gain_focus = true;
    let list = [on_map, on_focus, fresh];
    assert!(
        Matcher::map_entered(&list, &here(), false).is_empty(),
        "expected none"
    );
    assert!(
        Matcher::focus_changed(&list, &here(), true, false).is_empty(),
        "expected none"
    );
    assert_eq!(Matcher::map_entered(&list, &here(), true), [0]);
    let outpost = Context {
        instance: Some(Instance::Outpost),
        ..here()
    };
    assert!(
        Matcher::map_entered(&list, &outpost, true).is_empty(),
        "expected none"
    );
    assert_eq!(Matcher::focus_changed(&list, &here(), true, true), [1]);
    assert!(
        Matcher::focus_changed(&list, &here(), false, true).is_empty(),
        "expected none"
    );
}

/// Each kind's action: the chat line with its channel, the dialog command
/// (`take` for 0), `/tick`, the model use.
#[test]
fn each_kind_fires_its_line_or_use() {
    let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    assert_eq!(chat(&[], "hi").kind.fire(), Fire::Line(u("#hi")));
    assert_eq!(
        Kind::Dialog { id: 0x84 }.fire(),
        Fire::Line(u("/dialog 0x84"))
    );
    assert_eq!(Kind::Dialog { id: 0 }.fire(), Fire::Line(u("/dialog take")));
    assert_eq!(Kind::ToggleTick.fire(), Fire::Line(u("/tick")));
    assert_eq!(
        Kind::UseItem {
            model_id: 6370,
            by_slot: false,
            bag: 0,
            slot: 0,
        }
        .fire(),
        Fire::UseModel(6370)
    );
}

/// The file round-trips every field; an unknown type, a stray line and a
/// combo past [`MAX_KEYS`] are skipped or cut, with notes. Catches a field lost
/// on the way.
#[test]
fn the_file_round_trips_and_bounds_its_input() {
    let mut a = chat(&[CTRL, KEY_F], "hello");
    a.label = "Greet".to_owned();
    a.strict = true;
    a.block_key = true;
    a.on_outpost = true;
    a.maps = vec![55, 248];
    a.professions[1] = true;
    a.instance = Instance::Outpost;
    let mut b = Hotkey::new(Kind::UseItem {
        model_id: 6370,
        by_slot: false,
        bag: 0,
        slot: 0,
    });
    b.active = false;
    b.key_up = true;
    let list = vec![
        a,
        b,
        Hotkey::new(Kind::Dialog { id: 7 }),
        Hotkey::new(Kind::ToggleTick),
    ];
    let back = round_trip(&list);
    assert_eq!(back, list);
    let text = "stray=1\n[hotkey]\ntype=Teleport\n[hotkey]\ntype=Toggle\nToggleID=Tick\n\
                key_combo=1,2,3,4,5,6,7,8,9,10\n";
    let (back, notes) = decode(text);
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].combo.len(), MAX_KEYS);
    assert_eq!(notes.len(), 2, "{notes:?}");
}

/// `map_ids_exclude` (`TBHotkey.cpp` `16dfb39df`): a hotkey
/// is never valid in an excluded map, with or without an include list; the
/// list round-trips through the file under GWToolbox's key and is written
/// only when set.
#[test]
fn excluded_maps_block_a_hotkey_and_round_trip() {
    let at = here();
    let mut hk = chat(&[KEY_F], "hi");
    hk.maps_exclude = vec![at.map];
    assert!(!hk.is_valid(&at), "excluded");
    hk.maps = vec![at.map];
    assert!(!hk.is_valid(&at), "excluded wins over included");
    hk.maps.clear();
    hk.maps_exclude = vec![at.map + 1];
    assert!(hk.is_valid(&at), "another map excluded");
    let text = encode(std::slice::from_ref(&hk));
    assert!(text.contains("map_ids_exclude=56"), "{text}");
    let (back, notes) = decode(&text);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(back, vec![hk]);
    assert!(!encode(&[chat(&[KEY_F], "hi")]).contains("map_ids_exclude"));
}

/// `Target`, `DropUseBuff`, `FlagHero`, `EquipItem` (by slot), `GWKey`,
/// `Move`, `CommandPet` and `Toggle` Clicker / `CoinDrop` round-trip through
/// the file with GWToolbox's ini keys, and `Target` and `DropUseBuff` fire
/// their line and skill. Odd files: an out-of-range target type reads as NPC,
/// the hero clamps to 0..=11, a bare `Move`'s range is `Range::Compass`, an
/// unnamed pet behaviour reads as Fight and GWToolbox's numeric `ToggleID`
/// reads too. Fails when the type word table is shifted, the hero clamp is
/// dropped, `Move`'s default range is 0 or the `"2"` arm is missing.
#[test]
fn every_kind_fires_and_round_trips_and_odd_values_read_as_gwtoolbox() {
    type Odd = (&'static str, fn(&Kind) -> bool);
    use crate::qol::toggle_hotkey::Target;
    let kinds = [
        Kind::Target {
            target: 1,
            id: "6062".to_owned(),
        },
        Kind::DropUseBuff { skill: 2_358 },
        Kind::FlagHero {
            hero: 3,
            degree: Real(-45.5),
            distance: Real(300.0),
        },
        Kind::EquipItem {
            by_item: false,
            bag: 2,
            slot: 7,
            item: crate::qol::equip_hotkey::EquipMatch::default(),
        },
        Kind::UiKey { action: 0x93 },
        Kind::Move {
            to_target: true,
            x: Real(-1200.5),
            y: Real(300.0),
            range: Real(2500.0),
            from: Real(100.0),
        },
        Kind::CommandPet { behavior: 2 },
        Kind::Toggle(Target::Clicker),
        Kind::Toggle(Target::CoinDrop),
    ];
    assert_eq!(
        kinds[0].fire(),
        Fire::Line("/target gadget 6062".encode_utf16().collect())
    );
    assert_eq!(kinds[1].fire(), Fire::DropUseBuff(2_358));
    let back = round_trip(&kinds.clone().map(Hotkey::new));
    assert_eq!(back.len(), kinds.len());
    for (hk, kind) in back.iter().zip(&kinds) {
        assert_eq!(&hk.kind, kind);
    }
    let odd: [Odd; 5] = [
        (
            "type=Target\nTargetType=7",
            |k| matches!(k, Kind::Target { target: 0, id } if *id == TARGET_DEFAULT_ID),
        ),
        ("type=FlagHero\nhero=40", |k| {
            matches!(k, Kind::FlagHero { hero: 11, .. })
        }),
        (
            "type=Move",
            |k| matches!(k, Kind::Move { to_target: false, range, .. } if range.0 == MOVE_DEFAULT_RANGE),
        ),
        ("type=CommandPet\nbehavior=9", |k| {
            matches!(k, Kind::CommandPet { behavior: 0 })
        }),
        ("type=Toggle\nToggleID=2", |k| {
            matches!(k, Kind::Toggle(Target::CoinDrop))
        }),
    ];
    for (ini, reads) in odd {
        let (read, _) = decode(&format!("[hotkey]\n{ini}\n"));
        let kind = read.first().map(|h| &h.kind);
        assert!(kind.is_some_and(reads), "{ini:?}: {kind:?}");
    }
}

/// `Duplicate` puts a "(Copy)" right after the original; the
/// moves swap with a neighbour and stop at the ends. Fails when the copy is
/// inserted at the end.
#[test]
fn duplicate_and_moves_follow_tb_hotkey() {
    let mut list = vec![
        Hotkey::new(Kind::ToggleTick),
        Hotkey::new(Kind::Dialog { id: 1 }),
    ];
    list[1].label = "Take".to_owned();
    assert_eq!(duplicate(&mut list, 1), Some(2));
    assert_eq!(list[2].label, "Take (Copy)");
    assert_eq!(duplicate(&mut list, 2), Some(3));
    // GWToolbox cuts `" (Copy "` (a space after it), which `"Take (Copy)"`
    // does not hold: the suffix repeats, as there.
    assert_eq!(list[3].label, "Take (Copy) (Copy)");
    assert_eq!(duplicate(&mut list, 0), Some(1));
    assert_eq!(
        list[1].label, "Toggle (Copy)",
        "no label: the kind's name (OURS)"
    );
    assert_eq!(move_up(&mut list, 0), None);
    assert_eq!(move_down(&mut list, 0), Some(1));
    assert_eq!(list[0].label, "Toggle (Copy)");
    let bottom = list.len() - 1;
    assert_eq!(move_down(&mut list, bottom), None);
    assert_eq!(move_up(&mut list, bottom), Some(bottom - 1));
}

/// An Equip Item by item round-trips its
/// attributes under GWToolbox's keys (`EquipBy` 0, `ModelId`,
/// `ModStructSize`, `ModStruct` as `%08x` words) and the name's hash; it
/// fires its match; `check` wants the model, the name and every mod word.
/// Fails when `check` ignores the mod words.
#[test]
fn equip_item_by_item_round_trips_and_matches() {
    use crate::qol::equip_hotkey::EquipMatch;
    let item = EquipMatch {
        model_id: 1234,
        name_hash: 0x0123_4567_89ab_cdef,
        mods: vec![0x2418_0002, 0x2758_0001],
    };
    let hk = Hotkey::new(Kind::EquipItem {
        by_item: true,
        bag: 0,
        slot: 0,
        item: item.clone(),
    });
    let text = encode(std::slice::from_ref(&hk));
    assert!(
        text.contains("EquipBy=0\nBag=0\nSlot=0\nModelId=1234\nEncodedNameHash=0123456789abcdef\nModStructSize=2\nModStruct=24180002 27580001\n"),
        "{text}"
    );
    let (back, notes) = decode(&text);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(back, vec![hk.clone()]);
    assert_eq!(hk.kind.fire(), Fire::EquipMatch(item.clone()));
    assert!(item.check(1234, 0x0123_4567_89ab_cdef, &[0x2418_0002, 0x2758_0001]));
    assert!(!item.check(1234, 0x0123_4567_89ab_cdef, &[0x2418_0002, 0x2758_0002]));
    assert!(!item.check(1234, 0x0123_4567_89ab_cdef, &[0x2418_0002]));
    assert!(!item.check(1234, 1, &item.mods));
    assert!(!item.check(1235, item.name_hash, &item.mods));
    // GWToolbox's own ini (no hash): the model and mods read, the size cuts.
    let (gwtb, _) = decode(
        "[hotkey]\ntype=EquipItem\nEquipBy=0\nModelId=5\nModStructSize=1\nModStruct=0000000a 0000000b\n",
    );
    assert!(matches!(
        gwtb.first().map(|h| &h.kind),
        Some(Kind::EquipItem { by_item: true, item, .. })
            if item.model_id == 5 && item.mods == vec![0xa]
    ));
}

/// `HotkeyMove::Execute`'s range gate and stand-off. Fails without the `range
/// != 0` test.
#[test]
fn move_point_keeps_range_and_stops_short() {
    assert_eq!(
        move_point([0.0, 0.0], [300.0, 400.0], 0.0, 0.0),
        Some([300.0, 400.0])
    );
    assert_eq!(move_point([0.0, 0.0], [300.0, 400.0], 499.0, 0.0), None);
    assert_eq!(
        move_point([0.0, 0.0], [0.0, 400.0], 500.0, 100.0),
        Some([0.0, 300.0])
    );
    assert_eq!(
        move_point([5.0, 5.0], [5.0, 5.0], 0.0, 100.0),
        Some([5.0, 5.0])
    );
}

/// The mode switches (`HotkeysWindow.cpp` 222, 571-579): out of gamepad
/// mode `trigger_in_desktop_mode` gates a key, in it
/// `trigger_in_controller_mode`; a strict combo ignores both; entering an
/// explorable area reads them too. Both survive the file (written only when
/// off) and read as on when absent.
/// Fails on a switch read in the wrong mode, or a strict combo gated.
#[test]
fn the_mode_switches_gate_firing_and_round_trip() {
    let mut desk = chat(&[KEY_F], "f");
    desk.controller_mode = false;
    let pad = Context {
        controller_mode: true,
        ..here()
    };
    let fired = |hk: &Hotkey, at: &Context| {
        Matcher::default()
            .key(std::slice::from_ref(hk), at, KEY_F, true)
            .fired
    };
    assert_eq!(fired(&desk, &here()), [0]);
    assert!(
        fired(&desk, &pad).is_empty(),
        "gamepad mode: its switch off"
    );
    let mut strict = desk.clone();
    strict.strict = true;
    assert_eq!(
        fired(&strict, &pad),
        [0],
        "a strict combo skips the switches"
    );
    desk.on_explorable = true;
    let auto = |at: &Context| Matcher::map_entered(std::slice::from_ref(&desk), at, true);
    assert_eq!(auto(&here()), [0]);
    assert!(auto(&pad).is_empty());
    let mut off = chat(&[KEY_F], "f");
    off.desktop_mode = false;
    off.controller_mode = false;
    assert!(fired(&off, &here()).is_empty());
    assert!(fired(&off, &pad).is_empty());
    let (back, _) = decode(&encode(&[off.clone(), chat(&[KEY_G], "g")]));
    assert!(!back[0].desktop_mode && !back[0].controller_mode);
    assert!(
        back[1].desktop_mode && back[1].controller_mode,
        "absent: on"
    );
}

/// "Display message when triggered" is on but for a
/// `Target` (`HotkeyTarget.cpp` 16), always written, and read back.
#[test]
fn the_display_message_switch_defaults_by_kind_and_round_trips() {
    assert!(chat(&[KEY_F], "f").show_message);
    let target = Hotkey::new(Kind::Target {
        target: 0,
        id: String::new(),
    });
    assert!(!target.show_message);
    let mut quiet = chat(&[KEY_F], "f");
    quiet.show_message = false;
    let text = encode(&[quiet, target]);
    assert!(text.contains("show_message_in_emote_channel=0"));
    let (back, _) = decode(&text);
    assert!(!back[0].show_message && !back[1].show_message);
}

/// "Display error message on failure" is on by
/// default, always written and read back; the Dialog / Target / Move
/// trigger lines are GWToolbox's unnamed forms.
#[test]
fn the_error_switch_round_trips_and_the_trigger_lines_match_gwtoolbox() {
    let mut quiet = chat(&[KEY_F], "f");
    assert!(quiet.show_error);
    quiet.show_error = false;
    let text = encode(&[quiet, chat(&[KEY_F], "g")]);
    assert!(text.contains("show_error_on_failure=0"));
    assert!(text.contains("show_error_on_failure=1"));
    let (back, _) = decode(&text);
    assert!(!back[0].show_error && back[1].show_error);
    let en = crate::ui_strings::Language(0);
    assert_eq!(
        Kind::Dialog { id: 0x84 }.trigger_message("", en).as_deref(),
        Some("Sent dialog  (132)")
    );
    let target = Kind::Target {
        target: 1,
        id: "nearest".to_owned(),
    };
    assert_eq!(
        target.trigger_message("", en).as_deref(),
        Some("Triggered Target Signpost nearest")
    );
    assert_eq!(
        target
            .trigger_message("", crate::ui_strings::Language(3))
            .as_deref(),
        Some("Ziel ausgelöst: Wegweiser nearest"),
        "German (`de.tsv`)"
    );
    assert_eq!(Kind::ToggleTick.trigger_message("", en), None);
}

/// Catches a kind's name (Dialog Name, Move's Name, Target's Hotkey label, Item
/// Name) not kept through the file, not in the messages GWToolbox prints it in,
/// or kept for a kind without one.
#[test]
fn a_kinds_name_is_kept_and_printed_as_gwtoolbox() {
    let mut dialog = Hotkey::new(Kind::Dialog { id: 0x84 });
    dialog.name = "Take quest".to_owned();
    let mut tick = Hotkey::new(Kind::ToggleTick);
    tick.name = "ignored".to_owned();
    let back = round_trip(&[dialog, tick]);
    assert_eq!(back[0].name, "Take quest");
    assert_eq!(back[1].name, "", "no name for a Tick toggle");
    assert_eq!(
        back[0]
            .kind
            .trigger_message(&back[0].name, crate::ui_strings::Language(0))
            .as_deref(),
        Some("Sent dialog Take quest (132)")
    );
    let target = Kind::Target {
        target: 0,
        id: "nearest".to_owned(),
    };
    assert_eq!(
        target
            .trigger_message("Merchant", crate::ui_strings::Language(0))
            .as_deref(),
        Some("Triggered Target Merchant")
    );
    assert!(
        Kind::UseItem {
            model_id: 1,
            by_slot: false,
            bag: 0,
            slot: 0,
        }
        .takes_name()
    );
    assert!(!Kind::ToggleTick.takes_name());
}

/// A hotkey naming characters is valid only for
/// them (made-up names; the fix-up capitalises a typed name); the names
/// round-trip, the old single `player_name` read too.
#[test]
fn a_hotkey_naming_characters_fires_only_for_them() {
    let mut hk = chat(&[KEY_F], "f");
    hk.player_names = super::name_list("Test Ranger, test mesmer, Test Ranger");
    assert_eq!(hk.player_names.len(), 2, "no repeats");
    let mut at = here();
    assert!(!hk.is_valid(&at), "unknown player");
    at.player = crate::args::typed_name_key("Test Ranger");
    assert!(hk.is_valid(&at));
    at.player = crate::args::typed_name_key("Someone Else");
    assert!(!hk.is_valid(&at));
    let text = encode(&[hk]);
    assert!(text.contains("player_names=Test Ranger,test mesmer"));
    let (back, _) = decode(&text.replace("player_names=", "player_name=Third Name\nplayer_names="));
    assert_eq!(back[0].player_names.len(), 3);
}

/// The NPC range gate passes without an NPC or a
/// distance, else only with that NPC nearer than the distance; it
/// round-trips.
#[test]
fn the_npc_range_gate_needs_that_npc_near() {
    use super::{Real, in_range_of_npc};
    assert!(in_range_of_npc((Real(0.0), 0), []));
    assert!(
        in_range_of_npc((Real(0.0), 77), []),
        "no distance: anywhere"
    );
    assert!(!in_range_of_npc((Real(500.0), 77), [(78, 10.0)]));
    assert!(!in_range_of_npc((Real(500.0), 77), [(77, 600.0)]));
    assert!(in_range_of_npc(
        (Real(500.0), 77),
        [(78, 10.0), (77, 499.0)]
    ));
    let mut hk = chat(&[KEY_F], "f");
    hk.in_range = (Real(500.0), 77);
    let (back, _) = decode(&encode(&[hk]));
    assert_eq!(back[0].in_range, (Real(500.0), 77));
}

/// `HotkeyAction` ("Execute...") fires GWToolbox's
/// commands (`/chest`, `/title`, `/enter`) or a one-coin drop; `HotkeyUseItem`
/// by slot fires its bag slot; both round-trip through the file under
/// GWToolbox's keys (`ActionID`; `UseBy`, `Bag`, `Slot`), and an unknown
/// action reads as the chest. Fails when `fire` ignores `by_slot`.
#[test]
fn actions_and_use_by_slot_fire_and_round_trip() {
    let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let action = |action| Kind::Action { action };
    assert_eq!(action(ACTION_CHEST).fire(), Fire::Line(u("/chest")));
    assert_eq!(action(ACTION_DROP_GOLD).fire(), Fire::DropGold);
    assert_eq!(action(ACTION_TITLE).fire(), Fire::Line(u("/title")));
    assert_eq!(action(ACTION_ENTER).fire(), Fire::Line(u("/enter")));
    let slot = Kind::UseItem {
        model_id: 6370,
        by_slot: true,
        bag: 2,
        slot: 7,
    };
    assert_eq!(slot.fire(), Fire::UseSlot { bag: 2, slot: 7 });
    let list: Vec<Hotkey> = ACTIONS
        .iter()
        .map(|&a| Hotkey::new(action(a)))
        .chain([Hotkey::new(slot)])
        .collect();
    let text = encode(&list);
    assert!(
        text.contains("UseBy=1\nItemID=6370\nBag=2\nSlot=7\n"),
        "{text}"
    );
    let (back, notes) = decode(&text);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(back, list);
    let (back, _) = decode("[hotkey]\ntype=Action\nActionID=1\n");
    assert_eq!(back.first().map(|h| &h.kind), Some(&action(ACTION_CHEST)));
}

/// A named group with a nested group: `Farm` holds a chat line and
/// `Inner` (which holds a tick); a top-level hotkey after them.
fn grouped() -> Vec<Hotkey> {
    let mut farm = Hotkey::new(Kind::Group);
    farm.label = "Farm".to_owned();
    farm.set_combo([KEY_G]);
    let mut a = chat(&[KEY_F], "a");
    a.depth = 1;
    let mut inner = Hotkey::new(Kind::Group);
    inner.label = "Inner".to_owned();
    inner.depth = 1;
    let mut tick = Hotkey::new(Kind::ToggleTick);
    tick.depth = 2;
    vec![farm, a, inner, tick, chat(&[CTRL], "top")]
}

/// `HotkeyGroup` in the file: a group is its own `HotkeyGroup` entry, a
/// member names its group's label in `group`, siblings keep `sort_order`;
/// the list round-trips, nested group included. Catches a lost `group` line or
/// depth.
#[test]
fn a_group_and_its_members_round_trip() {
    let list = grouped();
    let text = encode(&list);
    assert!(text.contains("type=HotkeyGroup\n"), "{text}");
    assert!(text.contains("group=Farm\n"), "{text}");
    assert!(text.contains("group=Inner\n"), "{text}");
    let (back, notes) = decode(&text);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(back, list);
    assert_eq!(members(&back, 0), vec![1, 2]);
    assert_eq!(members(&back, 2), vec![3]);
    assert_eq!(parent(&back, 3), Some(2));
    assert_eq!(parent(&back, 4), None);
}

/// A GWToolbox hotkeys ini (invented text, GWToolbox's shape): sections
/// `[hotkey-NNNN:Type]`, `true` / `false` switches, a member read before its
/// group's own section (the group is made, then the section takes it),
/// `sort_order` reordering siblings. It loads, and Eden's file of it reads
/// back the same. Catches the header ignored, `true` read as off, or the early
/// member lost.
#[test]
fn a_gwtoolbox_ini_with_groups_loads_and_round_trips() {
    let ini = "\
[hotkey-0000:SendChat]
msg=second
channel=#
active=true
group=Farm
sort_order=1
[hotkey-0001:HotkeyGroup]
label=Farm
active=false
sort_order=0
trigger_on_explorable=true
[hotkey-0002:Dialog]
DialogID=7
group=Farm
sort_order=0
[hotkey-0003:Move]
type=1
x=10
y=20
sort_order=1
";
    let (list, notes) = decode(ini);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(list.len(), 4);
    assert!(list[0].is_group());
    assert_eq!(list[0].label, "Farm");
    assert!(!list[0].active && list[0].on_explorable);
    assert_eq!(list[1].kind, Kind::Dialog { id: 7 });
    assert_eq!(list[2].kind.section(), "SendChat");
    assert!(list[2].active, "`true` is on");
    assert_eq!((list[1].depth, list[2].depth, list[3].depth), (1, 1, 0));
    assert!(matches!(
        list[3].kind,
        Kind::Move {
            to_target: true,
            ..
        }
    ));
    let back = round_trip(&list);
    assert_eq!(back, list);
    // A later group of the same name takes the members and replaces it.
    let twice = "[hotkey-0:HotkeyGroup]\nlabel=G\n[hotkey-1:Dialog]\ngroup=G\n\
                 [hotkey-2:HotkeyGroup]\nlabel=G\nactive=false\n";
    let (list, _) = decode(twice);
    assert_eq!(list.len(), 2);
    assert!(!list[0].active, "the later group");
    assert_eq!(list[1].depth, 1);
}

/// `HotkeyGroup::Toggle`: not ongoing, its ACTIVE own members toggle (not
/// an inactive one, not a nested group's members); ongoing, only its
/// ongoing members. Catches inactive members run, or grandchildren run
/// directly.
#[test]
fn a_group_toggle_runs_its_active_members() {
    let mut list = grouped();
    assert_eq!(group_toggle(&list, 0, false, |_| false), vec![1, 2]);
    list[1].active = false;
    assert_eq!(group_toggle(&list, 0, false, |_| false), vec![2]);
    assert_eq!(group_toggle(&list, 2, false, |_| false), vec![3]);
    assert_eq!(group_toggle(&list, 0, true, |m| m == 1), vec![1]);
    assert_eq!(group_toggle(&list, 4, false, |_| true), Vec::<usize>::new());
    assert_eq!(list[0].kind.fire(), Fire::Group, "`Execute` does nothing");
}

/// `MoveUp` / `MoveDown` move a group with its members as one, only among
/// its siblings; `SetGroup` moves a hotkey into a group (never a group into
/// its own member) and back to the top; a deleted group's members take its
/// place; a group does not duplicate. Catches a member left behind.
#[test]
fn groups_reorder_as_a_unit() {
    let mut list = grouped();
    assert_eq!(move_down(&mut list, 0), Some(1));
    assert_eq!(list[0].kind.section(), "SendChat");
    assert!(list[1].is_group() && list[1].label == "Farm");
    assert_eq!(members(&list, 1), vec![2, 3]);
    assert_eq!(move_up(&mut list, 1), Some(0));
    assert_eq!(list, grouped());
    // Inside a group: only among its siblings.
    assert_eq!(move_up(&mut list, 1), None);
    assert_eq!(
        move_down(&mut list, 1),
        Some(3),
        "past Inner and its member"
    );
    assert_eq!(list[1].label, "Inner");
    assert_eq!(move_down(&mut list, 3), None, "the last member");
    let mut list = grouped();
    assert_eq!(
        set_group(&mut list, 0, Some(2)),
        None,
        "into its own member"
    );
    assert_eq!(set_group(&mut list, 4, Some(2)), Some(4));
    assert_eq!(list[4].depth, 2);
    assert_eq!(members(&list, 2), vec![3, 4]);
    assert_eq!(set_group(&mut list, 2, None), Some(2));
    assert_eq!(
        list.iter().map(|h| h.depth).collect::<Vec<_>>(),
        [0, 1, 0, 1, 1]
    );
    assert_eq!(new_group_label(&list, 99), "Group 2");
    assert_eq!(duplicate(&mut list, 0), None);
    let mut list = grouped();
    assert!(remove(&mut list, 0).is_some_and(|g| g.is_group()));
    assert_eq!(
        list.iter().map(|h| h.depth).collect::<Vec<_>>(),
        [0, 0, 1, 0]
    );
}

/// A member fires on entering an explorable area when its group has the
/// trigger (`inherited_trigger`). Catches the group's switch ignored.
#[test]
fn a_member_inherits_its_groups_map_trigger() {
    let mut list = grouped();
    list[0].on_explorable = true;
    // Members before their group (`check_order`).
    assert_eq!(Matcher::map_entered(&list, &here(), true), vec![1, 3, 2, 0]);
}

/// `AddHotkeyIfValid`'s order: a group's members (a nested group's first)
/// before the group; so a member that blocks other hotkeys stops its group
/// sharing its keys. Catches list order (the group would fire first and the
/// member's block never apply).
#[test]
fn a_groups_members_are_checked_before_it() {
    let list = grouped();
    let order: Vec<usize> = check_order(&list).map(|(i, _)| i).collect();
    assert_eq!(order, [1, 3, 2, 0, 4]);
    let mut list = grouped();
    list[1].set_combo([KEY_G]);
    list[1].block_others = true;
    let mut m = Matcher::default();
    let fired = m.key(&list, &here(), KEY_G, true).fired;
    assert_eq!(fired, vec![1], "the member, and its block stops the group");
}

/// A GWToolbox ini's keys import as Eden's: `key_combo`'s virtual keys
/// (space-separated; a leading number counts), the older `hotkey` +
/// `modifier` (`MOD_CONTROL | MOD_SHIFT` << 16), `strict_key_combo`; the left
/// mouse button and the Windows key have no Eden key and are noted; the
/// result round-trips through Eden's file. Catches VKs read as Eden codes, or
/// the modifier bits lost.
#[test]
fn a_gwtoolbox_ini_imports_its_keys() {
    let ini = "\
[hotkey-0000:SendChat]
msg=a
channel=#
key_combo=17 16 70x 112
strict_key_combo=true
[hotkey-0001:Dialog]
DialogID=1
hotkey=71
modifier=393216
[hotkey-0002:Dialog]
DialogID=2
key_combo=1 91 96
";
    let (list, notes) = decode(ini);
    // Ctrl 0x01, Shift 0x02, F 0x46, F1 0x20.
    assert_eq!(list[0].combo, vec![0x01, 0x02, 0x20, 0x46]);
    assert!(list[0].strict);
    assert_eq!(list[1].combo, vec![0x01, 0x02, 0x47], "G with Ctrl + Shift");
    assert_eq!(list[2].combo, vec![0x5f], "numpad 0 only");
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("0x01 0x5B"), "{notes:?}");
    let back = round_trip(&list);
    assert_eq!(back, list);
    assert_eq!(vk_key(0x7b), Some(0x2b), "F12");
    assert_eq!(vk_key(0x69), Some(0x68), "numpad 9");
    assert_eq!(vk_key(0xa3), Some(0x73), "right Control");
    assert_eq!(vk_key(0x13), None, "Pause");
    let side = [0x04, 0x05, 0x06].map(vk_key);
    assert_eq!(side, [0x6d, 0x6e, 0x6f].map(Some), "mouse buttons 3 to 5");
    assert_eq!([1, 2].map(vk_key), [None; 2], "the left and the right one");
}

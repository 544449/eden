use super::*;

#[test]
fn a_town_and_an_incomplete_mission() {
    let bits = MissionBits::default();
    let town = ZoneMapData {
        world: 0,
        kind: 1,
        ..ZoneMapData::default()
    };
    let i = IconInputs {
        mission: 10,
        md: &town,
        marker: false,
        hover: true,
        hard: false,
        bits: &bits,
        faction: NO_FACTION,
    };
    assert_eq!(
        icon_layers(&i),
        [ImageToken {
            list: 11,
            frame: 1,
            blink: false,
            tint: None,
        }]
    );
    let ms = ZoneMapData { kind: 5, ..town };
    let layers = icon_layers(&IconInputs {
        md: &ms,
        hover: false,
        ..i
    });
    // Base 7 and the blinking attention layer 8: not completed.
    assert_eq!(layers.len(), 2);
    assert_eq!(
        (layers[0].list, layers[1].list, layers[1].blink),
        (7, 8, true)
    );
}

/// A Cantha town with a controlling faction
/// stacks its base, the tinted fill (kind 0) and the emblem token (kind
/// 1, the faction fill), the emblem 24 × 24 on the icon's centre; no faction,
/// neither. **Fails if** the emblem token is not pushed.
#[test]
fn a_held_cantha_town_carries_the_emblem_token() {
    let bits = MissionBits::default();
    let town = ZoneMapData {
        world: 2,
        kind: 9,
        ..ZoneMapData::default()
    };
    let i = IconInputs {
        mission: 10,
        md: &town,
        marker: false,
        hover: false,
        hard: false,
        bits: &bits,
        faction: 1,
    };
    let lists: Vec<u32> = icon_layers(&i).iter().map(|t| t.list).collect();
    assert_eq!(lists, [15, FILL_LIST, EMBLEM_LIST]);
    let emblem = icon_layers(&i)[2];
    assert_eq!(
        emblem.rect([100.0, 100.0]),
        Some([88.0, 88.0, 112.0, 112.0])
    );
    let free = IconInputs {
        faction: NO_FACTION,
        ..i
    };
    assert_eq!(icon_layers(&free).len(), 1);
}

#[test]
fn the_medal_is_primary_then_secondary() {
    let bits = MissionBits {
        primary: vec![1 << 3],
        secondary: vec![1 << 3 | 1 << 4],
        ..MissionBits::default()
    };
    assert_eq!(bits.medal(3, false), 3);
    assert_eq!(bits.medal(4, false), 1);
    assert_eq!(bits.medal(5, false), 0);
    // The made-up list 2: geometry row 2, 32-texel cells on a 128 × 128 sheet.
    use_test_image_lists();
    let t = ImageToken {
        list: 2,
        frame: 5,
        blink: false,
        tint: None,
    };
    assert_eq!(t.uv(), [0.25, 0.25, 0.5, 0.5]);
}

/// A layer keeps its own cell size, anchored on the icon's centre, and
/// the icon is `max(cell − margins)` (the geometry table). Stretching every
/// layer to the largest cell draws a 32-texel location pin on a 128-texel icon
/// 4× too large. Fails when `rect` gets the icon's size.
#[test]
fn a_layer_keeps_its_cell_and_anchor() {
    // The made-up lists: list `i` on geometry row `i % 23`.
    use_test_image_lists();
    let token = |list| ImageToken {
        list,
        frame: 0,
        blink: false,
        tint: None,
    };
    // Row 0 (the 128-texel mission shield): margins 40/27 a side.
    assert_eq!(token(0).extent(), Some([48.0, 74.0]));
    // Row 2 (the 32-texel location pin): its tip, (16, 2), on the centre.
    assert_eq!(token(2).extent(), Some([28.0, 32.0]));
    assert_eq!(
        token(2).rect([100.0, 100.0]),
        Some([84.0, 98.0, 116.0, 130.0])
    );
    assert_eq!(
        token(0).rect([100.0, 100.0]),
        Some([36.0, 36.0, 164.0, 164.0])
    );
    // Row 22 (the 256 × 64 vanquish banner) and every list has a row.
    assert_eq!(
        token(22).rect([0.0, 0.0]),
        Some([-128.0, -56.0, 128.0, 8.0])
    );
    for list in 0..58 {
        assert!(token(list).extent().is_some(), "list {list}");
    }
}

/// The lists of mission 3's icon in `world`, `hard` or not, with the
/// primary bit (`p`) and the secondary bit (`s`) in both modes.
fn mission_lists(world: u32, hard: bool, p: bool, s: bool) -> Vec<u32> {
    const M: u32 = 3;
    let bit_words = |on: bool| vec![u32::from(on) << M];
    let bits = MissionBits {
        primary: bit_words(p),
        secondary: bit_words(s),
        hard_primary: bit_words(p),
        hard_secondary: bit_words(s),
        ..MissionBits::default()
    };
    let md = ZoneMapData {
        world,
        kind: 5,
        ..ZoneMapData::default()
    };
    icon_layers(&IconInputs {
        mission: M,
        md: &md,
        marker: false,
        hover: false,
        hard,
        bits: &bits,
        faction: NO_FACTION,
    })
    .iter()
    .map(|t| t.list)
    .collect()
}

/// Chapter 1 (type 5): the swords, secondary then
/// primary, under the shield, then the glow. Fails when the shield comes first
/// (the swords across its face).
#[test]
fn a_chapter1_mission_draws_its_swords_under_the_shield() {
    assert_eq!(mission_lists(0, false, true, true), [10, 9, 7]);
    assert_eq!(mission_lists(0, false, false, true), [10, 7, 8]);
    assert_eq!(mission_lists(0, false, false, false), [7, 8]);
    assert_eq!(mission_lists(0, true, true, true), [53, 52, 55]);
    assert_eq!(mission_lists(0, true, true, false), [52, 50]);
    assert_eq!(mission_lists(0, true, false, false), [50, 51]);
}

/// Chapters 2 and 3:
/// normal mode's base first; hard mode has no normal base and the
/// helmet last. Fails when Chapter 3 hard mode takes the base-first order, or
/// base 16 is kept in hard mode.
#[test]
fn chapters_2_and_3_put_the_hard_mode_helmet_last() {
    // Medal 3 (both bits), medal 2 (primary only), medal 0.
    assert_eq!(mission_lists(2, false, true, true), [16, 18, 19, 20]);
    assert_eq!(mission_lists(2, true, true, true), [52, 53, 54, 55]);
    assert_eq!(mission_lists(2, true, false, false), [51, 50]);
    assert_eq!(mission_lists(4, false, true, false), [30, 31, 32]);
    assert_eq!(mission_lists(4, true, true, false), [52, 53, 50]);
    assert_eq!(mission_lists(4, false, false, false), [30, 24]);
    assert_eq!(mission_lists(5, false, true, true), [39, 40, 41, 42]);
    assert_eq!(mission_lists(5, true, false, false), [51, 50]);
    assert_eq!(mission_lists(5, true, true, true), [52, 53, 54, 55]);
}

/// `(list, frame)` of `mission`'s layers, hovered, for row `md`.
fn layers_of(mission: u32, md: &ZoneMapData, marker: bool, hard: bool) -> Vec<(u32, u32)> {
    let bits = MissionBits {
        primary: vec![1 << 4],
        hard_primary: vec![1 << 5],
        ..MissionBits::default()
    };
    icon_layers(&IconInputs {
        mission,
        md,
        marker,
        hover: true,
        hard,
        bits: &bits,
        faction: NO_FACTION,
    })
    .iter()
    .map(|t| (t.list, t.frame))
    .collect()
}

/// The alias button: the single button (45, overview 46) and the
/// two-layer button (25 + 26, overview 27 + 28, the back at frame 0)
/// at the hover frame; any other alias is the error square. Fails when an alias
/// returns no layers, or the back is at the hover frame.
#[test]
fn an_alias_draws_its_travel_button_in_both_styles() {
    let alias = ZoneMapData {
        flags: FLAG_ALIAS,
        kind: 5,
        ..ZoneMapData::default()
    };
    for m in ALIAS_BUTTONS {
        assert_eq!(layers_of(m, &alias, false, false), [(45, 1)], "{m:#x}");
        assert_eq!(layers_of(m, &alias, true, false), [(46, 1)], "{m:#x}");
    }
    for m in ALIAS_PAIRS {
        assert_eq!(
            layers_of(m, &alias, false, false),
            [(25, 0), (26, 1)],
            "{m:#x}"
        );
        assert_eq!(
            layers_of(m, &alias, true, false),
            [(27, 0), (28, 1)],
            "{m:#x}"
        );
    }
    assert_eq!(layers_of(0x2f7, &alias, false, false), [(ERROR_LIST, 1)]);
}

/// Types 17 and 18: the frame is the (hard-mode) primary bit, hovered
/// or not. Fails when the frame is the hover.
#[test]
fn types_17_and_18_show_their_primary_bit() {
    for (kind, normal, hard) in [(17, 47, 56), (18, 48, 57)] {
        let md = ZoneMapData {
            kind,
            ..ZoneMapData::default()
        };
        // Mission 4 has the normal primary bit, 5 the hard one.
        assert_eq!(layers_of(4, &md, false, false), [(normal, 1)]);
        assert_eq!(layers_of(5, &md, false, false), [(normal, 0)]);
        assert_eq!(layers_of(4, &md, false, true), [(hard, 0)]);
        assert_eq!(layers_of(5, &md, false, true), [(hard, 1)]);
    }
}

/// Every builder's default arm pushes the error token:
/// the 64-texel solid square on the centre,
/// `0xffb000b0`, `0xffff00ff` hovered. Fails when a default arm pushes no
/// layer, or type 14 stays on list 11.
#[test]
fn an_unbuilt_type_draws_the_error_square() {
    let row = |world, kind| ZoneMapData {
        world,
        kind,
        ..ZoneMapData::default()
    };
    // Ch1 3 / 14 / 16; Ch2 4 / 17; Ch3E 6; Ch3N 18; world 6.
    for (world, kind) in [
        (0, 3),
        (0, 14),
        (1, 16),
        (2, 4),
        (2, 17),
        (4, 6),
        (5, 18),
        (6, 1),
    ] {
        assert_eq!(
            layers_of(9, &row(world, kind), false, false),
            [(ERROR_LIST, 1)],
            "world {world} type {kind}"
        );
    }
    // The overview marker has no error arm.
    assert_eq!(
        layers_of(9, &row(0, 3), true, false),
        <[(u32, u32); 0]>::default()
    );
    let square = |frame| ImageToken {
        list: ERROR_LIST,
        frame,
        blink: false,
        tint: None,
    };
    assert_eq!(square(0).solid(), Some([0xb0, 0, 0xb0, 0xff]));
    assert_eq!(square(1).solid(), Some([0xff, 0, 0xff, 0xff]));
    assert_eq!(square(0).extent(), Some([64.0, 64.0]));
    assert_eq!(
        square(0).rect([100.0, 100.0]),
        Some([68.0, 68.0, 132.0, 132.0])
    );
    assert_eq!(
        ImageToken {
            list: 7,
            ..square(0)
        }
        .solid(),
        None
    );
}

/// The image-control format creates a blinking layer at 0.2, so it is never
/// brighter than the blink's high before its first timer, and the
/// first rise starts where the wait left it. Fails when it starts at 1.0.
#[test]
fn a_blinking_layer_waits_at_the_low_opacity() {
    let start = 0.7;
    assert_eq!(blink_opacity(0.0, start), BLINK_LOW);
    assert_eq!(blink_opacity(start - 0.01, start), BLINK_LOW);
    assert_eq!(blink_opacity(start, start), BLINK_LOW);
    let peak = blink_opacity(start + BLINK_RISE, start);
    assert!((peak - BLINK_HIGH).abs() < 1e-5, "{peak}");
}

/// A list takes its geometry row's cell and sheet and registers one frame
/// or every cell of the sheet; a row past the geometry table is no list.
#[test]
fn a_list_follows_its_geometry_row() {
    let pin = list(5, false, 2, 7).expect("row 2");
    assert_eq!(
        (pin.cell, pin.sheet, pin.frames),
        ([32, 32], [128, 128], 16)
    );
    assert_eq!(list(5, true, 2, 7).map(|l| l.frames), Some(1));
    assert_eq!(list(5, false, 22, 7).map(|l| l.frames), Some(2));
    assert_eq!(list(5, false, GEOMETRY.len(), 7), None);
}

/// The client's lists: 58, the location pin (list 1) 16 frames of 32
/// texels, the mission shield (list 7) 128 texels with margins 40/27, the
/// vanquish banner (list 49) 256 × 64; a list past them has no image.
#[test]
fn the_client_image_lists_size_their_icons() {
    let lists = image_lists();
    assert_eq!(lists.len(), 58);
    let token = |list| ImageToken {
        list,
        frame: 0,
        blink: false,
        tint: None,
    };
    let pin = token(1).image().expect("list 1");
    assert_eq!((pin.cell, pin.frames), ([32, 32], 16));
    assert_eq!(token(7).extent(), Some([48.0, 74.0]));
    assert_eq!(token(49).image().map(|l| l.cell), Some([256, 64]));
    assert!((0..58).all(|l| token(l).extent().is_some()));
    assert_eq!(token(58).image(), None);
}

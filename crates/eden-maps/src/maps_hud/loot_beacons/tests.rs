use eden_client::drop_filter::Rarity;

use super::*;

fn flat_pick() -> MapPick {
    let rect = [0.0, 0.0, 6144.0, 6144.0];
    MapPick::new(rect).with_terrain(vec![-100.0; 33 * 33], 33, 33, rect, false)
}

fn on() -> LootBeaconPrefs {
    LootBeaconPrefs {
        enabled: true,
        ..eden_client::options::OptionsPrefs::new().loot_beacons()
    }
}

fn drop(agent: u32, x: f32, rarity: Rarity) -> (LootDrop, Option<WireText>) {
    let d = LootDrop {
        agent,
        pos: [x, 3000.0],
        plane: 0,
        z: -100.0,
        rarity,
        mine: true,
        quote: None,
    };
    (d, None)
}

const CAMERA: Option<([f32; 3], [f32; 3])> =
    Some(([3000.0, 2000.0, -800.0], [3000.0, 3000.0, -100.0]));

/// The module is off by default; on, a gold drop stands in a 24-vertex beam
/// in gold's name colour and two draped rings of the ring sprite's 16x16
/// grid, lifted off the ground; a white drop (white off) and a drop past the
/// compass range from the look-at target draw nothing; no pick draws
/// nothing. **Fails if** the switch, the classification, the range cull,
/// the drape or the ring lift are not read.
#[test]
fn loot_beacons_stand_on_drops() {
    let pick = flat_pick();
    let ground = (Some(&pick), None);
    let mut b = LootBeacons::default();
    let drops = [
        drop(1, 3000.0, Rarity::Gold),
        drop(2, 3100.0, Rarity::White),
        drop(3, 3000.0 + 5100.0, Rarity::Gold),
    ];
    let off = eden_client::options::OptionsPrefs::new().loot_beacons();
    assert!(!off.enabled, "GWToolbox's optional module: off");
    let (beams, rings) = b.frame(off, (&drops, 0), ground, CAMERA);
    assert!(beams.is_empty() && rings.is_empty());

    let (beams, rings) = b.frame(on(), (&drops, 0), ground, CAMERA);
    assert_eq!(beams.len(), 24);
    let ring_len = loot_beacons::RING_DIVS * loot_beacons::RING_DIVS * 6;
    assert_eq!(rings.len(), 2 * ring_len);
    let gold = loot_beacons::rarity_argb(Rarity::Gold).to_be_bytes();
    assert!(beams.iter().all(|v| v.colour[..3] == gold[1..]));
    assert_eq!(beams.iter().map(|v| v.colour[3]).max(), Some(gold[0]));
    assert!(beams.iter().all(|v| (v.position[0] - 3000.0).abs() <= 17.5));
    assert!(
        rings
            .iter()
            .all(|v| v.colour == [gold[1], gold[2], gold[3], gold[0]])
    );
    assert!(
        rings.iter().all(|v| v.position[2] == -100.0 - RING_LIFT),
        "draped on the flat ground, lifted"
    );
    assert_eq!(b.drapes.len(), 1, "only drawn drops are draped");

    let (beams, rings) = b.frame(on(), (&drops, 0), (None, None), CAMERA);
    assert!(beams.is_empty() && rings.is_empty());
    assert!(b.drapes.is_empty());
}

/// `kMaxBuildsPerFrame`: six new drops drape four a frame; the rest wait
/// for the next. **Fails if** the cap is not applied or a drop is never
/// draped.
#[test]
fn loot_beacons_drape_four_a_frame() {
    let pick = flat_pick();
    let ground = (Some(&pick), None);
    let mut b = LootBeacons::default();
    #[allow(clippy::cast_precision_loss, reason = "0..6")]
    let drops: Vec<_> = (0..6)
        .map(|i| drop(i, 2800.0 + 60.0 * i as f32, Rarity::Purple))
        .collect();
    assert_eq!(b.frame(on(), (&drops, 0), ground, CAMERA).0.len(), 4 * 24);
    assert_eq!(b.frame(on(), (&drops, 0), ground, CAMERA).0.len(), 6 * 24);
}

/// A name rule on the decoded name beats the rarity: a white drop matching
/// "/^bone$/" is drawn in the rule's colour; until its name lands it is
/// classed by rarity (white off: nothing); a reserved drop shows only with
/// the reserved switch, at 40% alpha. **Fails if** the rules, their
/// compile on a list change, the decoded name or the dimming are not read.
#[test]
fn loot_beacons_name_rules_and_reserved_drops() {
    let pick = flat_pick();
    let ground = (Some(&pick), None);
    let mut b = LootBeacons::default();
    let row: Vec<String> = ["1", "/^bone$/", "#FF0000FF", "1", "1", "1", "1", "1"]
        .map(str::to_owned)
        .to_vec();
    b.set_rows(&[row]);
    let drops = [drop(1, 3000.0, Rarity::White)];
    assert_eq!(b.frame(on(), (&drops, 0), ground, CAMERA).0, []);
    b.decoded.insert(1, "Bone".to_owned());
    let beams = b.frame(on(), (&drops, 0), ground, CAMERA).0;
    assert_eq!(
        beams.iter().map(|v| v.colour).max(),
        Some([0xFF, 0, 0, 0xFF])
    );

    b.set_rows(&[]);
    let mut theirs = drop(2, 3000.0, Rarity::Gold);
    theirs.0.mine = false;
    let drops = [theirs];
    assert_eq!(b.frame(on(), (&drops, 0), ground, CAMERA).0, []);
    let all = LootBeaconPrefs {
        show_reserved: true,
        ..on()
    };
    let (beams, rings) = b.frame(all, (&drops, 0), ground, CAMERA);
    assert_eq!(beams.iter().map(|v| v.colour[3]).max(), Some(68));
    assert!(rings.iter().all(|v| v.colour[3] == 68));
}

/// The ring sprite (`kRingTextureFileId` 0x2381, which
/// GWToolbox loads whole with `LoadTextureFromFileId`) decodes as a ring: a
/// 128 x 128 image, see-through at the centre and the edges (so GWToolbox's
/// CLAMP and Eden's WRAP sample alike), opaque on a band near the rim. `EDEN_RING_PNG=<path>` also writes it out to look at.
/// **Fails if** the id resolves to another image or the decode garbles it.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
#[allow(
    clippy::integer_division,
    reason = "the 128 x 128 sprite's middle pixel"
)]
fn the_ring_sprite_decodes_as_a_ring() {
    let Some(game_dat) = std::env::var_os(eden_base::run_env::GAME_DAT_ENV) else {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    };
    let loader =
        eden_client::agent_model::AgentLoader::open_legacy_archive(std::path::Path::new(&game_dat))
            .expect("the archive opens");
    let sprite = loader
        .load_texture(RING_TEXTURE_FILE_ID)
        .expect("0x2381 decodes");
    let (w, h) = (sprite.width(), sprite.height());
    if let Some(path) = std::env::var_os("EDEN_RING_PNG") {
        let png = eden_render::png::rgba8_to_png(sprite.pixels(), [w, h]).expect("encoded");
        std::fs::write(path, png).expect("written");
    }
    let alpha = |x: u32, y: u32| sprite.pixels()[((y * w + x) * 4 + 3) as usize];
    let row: Vec<u8> = (0..w).map(|x| alpha(x, h / 2)).collect();
    println!("0x2381: {w}x{h}, alpha across the middle row {row:?}");
    assert_eq!((w, h), (128, 128));
    assert_eq!(alpha(w / 2, h / 2), 0, "see-through centre");
    assert_eq!(
        (alpha(0, 0), row[0], row[127]),
        (0, 0, 0),
        "see-through edges (CLAMP = WRAP)"
    );
    assert_eq!(
        (&row[14..=16], &row[111..=113]),
        (&[255; 3][..], &[255; 3][..]),
        "the band"
    );
}

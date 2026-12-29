// Test scaffolding. The index arithmetic below walks a decoded image whose
// extent this module bounded at 16 MiB before allocating it, and the two
// halvings are a midpoint of a power-of-two texture.
#![allow(clippy::arithmetic_side_effects, clippy::integer_division)]

use crate::map_content::geometry::MapLoader;

/// Five maps chosen for CONTENT, not convenience. Their environments differ in
/// the ways that matter here: 219215 selects a ramp at string index **0** (the
/// index a zone would read as "absent"), 12040 authors **no** cloud layer at
/// all, and the other three carry a full ramp/cloud/sun set.
const MAPS: [u32; 5] = [10682, 11565, 12040, 12244, 219_215];

/// Green-channel RANGE down the middle column and across the middle row.
///
/// **A range, not a mean step**: a ramp is a *smooth* gradient, so adjacent
/// texels differ by 0 or 1 whichever way you walk. A gradient's defining
/// property is its total swing.
///
/// Green because a sky ramp's blue frequently saturates at both ends.
fn ramp_variation(ramp: &super::SkyTexture) -> (u32, u32) {
    let (w, h) = (ramp.width as usize, ramp.height as usize);
    let at = |x: usize, y: usize| u32::from(ramp.rgba[(y * w + x) * 4 + 1]);
    let range = |values: &mut dyn Iterator<Item = u32>| {
        values.fold((u32::MAX, 0_u32), |(lo, hi), v| (lo.min(v), hi.max(v)))
    };
    let (lo, hi) = range(&mut (0..h).map(|y| at(w / 2, y)));
    let down = hi.saturating_sub(lo);
    let (lo, hi) = range(&mut (0..w).map(|x| at(x, h / 2)));
    (down, hi.saturating_sub(lo))
}

/// Set to `1` to turn a missing archive into a failure instead of a skip.
const REQUIRE_GAME_DAT: &str = "EDEN_REQUIRE_GAME_DAT";

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn every_sampled_retail_map_resolves_and_decodes_its_ramp() {
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let loader = match MapLoader::open_legacy_archive(&path) {
        Ok(loader) => loader,
        Err(error) => {
            let required = std::env::var_os(REQUIRE_GAME_DAT).is_some_and(|value| value == "1");
            assert!(
                !required,
                "{REQUIRE_GAME_DAT}=1 but the archive is unusable: {error}"
            );
            println!("SKIPPED -- NOT A PASS: {} ({error})", path.display());
            return;
        }
    };

    for file_id in MAPS {
        let sky = loader
            .sky(file_id)
            .unwrap_or_else(|| panic!("map {file_id} has a global sky"));
        let ramp = sky
            .ramp
            .as_ref()
            .unwrap_or_else(|| panic!("map {file_id} resolves its elevation ramp"));
        // Retail ramps are 1024x256: a WIDE strip, u = azimuth and v =
        // elevation. A square or tall one would mean the axes had been read the
        // wrong way round.
        assert!(
            ramp.width > ramp.height,
            "map {file_id}: the ramp is an elevation strip and must be wider than it is tall; got {}x{}",
            ramp.width,
            ramp.height
        );
        assert_eq!(
            ramp.rgba.len(),
            ramp.width as usize * ramp.height as usize * 4,
            "map {file_id}: the decoded ramp must be exactly RGBA8"
        );
        // Not a flat colour: a ramp that decoded to one value would pass
        // every check above and put a solid sheet on screen.
        let first = ramp.rgba.first().copied();
        assert!(
            ramp.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|t| Some(t[0]) != first),
            "map {file_id}: the ramp decoded to a single colour"
        );

        // THE DEFINING PROPERTY, and the one that catches a wrong DXTL
        // channel assignment. An elevation ramp varies down the image and
        // barely across it: v is elevation, u is azimuth. Reading DXTL's
        // luminance as coverage instead leaves the colour half almost
        // uniform, which collapses the vertical range; swapping the axes
        // would invert the comparison outright.
        // THE DXTL CONTRACT, and the assertion that catches the port
        // being wrong. The ramp is a shell layer, so it reaches the atmosphere
        // program as the D3D9 device holds it: raw `(r, g, b, L)`, the program
        // multiplying the ramp by its own alpha (`sky_format`;
        // `a_dxtl_sky_layer_keeps_its_l_in_alpha_for_the_sky_programs`). The
        // CPU blitter's fold (`AtexReader.cpp`'s `case 'L'`, alpha 255 "BY
        // CONSTRUCTION") would leave every texel opaque, and an L lost on the
        // way would leave none lit: either fails here.
        let (lo, hi) = ramp
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .fold((u8::MAX, 0_u8), |(lo, hi), t| (lo.min(t[3]), hi.max(t[3])));
        println!("    ramp alpha (L): {lo}..={hi}");
        assert!(
            lo < 255 && hi > 0,
            "map {file_id}: a DXTL ramp keeps its L in alpha, so its \
             alpha is neither all 255 (the fold) nor all 0; got {lo}..={hi}"
        );

        // Real dynamic range in SOME direction. A decode that collapsed
        // to a near-flat image would pass every check above.
        //
        // Deliberately NOT `down > across`. Measured over these five
        // maps the green range is 46..=161 down against 26..=98 across,
        // and **map 12040 is 46 down against 67 across** — the ramps
        // carry substantial azimuthal content and are not the 1-D
        // elevation curves a 1-D reading assumes. An elevation-wins
        // assertion would have failed a correct decode, which is the
        // harmful direction.
        let (down, across) = ramp_variation(ramp);
        assert!(
            down.max(across) > 20,
            "map {file_id}: the ramp is nearly flat ({down} down, \
             {across} across); the decode produced no gradient"
        );
        println!("    green range: down={down} across={across}");
        println!(
            "map {file_id}: ramp {}x{}, cloud {:?}, haze {:?}",
            ramp.width,
            ramp.height,
            sky.cloud.as_ref().map(|c| (c.width, c.height)),
            sky.haze_color
        );
    }
}

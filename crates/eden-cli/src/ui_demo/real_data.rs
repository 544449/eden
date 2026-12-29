//! The real client data for layout tests that judge real sizes (a census, a
//! pixel layout): the game executable tables Eden reads at run time, and the
//! archive's faces. Made-up tables are not close enough for those; a
//! test that only needs some text keeps them.
//!
//! The data is found as every retail test finds it: `EDEN_GAME_DAT` (or the
//! profile's archive) and the game executable through the one resolver
//! (`EDEN_GAME_EXE`, beside the archive, Eden's stored copy). Absent, the test
//! prints a skip and returns; under `EDEN_REQUIRE_GAME_DAT=1` it fails.

use eden_ui::game::Resources;

/// Whether `EDEN_REQUIRE_GAME_DAT=1` makes a skip a failure.
fn required() -> bool {
    std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() == Ok("1")
}

/// `true` with the archive and a game executable present;
/// else `false`, printed as a skip.
///
/// # Panics
///
/// Absent under `EDEN_REQUIRE_GAME_DAT=1`.
pub(crate) fn present() -> bool {
    let dat = crate::launcher::profile::game_dat();
    let exe = crate::game_exe::resolve(dat.as_deref()).filter(|p| p.is_file());
    let (Some(_), Some(_)) = (dat, exe) else {
        assert!(
            !required(),
            "EDEN_REQUIRE_GAME_DAT=1 but the real Gw.dat / Gw.exe is not reachable \
             (EDEN_GAME_DAT, EDEN_GAME_EXE)"
        );
        println!(
            "SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to the retail archive, Gw.exe beside it"
        );
        return false;
    };
    true
}

/// `true` with `EDEN_GAME_DAT` set, for a test that needs the archive it
/// names; else `false`, printed as a skip.
///
/// # Panics
///
/// Unset under `EDEN_REQUIRE_GAME_DAT=1`.
pub(crate) fn archive_named() -> bool {
    if std::env::var_os(super::GAME_DAT_ENV).is_some() {
        return true;
    }
    assert!(
        !required(),
        "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
    );
    println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
    false
}

/// The archive's resources (the real faces) with the exe's tables read, or
/// `None` as [`present`] skips.
///
/// # Panics
///
/// As [`present`]; or the data is present and the art will not open.
pub(crate) fn resources() -> Option<Resources> {
    if !present() {
        return None;
    }
    let cache = super::SceneCache::open().expect("the real art opens");
    Some(cache.into_resources())
}

/// **No size and no language draws a script blank**: letters of every script
/// Eden's texts use, in the text faces of the five languages with fonts, from
/// the Small size to the largest step.
///
/// Fails when a range the record does not name is left out.
#[test]
fn every_text_face_has_every_script() {
    let Some(mut res) = resources() else {
        return;
    };
    let letters: Vec<char> = "AéśЖяあカ「한繁简本，…".chars().collect();
    let mut blank = Vec::new();
    for language in [0, 1, 6, 7, 8] {
        for step in -1..5 {
            for face in 0..6 {
                let got = res
                    .face_covering(language, step, face, &letters)
                    .expect("a face");
                let lost = letters.iter().filter(|c| !got.glyphs.contains_key(c));
                let lost: String = lost.collect();
                if !lost.is_empty() {
                    blank.push(format!("{language}/{step}/{face} {lost}"));
                }
            }
        }
    }
    assert!(blank.is_empty(), "{} faces: {blank:?}", blank.len());
}

/// **A script loaded later never changes the size of letters already shown**:
/// in every text face of the five languages with fonts, from the Small size to
/// the largest step, each letter keeps the rows it was first drawn with while
/// the other scripts load, and has the same whichever script came first.
///
/// Fails when a bitmap is judged by every script loaded.
#[test]
fn no_script_changes_the_size_of_another() {
    // One letter a range, the Latin first.
    let forward: Vec<char> = "HéśЖ…、あㄅㄱ한繁，".chars().collect();
    let backward: Vec<char> = forward.iter().rev().copied().collect();
    if !present() {
        return;
    }
    // Each letter's rows in one load order, and what changed on the way.
    let load = |order: &[char]| {
        let mut res = resources().expect("the data is present");
        let mut shown = std::collections::BTreeMap::new();
        let mut changed = Vec::new();
        for language in [0, 1, 6, 7, 8] {
            for step in -1..5 {
                for face in 0..6 {
                    for (i, &ch) in order.iter().enumerate() {
                        let got = res
                            .face_covering(language, step, face, &[ch])
                            .expect("a face");
                        for seen in order.iter().take(i + 1) {
                            let Some(g) = got.glyphs.get(seen) else {
                                changed.push(format!("{language}/{step}/{face} {seen} gone"));
                                continue;
                            };
                            let rows = (g.bearing_y, g.atlas[3]);
                            let was = *shown.entry((language, step, face, *seen)).or_insert(rows);
                            if was != rows {
                                let at = format!("{language}/{step}/{face} {seen}");
                                changed.push(format!("{at} {was:?} {rows:?} at {ch}"));
                            }
                        }
                    }
                }
            }
        }
        (shown, changed)
    };
    // The two orders share nothing but the archive: side by side.
    let ((first, mut changed), (second, more)) = std::thread::scope(|s| {
        let other = s.spawn(|| load(&backward));
        (load(&forward), other.join().expect("the backward order"))
    });
    changed.extend(more);
    for ((language, step, face, ch), rows) in &second {
        if let Some(was) = first.get(&(*language, *step, *face, *ch))
            && was != rows
        {
            changed.push(format!(
                "{language}/{step}/{face} {ch} {was:?} {rows:?} by the order"
            ));
        }
    }
    assert!(changed.is_empty(), "{}: {changed:?}", changed.len());
}

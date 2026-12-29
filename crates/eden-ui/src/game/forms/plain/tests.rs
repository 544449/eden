#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stdout)]

use super::*;

/// Every module's plain layouts.
const ALL: [&PlainForms; 17] = [
    &crate::game::dye::PLAIN,
    &crate::game::friends_window::PLAIN,
    &crate::game::guild_window::parts::PLAIN,
    &crate::game::hair_stylist::PLAIN,
    &crate::game::inventory::unclaimed::PLAIN,
    &crate::game::mercenary_roster::PLAIN,
    &crate::game::observer_window::PLAIN,
    &crate::game::score_chart::PLAIN,
    &crate::game::screens::char_create::PLAIN,
    &crate::game::screens::char_create::body::PLAIN,
    &crate::game::screens::char_select::PLAIN,
    &crate::game::screens::create_type::PLAIN,
    &crate::game::screens::edit_account::PLAIN,
    &crate::game::screens::loading::PLAIN,
    &crate::game::skills_window::card::PLAIN,
    &crate::game::vendor::PLAIN,
    &crate::game::vendor::guild_tabard::PLAIN,
];

fn part(forms: &[UiForm], name: &'static str) -> ([i16; 2], [u16; 2], u32) {
    let c = forms[0].control(name).unwrap_or_else(|| panic!("{name}"));
    (c.pos, c.size, c.locks)
}

/// The lines and cells share the form, the parts keep to their edges, a name
/// on two lines spans them. Fails if the rest is not found (every part near).
#[test]
fn a_text_becomes_placed_parts() {
    use locks::{BOTTOM as B, LEFT as L, RIGHT as R, TOP as T};
    let forms = read(
        "[A] 200 100 contain
20 Icon:40 Name~
20 Icon:40 . Mid:20 .
* List+Empty
10 . Ok~:~30
= Frame",
    );
    assert_eq!((forms.len(), forms[0].name.as_str()), (1, "A"));
    assert!(forms[0].contain);
    assert_eq!(forms[0].controls.len(), 7);
    assert_eq!(part(&forms, "Icon"), ([0, 0], [40, 46], L | T));
    assert_eq!(part(&forms, "Name"), ([46, 0], [154, 0], L | R | T));
    // 200 less 40, 20 and three gaps leaves 122: 61 on each side.
    assert_eq!(part(&forms, "Mid"), ([113, 26], [20, 20], T));
    let list = ([0, 52], [200, 32], L | R | T | B);
    assert_eq!(part(&forms, "List"), list);
    assert_eq!(part(&forms, "Empty"), list);
    assert_eq!(part(&forms, "Ok"), ([200, 100], [0, 0], R | B));
    assert_eq!(part(&forms, "Frame"), ([0, 0], [200, 100], L | R | T | B));
}

/// Every plain layout is well written: each line and cell reads, every part
/// has room and stands inside its form.
#[test]
fn every_plain_layout_fits_its_form() {
    for plain in ALL {
        let forms = plain.forms().forms();
        assert_eq!(forms.len(), plain.text.matches('[').count());
        for line in plain.text.lines().filter(|l| !l.starts_with('[')) {
            let mut words = line.split_whitespace();
            let height = words.next().unwrap_or_else(|| panic!("an empty line"));
            assert!(
                matches!(height, "*" | "=") || height.parse::<u16>().is_ok(),
                "{line}"
            );
            for (_, width) in words.filter_map(|w| w.split_once(':')) {
                assert!(
                    width.trim_start_matches('~').parse::<u16>().is_ok(),
                    "{line}"
                );
            }
        }
        for form in forms {
            for c in &form.controls {
                for i in 0..2 {
                    let end = i32::from(c.pos[i]) + i32::from(c.size[i]);
                    assert!(
                        end <= i32::from(form.def_size[i]),
                        "{} {c:?} past {:?}",
                        form.name,
                        form.def_size
                    );
                }
            }
        }
    }
}

/// The game's own forms file has every form and part the plain layouts name,
/// so no window falls back to them while the archive is there.
#[test]
#[ignore = "requires the real Gw.dat; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_archive_has_every_plain_form() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let archive = eden_core::retail::game_dat_path().and_then(|dat| UiForms::open(&dat).ok());
    let Some(archive) = archive else {
        assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 but no forms were read");
        println!("SKIPPED -- NOT A PASS: no game archive");
        return;
    };
    let mut missing = Vec::new();
    for form in ALL.iter().flat_map(|p| p.forms().forms()) {
        let Some(own) = archive
            .forms()
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(&form.name))
        else {
            missing.push(form.name.clone());
            continue;
        };
        missing.extend(
            form.controls
                .iter()
                .filter(|c| {
                    !own.controls
                        .iter()
                        .any(|o| o.name.eq_ignore_ascii_case(&c.name))
                })
                .map(|c| format!("{}.{}", form.name, c.name)),
        );
    }
    assert!(missing.is_empty(), "not in the archive: {missing:?}");
}

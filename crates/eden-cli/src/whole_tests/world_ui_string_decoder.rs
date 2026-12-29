//! From `world_ui/hud/dev_tools/string_decoder.rs`.

#![allow(clippy::expect_used, reason = "a test over the retail files")]

use eden_client::ui_strings::{Language, StringService};
use eden_ui::game::{ScaleInputs, UiScale, UiScaleLevel};

/// The "Decode as" list shows every language name whole. Every language's name
/// (the list's rows), measured one line with the retail faces in every UI
/// language: the widest is `string_decoder_window::LANG_NAME_W` to within a
/// unit, which the window opens wide enough to show (`string_decoder_window`'s
/// own test).
///
/// Fails with a `LANG_NAME_W` of 100.
#[test]
#[allow(clippy::print_stdout, reason = "the measured widths")]
fn the_decode_as_list_fits_the_widest_language_name() {
    use eden_client::ui_strings::StringKey;
    use eden_ui::game::measure::{Measure, label_size};
    use eden_ui::game::string_decoder_window::LANG_NAME_W;
    use eden_ui::game::text::LabelText;
    let Some(mut res) = crate::ui_demo::real_data::resources() else {
        return;
    };
    let dat = crate::launcher::profile::game_dat().expect("the archive");
    let exe = crate::game_exe::resolve(Some(&dat)).expect("the executable");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let languages = s.languages().to_vec();
    let names: Vec<StringKey> = languages
        .iter()
        .map(|l| {
            StringKey::Id(eden_client::maps::world_map::district::language_name(
                u32::from(l.0),
            ))
        })
        .collect();
    let mut widest = (0.0, String::new());
    for &shown_in in &languages {
        for &key in &names {
            assert!(s.request_in(key, shown_in), "language {}", shown_in.0);
        }
        let mut landed = Vec::new();
        let start = std::time::Instant::now();
        while landed.len() < names.len() {
            let _ = s.poll();
            landed.extend(s.poll_in(|l, k| l == shown_in && names.contains(&k)));
            assert!(start.elapsed().as_secs() < 20, "language {}", shown_in.0);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut inputs = ScaleInputs::desktop(UiScaleLevel::Normal);
        inputs.language = u32::from(shown_in.0);
        let scale = UiScale::new(inputs, &res.heights(inputs.language), [1280, 800]);
        for (_, name) in landed {
            let text = name.result.expect("a language name");
            let label = LabelText::Authored(text.rich().clone());
            let [w, _] = label_size(&mut res, &scale, &label, &[], Measure::line(u32::MAX))
                .expect("measured");
            let shown = eden_ui::game::strings::plain_text(&text);
            println!("in {}: {shown} {w:.1}", shown_in.0);
            if w > widest.0 {
                widest = (w, format!("{shown} (in {})", shown_in.0));
            }
        }
    }
    println!("widest: {widest:?}");
    assert!(
        widest.0 <= LANG_NAME_W && widest.0 > LANG_NAME_W - 1.0,
        "widest {widest:?}, LANG_NAME_W {LANG_NAME_W}"
    );
}

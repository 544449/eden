//! GWToolbox's String Decoder on the world UI
//! (`Windows/StringDecoderWindow.cpp`), opened and closed by its Options
//! switch (hidden by default), its close box turning the switch off: the
//! typed units (`eden_client::qol::string_decoder`) printed into the chat as a
//! local Global line (GWToolbox's `WriteChat(CHANNEL_GLOBAL, decoded)`),
//! which Eden's chat decodes with its one decoder; nothing is sent. A
//! map's name id from the map tables (`eden_maps::maps_hud::map_tables`).
//!
//! Source: GWToolbox++ `Windows/StringDecoderWindow.cpp` (`upstream/dev`).

use eden_client::chat::CommType;
use eden_client::eden_text::{EdenText, resolve};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::string_decoder;
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_ui::game::string_decoder_window::{self, StringDecoderAction, StringDecoderWindow};
use eden_ui::game::{Notify, Tree};

use crate::world_ui::WorldUi;

/// The String Decoder's state between frames.
#[derive(Debug, Default)]
pub struct StringDecoderHost {
    /// The window and its clicks since the last frame.
    decoder: Option<StringDecoderWindow>,
    decoder_actions: Vec<StringDecoderAction>,
    /// The service's languages (the "Decode as" rows), the
    /// decode in flight and the last decoded text.
    languages: Vec<Language>,
    decoding: Option<(WireHandle, Language)>,
    decoded: Option<String>,
    /// The last decoded units, decoded again when the language changes.
    last: Option<Vec<u16>>,
    /// The shot page shows the window whatever its switch.
    shot: bool,
}

/// The String Decoder's shot page, and one with the window dragged taller
/// (every row shown).
pub const SHOT_PAGE: &str = "dev_string_decoder";
pub const TALL_SHOT_PAGE: &str = "dev_string_decoder_tall";

impl StringDecoderHost {
    /// The window at its size, as its live frame lays it (a shot page).
    pub(super) fn relayout(&self, tree: &mut Tree) {
        if let Some(w) = self.decoder.as_ref() {
            w.relayout(tree);
        }
    }

    /// A notify on the String Decoder; `true` when taken.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        if let Some(a) = self
            .decoder
            .as_mut()
            .and_then(|w| w.on_notify(tree, notify))
        {
            self.decoder_actions.push(a);
            return true;
        }
        false
    }
}

/// [`WorldUi::string_decoder_frame`]'s decode in the "Decode
/// as" language: `last` (the last decode's units) submitted in the picked
/// row's language (`fallback` past the rows), and a landed decode shown in
/// the window and kept as Copy's text.
fn decode_in_language(
    (w, tree, service): (&StringDecoderWindow, &mut Tree, &mut StringService),
    (decoding, decoded): (&mut Option<(WireHandle, Language)>, &mut Option<String>),
    (languages, fallback): (&[Language], Language),
    last: Option<Vec<u16>>,
) {
    if let Some(units) = last {
        if let Some((handle, _)) = decoding.take() {
            service.release(handle);
        }
        let picked = languages.get(w.language(tree)).copied().unwrap_or(fallback);
        let handle = service.submit_wire(string_decoder::wire_of(units));
        if service.request_in(StringKey::Wire(handle), picked) {
            *decoding = Some((handle, picked));
        } else {
            service.release(handle);
            w.set_decoded(tree, None);
            *decoded = None;
        }
    }
    if let Some((handle, picked)) = *decoding {
        let key = StringKey::Wire(handle);
        if let Some((_, landed)) = service
            .poll_in(|l, k| l == picked && k == key)
            .into_iter()
            .next()
        {
            *decoding = None;
            service.release(handle);
            if let Ok(text) = landed.result {
                *decoded = Some(eden_ui::game::strings::plain_text(&text));
                w.set_decoded(tree, Some(text.rich().clone()));
            } else {
                *decoded = None;
                w.set_decoded(tree, None);
            }
        }
    }
}

/// A number typed in GWToolbox's hexadecimal `InputInt` (an optional `0x`).
fn hex_id(text: &str) -> Option<u32> {
    let t = text.trim();
    let t = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    u32::from_str_radix(t, 16).ok()
}

/// The picked map's name id (`None`: no such map).
fn map_name(m: u32) -> Option<u32> {
    string_decoder::map_name_id(eden_maps::maps_hud::map_tables(), m)
}

impl WorldUi {
    /// Each frame, the String Decoder open (by its switch) or
    /// closed, and its clicks since the last frame: a decode prints the
    /// units into the chat. And decodes them in the "Decode
    /// as" language through the string service (`request_in`, the one
    /// decoder), shown in the window, copied by Copy.
    #[allow(clippy::too_many_lines, reason = "the window's rows in order")]
    pub fn string_decoder_frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::StringDecoderWindow))
            != 0;
        let language = self.hud.qol.language.unwrap_or(Language::ENGLISH);
        let host = &mut self.hud.dev_tools.string_decoder;
        if host.shot {
            return;
        }
        if !shown {
            host.decoder_actions.clear();
            if let Some(w) = host.decoder.take() {
                w.close(tree);
            }
            if let Some((handle, _)) = host.decoding.take() {
                service.release(handle);
            }
            return;
        }
        if host.decoder.is_none() {
            let title = resolve(EdenText::OptionsStringDecoderWindow, None, language);
            // GWToolbox's own words (English, as its window); "Decode as" and
            // Copy are Eden's.
            let words = string_decoder_window::Words {
                title: &title,
                labels: ["Encoded string id:", "Encoded string:", "Map"],
                buttons: ["Decode", "Decode Map Name"],
                extra: ["Decode as", "Copy"],
            };
            host.languages = service.languages().to_vec();
            let names: Vec<u32> = host
                .languages
                .iter()
                .map(|l| eden_client::maps::world_map::district::language_name(u32::from(l.0)))
                .collect();
            let current = service.language();
            let selected = host
                .languages
                .iter()
                .position(|&l| l == current)
                .unwrap_or(0);
            host.decoder = Some(StringDecoderWindow::open(
                tree,
                words,
                (&names, selected),
                eden_base::game_tables::map_catalog(),
            ));
        }
        let mut lines = Vec::new();
        let mut again = false;
        if let Some(w) = host.decoder.as_ref() {
            w.relayout(tree);
            for action in std::mem::take(&mut host.decoder_actions) {
                let text = match action {
                    StringDecoderAction::Decode { id, encoded } => {
                        if let Some(t) = hex_id(&id).and_then(string_decoder::id_text) {
                            w.set_encoded(tree, &t);
                            t
                        } else {
                            encoded
                        }
                    }
                    StringDecoderAction::DecodeMap(map) => {
                        let Some(t) = map_name(map).and_then(string_decoder::id_text) else {
                            continue;
                        };
                        w.set_encoded(tree, &t);
                        t
                    }
                    StringDecoderAction::MapPicker => continue,
                    StringDecoderAction::Copy => {
                        if let Some(text) = host.decoded.clone() {
                            eden_platform::Clipboard::write(
                                &mut eden_platform::SystemClipboard::new(),
                                text,
                            );
                        }
                        continue;
                    }
                    StringDecoderAction::Language => {
                        again = true;
                        continue;
                    }
                };
                if let Some(units) = string_decoder::units_of(&text) {
                    lines.push(units);
                } else {
                    tracing::info!("string decoder: the text is not a coded string");
                }
            }
            // The last decode in the picked language; a new pick decodes it
            // again.
            if let Some(units) = lines.last() {
                host.last = Some(units.clone());
            }
            let decode = lines
                .last()
                .cloned()
                .or_else(|| again.then(|| host.last.clone()).flatten());
            decode_in_language(
                (w, tree, service),
                (&mut host.decoding, &mut host.decoded),
                (&host.languages, language),
                decode,
            );
        }
        let closed = host.decoder.as_ref().is_some_and(|w| w.take_closed(tree));
        if closed {
            if let Some(w) = host.decoder.take() {
                w.close(tree);
            }
            self.options
                .set_pref(PrefId::Eden(EdenPref::StringDecoderWindow), 0);
        }
        for units in lines {
            self.chat.system_line(CommType::Global.wire(), units);
        }
    }

    /// Its shot page: the window with a string typed and its decoded text.
    pub fn open_string_decoder_shot(&mut self, tree: &mut Tree, tall: bool) {
        self.close_string_decoder_shot(tree);
        let host = &mut self.hud.dev_tools.string_decoder;
        if let Some(w) = host.decoder.take() {
            w.close(tree);
        }
        host.shot = true;
        let words = string_decoder_window::Words {
            title: "String Decoder",
            labels: ["Encoded string id:", "Encoded string:", "Map"],
            buttons: ["Decode", "Decode Map Name"],
            extra: ["Decode as", "Copy"],
        };
        let names: Vec<u32> = (0..6)
            .map(eden_client::maps::world_map::district::language_name)
            .collect();
        let w = StringDecoderWindow::open(
            tree,
            words,
            (&names, 0),
            eden_base::game_tables::map_catalog(),
        );
        w.set_encoded(tree, "0x8101 0x2c3e");
        w.set_decoded(
            tree,
            Some(eden_client::ui_art::RichText::from_text(
                "Spirit of Extinction",
            )),
        );
        if tall && let Some(r) = tree.rect(w.window) {
            tree.set_rect(w.window, eden_ui::game::Rect { h: 360.0, ..r });
        }
        host.decoder = Some(w);
    }

    /// Its shot page closed.
    pub fn close_string_decoder_shot(&mut self, tree: &mut Tree) {
        let host = &mut self.hud.dev_tools.string_decoder;
        if !std::mem::take(&mut host.shot) {
            return;
        }
        if let Some(w) = host.decoder.take() {
            w.close(tree);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "a test on the retail files")]

    use eden_client::options::{EdenPref, PrefId};
    use eden_client::ui_strings::{Language, StringService};
    use eden_ui::game::Tree;
    use eden_ui::game::string_decoder_window::StringDecoderAction;

    use crate::world_ui::WorldUi;
    use crate::world_ui::test_support::stepped_1280x800 as tree;

    /// Set to `1` to turn a skip for a missing archive into a failure.
    const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

    /// Announces a skip, or turns it into a failure under [`REQUIRE_ENV`].
    ///
    /// # Panics
    ///
    /// If `EDEN_REQUIRE_GAME_DAT=1` and the archive was not reachable.
    #[allow(clippy::print_stdout, reason = "a test on the retail files")]
    fn announce_skip(reason: &str) {
        let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
        assert!(
            !required,
            "{REQUIRE_ENV}=1 but the archive is unusable: {reason}"
        );
        println!("SKIPPED -- NOT A PASS: {reason}");
    }

    /// The retail string service (`EDEN_GAME_DAT`, `Gw.exe` beside it), or
    /// a skip.
    fn retail_service() -> Option<StringService> {
        let Some(dat) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
            announce_skip("EDEN_GAME_DAT unset");
            return None;
        };
        let exe = dat.with_file_name("Gw.exe");
        Some(StringService::open(&dat, &exe, Language::ENGLISH).expect("string service"))
    }

    /// The String Decoder open by its switch.
    fn opened(tree: &mut Tree, s: &mut StringService) -> WorldUi {
        let mut ui = WorldUi::default();
        ui.options
            .set_pref(PrefId::Eden(EdenPref::StringDecoderWindow), 1);
        ui.string_decoder_frame(tree, s);
        ui
    }

    /// The Decode click on a spirit's coded name.
    fn decode_spirit() -> StringDecoderAction {
        let (units, _) = eden_client::qol::agent_appearance::SPIRITS[0];
        let encoded: Vec<String> = units.iter().map(|u| format!("0x{u:04x}")).collect();
        StringDecoderAction::Decode {
            id: String::new(),
            encoded: encoded.join(" "),
        }
    }

    /// "Decode as" row `row` picked, then `action` (Decode, or Language for
    /// the last units again); the frames run until the decode is no longer
    /// in flight. The decoded text (`None`: it failed).
    fn decode_in(
        (ui, tree, s): (&mut WorldUi, &mut Tree, &mut StringService),
        row: usize,
        action: StringDecoderAction,
    ) -> Option<String> {
        let host = &mut ui.hud.dev_tools.string_decoder;
        host.decoder.as_ref().expect("open").set_language(tree, row);
        host.decoder_actions.push(action);
        ui.string_decoder_frame(tree, s);
        let start = std::time::Instant::now();
        while ui.hud.dev_tools.string_decoder.decoding.is_some() {
            let _ = s.poll();
            ui.string_decoder_frame(tree, s);
            assert!(start.elapsed().as_secs() < 10, "nothing landed");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        ui.hud.dev_tools.string_decoder.decoded.clone()
    }

    /// The live decode over the retail tables: Decode in a picked "Decode
    /// as" language (Spanish) lands that language's text, a language
    /// change (German) decodes the same units again in it, and then every
    /// language the service has decodes them (printed). No clipboard.
    #[test]
    #[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT)"]
    #[allow(clippy::print_stdout, reason = "a test on the retail files")]
    fn decode_as_on_the_retail_tables() {
        let Some(mut s) = retail_service() else {
            return;
        };
        let mut tree = tree();
        let mut ui = opened(&mut tree, &mut s);
        let languages = s.languages().to_vec();
        let row = |slot: u8| {
            languages
                .iter()
                .position(|&l| l == Language(slot))
                .expect("a populated language")
        };
        let spanish = decode_in((&mut ui, &mut tree, &mut s), row(5), decode_spirit());
        println!("decode as 5: {spanish:?}");
        assert_eq!(spanish.as_deref(), Some("Espíritu de la extinción"));
        let german = decode_in(
            (&mut ui, &mut tree, &mut s),
            row(3),
            StringDecoderAction::Language,
        );
        println!("decode as 3: {german:?}");
        assert_eq!(german.as_deref(), Some("Auslöschungsgeist"));
        for (i, language) in languages.iter().enumerate() {
            let text = decode_in(
                (&mut ui, &mut tree, &mut s),
                i,
                StringDecoderAction::Language,
            );
            println!("decode as {}: {text:?}", language.0);
            assert!(
                text.is_some_and(|t| !t.is_empty()),
                "language {} decoded nothing",
                language.0
            );
        }
    }

    /// Copy puts the decoded text on the OS clipboard (read back). Touches
    /// the clipboard: run by hand where one is reachable.
    #[test]
    #[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT) and writes the OS clipboard"]
    #[allow(clippy::print_stdout, reason = "a test on the retail files")]
    fn copy_puts_the_decoded_text_on_the_clipboard() {
        let Some(mut s) = retail_service() else {
            return;
        };
        let mut tree = tree();
        let mut ui = opened(&mut tree, &mut s);
        let english = s
            .languages()
            .iter()
            .position(|&l| l == Language::ENGLISH)
            .expect("English");
        let decoded = decode_in((&mut ui, &mut tree, &mut s), english, decode_spirit());
        assert!(decoded.is_some(), "nothing decoded");
        ui.hud
            .dev_tools
            .string_decoder
            .decoder_actions
            .push(StringDecoderAction::Copy);
        ui.string_decoder_frame(&mut tree, &mut s);
        let read = eden_platform::Clipboard::read(&mut eden_platform::SystemClipboard::new());
        println!("clipboard: {read:?}");
        assert_eq!(read, decoded);
    }
}

//! The chat window on a synthetic tree, made-up forms and synthetic lines.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    reason = "test fixtures; the forms' sizes are whole units"
)]

use std::sync::Arc;

use eden_client::chat::{
    ChatLine, ChatModel, ChatTab, ChatUnits, CommType, Incoming, Sender, WireSink,
};
use eden_client::ui_art::RichText;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{Landed, StringKey, UiText, WireHandle, WireText};

use super::super::scale::{ScaleInputs, UiScale, UiScaleLevel};
use super::super::{Resources, Tree};
use super::*;

fn tree() -> Tree {
    let heights = crate::game::test_support::heights();
    let scale = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights,
        [1024, 768],
    );
    Tree::new(scale)
}

fn forms() -> UiForms {
    UiForms::parse(crate::game::test_support::CHAT_FORMS.as_bytes()).unwrap()
}

/// A sink that hands out handles and keeps nothing.
#[derive(Default)]
struct Handles(u64);

impl WireSink for Handles {
    fn submit(&mut self, _text: WireText) -> WireHandle {
        self.0 += 1;
        WireHandle(self.0)
    }

    fn release(&mut self, _handle: WireHandle) {}
}

fn model(channels: &[u8]) -> ChatModel {
    let mut m = ChatModel::new();
    let mut sink = Handles::default();
    for &channel in channels {
        let incoming = Incoming {
            channel,
            sender: Sender::System,
            text: ChatUnits::from_wire(vec![0x108, 0x107, 0x41, 0x1]),
        };
        m.receive(&incoming, &mut sink).unwrap();
    }
    m
}

#[test]
fn the_window_is_placed_by_the_forms_and_builds_its_children() {
    let mut t = tree();
    let w = ChatWindow::open(&mut t, &forms()).expect("forms");
    let window = t.rect(w.window).unwrap();
    assert_eq!([window.w, window.h], [540.0, 210.0]);
    assert_eq!(t.code(w.log), Some(code::LOG));
    assert_eq!(t.name(w.edit), Some("EditMessage"));
    // The Log fills the inner frame's width under the filter row.
    let log = t.rect(w.log).unwrap();
    assert!(log.w > 500.0 && log.y > 0.0, "{log:?}");
    assert_eq!(t.children(w.filters.0).len(), 6);
    assert_eq!(t.children(w.tabs.0).len(), 6);
    // Six equal cells across each row.
    let a = t.rect(w.filters.1[0]).unwrap();
    let b = t.rect(w.filters.1[1]).unwrap();
    assert!((b.x - a.x - a.w).abs() < 1e-3 && a.w > 0.0);
    assert_eq!(w.tab(), ChatTab::All);
    // In the demo, the tabs are a 26-tall strip at the control's top
    // from x 8, not the control's height; the input's zero form height takes
    // its native one and sits under the strip.
    let tab = t.rect(w.tabs.1[0]).unwrap();
    assert_eq!(
        [tab.x, tab.y, tab.h],
        [super::TAB_STRIP_X, 0.0, super::TAB_HEIGHT]
    );
    let edit = t.abs_rect(w.edit).unwrap();
    let strip = t.abs_rect(w.tabs.1[0]).unwrap();
    assert_eq!(
        edit.h,
        super::super::widgets::edit_box::native_height(t.scale())
    );
    assert!(
        edit.h > 0.0 && edit.y >= strip.y + strip.h - 2.0,
        "{edit:?} {strip:?}"
    );
    w.close(&mut t);
    assert_eq!(t.children(t.root()).len(), 0);
}

/// The client's table: the states as the pref stores them, what the button
/// does, its cell, and which children each state shows.
#[test]
fn the_states_store_press_and_show_by_the_table() {
    use ChatState::{Closed, Open, OpenStyled, Quick, Rage};
    for (pref, state) in [
        (0, Closed),
        (1, Open),
        (2, Quick),
        (3, OpenStyled),
        (4, Rage),
    ] {
        assert_eq!(ChatState::from_pref(pref), Some(state));
        assert_eq!(state.pref(), pref);
    }
    assert_eq!(ChatState::from_pref(5), None, "past 4: not a state");
    assert_eq!(Closed.toggled(false), Open);
    assert_eq!(
        Closed.toggled(true),
        OpenStyled,
        "a styled frame opens to 3"
    );
    for open in [Open, Quick, OpenStyled, Rage] {
        assert_eq!(open.toggled(false), Closed);
    }
    let cells: Vec<u32> = [Closed, Open, Quick, OpenStyled, Rage]
        .map(ChatState::button_cell)
        .to_vec();
    assert_eq!(cells, [0, 1, 1, 1, 1], "the client's cell table");
    let row = |s: ChatState, whisper| {
        let v = shown(s, whisper);
        [v.filters, v.edit_message, v.edit_name, v.tabs, v.log]
    };
    assert_eq!(row(Closed, true), [false, false, false, false, true]);
    assert_eq!(row(Open, false), [true, true, false, true, true]);
    assert_eq!(row(Quick, false), [false, true, false, true, true]);
    assert_eq!(row(OpenStyled, true), [true, true, true, true, true]);
    assert_eq!(row(Rage, false), [true, true, false, true, true]);
}

/// The window opens full: the border's box (`134697`) drawn over it and its
/// children inside the `{6,4,6,4}` client border. The button closes it: no box,
/// the log alone where it was; a second click opens it again.
#[test]
fn the_state_button_closes_and_opens_the_window_and_its_background() {
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    let mut res = crate::game::test_support::resources();
    for file_id in [BORDER_ART, BUTTON_ART] {
        res.insert_image(eden_client::ui_art::UiImage {
            file_id,
            width: 64,
            height: 64,
            rgba: Arc::from(vec![0x80_u8; 64 * 64 * 4]),
        });
    }
    let border_tex = |res: &mut Resources| res.image(BORDER_ART).map(|(tex, _)| tex.texture_id());
    let draws_border = |t: &mut Tree, res: &mut Resources| {
        let tex = border_tex(res);
        let frame = t.frame(res);
        frame.draws.iter().any(|d| Some(d.mesh.texture_id) == tex)
    };
    assert_eq!(w.state(), ChatState::Open);
    assert_eq!(t.code(w.button), Some(code::STATE_SWITCH));
    let window = t.abs_rect(w.window).unwrap();
    let inner = t.abs_rect(w.inner).unwrap();
    assert_eq!(
        [inner.x - window.x, inner.y - window.y],
        [CLIENT_BORDER[0], CLIENT_BORDER[1]],
        "inside the client border"
    );
    assert!(draws_border(&mut t, &mut res), "the open window's box");
    assert!(t.visible(w.filters.0) && t.visible(w.tabs.0) && t.visible(w.edit));

    assert_eq!(
        w.on_notify(&mut t, Notify::Activated(w.button)),
        Some(ChatEvent::State(ChatState::Closed))
    );
    assert!(!draws_border(&mut t, &mut res), "closed: no box");
    assert!(!t.visible(w.filters.0) && !t.visible(w.tabs.0) && !t.visible(w.edit));
    assert!(t.visible(w.log), "the log stays");
    // The client border, and the log, do not move.
    assert_eq!(t.abs_rect(w.inner).unwrap(), inner, "the same client rect");
    let log = t.abs_rect(w.log).unwrap();
    w.set_state(&mut t, ChatState::Quick);
    assert_eq!(t.abs_rect(w.log).unwrap(), log, "quick: the log stays");
    w.set_state(&mut t, ChatState::Closed);

    assert_eq!(
        w.on_notify(&mut t, Notify::Activated(w.button)),
        Some(ChatEvent::State(ChatState::Open))
    );
    assert!(draws_border(&mut t, &mut res));
    // A saved state comes back through `set_state`.
    w.set_state(&mut t, ChatState::Closed);
    assert_eq!(w.state(), ChatState::Closed);
}

/// The
/// button is clickable through the tree. The inner frame covers the whole
/// window, but the client creates it mouse-disabled, so a press on the button
/// reaches it.
#[test]
fn a_click_on_the_state_button_reaches_it_through_the_inner_frame() {
    use super::super::GameInput;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    let r = t.scale().to_device(t.abs_rect(w.button).unwrap());
    let at = [r.x + r.w * 0.5, r.y + r.h * 0.5];
    for (round, want) in [(0, ChatState::Closed), (1, ChatState::Open)] {
        let mut notifies = Vec::new();
        for pressed in [true, false] {
            notifies.extend(t.input(GameInput::PointerMoved(at)));
            notifies.extend(t.input(GameInput::PointerButton {
                pos: at,
                primary: true,
                pressed,
            }));
        }
        let got: Vec<ChatEvent> = notifies
            .into_iter()
            .filter_map(|n| w.on_notify(&mut t, n))
            .collect();
        assert_eq!(got, [ChatEvent::State(want)], "click {round}");
        assert_eq!(w.state(), want);
    }
    assert!(!t.mouse_enabled(w.inner), "the inner frame takes no mouse");
}

/// Closed and quick, the window body and an empty log take no pointer (their
/// hit test answers nothing): a click there
/// reaches the world. The button stays the chat's; open, the log is.
/// Fails when `ChatFrame::hit_test` answers `true`.
#[test]
fn a_closed_chat_passes_the_pointer_but_keeps_its_button() {
    use super::super::GameInput;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    let under = |t: &mut Tree, id: FrameId| {
        let r = t.scale().to_device(t.abs_rect(id).unwrap());
        let at = [r.x + r.w * 0.5, r.y + r.h * 0.5];
        t.input(GameInput::PointerMoved(at));
        // The world gets the click exactly when nothing of the layer is hit.
        assert_eq!(t.wants_pointer(at), t.hovered().is_some());
        t.hovered()
    };
    for (state, body) in [
        (ChatState::Closed, None),
        (ChatState::Quick, None),
        (ChatState::Open, Some(w.log)),
    ] {
        w.set_state(&mut t, state);
        // The log's middle: in the window, clear of the button, tabs and edit.
        assert_eq!(under(&mut t, w.log), body, "{state:?}");
        assert_eq!(
            under(&mut t, w.button),
            Some(w.button),
            "{state:?}: the button"
        );
    }
}

#[test]
fn missing_forms_are_refused() {
    let mut t = tree();
    let no_chat = UiForms::parse(b"[GmView]\nDefSize=1024,768\nChat=10,480,540,210,lb\n").unwrap();
    assert_eq!(ChatWindow::open(&mut t, &no_chat), Err(NoSuchForm));
    assert_eq!(
        ChatWindow::open(&mut t, &UiForms::default()),
        Err(NoSuchForm)
    );
}

#[test]
fn filters_and_tabs_turn_into_events() {
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).unwrap();
    let trade = w.filters.1[3];
    assert_eq!(
        w.on_notify(&mut t, Notify::CheckedOff(trade)),
        Some(ChatEvent::Filter {
            comm: CommType::Trade,
            filtered: true
        })
    );
    // The fifth tab in display order is the alliance tab.
    let alliance = w.tabs.1[4];
    assert_eq!(
        w.on_notify(&mut t, Notify::CheckedOn(alliance)),
        Some(ChatEvent::Tab(ChatTab::Alliance))
    );
    assert_eq!(w.tab(), ChatTab::Alliance);
    let first = w.tabs.1[0];
    assert!(
        !t.control_mut::<Tab>(first).unwrap().checked(),
        "siblings unchecked"
    );
    assert_eq!(w.on_notify(&mut t, Notify::Activated(alliance)), None);
}

/// The window's selected tab, and which tabs are enabled, in display order.
fn tabs_now(t: &Tree, w: &ChatWindow) -> (ChatTab, [bool; 6]) {
    (w.tab(), w.tabs.1.map(|id| t.is_enabled(id)))
}

/// Without a guild and while observing the shut tabs grey out, a selected one
/// gives way, and no key starts a message on one; the guild back opens them.
/// **Fails if** a tab stays open, the selection stays on a shut tab, a key
/// opens the chat on one, or the message goes out on it.
#[test]
fn shut_tabs_grey_out_and_take_no_message() {
    use keys::ChatKey;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).unwrap();
    assert_eq!(tabs_now(&t, &w), (ChatTab::All, [true; 6]));
    w.on_key(&mut t, ChatKey::Tab(ChatTab::Guild));
    let gate = |observing, guildless| TabGate {
        observing,
        guildless,
    };
    // All, Guild, Party, Trade, Alliance, Whisper.
    w.set_gate(&mut t, gate(false, true));
    let guildless = [true, false, true, true, false, true];
    assert_eq!(tabs_now(&t, &w), (ChatTab::All, guildless));
    w.set_state(&mut t, ChatState::Closed);
    assert_eq!(w.on_key(&mut t, ChatKey::Tab(ChatTab::Guild)), None);
    assert_eq!((w.state(), w.tab()), (ChatState::Closed, ChatTab::All));

    w.set_gate(&mut t, gate(true, true));
    let both = [false, false, true, false, false, true];
    assert_eq!(tabs_now(&t, &w), (ChatTab::Party, both));
    w.on_key(&mut t, ChatKey::Tab(ChatTab::Trade));
    assert_eq!(w.tab(), ChatTab::Party);

    w.set_gate(&mut t, TabGate::default());
    assert_eq!(tabs_now(&t, &w), (ChatTab::Party, [true; 6]));
    w.on_key(&mut t, ChatKey::Tab(ChatTab::Guild));
    assert_eq!(w.tab(), ChatTab::Guild);
}

/// A click on a shut tab chooses nothing. **Fails if** the tab is only drawn
/// grey.
#[test]
fn a_click_on_a_shut_tab_does_nothing() {
    use crate::game::test_support::click;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).unwrap();
    let guild = w.tabs.1[1];
    let r = t.scale().to_device(t.abs_rect(guild).unwrap());
    let at = [r.x + r.w * 0.5, r.y + r.h * 0.5];
    for (guildless, want) in [(true, ChatTab::All), (false, ChatTab::Guild)] {
        w.set_gate(
            &mut t,
            TabGate {
                observing: false,
                guildless,
            },
        );
        for n in click(&mut t, at) {
            w.on_notify(&mut t, n);
        }
        assert_eq!(w.tab(), want);
    }
}

/// The kept tab is selected again: a whisper only with a name, a shut tab not
/// at all. **Fails if** the whisper tab opens to nobody.
#[test]
fn a_kept_tab_is_selected_again() {
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).unwrap();
    w.restore_tab(&mut t, ChatTab::Trade);
    assert_eq!(w.tab(), ChatTab::Trade);
    w.restore_tab(&mut t, ChatTab::Whisper);
    assert_eq!(w.tab(), ChatTab::All, "to nobody");
    let name: Vec<u16> = "Ann Whisperer".encode_utf16().collect();
    w.set_whisper_name(&mut t, &name);
    w.restore_tab(&mut t, ChatTab::Whisper);
    assert_eq!(w.tab(), ChatTab::Whisper);
    assert!(t.visible(w.name));
    let guildless = TabGate {
        observing: false,
        guildless: true,
    };
    w.set_gate(&mut t, guildless);
    w.restore_tab(&mut t, ChatTab::Alliance);
    assert_eq!(w.tab(), ChatTab::All);
}

#[test]
fn sync_shows_the_models_unfiltered_rows_and_its_filter_state() {
    let mut t = tree();
    let w = ChatWindow::open(&mut t, &forms()).unwrap();
    let mut m = model(&[3, 12, 3, 10]);
    m.set_filtered(CommType::Trade, true);
    w.sync(&mut t, &m);
    assert_eq!(t.control_mut::<ChatLogView>(w.log).unwrap().len(), 3);
    assert!(!t.control_mut::<CheckBox>(w.filters.1[3]).unwrap().checked());
    assert!(t.control_mut::<CheckBox>(w.filters.1[0]).unwrap().checked());
}

/// A 12-row face: every printable ASCII character a 1 x 12 lit block.
fn face() -> Arc<super::super::UiGlyphFace> {
    use std::collections::BTreeMap;
    let mut glyphs = BTreeMap::new();
    for ch in '!'..='~' {
        glyphs.insert(
            ch,
            super::super::UiGlyph {
                atlas: [0, 0, 1, 12],
                bearing_y: 0,
                advance: 1,
                kern_left: [0; 4],
                kern_width: [1; 4],
                kerned: false,
            },
        );
    }
    Arc::new(super::super::UiGlyphFace {
        language: 0,
        size_step: 0,
        face: 0,
        extra_scale: 1.0,
        cell_height: 12,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [1, 12],
        coverage: Arc::from(vec![255_u8; 12]),
        glyphs,
    })
}

/// A chat window and resources holding [`face`] for every face id.
fn opened_with_faces() -> (Tree, Resources, ChatWindow) {
    let mut t = tree();
    let w = ChatWindow::open(&mut t, &forms()).unwrap();
    let mut res = crate::game::test_support::resources();
    let step = t.scale().text_step();
    for f in 0..16 {
        res.insert_face(0, step, f, face());
    }
    (t, res, w)
}

/// Landed rows draw bottom-up: the newest lowest, an older one above it.
#[test]
fn landed_rows_draw_newest_at_the_bottom() {
    let (mut t, mut res, w) = opened_with_faces();
    let lines: Vec<ChatLine> = (1..=2).map(line).collect();
    t.control_mut::<ChatLogView>(w.log)
        .unwrap()
        .set_lines(&lines);
    // The older row is short, the newest long: told apart by width.
    for (h, text) in [(1, "x"), (2, "xxxxxxxx")] {
        ask_row(&mut res, h, text);
    }
    let frame = t.frame(&mut res);
    // (top, width) per band.
    let bands: Vec<(f32, f32)> = frame
        .draws
        .iter()
        .filter_map(|d| {
            let ys = d.mesh.vertices.iter().map(|v| v.pos.y);
            let top = ys.reduce(f32::min)?;
            let left = d.mesh.vertices.iter().map(|v| v.pos.x).reduce(f32::min)?;
            let right = d.mesh.vertices.iter().map(|v| v.pos.x).reduce(f32::max)?;
            Some((top, right - left))
        })
        .collect();
    assert_eq!(bands.len(), 2, "one band per row");
    let newest = bands.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    let older = bands.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    assert!(newest.0 > older.0, "the newest row is lowest: {bands:?}");
    let log = t.scale().to_device(t.abs_rect(w.log).unwrap());
    assert!(newest.0 < log.y + log.h && older.0 >= log.y);
}

/// GWToolbox's "Chat window font size" draws
/// the log's rows in the chosen font (Largest: style 9), measured anew.
/// Fails when the rows keep the default style, or the height they had in the
/// smaller font (the row runs out below the log).
#[test]
fn the_chat_font_size_changes_the_rows_font() {
    eden_client::text_styles::use_test_text_styles();
    let largest = crate::game::text::style_row(9).face;
    let (mut t, mut res, w) = opened_with_faces();
    let step = t.scale().text_step();
    // Style 9's face: blocks twice as tall.
    let mut tall = (*face()).clone();
    tall.face = largest;
    tall.cell_height = 24;
    tall.atlas_size = [1, 24];
    tall.coverage = Arc::from(vec![255_u8; 24]);
    for g in tall.glyphs.values_mut() {
        g.atlas = [0, 0, 1, 24];
    }
    res.insert_face(0, step, largest, Arc::new(tall));
    let lines: Vec<ChatLine> = (1..=1).map(line).collect();
    t.control_mut::<ChatLogView>(w.log)
        .unwrap()
        .set_lines(&lines);
    ask_row(&mut res, 1, "xx");
    // The one row's top and bottom.
    let band = |t: &mut Tree, res: &mut crate::game::Resources| {
        let frame = t.frame(res);
        let meshes = frame.draws.iter().map(|d| &d.mesh);
        let ys = || {
            meshes
                .clone()
                .flat_map(|m| m.vertices.iter().map(|v| v.pos.y))
        };
        let (top, bottom) = (ys().reduce(f32::min), ys().reduce(f32::max));
        (top.unwrap(), bottom.unwrap())
    };
    let small = band(&mut t, &mut res);
    w.set_font_size(&mut t, 3);
    let large = band(&mut t, &mut res);
    assert!(
        large.1 - large.0 > small.1 - small.0 + 1.0,
        "Largest draws taller: {small:?} -> {large:?}"
    );
    assert!(
        (large.1 - small.1).abs() < 2.0,
        "on the log's bottom as before: {small:?} -> {large:?}"
    );
}

/// The rows' bands `(top, bottom)` of a log of a short row over a long one
/// at `level`; `then`, the same log redrawn at that level after `level`.
#[allow(clippy::cast_possible_truncation, reason = "pixel rows")]
fn bands_at(level: UiScaleLevel, then: Option<UiScaleLevel>) -> Vec<(i32, i32)> {
    let mut t = tree();
    let mut res = crate::game::test_support::resources();
    let at = |t: &mut Tree, res: &mut crate::game::Resources, level| {
        let scale = UiScale::new(
            ScaleInputs::desktop(level),
            &crate::game::test_support::heights(),
            [1024, 768],
        );
        t.set_scale(scale);
        let step = t.scale().text_step();
        for f in 0..16 {
            res.insert_face(0, step, f, face());
        }
    };
    at(&mut t, &mut res, level);
    let w = ChatWindow::open(&mut t, &forms()).unwrap();
    let lines: Vec<ChatLine> = (1..=2).map(line).collect();
    t.control_mut::<ChatLogView>(w.log)
        .unwrap()
        .set_lines(&lines);
    let long = "x ".repeat(150);
    for (h, text) in [(1, "y"), (2, long.as_str())] {
        ask_row(&mut res, h, text);
    }
    let mut frame = t.frame(&mut res);
    if let Some(level) = then {
        at(&mut t, &mut res, level);
        frame = t.frame(&mut res);
    }
    let mut bands: Vec<(i32, i32)> = frame
        .draws
        .iter()
        .filter_map(|d| {
            let ys = d.mesh.vertices.iter().map(|v| v.pos.y);
            let top = ys.clone().reduce(f32::min)?;
            let bottom = ys.reduce(f32::max)?;
            Some((top.round() as i32, bottom.round() as i32))
        })
        .collect();
    bands.sort_unstable();
    // Relative to the bottom: the window's own place may round apart.
    let bottom = bands.last().map_or(0, |b| b.1);
    bands
        .iter()
        .map(|&(t, b)| (t - bottom, b - bottom))
        .collect()
}

/// A row measured at one interface size is measured again at another: the
/// rows land where a log opened at that size puts them. Fails when the measure
/// is kept across the scale change (keyed on the width only).
#[test]
#[allow(clippy::assert_is_empty, reason = "test fixtures")]
fn a_scale_change_measures_the_rows_again() {
    let fresh = bands_at(UiScaleLevel::Small, None);
    assert!(!fresh.is_empty());
    assert_eq!(
        bands_at(UiScaleLevel::Level4, Some(UiScaleLevel::Small)),
        fresh
    );
}

fn line(seq: u64) -> ChatLine {
    ChatLine {
        seq,
        comm: CommType::All,
        handle: WireHandle(seq),
        received: 0,
    }
}

/// Lands `texts` for rows 0.. under the strings' epoch.
fn land_rows(res: &mut Resources, texts: &[String]) {
    for (h, text) in (0..).zip(texts) {
        ask_row(res, h, text);
    }
}

/// Asks for row `h`'s string and lands `text` for it.
fn ask_row(res: &mut Resources, h: u64, text: &str) {
    res.strings().get(StringKey::Wire(WireHandle(h)));
    land_row(res, h, text);
}

/// Lands `text` for row `h`, asked for before.
fn land_row(res: &mut Resources, h: u64, text: &str) {
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key: StringKey::Wire(WireHandle(h)),
        epoch,
        result: Ok(Arc::new(UiText::from_rich(RichText::from_text(text)))),
    });
}

/// A chat window whose log shows `texts`, landed, long after they arrived.
fn log_of(texts: &[String]) -> (Tree, Resources, ChatWindow) {
    let (mut t, mut res, w) = opened_with_faces();
    let lines: Vec<ChatLine> = (0..).zip(texts).map(|(n, _)| line(n)).collect();
    let log = t.control_mut::<ChatLogView>(w.log).unwrap();
    log.set_lines(&lines);
    log.set_now(1_000_000_000_000);
    land_rows(&mut res, texts);
    (t, res, w)
}

/// The strings nobody asked for in a while are dropped.
fn sweep(res: &mut Resources) {
    for _ in 0..3 {
        res.strings().end_frame(11.0);
    }
    let first = StringKey::Wire(WireHandle(0));
    assert_eq!(res.strings().version(first), 0, "dropped");
}

/// The rows' top and width in the next frame.
fn drawn(t: &mut Tree, res: &mut Resources) -> [f32; 2] {
    let frame = t.frame(res);
    let points = || {
        let meshes = frame.draws.iter().map(|d| &d.mesh);
        meshes.flat_map(|m| m.vertices.iter().map(|v| v.pos))
    };
    let top = points().map(|p| p.y).reduce(f32::min).unwrap();
    let left = points().map(|p| p.x).reduce(f32::min).unwrap();
    let right = points().map(|p| p.x).reduce(f32::max).unwrap();
    [top, right - left]
}

/// Opened, the log lays each row out once beside its bar, and only the
/// newest that fill the view at the full width too; closed longer than its
/// strings are kept and opened again, it lays out what it draws. Catches every
/// row laid out at both widths at each opening.
#[test]
fn opening_the_log_lays_each_row_out_once() {
    use crate::game::text::LAYOUTS;
    let texts: Vec<String> = (0..200).map(|n| format!("row {n}")).collect();
    let (mut t, mut res, w) = log_of(&texts);
    let mut layouts = |res: &mut Resources, show: bool| {
        let log = t.control_mut::<ChatLogView>(w.log).unwrap();
        log.show_history(show);
        let before = LAYOUTS.get();
        t.frame(res);
        LAYOUTS.get() - before
    };
    let closed = layouts(&mut res, false);
    assert!(closed < 60, "every row has run out: {closed}");
    let first = layouts(&mut res, true);
    assert!((200..260).contains(&first), "{first}");
    layouts(&mut res, false);
    sweep(&mut res);
    let again = layouts(&mut res, true);
    assert!(again < 60, "{again}");
    land_rows(&mut res, &texts);
    let landed = layouts(&mut res, true);
    assert!(landed < 60, "{landed}");
}

/// With the history hidden the log measures its rows ahead: a few in a
/// frame, each once its string has landed, all again after a setting
/// changed, and nothing once they are known. Opened then, it lays out only
/// what it draws. Catches all rows measured in the frame that opens the log or
/// in one hidden frame, rows held up by newer ones whose strings never land,
/// and heights kept over a changed setting.
#[test]
fn the_hidden_log_measures_its_rows_ahead() {
    use super::log::AHEAD_ROWS;
    use crate::game::text::LAYOUTS;
    let texts: Vec<String> = (0..200).map(|n| format!("row {n}")).collect();
    let (mut t, mut res, w) = log_of(&texts);
    sweep(&mut res);
    // A frame's layouts and the rows' strings it asks for, which land after
    // it, but for the newest twenty's.
    let mut frame = |t: &mut Tree, show: bool| {
        let log = t.control_mut::<ChatLogView>(w.log).unwrap();
        log.show_history(show);
        let before = LAYOUTS.get();
        let asked = t.frame(&mut res).string_requests;
        let laid = LAYOUTS.get() - before;
        let mut rows = 0;
        for key in asked {
            if let StringKey::Wire(WireHandle(h)) = key {
                rows += 1;
                if h < 180 {
                    land_row(&mut res, h, &format!("row {h}"));
                }
            }
        }
        [laid, rows]
    };
    // The window's own texts.
    frame(&mut t, false);
    for font_size in [3, 0] {
        for _ in 0..60 {
            let [laid, asked] = frame(&mut t, false);
            assert!(laid <= AHEAD_ROWS && asked <= AHEAD_ROWS, "{laid} {asked}");
        }
        assert_eq!(frame(&mut t, false), [0, 0], "all known");
        let [opened, _] = frame(&mut t, true);
        assert!(opened < 60, "{opened}");
        w.set_font_size(&mut t, font_size);
    }
}

/// A row follows its string: landed again, and dropped while closed and
/// landed in another language (its versions start over). Catches a row that
/// keeps what it composed or measured before.
#[test]
fn a_drawn_row_follows_its_string() {
    let (mut t, mut res, _w) = log_of(&["xx".to_owned()]);
    let [top, narrow] = drawn(&mut t, &mut res);
    assert_eq!(drawn(&mut t, &mut res), [top, narrow], "still");
    land_rows(&mut res, &["xxxxxxxx".to_owned()]);
    let [_, wide] = drawn(&mut t, &mut res);
    assert!(wide > narrow, "{narrow} -> {wide}");
    sweep(&mut res);
    let epoch = res.strings().epoch() + 1;
    res.strings().invalidate_all(epoch);
    // Twice: the version the row last saw, again.
    for _ in 0..2 {
        land_rows(&mut res, &["x ".repeat(150)]);
    }
    let [wrapped, _] = drawn(&mut t, &mut res);
    assert!(wrapped < top - 10.0, "{top} -> {wrapped}");
}

/// A tap (the pointer's move, the press and the release with no draw between,
/// the pointer then gone) on a sender's name takes it, and beside it nothing.
/// Fails if a press reads the anchor the last draw had the pointer on: no
/// tap finds a name.
#[test]
fn a_tap_on_a_name_takes_it() {
    use super::super::GameInput;
    use eden_client::ui_art::{ANCHOR_EFFECTS, AnchorStyle};
    let (mut t, mut res, mut w) = opened_with_faces();
    t.control_mut::<ChatLogView>(w.log)
        .unwrap()
        .set_lines(&[line(1)]);
    let mut rich = RichText::plain("aaaaaaaa");
    rich.runs[0].style.anchor = Some(0);
    rich.anchors = vec![AnchorStyle {
        colour: [0xff; 4],
        hover: [0xff; 4],
        id: Some(1),
        effects: ANCHOR_EFFECTS,
    }];
    rich.runs.extend(RichText::plain("xxxxxxxx").runs);
    let key = StringKey::Wire(WireHandle(1));
    res.strings().get(key);
    res.strings().land(Landed {
        key,
        epoch: 0,
        result: Ok(Arc::new(UiText::from_rich(rich))),
    });
    t.frame(&mut res);
    let log = t.scale().to_device(t.abs_rect(w.log).unwrap());
    let mut taken = Vec::new();
    for dx in 0..60_u8 {
        let pos = [log.x + f32::from(dx) + 0.5, log.y + log.h - 6.0];
        t.input(GameInput::PointerMoved(pos));
        let mut notes = Vec::new();
        for pressed in [true, false] {
            notes.extend(t.input(GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            }));
        }
        t.input(GameInput::PointerLeft);
        for n in notes {
            w.on_notify(&mut t, n);
            taken.push(dx);
        }
        // Not a double click with the next one.
        t.advance(2.0);
        t.frame(&mut res);
    }
    assert!(!taken.is_empty(), "no tap found the name");
    assert!(taken.len() < 40, "the text beside it too: {taken:?}");
}

#[test]
fn scrolling_holds_its_rows_as_new_ones_arrive() {
    // Undrawn, the log has no measured range: the wheel moves nothing.
    let mut log = ChatLogView::new();
    let lines: Vec<ChatLine> = (0..10).map(line).collect();
    log.set_lines(&lines);
    log.scroll_by(4);
    assert_eq!(log.scroll(), 0, "no range before the first draw");

    let (mut t, mut res, w) = opened_with_faces();
    let all: Vec<ChatLine> = (0..80).map(line).collect();
    for l in &all {
        ask_row(&mut res, l.handle.0, "x");
    }
    // Draws (the range), lets the glide settle, draws again.
    let show = |t: &mut Tree, res: &mut Resources, n: usize| {
        t.control_mut::<ChatLogView>(w.log)
            .unwrap()
            .set_lines(&all[..n]);
        t.frame(res);
        for _ in 0..60 {
            t.advance(0.05);
        }
        t.frame(res);
        t.control_mut::<ChatLogView>(w.log).unwrap().scroll()
    };
    assert_eq!(show(&mut t, &mut res, 60), 0, "follows the newest");
    t.control_mut::<ChatLogView>(w.log).unwrap().scroll_by(30);
    let away = show(&mut t, &mut res, 60);
    assert_eq!(away, 30, "units, not rows");
    // Two rows arrive: the view stays on the same rows, two rows further up.
    let two = show(&mut t, &mut res, 62) - away;
    assert!(two > 0, "the same rows stay in view");
    assert_eq!(show(&mut t, &mut res, 64), away + 2 * two);
    t.control_mut::<ChatLogView>(w.log)
        .unwrap()
        .scroll_by(-100_000);
    assert_eq!(show(&mut t, &mut res, 64), 0, "back to the newest");
    // One row fits: nothing to scroll.
    t.control_mut::<ChatLogView>(w.log)
        .unwrap()
        .set_lines(&all[63..64]);
    t.frame(&mut res);
    let log = t.control_mut::<ChatLogView>(w.log).unwrap();
    log.scroll_by(5);
    assert_eq!(log.scroll(), 0, "one row: nothing to scroll");
    // Evicted rows leave; rows kept keep their place.
    log.set_lines(&all[2..12]);
    assert_eq!(log.len(), 10);
}

/// The bar: shown while the rows overflow; its up arrow scrolls older and stops
/// the follow, the thumb dragged to the bottom follows the newest again; hidden
/// with the history.
#[test]
fn the_log_bar_scrolls_and_hides_with_the_history() {
    let (mut t, mut res, w) = opened_with_faces();
    let all: Vec<ChatLine> = (0..60).map(line).collect();
    for l in &all {
        ask_row(&mut res, l.handle.0, "x");
    }
    let settle = |t: &mut Tree, res: &mut Resources| {
        t.frame(res);
        for _ in 0..60 {
            t.advance(0.05);
        }
        t.frame(res);
    };
    t.control_mut::<ChatLogView>(w.log).unwrap().set_lines(&all);
    settle(&mut t, &mut res);
    assert!(t.control_mut::<ChatLogView>(w.log).unwrap().shows_bar());
    let log = t.abs_rect(w.log).unwrap();
    let bar_x = log.x + log.w - 8.0;
    let click = |t: &mut Tree, from: [f32; 2], to: [f32; 2]| {
        crate::game::test_support::drag(t, from, to);
    };
    // The up arrow: one line older.
    let up = [bar_x, log.y + 8.0];
    click(&mut t, up, up);
    settle(&mut t, &mut res);
    let away = t.control_mut::<ChatLogView>(w.log).unwrap().scroll();
    assert_eq!(away, super::log::INCREMENT, "one line up");
    // A new row does not pull the view down.
    let more: Vec<ChatLine> = (0..61).map(line).collect();
    ask_row(&mut res, more[60].handle.0, "x");
    t.control_mut::<ChatLogView>(w.log)
        .unwrap()
        .set_lines(&more);
    settle(&mut t, &mut res);
    assert!(t.control_mut::<ChatLogView>(w.log).unwrap().scroll() > away);
    // The thumb dragged past the bottom: the newest, followed again.
    let thumb_from = [bar_x, log.y + log.h - 24.0];
    click(&mut t, thumb_from, [bar_x, log.y + log.h + 200.0]);
    settle(&mut t, &mut res);
    // The track below the thumb pages down to the newest if the drag
    // missed the thumb; either way the view ends on the newest.
    for _ in 0..40 {
        if t.control_mut::<ChatLogView>(w.log).unwrap().scroll() == 0 {
            break;
        }
        let below = [bar_x, log.y + log.h - 20.0];
        click(&mut t, below, below);
        settle(&mut t, &mut res);
    }
    assert_eq!(t.control_mut::<ChatLogView>(w.log).unwrap().scroll(), 0);
    // Hidden history: no bar.
    t.control_mut::<ChatLogView>(w.log)
        .unwrap()
        .show_history(false);
    settle(&mut t, &mut res);
    assert!(!t.control_mut::<ChatLogView>(w.log).unwrap().shows_bar());
}

/// A drawn row asks for its `Wire` string; a pending row draws nothing; and
/// every landing gives a row a band generation no row has had.
#[test]
fn rows_ask_for_their_strings_and_never_share_a_generation() {
    let mut t = tree();
    let w = ChatWindow::open(&mut t, &forms()).unwrap();
    let mut res = crate::game::test_support::resources();
    let lines: Vec<ChatLine> = (1..=2).map(line).collect();
    t.control_mut::<ChatLogView>(w.log)
        .unwrap()
        .set_lines(&lines);
    let frame = t.frame(&mut res);
    let mut asked = frame.string_requests.clone();
    asked.sort_by_key(|k| match k {
        StringKey::Wire(h) => h.0,
        _ => u64::MAX,
    });
    assert!(asked.contains(&StringKey::Wire(WireHandle(1))));
    assert!(asked.contains(&StringKey::Wire(WireHandle(2))));
    let ready = |h| Landed {
        key: StringKey::Wire(WireHandle(h)),
        epoch: 0,
        result: Ok(Arc::new(UiText::from_rich(RichText::plain("x")))),
    };
    for h in [1, 2] {
        res.strings().get(StringKey::Wire(WireHandle(h)));
        res.strings().land(ready(h));
    }
    let log = t.control_mut::<ChatLogView>(w.log).unwrap();
    let mut seen = log.generations(&mut res);
    assert_eq!(
        log.generations(&mut res),
        seen,
        "stable while nothing lands"
    );
    res.strings().land(ready(1));
    seen.push(log.generations(&mut res)[0]);
    let mut unique = seen.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), seen.len(), "{seen:?}");
}

// ---- the keyboard ------------------------------------------------------------

fn press(key: super::super::UiKey, shift: bool) -> super::super::KeyEvent {
    super::super::KeyEvent {
        key,
        pressed: true,
        mods: super::super::Modifiers {
            shift,
            ..super::super::Modifiers::default()
        },
        repeat: false,
    }
}

fn typed(t: &mut Tree, w: &ChatWindow) -> Vec<u16> {
    t.control_mut::<super::super::widgets::edit_box::EditBox>(w.edit)
        .unwrap()
        .typed_units()
        .to_vec()
}

/// The game's bound actions and the frame's Shift registrations, as the client
/// makes them: `0x88` / `0xbe` / `0xc0` / `0xa1`, and `" ! @ # $ %` →
/// whisper, all, guild, party, trade, alliance — Shift alone, first press.
#[test]
fn the_chat_keys_are_the_clients() {
    use super::super::{Modifiers, UiKey};
    use keys::{ChatKey, action_key, shift_tab};
    assert_eq!(action_key(0x88), Some(ChatKey::Open));
    assert_eq!(action_key(0xbe), Some(ChatKey::Reply));
    assert_eq!(action_key(0xc0), Some(ChatKey::Slash));
    assert_eq!(action_key(0xa1), Some(ChatKey::Toggle));
    assert_eq!(action_key(0x87), None, "the logout dialog's");
    let tabs: Vec<_> = ['\'', '1', '2', '3', '4', '5']
        .map(|c| shift_tab(UiKey::Char(c)))
        .to_vec();
    assert_eq!(
        tabs,
        [
            Some(ChatTab::Whisper),
            Some(ChatTab::All),
            Some(ChatTab::Guild),
            Some(ChatTab::Party),
            Some(ChatTab::Trade),
            Some(ChatTab::Alliance)
        ]
    );
    assert_eq!(shift_tab(UiKey::Char('6')), None);
    let two = UiKey::Char('2');
    assert_eq!(
        ChatWindow::registered(&press(two, true)),
        Some(ChatKey::Tab(ChatTab::Guild))
    );
    assert_eq!(
        ChatWindow::registered(&press(two, false)),
        None,
        "a skill key"
    );
    let ctrl_shift = super::super::KeyEvent {
        mods: Modifiers {
            shift: true,
            ctrl: true,
            alt: false,
        },
        ..press(two, true)
    };
    assert_eq!(
        ChatWindow::registered(&ctrl_shift),
        None,
        "modifiers must equal"
    );
    let repeat = super::super::KeyEvent {
        repeat: true,
        ..press(two, true)
    };
    assert_eq!(ChatWindow::registered(&repeat), None);
}

/// Enter opens a closed chat quick and focuses the input; `/` does that
/// with `"/"` typed; `` ` `` toggles closed ↔ open; a Shift tab selects its
/// tab (quick from closed).
#[test]
fn bound_keys_open_focus_and_toggle_the_chat() {
    use keys::ChatKey;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    w.set_state(&mut t, ChatState::Closed);
    assert_eq!(
        w.on_key(&mut t, ChatKey::Open),
        Some(ChatEvent::State(ChatState::Quick))
    );
    assert_eq!(t.key_focus(), Some(w.edit));
    assert!(!t.visible(w.filters.0), "quick: no filters");

    t.set_key_focus(None);
    w.set_state(&mut t, ChatState::Closed);
    w.on_key(&mut t, ChatKey::Slash);
    assert_eq!((w.state(), t.key_focus()), (ChatState::Quick, Some(w.edit)));
    assert_eq!(typed(&mut t, &w), [u16::from(b'/')]);

    w.set_state(&mut t, ChatState::Closed);
    assert_eq!(
        w.on_key(&mut t, ChatKey::Toggle),
        Some(ChatEvent::State(ChatState::Open))
    );
    assert_eq!(
        w.on_key(&mut t, ChatKey::Toggle),
        Some(ChatEvent::State(ChatState::Closed))
    );
    w.on_key(&mut t, ChatKey::Tab(ChatTab::Party));
    assert_eq!((w.state(), w.tab()), (ChatState::Quick, ChatTab::Party));
    assert_eq!(
        w.on_key(&mut t, ChatKey::Toggle),
        Some(ChatEvent::State(ChatState::Closed)),
        "quick is not closed: the chat toggle sends 0x56"
    );
    // Open already: Enter only focuses, no state change.
    w.set_state(&mut t, ChatState::Open);
    t.set_key_focus(None);
    assert_eq!(w.on_key(&mut t, ChatKey::Open), None);
    assert_eq!(t.key_focus(), Some(w.edit));
}

/// The reply key: with no whisper heard the whisper tab's name edit takes the focus; after
/// `AtoC 12` whispers the newest sender fills the name edit and the message edit takes the
/// focus. A whisper started with no name keeps a name already typed.
#[test]
fn the_reply_key_whispers_the_newest_sender() {
    use keys::ChatKey;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    w.set_state(&mut t, ChatState::Closed);
    w.on_key(&mut t, ChatKey::Reply);
    assert_eq!(w.tab(), ChatTab::Whisper);
    assert_eq!(t.key_focus(), Some(w.name), "no sender: the name edit");

    let ann: Vec<u16> = "Ann Whisperer".encode_utf16().collect();
    let bob: Vec<u16> = "Bob Whisperer".encode_utf16().collect();
    w.add_whisper(&ann);
    w.add_whisper(&bob);
    t.set_key_focus(None);
    w.on_key(&mut t, ChatKey::Reply);
    assert_eq!(w.name_units(&mut t), bob);
    assert_eq!(t.key_focus(), Some(w.edit), "a sender: the message edit");

    w.add_whisper(&ann);
    w.start_whisper(&mut t, &[]);
    assert_eq!(w.name_units(&mut t), bob, "a typed name stays");
    t.set_key_focus(None);
    w.on_key(&mut t, ChatKey::Reply);
    assert_eq!(w.name_units(&mut t), ann, "the newest again");
}

/// Added text: a closed chat opens full, the text goes after what is typed, the edit
/// takes the focus, nothing is sent; past `0x78` units nothing changes.
#[test]
fn added_text_lands_in_the_edit_unsent() {
    use keys::{ADD_TEXT_MAX, AddText};
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    w.set_state(&mut t, ChatState::Closed);
    let units: Vec<u16> = "[a;b]".encode_utf16().collect();
    assert_eq!(
        w.add_text(&mut t, &units),
        AddText::Added(Some(ChatEvent::State(ChatState::Open)))
    );
    assert_eq!(typed(&mut t, &w), units);
    assert_eq!(t.key_focus(), Some(w.edit));
    assert!(w.take_sent().is_none(), "nothing is sent");
    assert_eq!(w.add_text(&mut t, &units), AddText::Added(None));
    assert_eq!(typed(&mut t, &w).len(), units.len() * 2);
    let long = vec![u16::from(b'x'); ADD_TEXT_MAX];
    assert_eq!(w.add_text(&mut t, &long), AddText::TooLong);
    assert_eq!(typed(&mut t, &w).len(), units.len() * 2, "unchanged");
}

/// The focused input's own keys: Escape and Enter empty it, drop the focus
/// and close a quick chat; Shift+`2` on an EMPTY input is the guild tab (and
/// is not typed); with text in it the input keeps the key.
#[test]
fn the_inputs_keys_close_and_switch_tabs() {
    use super::super::UiKey;
    use keys::ChatKey;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    w.set_state(&mut t, ChatState::Closed);
    w.on_key(&mut t, ChatKey::Slash);
    assert_eq!(
        w.edit_key(&mut t, &press(UiKey::Escape, false)),
        Some(Some(ChatEvent::State(ChatState::Closed)))
    );
    assert_eq!(t.key_focus(), None);
    assert!(typed(&mut t, &w).is_empty(), "emptied");
    assert_eq!(
        w.edit_key(&mut t, &press(UiKey::Enter, false)),
        None,
        "not focused: not the input's"
    );

    w.on_key(&mut t, ChatKey::Open);
    let two = press(UiKey::Char('2'), true);
    assert_eq!(w.edit_key(&mut t, &two), Some(None));
    assert_eq!(w.tab(), ChatTab::Guild);
    w.on_key(&mut t, ChatKey::Slash);
    assert_eq!(w.edit_key(&mut t, &two), None, "text in the input: typed");
    assert_eq!(
        w.edit_key(&mut t, &press(UiKey::Enter, false)),
        Some(Some(ChatEvent::State(ChatState::Closed)))
    );
    assert_eq!(t.key_focus(), None);

    // An open chat stays open; the input still gives the focus back.
    w.set_state(&mut t, ChatState::Open);
    w.on_key(&mut t, ChatKey::Open);
    assert_eq!(w.edit_key(&mut t, &press(UiKey::Escape, false)), Some(None));
    assert_eq!((w.state(), t.key_focus()), (ChatState::Open, None));
}

/// Enter leaves the typed line, with its tab, for the caller to send, once;
/// Escape, an empty input and rage mode leave none. The line's `Debug` names no
/// unit.
#[test]
fn enter_leaves_the_typed_line_for_the_send() {
    use super::super::UiKey;
    use keys::ChatKey;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    let enter = press(UiKey::Enter, false);
    w.on_key(&mut t, ChatKey::Tab(ChatTab::Party));
    w.on_key(&mut t, ChatKey::Slash);
    w.edit_key(&mut t, &enter);
    let sent = w.take_sent().expect("a line");
    assert_eq!(
        (sent.tab, sent.typed.as_slice()),
        (ChatTab::Party, &[0x2f][..])
    );
    assert!(!format!("{sent:?}").contains("47"), "{sent:?}");
    assert_eq!(w.take_sent(), None, "taken once");

    w.on_key(&mut t, ChatKey::Open);
    w.edit_key(&mut t, &enter);
    assert_eq!(w.take_sent(), None, "nothing typed");
    w.on_key(&mut t, ChatKey::Slash);
    w.edit_key(&mut t, &press(UiKey::Escape, false));
    assert_eq!(w.take_sent(), None, "Escape sends nothing");
    w.set_state(&mut t, ChatState::Rage);
    w.on_key(&mut t, ChatKey::Slash);
    w.edit_key(&mut t, &enter);
    assert_eq!(w.take_sent(), None, "not in rage mode");
}

/// The edit's sent log: Enter adds the line, Up recalls older, Down newer, past
/// either end the edit keeps its text, Escape resets the walk.
#[test]
fn the_arrows_recall_sent_lines() {
    use super::super::UiKey;
    use keys::ChatKey;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    w.set_state(&mut t, ChatState::Open);
    let send = |t: &mut Tree, w: &mut ChatWindow, s: &str| {
        w.on_key(t, ChatKey::Open);
        let units: Vec<u16> = s.encode_utf16().collect();
        w.add_text(t, &units);
        w.edit_key(t, &press(UiKey::Enter, false));
        w.take_sent()
    };
    assert!(send(&mut t, &mut w, "one").is_some());
    assert!(send(&mut t, &mut w, "two").is_some());
    w.on_key(&mut t, ChatKey::Open);
    let u = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    w.edit_key(&mut t, &press(UiKey::Up, false));
    assert_eq!(typed(&mut t, &w), u("two"));
    w.edit_key(&mut t, &press(UiKey::Up, false));
    assert_eq!(typed(&mut t, &w), u("one"));
    w.edit_key(&mut t, &press(UiKey::Up, false));
    assert_eq!(typed(&mut t, &w), u("one"), "past the oldest: kept");
    w.edit_key(&mut t, &press(UiKey::Down, false));
    assert_eq!(typed(&mut t, &w), u("two"));
    w.edit_key(&mut t, &press(UiKey::Escape, false));
    w.on_key(&mut t, ChatKey::Open);
    w.edit_key(&mut t, &press(UiKey::Up, false));
    assert_eq!(typed(&mut t, &w), u("two"), "Escape reset the walk");
    assert_eq!(w.sent_log().entries().len(), 2);
}

/// The command suggestions: they open on `/`, the arrows choose among
/// several, Tab fills in, Escape closes the list alone. **Looking sends
/// nothing**: no key but Enter leaves a line, and Enter's is the typed one
/// when no arrow chose another. Catches a key that sends or that changes what
/// Enter sends.
#[test]
fn the_command_suggestions_fill_in_and_send_nothing() {
    use super::super::UiKey;
    use eden_client::qol::command_list::Context;
    use keys::ChatKey;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    w.set_state(&mut t, ChatState::Open);
    let u = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    w.on_key(&mut t, ChatKey::Open);
    w.suggest(&mut t, true, Context::default);
    assert_eq!(t.popup_of(w.edit), None, "nothing typed, no list");
    w.add_text(&mut t, &u("/we"));
    w.suggest(&mut t, true, Context::default);
    assert!(t.popup_of(w.edit).is_some());
    w.edit_key(&mut t, &press(UiKey::Down, false));
    w.edit_key(&mut t, &press(UiKey::Up, false));
    assert_eq!(typed(&mut t, &w), u("/we"), "choosing types nothing");
    w.set_draft(&mut t, &u("/dhk"));
    w.suggest(&mut t, true, Context::default);
    w.edit_key(&mut t, &press(UiKey::Tab, false));
    assert_eq!(typed(&mut t, &w), u("/disableheroskill "));
    assert!(t.popup_of(w.edit).is_some(), "its arguments");
    w.edit_key(&mut t, &press(UiKey::Escape, false));
    assert_eq!(t.popup_of(w.edit), None);
    assert_eq!(typed(&mut t, &w), u("/disableheroskill "), "the line stays");
    w.suggest(&mut t, true, Context::default);
    assert_eq!(t.popup_of(w.edit), None, "closed until the line changes");
    assert_eq!(w.take_sent(), None, "looking sends nothing");

    w.add_text(&mut t, &u("x"));
    w.suggest(&mut t, true, Context::default);
    assert!(t.popup_of(w.edit).is_some());
    w.edit_key(&mut t, &press(UiKey::Enter, false));
    let sent = w.take_sent().expect("a line");
    assert_eq!(sent.typed, u("/disableheroskill x"), "as typed");
    w.suggest(&mut t, true, Context::default);
    assert_eq!(t.popup_of(w.edit), None);

    // Values on their way: asked again until they are there, then no more.
    let at = |values, pending| Context {
        values: Some((eden_client::qol::command_list::Source::Outpost, values)),
        pending,
        ..Context::default()
    };
    let value = eden_client::qol::command_list::Value::new("Invented Post");
    w.on_key(&mut t, ChatKey::Open);
    w.add_text(&mut t, &u("/tp inv"));
    assert_eq!(w.suggest_due(&mut t).as_deref(), Some("/tp inv"));
    w.suggest(&mut t, true, || at(Vec::new(), true));
    assert!(w.suggest_due(&mut t).is_some(), "still waiting");
    w.suggest(&mut t, true, || at(vec![value], false));
    assert_eq!(w.suggest_due(&mut t), None);
    w.edit_key(&mut t, &press(UiKey::Tab, false));
    assert_eq!(typed(&mut t, &w), u("/tp Invented Post "));
    assert!(w.suggest_due(&mut t).is_some(), "the new line's own values");
    assert_eq!(w.take_sent(), None, "looking sends nothing");
    w.edit_key(&mut t, &press(UiKey::Escape, false));
    w.edit_key(&mut t, &press(UiKey::Escape, false));

    // A recalled line opens none: the arrows go on recalling.
    w.on_key(&mut t, ChatKey::Open);
    w.edit_key(&mut t, &press(UiKey::Up, false));
    w.suggest(&mut t, true, Context::default);
    assert_eq!(t.popup_of(w.edit), None);

    // Switched off: none.
    w.edit_key(&mut t, &press(UiKey::Escape, false));
    w.on_key(&mut t, ChatKey::Slash);
    w.suggest(&mut t, false, Context::default);
    assert_eq!(t.popup_of(w.edit), None);
}

/// Right at the line's end writes the chosen suggestion, and so do Up and
/// Down when there is only one. Right inside the line moves the caret, and
/// with nothing left to write the arrows recall sent lines.
///
/// Fails when Right writes anywhere in the line, a lone row is stepped to, or
/// an arrow that writes nothing is kept.
#[test]
fn the_arrows_write_a_suggestion() {
    use super::super::UiKey;
    use eden_client::qol::command_list::{Context, suggest};
    use keys::ChatKey;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    w.set_state(&mut t, ChatState::Open);
    let u = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    let start = |t: &mut Tree, w: &mut ChatWindow, s: &str| {
        w.on_key(t, ChatKey::Open);
        w.set_draft(t, &u(s));
        w.suggest(t, true, Context::default);
        assert!(t.popup_of(w.edit).is_some(), "{s}");
    };
    let rows = |s: &str| suggest(s, &Context::default()).map_or(0, |found| found.rows.len());
    assert_eq!(rows("/weather"), 1, "fixture");
    for key in [UiKey::Right, UiKey::Up, UiKey::Down] {
        start(&mut t, &mut w, "/weather");
        assert!(w.edit_key(&mut t, &press(key, false)).is_some());
        assert_eq!(typed(&mut t, &w), u("/weather "), "{key:?}");
        assert!(t.popup_of(w.edit).is_some(), "its arguments");
    }
    // Of several rows Down chooses, and Right writes the chosen one.
    let several = suggest("/we", &Context::default()).expect("rows").rows;
    assert!(several.len() > 1, "fixture");
    start(&mut t, &mut w, "/we");
    w.edit_key(&mut t, &press(UiKey::Down, false));
    assert_eq!(typed(&mut t, &w), u("/we"), "choosing types nothing");
    w.edit_key(&mut t, &press(UiKey::Right, false));
    let second = several.get(1).expect("two rows");
    assert_eq!(typed(&mut t, &w), u(&second.fill));
    // Inside the line Right is the edit's own.
    start(&mut t, &mut w, "/weather");
    t.control_mut::<super::super::widgets::edit_box::EditBox>(w.edit)
        .expect("the edit")
        .caret_to_start();
    assert_eq!(w.edit_key(&mut t, &press(UiKey::Right, false)), None);
    assert_eq!(typed(&mut t, &w), u("/weather"));
    assert_eq!(w.take_sent(), None, "none of it sends");
    // A whole command without arguments: nothing to write, Up recalls.
    let whole = eden_client::qol::command_list::COMMANDS
        .iter()
        .filter(|c| c.args.is_empty())
        .filter_map(|c| c.names.first())
        .map(|n| format!("/{n}"))
        .find(|n| rows(n) == 1)
        .expect("fixture: a command that is a row alone");
    start(&mut t, &mut w, &whole);
    w.edit_key(&mut t, &press(UiKey::Enter, false));
    let sent = w.take_sent().expect("a line").typed;
    assert_eq!(sent, u(&whole));
    start(&mut t, &mut w, &whole);
    assert_eq!(w.edit_key(&mut t, &press(UiKey::Right, false)), None);
    w.edit_key(&mut t, &press(UiKey::Up, false));
    assert_eq!(t.popup_of(w.edit), None, "recalled: no list");
    assert_eq!(typed(&mut t, &w), sent);
}

/// After an arrow the edit shows the rest of the chosen row, and Enter sends
/// the line that row makes; a command that takes arguments is only written.
/// Without an arrow Enter sends what was typed.
///
/// Fails when Enter always takes the row, the typed line is sent after an
/// arrow, a command is sent without its arguments, or the ghost is kept as the
/// line changes.
#[test]
fn enter_takes_the_row_the_arrows_chose() {
    use super::super::UiKey;
    use eden_client::qol::command_list::{Context, Source, Value, suggest};
    use keys::ChatKey;
    let mut t = tree();
    let mut w = ChatWindow::open(&mut t, &forms()).expect("forms");
    w.set_state(&mut t, ChatState::Open);
    let u = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    let context = || Context {
        values: Some((Source::Condition, vec![Value::new("Heavy Rain")])),
        ..Context::default()
    };
    let ghost = |t: &mut Tree, w: &mut ChatWindow| {
        w.suggest(t, true, context);
        t.control_mut::<super::super::widgets::edit_box::EditBox>(w.edit)
            .expect("the edit")
            .ghost()
            .to_owned()
    };
    let rows = suggest("/weather ", &context()).expect("rows").rows;
    let rain = rows.iter().position(|r| r.label == "Heavy Rain");
    let rain = rain.expect("a condition");
    w.on_key(&mut t, ChatKey::Open);
    w.add_text(&mut t, &u("/weather "));
    assert_eq!(ghost(&mut t, &mut w), "", "nothing chosen yet");
    for _ in 0..rain {
        w.edit_key(&mut t, &press(UiKey::Down, false));
    }
    assert_eq!(ghost(&mut t, &mut w), "Heavy Rain");
    assert_eq!(typed(&mut t, &w), u("/weather "), "no part of the text");
    w.edit_key(&mut t, &press(UiKey::Enter, false));
    let sent = w.take_sent().expect("a line");
    assert_eq!(sent.typed, u("/weather Heavy Rain"));

    // Not chosen by an arrow: as typed.
    w.on_key(&mut t, ChatKey::Open);
    w.add_text(&mut t, &u("/weather "));
    assert_eq!(ghost(&mut t, &mut w), "");
    w.edit_key(&mut t, &press(UiKey::Enter, false));
    assert_eq!(w.take_sent().expect("a line").typed, u("/weather "));

    // A command with arguments: written, its arguments shown, nothing sent.
    let rows = suggest("/we", &Context::default()).expect("rows").rows;
    let command = rows.iter().position(|r| r.label == "/weather");
    let command = command.expect("the command");
    w.on_key(&mut t, ChatKey::Open);
    w.add_text(&mut t, &u("/we"));
    assert_eq!(ghost(&mut t, &mut w), "");
    // Round the end and on to it.
    for _ in 0..rows.len() + command {
        w.edit_key(&mut t, &press(UiKey::Down, false));
    }
    assert_eq!(ghost(&mut t, &mut w), "ather");
    w.add_text(&mut t, &u("a"));
    let after = ghost(&mut t, &mut w);
    assert_eq!(after, "", "another line, nothing chosen");
    w.set_draft(&mut t, &u("/we"));
    let _ = ghost(&mut t, &mut w);
    // Round the end and on to it.
    for _ in 0..rows.len() + command {
        w.edit_key(&mut t, &press(UiKey::Down, false));
    }
    w.edit_key(&mut t, &press(UiKey::Enter, false));
    assert_eq!(w.take_sent(), None, "its arguments first");
    assert_eq!(typed(&mut t, &w), u("/weather "));
    assert!(t.popup_of(w.edit).is_some(), "its arguments");
}

/// A finger scrolls the log: older rows for a move down, the rows then stay
/// as new ones arrive, and back at the newest it follows again. A swipe on the
/// hidden history does nothing. Fails when `swipes` answers `No`.
#[test]
fn a_finger_scrolls_the_log() {
    use crate::game::test_support::swipe;
    let texts = |n: u32| -> Vec<String> { (0..n).map(|n| format!("row {n}")).collect() };
    let (mut t, mut res, w) = log_of(&texts(80));
    for _ in 0..2 {
        t.frame(&mut res);
        land_rows(&mut res, &texts(80));
    }
    t.frame(&mut res);
    let r = t.abs_rect(w.log).unwrap();
    let at = [r.x + 40.0, r.y + r.h * 0.5];
    let scroll = |t: &mut Tree| t.control_mut::<ChatLogView>(w.log).unwrap().scroll();
    let settle = |t: &mut Tree| {
        while t.next_tick().is_some() {
            t.advance(0.02);
        }
    };
    assert_eq!(scroll(&mut t), 0);
    assert_eq!(swipe(&mut t, at, [0.0, 60.0]), []);
    assert_eq!(scroll(&mut t), 54);
    settle(&mut t);
    let away = scroll(&mut t);
    assert!(away > 54, "it glides on");
    t.frame(&mut res);
    assert_eq!(scroll(&mut t), away, "not pulled back");
    for _ in 0..20 {
        swipe(&mut t, at, [0.0, -90.0]);
        settle(&mut t);
    }
    assert_eq!(scroll(&mut t), 0);
    let more: Vec<ChatLine> = (0..82).map(line).collect();
    let log = t.control_mut::<ChatLogView>(w.log).unwrap();
    log.set_lines(&more);
    t.frame(&mut res);
    land_rows(&mut res, &texts(82));
    t.frame(&mut res);
    assert_eq!(scroll(&mut t), 0, "it follows the newest again");

    let log = t.control_mut::<ChatLogView>(w.log).unwrap();
    log.show_history(false);
    swipe(&mut t, at, [0.0, 60.0]);
    assert_eq!(scroll(&mut t), 0);
}

/// In a log that scrolls, a finger's tap on a sender's name takes the name; a
/// swipe that begins on it scrolls and takes nothing.
/// Fails when `swipes` answers `No` (the swipe takes the name).
#[test]
fn a_finger_on_a_name_taps_or_scrolls() {
    use crate::game::test_support::swipe;
    use eden_client::ui_art::{ANCHOR_EFFECTS, AnchorStyle};
    let texts: Vec<String> = (0..80).map(|_| "aaaaaaaa".to_owned()).collect();
    let (mut t, mut res, w) = log_of(&texts);
    let mut rich = RichText::plain("aaaaaaaa");
    rich.runs[0].style.anchor = Some(0);
    rich.anchors = vec![AnchorStyle {
        colour: [0xff; 4],
        hover: [0xff; 4],
        id: Some(1),
        effects: ANCHOR_EFFECTS,
    }];
    for _ in 0..2 {
        t.frame(&mut res);
        for h in 0..80 {
            let epoch = res.strings().epoch();
            res.strings().land(Landed {
                key: StringKey::Wire(WireHandle(h)),
                epoch,
                result: Ok(Arc::new(UiText::from_rich(rich.clone()))),
            });
        }
    }
    t.frame(&mut res);
    let r = t.abs_rect(w.log).unwrap();
    let tap = |t: &mut Tree, at| swipe(t, at, [0.0, 0.0]);
    // A place on the newest row's name.
    let at = (0..40_u8)
        .map(|dy| [r.x + 6.0, r.y + r.h - f32::from(dy) - 0.5])
        .find(|&at| !tap(&mut t, at).is_empty())
        .expect("a name under the finger");
    let log = t.control_mut::<ChatLogView>(w.log).unwrap();
    assert!(log.take_clicked_name().is_some() || log.take_target_name().is_some());
    assert_eq!(swipe(&mut t, at, [0.0, 60.0]), []);
    let log = t.control_mut::<ChatLogView>(w.log).unwrap();
    assert_eq!(log.scroll(), 54);
    assert!(log.take_clicked_name().is_none() && log.take_target_name().is_none());
}

/// Closed, a line still shown takes a click on its sender's name (as on a link:
/// both are anchors), under the hand cursor; beside the name the click is the world's, the wheel
/// everywhere, and all of it once the line has run out. Fails when the hidden
/// history takes no mouse.
#[test]
fn a_closed_chat_takes_a_click_on_an_anchor_alone() {
    use crate::game::cursor::{CursorKind, CursorTarget};
    use crate::game::test_support::click;
    use eden_client::ui_art::{ANCHOR_EFFECTS, AnchorStyle};
    let (mut t, mut res, mut w) = log_of(&["aaaaaaaa".to_owned()]);
    w.set_state(&mut t, ChatState::Closed);
    // The test face's letters are a pixel wide.
    let mut rich = RichText::from_text(&"a".repeat(40));
    let plain = rich.runs[0].clone();
    rich.runs[0].style.anchor = Some(0);
    rich.runs.push(plain);
    rich.anchors = vec![AnchorStyle {
        colour: [0xff; 4],
        hover: [0xff; 4],
        id: Some(1),
        effects: ANCHOR_EFFECTS,
    }];
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key: StringKey::Wire(WireHandle(0)),
        epoch,
        result: Ok(Arc::new(UiText::from_rich(rich))),
    });
    let mut at_time = |t: &mut Tree, now: u64| {
        t.control_mut::<ChatLogView>(w.log).unwrap().set_now(now);
        t.frame(&mut res);
        let r = t.scale().to_device(t.abs_rect(w.log).unwrap());
        let row = (0..200_u16).map(move |x| [r.x + f32::from(x) + 0.5, r.y + r.h - 4.5]);
        row.map(|at| {
            t.input(crate::game::GameInput::PointerMoved(at));
            let hand = CursorTarget::Client {
                own: Some(CursorKind::HAND),
            };
            let hit = t.wants_pointer(at);
            assert_eq!(t.cursor_target() == hand, hit, "the hand");
            (at, hit, t.wants_wheel(at))
        })
        .collect::<Vec<_>>()
    };
    let shown = at_time(&mut t, 10_000_000);
    assert!(shown.iter().all(|&(_, _, wheel)| !wheel), "the wheel");
    let name = shown.iter().filter(|&&(_, hit, _)| hit).count();
    assert!((30..60).contains(&name), "the name alone: {name}");
    let (on, off) = (shown[10].0, shown[name + 4].0);
    let mut clicked = |at| {
        let _ = click(&mut t, at);
        let log = t.control_mut::<ChatLogView>(w.log).unwrap();
        log.take_clicked_name().is_some()
    };
    assert!(!clicked(off), "beside it");
    assert!(clicked(on), "on it");
    let gone = at_time(&mut t, 1_000_000_000_000);
    assert!(gone.iter().all(|&(_, hit, _)| !hit), "run out");
}

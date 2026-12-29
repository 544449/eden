//! The Enemy Window's rows and the Bonds widget's cells.

use std::sync::Arc;

use super::*;
use crate::game::bonds::{BondIcon, BondsFrame, BondsGrid, BondsView};
use crate::game::toolbox::key::{DUPING, ENEMIES, OBSERVER_PLAYER, OBSERVER_TARGET, TARGET_INFO};
use crate::game::{ScaleInputs, UiScale, UiScaleLevel};

fn scale() -> UiScale {
    let heights = crate::game::test_support::stepped_heights();
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights,
        [1280, 800],
    )
}

fn tree() -> Tree {
    Tree::new(scale())
}

/// Every glyph 5 wide (advance 5, spacing 1), cell 12, every face.
fn res() -> Resources {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces_at(&mut res, scale().text_step(), 12);
    res
}

fn row(agent: u32) -> ListRow {
    ListRow {
        agent: Some(agent),
        selected: false,
        bar: Some((0.5, [156, 0, 0, 255])),
        health: None,
        text: vec![Piece::Plain("Lvl 20 ".to_owned())],
        colour: [0xff; 4],
        pips: 2,
        columns: [String::new(), "0:03".to_owned()],
    }
}

/// `DrawEnemies`: a press on a shown row selects its agent
/// (`ChangeTarget`); a row the window is too short for is not shown and
/// takes no press.
#[test]
fn a_row_press_selects_its_agent() {
    let mut t = tree();
    let mut w = ListWindow::open(&mut t, "Enemy Window", "QolEnemies", ENEMIES);
    w.set(&mut t, vec![row(5), row(6)]);
    let scale = *t.scale();
    let press = |t: &mut Tree, h: Unit| {
        let view = FrameView::new(w.list, Rect::new(0.0, 0.0, 300.0, h), &scale);
        t.control_mut::<ListFrame>(w.list)
            .and_then(|c| c.event(&view, FrameEvent::Press([10.0, ROW_H + 5.0])))
    };
    assert_eq!(
        press(&mut t, 3.0 * ROW_H),
        Some(Notify::SelectAgent { agent: 6 })
    );
    assert_eq!(
        press(&mut t, ROW_H + 10.0),
        None,
        "the second row does not fit"
    );
    w.set(&mut t, vec![row(7)]);
    assert_eq!(w.rows(&mut t)[0].agent, Some(7));
    w.close(&mut t);
}

/// The toolbox windows' settings reach the list windows and the Notepad: the
/// close box goes, the cog and the camera show. Fails for a window whose
/// chrome the settings cannot reach: it keeps its close box and gets no cog.
#[test]
fn the_shared_settings_reach_the_list_windows_and_the_notepad() {
    use crate::game::notepad::NotepadWindow;
    use crate::game::toolbox::{Shared, TitleTools, apply_shared, key::NOTEPAD};
    use eden_client::options::{PrefId, toolbox_window as f};
    let mut t = tree();
    let keys = [
        ENEMIES,
        DUPING,
        TARGET_INFO,
        OBSERVER_PLAYER,
        OBSERVER_TARGET,
    ];
    let mut windows: Vec<(WindowKey, FrameId)> = keys
        .map(|key| (key, ListWindow::open(&mut t, "List", "List", key).window))
        .to_vec();
    let notes = eden_client::qol::notepad::Notes::default();
    let notepad = NotepadWindow::open(&mut t, "Notepad", notes, 0);
    windows.push((NOTEPAD, notepad.window));
    let tools = TitleTools {
        cog: true,
        camera: true,
    };
    let shared = Shared {
        close: false,
        tools,
        ..Shared::DEFAULT
    };
    let prefs = |id| {
        let PrefId::ToolboxWindow(_, field) = id else {
            return 0;
        };
        u32::from(field == f::TITLEBAR || field == f::CLOSE)
    };
    let _ = apply_shared(&mut t, prefs, shared);
    let missed: Vec<WindowKey> = windows
        .into_iter()
        .filter(|&(_, id)| {
            let chrome = t.window_chrome(id).expect("a window");
            chrome.tools() != tools || chrome.style() & style::BUTTON_AREA != 0
        })
        .map(|(key, _)| key)
        .collect();
    assert_eq!(missed, []);
}

/// A press on a link row reports its index and selects nothing; another row
/// still selects. The button stands under the last row and reports its own
/// press; hidden, it takes no room. Catches a link press lost to the row's
/// agent, and the button over the rows.
#[test]
fn a_link_row_and_the_button_report_their_presses() {
    use eden_client::eden_text::EdenText;
    let mut t = tree();
    let mut w = ListWindow::open(&mut t, "Target Info", "QolTargetInfo", TARGET_INFO);
    w.add_button(
        &mut t,
        StringKey::Eden {
            text: EdenText::TargetInfoViewMore,
            num: None,
        },
    );
    w.set_links(&mut t, vec![1]);
    w.set(&mut t, vec![row(5), row(6)]);
    let click = |t: &mut Tree, id: FrameId, y: Unit| {
        let r = t.abs_rect(id).expect("laid out");
        let k = t.scale().px_per_unit;
        let mut out = Vec::new();
        for pressed in [true, false] {
            out.extend(t.input(crate::game::GameInput::PointerButton {
                pos: [(r.x + 20.0) * k, (r.y + y) * k],
                primary: true,
                pressed,
            }));
        }
        out
    };
    let first = click(&mut t, w.list, 5.0);
    assert!(
        first.contains(&Notify::SelectAgent { agent: 5 }),
        "{first:?}"
    );
    let link = click(&mut t, w.list, ROW_H + 5.0);
    assert_eq!(link.iter().find_map(|&n| w.link_clicked(n)), Some(1));
    assert!(
        !link.iter().any(|n| matches!(n, Notify::SelectAgent { .. })),
        "{link:?}"
    );
    let button = w.button.expect("added");
    assert!(!t.visible(button), "hidden first");
    w.show_button(&mut t, true);
    w.fit(&mut t);
    let (list, at) = (t.rect(w.list).unwrap(), t.rect(button).unwrap());
    assert!(at.y >= 2.0 * ROW_H && at.y >= list.bottom(), "{at:?}");
    let pressed = click(&mut t, button, 5.0);
    assert!(pressed.iter().any(|&n| w.button_pressed(n)), "{pressed:?}");
}

/// The rows' frame is the window's client rect at any size, so no row leaves
/// the window (once fitted; more rows than it holds scroll).
#[test]
fn the_rows_frame_stays_inside_the_window() {
    let mut t = tree();
    let w = ListWindow::open(&mut t, "Enemy Window", "QolEnemies", ENEMIES);
    let client = |t: &mut Tree| t.content_size(w.window);
    let list = |t: &Tree| t.rect(w.list).expect("the rows' frame");
    let [cw, ch] = client(&mut t);
    assert_eq!([list(&t).w, list(&t).h], [cw, ch]);
    t.set_rect(w.window, Rect::new(10.0, 10.0, MIN_SIZE[0], MIN_SIZE[1]));
    // The host fits it each frame (`set`); the rows'
    // frame follows the scrolling view.
    w.fit(&mut t);
    let [cw, ch] = client(&mut t);
    let r = list(&t);
    assert!(r.w <= cw && r.h <= ch, "{r:?} in {cw}x{ch}");
    assert_eq!(rows_fitting(ROW_H - 1.0, ROW_H), 0);
    assert_eq!(rows_fitting(2.0 * ROW_H + 1.0, ROW_H), 2);
}

/// GWToolbox's row clips its name: a text wider than its rect keeps the
/// longest leading run that fits; a text that fits stays whole.
#[test]
fn a_long_name_is_cut_to_its_row() {
    let mut res = res();
    let scale = scale();
    let measure = |res: &mut Resources, rich: &RichText, w: Unit| {
        let req = TextRequest {
            text: rich,
            rect: Rect::new(0.0, 0.0, w, ROW_H),
            style: text::DEFAULT_STYLE,
            extra_effects: effect::SHADOW,
            colour: None,
            flags: LayoutFlags(LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: FrameId(0),
            generation: 1,
        };
        let (fitted, _) = fit_text(res, &req, &scale, None);
        let shown = fitted.unwrap_or_else(|| rich.clone());
        let width = text::measure(
            res,
            &TextRequest {
                text: &shown,
                ..req
            },
            &scale,
        )[0];
        (shown, width)
    };
    let long = RichText::from_text("Lvl 20 Mursaat Elementalist - Meteor Shower");
    let (shown, width) = measure(&mut res, &long, 60.0);
    assert!(width <= 60.0, "{width}");
    assert!(shown != long, "cut");
    let short = RichText::from_text("Lvl 2");
    let (shown, _) = measure(&mut res, &short, 60.0);
    assert_eq!(shown, short, "fits whole");
}

/// A cut text keeps each run's colour, a slot's characters among them (an
/// item's name in its rarity colour). Catches a name that turns white in a
/// narrow window.
#[test]
fn a_cut_text_keeps_its_runs_colours() {
    let run = |content, colour| TextRun {
        content,
        style: RunStyle {
            colour,
            ..RunStyle::default()
        },
        break_before: Break::None,
        indent: 0,
        bullet: false,
    };
    let gold = Some([0xff, 0xd2, 0x4f, 0xff]);
    let rich = RichText {
        runs: vec![
            run(RunContent::Text("Weapon: ".chars().collect()), None),
            run(RunContent::Slot(0), gold),
            run(RunContent::Text(" (sent)".chars().collect()), None),
        ],
        anchors: Vec::new(),
    };
    let slots = [SlotValue::Authored("Cruel Sword")];
    let read = |keep| -> Vec<(String, Option<[u8; 4]>)> {
        let runs = cut(&rich, &slots, keep).runs;
        runs.iter()
            .map(|r| (run_chars(r, &[]).iter().collect(), r.style.colour))
            .collect()
    };
    let label = ("Weapon: ".to_owned(), None);
    assert_eq!(read(13), [label.clone(), ("Cruel".to_owned(), gold)]);
    assert_eq!(
        read(21),
        [
            label,
            ("Cruel Sword".to_owned(), gold),
            (" (".to_owned(), None)
        ]
    );
}

/// The expander row draws the client's sign, another cell when it is open,
/// and its press is a link's; the row without one draws none. Catches a sign on
/// the wrong row or one that never turns.
#[test]
#[allow(clippy::float_cmp, reason = "texture coordinates copied, not computed")]
fn an_expander_row_draws_the_clients_sign() {
    let mut t = tree();
    let mut res = res();
    res.insert_image(crate::game::UiImage {
        file_id: EXPAND_ART,
        width: 32,
        height: 32,
        rgba: Arc::from(vec![255_u8; 32 * 32 * 4]),
    });
    let mut w = ListWindow::open(&mut t, "Target Info", "QolTargetInfo", TARGET_INFO);
    // The sign's top left corner: its place down the window, its cell.
    let sign = |t: &mut Tree, res: &mut Resources| -> Option<(f32, [f32; 2])> {
        let (tex, _) = res.image(EXPAND_ART)?;
        let drawn = t.frame(res);
        let sign = drawn
            .draws
            .iter()
            .find(|d| d.mesh.texture_id == tex.texture_id())?;
        let v = sign.mesh.vertices.first()?;
        Some((v.pos.y, [v.uv.x, v.uv.y]))
    };
    w.set(&mut t, vec![row(5), row(6)]);
    assert_eq!(sign(&mut t, &mut res), None);
    w.set_expander(&mut t, Some((0, false)));
    let (first, _) = sign(&mut t, &mut res).expect("the first row's sign");
    w.set_expander(&mut t, Some((1, false)));
    let (second, closed) = sign(&mut t, &mut res).expect("the second row's sign");
    let pitch = ROW_H * t.scale().px_per_unit;
    assert!((second - first - pitch).abs() < 1.0, "{first} {second}");
    w.set_expander(&mut t, Some((1, true)));
    let (_, open) = sign(&mut t, &mut res).expect("the open sign");
    assert!(closed != open, "another cell: {closed:?}");
    w.close(&mut t);
}

/// `BondsWidget`: a press on a drawn bond or an empty cell of a drawn row
/// is kept once (the drop, or `click_to_cast`); a press off the rows or
/// past the columns is not.
#[test]
fn a_press_on_a_bond_cell_is_kept_once() {
    let mut t = tree();
    let grid = BondsGrid::open(&mut t);
    let view = BondsView {
        rect: Rect::new(100.0, 100.0, 40.0, 60.0),
        rows: vec![Some([0.0, 20.0]), None, Some([40.0, 20.0])],
        cell: 20.0,
        icons: vec![BondIcon {
            row: 2,
            column: 1,
            icon: None,
            border_cell: 0,
            overlay: None,
        }],
        background: None,
    };
    grid.set(&mut t, view, true);
    let scale = *t.scale();
    let fv = FrameView::new(grid.frame, Rect::new(100.0, 100.0, 40.0, 60.0), &scale);
    let press = |t: &mut Tree, at: [Unit; 2]| {
        if let Some(c) = t.control_mut::<BondsFrame>(grid.frame) {
            let _ = c.event(&fv, FrameEvent::Press(at));
        }
        grid.take_pressed(t)
    };
    assert_eq!(press(&mut t, [25.0, 45.0]), Some((2, 1)));
    assert_eq!(grid.take_pressed(&mut t), None, "taken once");
    assert_eq!(press(&mut t, [5.0, 45.0]), Some((2, 0)), "an empty cell");
    assert_eq!(press(&mut t, [25.0, 25.0]), None, "the undrawn ally row");
    assert_eq!(press(&mut t, [45.0, 5.0]), None, "past the columns");
    grid.close(&mut t);
}

/// **An enemy row with a status record draws the party bar's native fill and
/// frame**, the fill's head at the row's health fraction
/// (`party::bar::fill_quads` over the bar's client rect), the skin by the
/// status word (normal: skin 5's art; a degeneration hex: skin 1's). A row
/// without one keeps the plain bar. Fails on the solid GWToolbox bar, a fill at
/// the wrong fraction, or the skin ignored.
#[test]
#[allow(clippy::float_cmp, reason = "texture coordinates copied, not computed")]
fn an_enemy_row_draws_the_native_bar_at_its_health() {
    use crate::game::party::bar::{self, BarFill, status};
    let mut t = tree();
    let mut res = res();
    for art in [bar::FILL_ART[5], bar::FILL_ART[1], bar::FRAME_ART] {
        res.insert_image(crate::game::UiImage {
            file_id: art,
            width: 16,
            height: 16,
            rgba: Arc::from(vec![255_u8; 16 * 16 * 4]),
        });
    }
    let mut w = ListWindow::open(&mut t, "Enemy Window", "QolEnemies", ENEMIES);
    let enemy = |fraction, status| ListRow {
        bar: None,
        health: Some(BarFill::Stat {
            fraction,
            status,
            combo: 0,
        }),
        ..row(5)
    };
    // The x span of what art `file` drew, device units.
    let span = |t: &mut Tree, res: &mut Resources, file: u32| -> Option<[f32; 2]> {
        let (tex, _) = res.image(file)?;
        let drawn = t.frame(res);
        let xs: Vec<f32> = drawn
            .draws
            .iter()
            .filter(|d| d.mesh.texture_id == tex.texture_id())
            .flat_map(|d| d.mesh.vertices.iter().map(|v| v.pos.x))
            .collect();
        (!xs.is_empty()).then(|| {
            [
                xs.iter().copied().fold(f32::INFINITY, f32::min),
                xs.iter().copied().fold(f32::NEG_INFINITY, f32::max),
            ]
        })
    };
    w.set(&mut t, vec![enemy(0.4, 0)]);
    let frame = span(&mut t, &mut res, bar::FRAME_ART).expect("the native frame");
    let fill = span(&mut t, &mut res, bar::FILL_ART[5]).expect("skin 5's fill");
    // The fill's quads span the whole client (the empty part is the art's
    // last column); its head sits at the fraction.
    let client = Rect::new(
        frame[0] + bar::BAR_BORDER,
        0.0,
        frame[1] - frame[0] - 2.0 * bar::BAR_BORDER,
        10.0,
    );
    let quads = bar::fill_quads(client, 0.4);
    assert!(quads.len() >= 2, "a solid part and the head");
    assert!((fill[0] - client.x).abs() < 0.5 && (fill[1] - (client.x + client.w)).abs() < 0.5);
    let head = quads
        .iter()
        .find(|(_, u0, u1)| u0 != u1)
        .expect("the head")
        .0;
    let want = (client.w + 0.0) * 0.4 + client.x;
    assert!(
        head.x <= want && want <= head.x + head.w,
        "head {head:?} at {want}"
    );
    // A degeneration hex: skin 1's art.
    w.set(&mut t, vec![enemy(0.4, status::DEGEN_HEX)]);
    assert!(
        span(&mut t, &mut res, bar::FILL_ART[1]).is_some(),
        "the hex skin"
    );
    // No record: the plain bar, no native art.
    w.set(&mut t, vec![row(5)]);
    assert!(span(&mut t, &mut res, bar::FRAME_ART).is_none());
    w.close(&mut t);
}

/// Observer Player, Observer
/// Target, Target Info and Duping keep their size as the Enemy Window: a
/// name wider than its bar does not grow the window (it opens at the
/// default size, the name cut); a size the player gives one is kept for it
/// alone and it reopens at that size. Fails when `open` skips `toolbox::place`
/// (reopens at the default).
#[test]
fn every_list_window_keeps_its_size_and_reopens_at_the_players() {
    use crate::game::party::bar::BarFill;
    let mut t = tree();
    let mut res = res();
    let long = ListRow {
        text: vec![Piece::Plain(
            "Lvl 24 An Invented Very Long Enemy Name Here And More Of It".to_owned(),
        )],
        bar: None,
        health: Some(BarFill::Stat {
            fraction: 0.5,
            status: eden_client::target_bar::status::HEXED,
            combo: 0,
        }),
        ..row(5)
    };
    let keys = [
        ("QolObserverPlayer", OBSERVER_PLAYER),
        ("QolObserverTarget", OBSERVER_TARGET),
        ("QolTargetInfo", TARGET_INFO),
        ("QolDuping", DUPING),
    ];
    for (n, (name, key)) in (0_u8..).zip(keys) {
        let mut w = ListWindow::open(&mut t, name, name, key);
        for _ in 0..3 {
            w.set(&mut t, vec![long.clone(), row(6)]);
            let _ = t.frame(&mut res);
        }
        let r = t.rect(w.window).expect("the window");
        assert!(
            (r.w - DEFAULT_RECT.w).abs() < 0.5 && (r.h - DEFAULT_RECT.h).abs() < 0.5,
            "{name} kept the default size: {r:?}"
        );
        // The player's size, a different one per window.
        let sized = Rect {
            w: 320.0 + 10.0 * Unit::from(n),
            h: 260.0,
            ..r
        };
        t.set_window_rect(w.window, sized);
        w.set(&mut t, vec![long.clone()]);
        w.close(&mut t);
    }
    for (n, (name, key)) in (0_u8..).zip(keys) {
        let w = ListWindow::open(&mut t, name, name, key);
        let r = t.rect(w.window).expect("the window");
        let want = 320.0 + 10.0 * Unit::from(n);
        assert!(
            (r.w - want).abs() < 0.5 && (r.h - 260.0).abs() < 0.5,
            "{name} reopened at the player's: {r:?}"
        );
        w.close(&mut t);
    }
}

/// An enemy row is drawn as a
/// party member: rows at the party bar's pitch, the name inside the bar in
/// the party's colours (selected gold, dead grey), the status dots docked at
/// the bar's right (the party's dot frame), no row highlight. Fails when
/// `pitch` keeps GWToolbox's 23-unit rows.
#[test]
fn an_enemy_row_is_drawn_as_a_party_member() {
    use crate::game::party::bar::{self, BarFill, status};
    let enemy = |status, selected| ListRow {
        bar: None,
        selected,
        health: Some(BarFill::Stat {
            fraction: 0.5,
            status,
            combo: 0,
        }),
        ..row(5)
    };
    let rows = vec![enemy(0, true), enemy(status::DEAD, false)];
    assert_eq!(pitch(&rows), bar::BAR_HEIGHT);
    assert_eq!(pitch(&[row(1)]), ROW_H, "plain rows keep GWToolbox's");
    // The name band: after the party's label inset, before the dots.
    let r = Rect::new(0.0, 0.0, 200.0, bar::BAR_HEIGHT);
    let hexed = BarFill::Stat {
        fraction: 0.5,
        status: eden_client::target_bar::status::HEXED,
        combo: 0,
    };
    let band = party_band(r, hexed);
    let dots = bar::health_dots(hexed).expect("a dot");
    assert_eq!(band.x, bar::label_left(r));
    assert_eq!(band.right(), bar::dots_rect(r, &dots).1);
    // The party's name colours: selected gold, dead grey (dead first).
    assert_eq!(bar::name_colour(false, true), bar::LABEL_SELECTED);
    assert_eq!(bar::name_colour(true, true), bar::LABEL_DEAD);
    assert!(bar::is_dead(BarFill::Stat {
        fraction: 0.0,
        status: status::DEAD,
        combo: 0
    }));
    // Drawn at the party's pitch: two rows fit two bars, not GWToolbox's.
    let mut t = tree();
    let mut w = ListWindow::open(&mut t, "Enemy Window", "QolEnemies", ENEMIES);
    w.set(&mut t, rows);
    let list = t.rect(w.list).expect("the rows");
    assert_eq!(
        rows_fitting(list.h, bar::BAR_HEIGHT),
        rows_fitting(list.h, pitch(&w.rows(&mut t)))
    );
    w.close(&mut t);
}

/// The Enemy Window opens at
/// GWToolbox's centred place unless that covers the party window, then left
/// of it. A long name does not grow it
/// (it keeps the default width, the name cut to its bar); moved by the
/// player, it stays where they put it. Fails when `open_enemies` leaves `grows`
/// on (it grows).
#[test]
fn the_enemy_window_opens_clear_of_the_party_window_and_keeps_its_size() {
    let screen = [800.0, 500.0];
    let centred = first_rect(screen, None, None, &[]);
    assert_eq!((centred.x, centred.w), (250.0, DEFAULT_RECT.w));
    let party = Rect::new(500.0, 0.0, 300.0, 500.0);
    let clear = first_rect(screen, Some(party), None, &[]);
    assert!(clear.right() + PARTY_GAP <= party.x + 1e-3, "{clear:?}");
    let mut t = tree();
    let root = t.root();
    let p = t.add(
        root,
        FrameSpec::new(
            Rect::new(900.0, 0.0, 300.0, 700.0),
            Box::new(crate::game::widgets::panel::Panel::new(0, None)),
        ),
    );
    t.set_identity(p, None, Some("Party"));
    let mut res = res();
    let mut w = ListWindow::open_enemies(&mut t, "Enemy Window", "QolEnemies");
    let long = ListRow {
        text: vec![Piece::Plain(
            "Lvl 24 An Invented Very Long Enemy Name Here And More Of It".to_owned(),
        )],
        ..row(5)
    };
    for _ in 0..3 {
        w.set(&mut t, vec![long.clone()]);
        let _ = t.frame(&mut res);
    }
    let r = t.rect(w.window).expect("the window");
    assert!(
        (r.w - DEFAULT_RECT.w).abs() < 1e-3,
        "it kept its width: {r:?}"
    );
    assert!((r.h - DEFAULT_RECT.h).abs() < 1e-3, "and its height: {r:?}");
    assert!(r.right() + PARTY_GAP <= 900.0 + 1e-3, "{r:?}");
    let list = t.rect(w.list).expect("the rows");
    let view = t.rect(w.view).expect("the view");
    assert!(
        list.w <= view.w + 1e-3,
        "no sideways scroll: {list:?} {view:?}"
    );
    // Moved by the player (over the party window): kept there.
    t.set_window_rect(w.window, Rect { x: 700.0, ..r });
    let longer = ListRow {
        text: vec![Piece::Plain(format!(
            "{} Even Longer Still",
            "Lvl 24 An Invented Very Long Enemy Name Here And More Of It"
        ))],
        ..row(5)
    };
    for _ in 0..3 {
        w.set(&mut t, vec![longer.clone()]);
        let _ = t.frame(&mut res);
    }
    assert!((t.rect(w.window).expect("the window").x - 700.0).abs() < 1e-3);
    w.close(&mut t);
}

/// With the Bonds strip shown left of the party
/// window, the Enemy Window opens clear of both, and moves clear when the
/// strip shows after it opened. Fails when `party_rect` skips the strip, or
/// `fit` has no `shifted` re-place.
#[test]
fn the_enemy_window_opens_clear_of_the_bonds_strip() {
    let mut t = tree();
    let screen = t.scale().screen;
    let root = t.root();
    let party = Rect::new(screen[0] - 300.0, 0.0, 300.0, screen[1]);
    let p = t.add(
        root,
        FrameSpec::new(
            party,
            Box::new(crate::game::widgets::panel::Panel::new(0, None)),
        ),
    );
    t.set_identity(p, None, Some("Party"));
    let grid = BondsGrid::open(&mut t);
    // From the screen's middle to the party window: under the centred place.
    let strip = Rect::new(screen[0] * 0.5, 40.0, party.x - screen[0] * 0.5, 200.0);
    grid.set(
        &mut t,
        BondsView {
            rect: strip,
            ..BondsView::default()
        },
        false,
    );
    let w = ListWindow::open_enemies(&mut t, "Enemy Window", "QolEnemies");
    let r = t.rect(w.window).expect("the window");
    assert!(
        r.right() + PARTY_GAP <= strip.x + 1e-3,
        "{r:?} vs {strip:?}"
    );
    w.close(&mut t);
    // The strip shown after the window opened: the window moves clear.
    grid.set(&mut t, BondsView::default(), false);
    let w = ListWindow::open_enemies(&mut t, "Enemy Window", "QolEnemies");
    w.fit(&mut t);
    let before = t.rect(w.window).expect("the window");
    assert!(
        before.right() > strip.x,
        "over the strip's place: {before:?}"
    );
    grid.set(
        &mut t,
        BondsView {
            rect: strip,
            ..BondsView::default()
        },
        false,
    );
    w.fit(&mut t);
    let r = t.rect(w.window).expect("the window");
    assert!(
        r.right() + PARTY_GAP <= strip.x + 1e-3,
        "later: {r:?} vs {strip:?}"
    );
    w.close(&mut t);
    grid.close(&mut t);
}

/// No room left of the Bonds strip (a wide window on a
/// narrow screen): the window goes under the strip, clear of the party
/// window. Fails without the `below` step in `clear_of`.
#[test]
fn with_no_room_left_of_the_strip_the_enemy_window_goes_under_it() {
    let screen = [480.0, 300.0];
    let party = Rect::new(330.0, 0.0, 150.0, 300.0);
    let bonds = Rect::new(270.0, 20.0, 60.0, 60.0);
    let r = clear_of(
        Rect::new(100.0, 40.0, 310.0, 150.0),
        party,
        Some(bonds),
        &[],
        screen,
    );
    assert!(r.y >= bonds.bottom() + PARTY_GAP - 1e-3, "{r:?}");
    assert!(r.right() + PARTY_GAP <= party.x + 1e-3, "{r:?}");
}

/// Moved left to clear the party window, the
/// Enemy Window would land on the Exploitable Corpses widget in the left
/// column; it takes the nearest place clear of the widget and the party
/// window on the screen instead. Fails without the widget step in `clear_of`.
#[test]
fn the_enemy_window_clears_the_qol_widgets() {
    let screen = [640.0, 400.0];
    let party = Rect::new(500.0, 0.0, 140.0, 400.0);
    let corpses = Rect::new(16.0, 270.0, 250.0, 18.0);
    let r = clear_of(
        Rect::new(100.0, 150.0, 410.0, 200.0),
        party,
        None,
        &[corpses],
        screen,
    );
    let hits = |a: Rect, b: Rect| {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    };
    assert!(!hits(r, corpses), "{r:?} over the widget");
    assert!(
        r.right() + PARTY_GAP <= party.x + 1e-3,
        "{r:?} over the party window"
    );
    assert!(
        r.x >= 0.0 && r.y >= 0.0 && r.bottom() <= screen[1] + 1e-3,
        "{r:?} on screen"
    );
}

/// With no room beside the party window (the
/// window wider than the room left of it), the Enemy Window still clears
/// the widgets. Fails without the second pass in `clear_of`.
#[test]
fn with_no_room_by_the_party_window_the_widgets_still_clear() {
    let screen = [480.0, 300.0];
    let party = Rect::new(300.0, 0.0, 180.0, 300.0);
    let corpses = Rect::new(16.0, 260.0, 150.0, 18.0);
    let r = clear_of(
        Rect::new(0.0, 200.0, 400.0, 90.0),
        party,
        None,
        &[corpses],
        screen,
    );
    let hits = |a: Rect, b: Rect| {
        a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    };
    assert!(!hits(r, corpses), "{r:?}");
    assert!(r.y >= 0.0 && r.bottom() <= screen[1] + 1e-3, "{r:?}");
}

/// The Enemy Window keeps the size it
/// opened at (the default, or the player's saved one) whatever its rows: more
/// rows than it holds scroll, fewer leave it as tall; a size the player gives
/// it stays, and it reopens at that size. Fails when the height follows the
/// rows.
#[test]
fn the_enemy_window_keeps_its_size_and_reopens_at_the_players() {
    let mut t = tree();
    let mut w = ListWindow::open_enemies(&mut t, "Enemy Window", "QolEnemies");
    let first = t.rect(w.window).expect("window");
    assert!((first.w - DEFAULT_RECT.w).abs() < 0.5 && (first.h - DEFAULT_RECT.h).abs() < 0.5);
    for n in [1, 3, 30] {
        w.set(&mut t, (0..n).map(row).collect());
        let r = t.rect(w.window).expect("window");
        assert!(
            (r.h - first.h).abs() < 0.5 && (r.w - first.w).abs() < 0.5,
            "{n} rows: {r:?}"
        );
    }
    // The player sizes it: kept, and the next open is at that size.
    let sized = Rect {
        w: 360.0,
        h: 300.0,
        ..first
    };
    t.set_window_rect(w.window, sized);
    w.set(&mut t, (0..2).map(row).collect());
    let r = t.rect(w.window).expect("window");
    assert!(
        (r.w - 360.0).abs() < 0.5 && (r.h - 300.0).abs() < 0.5,
        "the player's: {r:?}"
    );
    w.close(&mut t);
    let w = ListWindow::open_enemies(&mut t, "Enemy Window", "QolEnemies");
    let r = t.rect(w.window).expect("window");
    assert!(
        (r.w - 360.0).abs() < 0.5 && (r.h - 300.0).abs() < 0.5,
        "reopened: {r:?}"
    );
    w.close(&mut t);
}

///More rows than the window
/// holds make the rows' frame every row tall inside a scrolling view (none
/// is cut), and a window taller than the screen is cut to the screen's
/// height. Fails without `sync_view` in `fit`.
#[test]
fn rows_past_the_bottom_scroll_and_the_window_fits_the_screen() {
    let mut t = tree();
    let mut w = ListWindow::open(
        &mut t,
        "Observer Player",
        "QolObserverPlayer",
        OBSERVER_PLAYER,
    );
    let screen = t.scale().screen;
    let r = t.rect(w.window).expect("the window");
    t.set_rect(
        w.window,
        Rect {
            h: screen[1] + 200.0,
            ..r
        },
    );
    let rows: Vec<ListRow> = (0..60).map(row).collect();
    w.set(&mut t, rows);
    let win = t.rect(w.window).expect("the window");
    assert!(win.h <= screen[1] + 1e-3, "{win:?} on {screen:?}");
    w.fit(&mut t);
    let list = t.rect(w.list).expect("the rows");
    assert!((list.h - 60.0 * ROW_H).abs() < 1e-3, "every row: {list:?}");
    w.close(&mut t);
}

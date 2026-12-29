use super::*;
use crate::game::UiGlyph;
use crate::game::scale::{ScaleInputs, UiScaleLevel};
use crate::game::test_support::announce_skip;
use crate::game::test_support::unit_scale as scale;
use std::collections::BTreeMap;

/// The whole 1280 × 800 screen.
const SCREEN: DeviceRect = DeviceRect {
    x: 0.0,
    y: 0.0,
    w: 1280.0,
    h: 800.0,
};

/// Both no-break tables are strictly ascending (the test binary-searches
/// them), and no line starts with the ideographic full stop.
#[test]
fn the_no_break_tables_ascend_and_a_full_stop_never_starts_a_line() {
    for table in [&NO_BREAK_BEFORE[..], &NO_BREAK_AFTER[..]] {
        assert!(table.windows(2).all(|w| w[0] < w[1]));
    }
    assert!(!can_break_before('\u{3002}', '\u{3042}'));
    assert!(can_break_before('\u{3042}', '\u{3002}'));
}

/// The wrap limit rounds the frame-unit width to pixels: a width measured as `n
/// · fpx` gives back `n` even where `n · fpx / fpx` lands an ulp under `n` (the
/// loading screen's address, `Small`); half a pixel and more rounds up; NaN and
/// anything past `u32` is no limit.
#[test]
fn the_wrap_limit_rounds_to_the_nearest_pixel() {
    /// A cell and a scale that do not divide evenly (`Small`'s 0.9).
    const CELL: u16 = 12;
    const FPX: f32 = 0.9;
    eden_client::text_styles::use_test_text_styles();
    let h = f32::from(CELL) * FPX;
    for n in 1..=400_u16 {
        let width = f32::from(n) * FPX;
        assert_eq!(wrap_limit(width, CELL, h), u32::from(n), "{n}");
    }
    assert_eq!(wrap_limit(54.4 * FPX, CELL, h), 54);
    assert_eq!(wrap_limit(54.6 * FPX, CELL, h), 55);
    assert_eq!(wrap_limit(f32::NAN, CELL, h), u32::MAX);
    assert_eq!(wrap_limit(f32::INFINITY, CELL, h), u32::MAX);
    assert_eq!(wrap_limit(-3.0, CELL, h), 0);
}

fn glyph(x: u16, w: u16, left: [u32; 4], width: [u32; 4], kerned: bool) -> UiGlyph {
    UiGlyph {
        atlas: [x, 0, w, 2],
        bearing_y: 3,
        advance: w,
        kern_left: left,
        kern_width: width,
        kerned,
    }
}

/// A 12-row face: spacing 1, space gap 3. `a`/`b` are 5-wide kerned
/// blocks, `1` a 4-wide non-letter, `A`/`V` triangles, `h` one half-lit
/// pixel. Every other printable ASCII character is a 1-wide block.
fn face() -> Arc<UiGlyphFace> {
    let (aw, ah) = (32u32, 2u32);
    let mut coverage = vec![0u8; (aw * ah) as usize];
    for y in 0..2 {
        for x in 0..16 {
            coverage[y * 32 + x] = 255;
        }
    }
    coverage[20] = 128;
    let mut glyphs = BTreeMap::new();
    for ch in '!'..='~' {
        glyphs.insert(ch, glyph(0, 1, [0; 4], [1; 4], false));
    }
    glyphs.insert('a', glyph(0, 5, [0; 4], [5; 4], true));
    glyphs.insert('b', glyph(11, 5, [0; 4], [5; 4], true));
    glyphs.insert('1', glyph(6, 4, [0; 4], [4; 4], false));
    glyphs.insert('A', glyph(0, 5, [2, 1, 1, 0], [1, 3, 3, 5], true));
    glyphs.insert('V', glyph(0, 5, [0, 0, 1, 2], [5, 5, 3, 1], true));
    let mut h = glyph(20, 1, [0; 4], [1; 4], true);
    h.atlas[3] = 1;
    glyphs.insert('h', h);
    Arc::new(UiGlyphFace {
        language: 0,
        size_step: 0,
        face: 0,
        extra_scale: 1.0,
        cell_height: 12,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [aw, ah],
        coverage: coverage.into(),
        glyphs,
    })
}

fn plain_run() -> ResolvedRun {
    resolve_run(0, 0, None, &RunStyle::default(), None, false)
}

fn infos(n: usize) -> Vec<RunInfo> {
    (0..n)
        .map(|_| RunInfo {
            resolved: plain_run(),
            face: Some(face()),
        })
        .collect()
}

fn items(s: &str) -> Vec<Item> {
    s.chars()
        .enumerate()
        .map(|(at, ch)| Item {
            run: 0,
            at,
            ch,
            underline: false,
        })
        .collect()
}

fn line_text(line: &[Item]) -> String {
    line.iter().map(|i| i.ch).collect()
}

fn xs(s: &str) -> (Vec<Option<u32>>, u32) {
    let (p, end) = place(&items(s), &infos(1));
    (p.iter().map(|p| p.x).collect(), end)
}

#[test]
fn a_space_advances_its_gap_from_the_rightmost_ink() {
    eden_client::text_styles::use_test_text_styles();
    // a@0 stops at 6 (1 spacing + 5 ink); the space gap starts at 6 and
    // b draws at 9, ending at 9 + 1 + 5.
    assert_eq!(xs("a b"), (vec![Some(0), None, Some(9)], 15));
}

#[test]
fn a_letter_after_a_non_letter_takes_letter_spacing() {
    eden_client::text_styles::use_test_text_styles();
    assert_eq!(xs("1a"), (vec![Some(0), Some(5)], 11));
}

#[test]
fn kerned_pairs_tuck_under_their_neighbour() {
    eden_client::text_styles::use_test_text_styles();
    // V's top bands clear A's peak: V draws at 5, not at A's right edge 6.
    assert_eq!(xs("AV"), (vec![Some(0), Some(5)], 11));
}

#[test]
fn bold_adds_one_to_letter_spacing() {
    eden_client::text_styles::use_test_text_styles();
    let mut runs = infos(1);
    runs[0].resolved.effects = effect::BOLD;
    let (p, end) = place(&items("ab"), &runs);
    assert_eq!(p[1].x, Some(7));
    assert_eq!(end, 14);
}

#[test]
fn wrap_breaks_at_spaces_and_drops_the_trailing_one() {
    eden_client::text_styles::use_test_text_styles();
    let mut split = false;
    let lines = wrap(&items("a b a"), &infos(1), Some(16), &mut split);
    let text: Vec<String> = lines.iter().map(|l| line_text(l)).collect();
    assert_eq!(text, vec!["a b", "a"]);
    assert!(!split, "a break at a space cuts no word");
    assert_eq!(wrap(&items("a b a"), &infos(1), None, &mut split).len(), 1);
}

#[test]
fn wrap_splits_a_word_wider_than_the_line() {
    eden_client::text_styles::use_test_text_styles();
    let mut split = false;
    let lines = wrap(&items("aaaa"), &infos(1), Some(13), &mut split);
    let text: Vec<String> = lines.iter().map(|l| line_text(l)).collect();
    assert_eq!(text, vec!["aa", "aa"]);
    assert!(split, "the word was cut");
}

fn request<'a>(
    text: &'a RichText,
    rect: Rect,
    flags: u32,
    slots: &'a [SlotValue<'a>],
) -> TextRequest<'a> {
    TextRequest {
        text,
        rect,
        style: 0,
        extra_effects: 0,
        colour: None,
        flags: LayoutFlags(flags),
        hovered_anchor: None,
        slots,
        frame: FrameId(7),
        generation: 0,
    }
}

fn laid_with(text: &RichText, rect: Rect, flags: u32, slots: &[SlotValue<'_>]) -> Laid {
    let req = request(text, rect, flags, slots);
    let f = face();
    lay_out_with(&mut |_, _| Some(Arc::clone(&f)), &text.runs, &req, &scale()).unwrap()
}

fn laid(text: &RichText, rect: Rect, flags: u32) -> Laid {
    laid_with(text, rect, flags, &[])
}

const RECT: Rect = Rect {
    x: 10.0,
    y: 20.0,
    w: 100.0,
    h: 40.0,
};

#[test]
fn layout_flags_place_the_line() {
    eden_client::text_styles::use_test_text_styles();
    let t = RichText::plain("a");
    let at = |flags| {
        let l = laid(&t, RECT, flags);
        let req = request(&t, RECT, flags, &[]);
        line_start(&l, &l.lines[0], &req, LinePlacement::LineBox)
    };
    assert_eq!(at(0), [10.0, 20.0]);
    assert_eq!(at(LayoutFlags::H_CENTRE), [10.0 + 47.0, 20.0]);
    assert_eq!(at(LayoutFlags::RIGHT), [10.0 + 94.0, 20.0]);
    assert_eq!(at(LayoutFlags::V_CENTRE), [10.0, 20.0 + 14.0]);
    assert_eq!(at(LayoutFlags::BOTTOM), [10.0, 20.0 + 28.0]);
    assert_eq!(laid(&t, RECT, 0).size, [6.0, 12.0]);
}

#[test]
fn line_pitch_is_cell_height_plus_two_and_break_tags_scale_the_cell() {
    eden_client::text_styles::use_test_text_styles();
    let tops = |text: &RichText| -> Vec<f32> {
        laid(text, RECT, 0)
            .lines
            .iter()
            .map(|l| l.origin[1])
            .collect()
    };
    // A newline steps the pitch, cell 12 + 2.
    assert_eq!(tops(&RichText::plain("a\na")), vec![0.0, 14.0]);
    // A break tag steps the cell alone: the client's quest reward lines.
    let mut t = RichText::plain("a");
    let mut second = t.runs[0].clone();
    for (brk, want) in [
        (Break::Line, 12.0),
        (Break::LineAndHalf, 18.0),
        (Break::Paragraph, 24.0),
    ] {
        second.break_before = brk;
        t.runs.truncate(1);
        t.runs.push(second.clone());
        assert_eq!(tops(&t), vec![0.0, want], "{brk:?}");
    }
}

/// Break tags with nothing after them add no height (a quest offer's body
/// with its answers stripped: the client's gap before the answers is one
/// blank line). Fails when the block reaches the trailing break.
#[test]
fn trailing_break_tags_add_no_height() {
    eden_client::text_styles::use_test_text_styles();
    let mut t = RichText::plain("a");
    let mut tail = t.runs[0].clone();
    tail.break_before = Break::Paragraph;
    tail.content = RunContent::Text(Vec::new());
    t.runs.push(tail);
    assert_eq!(
        laid(&t, RECT, 0).size,
        laid(&RichText::plain("a"), RECT, 0).size
    );
}

#[test]
fn a_tight_wrap_label_steps_by_the_cell_alone_and_one_line_is_unchanged() {
    eden_client::text_styles::use_test_text_styles();
    // "aa" fits, "aa aa" does not: two lines.
    let narrow = Rect {
        x: 0.0,
        y: 0.0,
        w: 20.0,
        h: 400.0,
    };
    let tops = |text: &'static str, flags: u32| -> Vec<f32> {
        laid(&RichText::plain(text), narrow, flags)
            .lines
            .iter()
            .map(|l| l.origin[1])
            .collect()
    };
    let cell = 12.0;
    // The client's pitch for wrapped body text: the cell plus 2 texels.
    assert_eq!(tops("aa aa", 0), vec![0.0, cell + LINE_GAP_TEXELS]);
    // A control label's: the cell plus Eden's tighter gap.
    let tight = tops("aa aa", LayoutFlags::TIGHT_WRAP);
    assert_eq!(tight, vec![0.0, cell + TIGHT_LINE_GAP_TEXELS]);
    const { assert!(TIGHT_LINE_GAP_TEXELS < LINE_GAP_TEXELS) };
    // One line: same place and size either way.
    let a = RichText::plain("a");
    let plain = laid(&a, RECT, LayoutFlags::V_CENTRE);
    let label = laid(&a, RECT, LayoutFlags::V_CENTRE | LayoutFlags::TIGHT_WRAP);
    assert_eq!(plain.lines[0].origin, label.lines[0].origin);
    assert_eq!(plain.size, label.size);
}

#[test]
fn wrapped_text_reflows_to_the_current_width() {
    eden_client::text_styles::use_test_text_styles();
    let t = RichText::plain("aa aa aa aa aa aa aa aa aa aa");
    let lines = |w: f32| {
        laid(
            &t,
            Rect {
                x: 0.0,
                y: 0.0,
                w,
                h: 400.0,
            },
            0,
        )
        .lines
        .len()
    };
    let (wide, mid, narrow) = (lines(400.0), lines(60.0), lines(30.0));
    assert_eq!(wide, 1);
    assert!(mid > wide && narrow > mid, "{wide} {mid} {narrow}");
    // With NO_WRAP it stays one line however narrow (and is clipped).
    let one = laid(
        &t,
        Rect {
            x: 0.0,
            y: 0.0,
            w: 30.0,
            h: 400.0,
        },
        LayoutFlags::NO_WRAP,
    );
    assert_eq!(one.lines.len(), 1);
}

/// An indented paragraph wraps at the rect's width less its indent
/// (`indent × 3 × line height`), and its lines start at the indent.
#[test]
fn an_indented_paragraph_wraps_at_the_width_less_its_indent() {
    /// The indent's width at one step: 3 × the face's 12-unit line.
    const INDENT: f32 = 36.0;
    const WIDTH: f32 = 60.0;
    eden_client::text_styles::use_test_text_styles();
    let rect = |w| Rect {
        x: 0.0,
        y: 0.0,
        w,
        h: 400.0,
    };
    let texts = |l: &Laid| -> Vec<String> {
        l.lines
            .iter()
            .map(|line| line.items.iter().map(|(i, _)| i.ch).collect())
            .collect()
    };
    let plain = RichText::plain("aa aa aa aa aa aa");
    let mut indented = plain.clone();
    indented.runs[0].indent = 1;
    let laid_indented = laid(&indented, rect(WIDTH), 0);
    let narrower = texts(&laid(&plain, rect(WIDTH - INDENT), 0));
    assert_eq!(texts(&laid_indented), narrower);
    assert_ne!(narrower, texts(&laid(&plain, rect(WIDTH), 0)), "it matters");
    assert!(laid_indented.lines.iter().all(|l| l.origin[0] == INDENT));
}

#[test]
fn a_slot_is_drawn_literally() {
    eden_client::text_styles::use_test_text_styles();
    let t = RichText {
        runs: vec![TextRun {
            content: RunContent::Slot(0),
            style: RunStyle::default(),
            break_before: Break::None,
            indent: 0,
            bullet: false,
        }],
        anchors: Vec::new(),
    };
    let slots = [SlotValue::Glyphs("<c=#ff0000>x")];
    let l = laid_with(&t, RECT, LayoutFlags::NO_WRAP, &slots);
    let drawn: String = l.lines[0].items.iter().map(|(i, _)| i.ch).collect();
    assert_eq!(drawn, "<c=#ff0000>x");
    assert_eq!(
        l.runs[0].resolved.colour,
        eden_client::text_styles::text_styles()[0].colour
    );
    // A missing slot draws nothing.
    let l = laid_with(&t, RECT, 0, &[]);
    assert_eq!(l.lines[0].items, []);
}

/// A window does not clip: a button's label draws under its client clip, which
/// for a button (which does not clip itself) is the PARENT's clip. An over-long
/// label runs past the button and stops at the dialog; a clipping frame stops
/// it at its own client rect.
#[test]
fn an_over_long_label_spills_to_the_parent_clip_unless_the_frame_clips() {
    use crate::game::widgets::button::{Button, ButtonSkin};
    use crate::game::{Control, TextSource};
    eden_client::text_styles::use_test_text_styles();
    let mut res = crate::game::test_support::resources();
    res.insert_face(0, 0, 0, face());
    let s = scale();
    let button = Rect::new(100.0, 100.0, 40.0, 24.0);
    let dialog = Rect::new(50.0, 50.0, 200.0, 100.0);
    let b = Button::new(
        RichText::plain("aaaaaaaaaaaa"),
        TextSource::None,
        ButtonSkin::of_style(0x44_0000),
    );
    let label = |view: &FrameView<'_>, res: &mut Resources| {
        let mut out = DrawList::new(SCREEN);
        b.draw(view, &mut out, res);
        // One band per wrapped line: the union of all of them.
        let clip = out.draws().last().expect("the label band").clip;
        let ys = out
            .draws()
            .iter()
            .flat_map(|d| d.mesh.vertices.iter().map(|v| v.pos.y));
        let (y0, y1) = ys.fold((f32::MAX, f32::MIN), |(a, z), y| (a.min(y), z.max(y)));
        (clip, [y0, y1])
    };
    let mut view = FrameView::new(FrameId(4), button, &s);
    view.clip = dialog;
    let (clip, [y0, y1]) = label(&view, &mut res);
    assert_eq!(clip, aligned_clip(dialog, &s), "the parent's clip");
    // Push-button labels wrap
    // (flags 5, no NO_WRAP), so the long word splits into lines that
    // spill above and below the button instead of left and right.
    assert!(y0 < button.y && y1 > button.y + button.h, "{y0}..{y1}");

    // A clipping frame: its client rect, the rect less its border.
    let client = Rect::new(110.0, 109.0, 20.0, 4.0);
    view.clips_self = true;
    view.own_clip = Some(client);
    let (clip, _) = label(&view, &mut res);
    assert_eq!(clip, aligned_clip(client, &s), "its own client rect");
}

/// The font lookup loads a range on a miss: each run
/// asks its face for its own characters, a slot's literal ones included,
/// so a Hangul name finds the Hangul range.
#[test]
fn each_run_asks_its_face_for_its_characters() {
    eden_client::text_styles::use_test_text_styles();
    let run = |content| TextRun {
        content,
        style: RunStyle::default(),
        break_before: Break::None,
        indent: 0,
        bullet: false,
    };
    let t = RichText {
        runs: vec![
            run(RunContent::Text("ab".chars().collect())),
            run(RunContent::Slot(0)),
        ],
        anchors: Vec::new(),
    };
    let slots = [SlotValue::Glyphs("\u{d55c}\u{ae00}")];
    let req = request(&t, RECT, LayoutFlags::NO_WRAP, &slots);
    let f = face();
    let mut asked: Vec<String> = Vec::new();
    lay_out_with(
        &mut |_, chars| {
            asked.push(chars.iter().collect());
            Some(Arc::clone(&f))
        },
        &t.runs,
        &req,
        &scale(),
    )
    .unwrap();
    // The base face first (metrics only), then one ask per run.
    assert_eq!(asked, ["", "ab", "\u{d55c}\u{ae00}"]);
}

fn laid_effects(text: &RichText, extra_effects: u32) -> Laid {
    let req = TextRequest {
        extra_effects,
        ..request(text, RECT, LayoutFlags::NO_WRAP, &[])
    };
    let f = face();
    lay_out_with(&mut |_, _| Some(Arc::clone(&f)), &text.runs, &req, &scale()).unwrap()
}

fn drawn(l: &Laid) -> String {
    l.lines[0].items.iter().map(|(i, _)| i.ch).collect()
}

#[test]
fn a_mnemonic_underscore_draws_nothing_and_escapes_itself() {
    eden_client::text_styles::use_test_text_styles();
    let t = RichText::plain("_ab a__b_");
    let l = laid_effects(&t, effect::MNEMONIC | effect::SOFT_SHADOW);
    // The first `_` is consumed, `__` is one `_`, a trailing `_` only arms.
    assert_eq!(drawn(&l), "ab a_b");
    // Only the glyph after a lone `_` is armed; `__`'s `_` is plain.
    let armed: Vec<bool> = l.lines[0].items.iter().map(|(i, _)| i.underline).collect();
    assert_eq!(armed, [true, false, false, false, false, false]);
    // The consumed `_` takes no advance: `a` still draws at 0.
    assert_eq!(l.lines[0].items[0].1.x, Some(0));
    // Without the flag every `_` is a glyph.
    assert_eq!(drawn(&laid_effects(&t, effect::SOFT_SHADOW)), "_ab a__b_");
}

/// A button label that is not client text (a build title, a name, an Eden
/// or GWToolbox text) draws its `_` as GWToolbox does: "`a_b`", no underline.
/// A client string keeps the mnemonic.
#[test]
fn a_non_client_label_draws_its_underscore() {
    use crate::game::widgets::button::label_effects;
    eden_client::text_styles::use_test_text_styles();
    let t = RichText::plain("a_b");
    let typed = LabelText::Authored(t.clone());
    let l = laid_effects(&t, label_effects(&typed));
    assert_eq!(drawn(&l), "a_b");
    assert!(l.lines[0].items.iter().all(|(i, _)| !i.underline));
    let eden = LabelText::Client(crate::game::strings::TextSlot::new(StringKey::Eden {
        text: eden_client::eden_text::EdenText::ToolboxCogTip,
        num: None,
    }));
    assert_eq!(label_effects(&eden), effect::SOFT_SHADOW);
    let client = LabelText::client(0x1c3);
    let l = laid_effects(&RichText::plain("_Play"), label_effects(&client));
    assert_eq!(drawn(&l), "Play");
    assert!(l.lines[0].items[0].0.underline);
}

#[test]
fn one_of_keeps_bold_then_outline_then_soft_then_shadow() {
    use effect::*;
    eden_client::text_styles::use_test_text_styles();
    let rows = UNDERLINE | STRIKE;
    assert_eq!(one_of(BOLD | SOFT_SHADOW | rows), BOLD | rows);
    assert_eq!(one_of(OUTLINE | SOFT_SHADOW | SHADOW), OUTLINE);
    assert_eq!(
        one_of(SOFT_SHADOW | SHADOW | INVERSE),
        SOFT_SHADOW | INVERSE
    );
    assert_eq!(one_of(SHADOW | OUTLINE | MNEMONIC), OUTLINE | MNEMONIC);
    // One of the four alone is left as it is.
    assert_eq!(one_of(SOFT_SHADOW | MNEMONIC), SOFT_SHADOW | MNEMONIC);
}

#[test]
fn resolve_run_colour_falls_back_to_the_style_last() {
    eden_client::text_styles::use_test_text_styles();
    let base = resolve_run(7, 0, None, &RunStyle::default(), None, false);
    let style = style_row(7);
    assert_eq!(
        base,
        ResolvedRun {
            face: style.face,
            effects: style.effects,
            colour: style.colour
        }
    );
    // <c=> beats the base colour; an alpha-less <c=0xRRGGBB> falls back to
    // the STYLE colour, not to the base colour.
    let run = |colour| RunStyle {
        colour,
        ..RunStyle::default()
    };
    let c = resolve_run(
        0,
        0,
        Some([9, 9, 9, 255]),
        &run(Some([1, 2, 3, 255])),
        None,
        false,
    );
    assert_eq!(c.colour, [1, 2, 3, 255]);
    let c = resolve_run(0, 0, Some([9, 9, 9, 255]), &run(None), None, false);
    assert_eq!(c.colour, [9, 9, 9, 255]);
    let c = resolve_run(
        0,
        0,
        Some([9, 9, 9, 255]),
        &run(Some([1, 2, 3, 0])),
        None,
        false,
    );
    assert_eq!(c.colour, eden_client::text_styles::text_styles()[0].colour);
    let c = resolve_run(0, 0, Some([9, 9, 9, 0]), &run(None), None, false);
    assert_eq!(c.colour, eden_client::text_styles::text_styles()[0].colour);
}

#[test]
fn resolve_run_font_slot_replaces_the_style_and_bold_wins() {
    eden_client::text_styles::use_test_text_styles();
    let run = RunStyle {
        font_slot: Some(8),
        flags: effect::BOLD | effect::UNDERLINE,
        ..RunStyle::default()
    };
    // A button label: base soft shadow; <b> keeps bold without its shadow.
    let r = resolve_run(0, effect::SOFT_SHADOW, None, &run, None, false);
    assert_eq!(r.face, style_row(8).face);
    assert_eq!(r.effects, effect::BOLD | effect::UNDERLINE);
    assert_eq!(r.colour, eden_client::text_styles::text_styles()[8].colour);
    // Clamped to the last row.
    let r = resolve_run(99, 0, None, &RunStyle::default(), None, false);
    assert_eq!(r.face, eden_client::text_styles::text_styles()[14].face);
}

#[test]
fn anchor_runs_take_their_own_colours() {
    eden_client::text_styles::use_test_text_styles();
    let a = AnchorStyle {
        colour: [0x64, 0xbe, 0xeb, 0xff],
        hover: [0x78, 0xd2, 0xff, 0xff],
        id: None,
        effects: crate::game::ui_art::ANCHOR_EFFECTS,
    };
    let run = RunStyle {
        colour: Some([1, 1, 1, 255]),
        anchor: Some(0),
        ..RunStyle::default()
    };
    assert_eq!(
        resolve_run(0, 0, None, &run, Some(&a), false).colour,
        a.colour
    );
    assert_eq!(
        resolve_run(0, 0, None, &run, Some(&a), true).colour,
        a.hover
    );
}

#[test]
fn style_ids_clamp_and_max_is_the_default() {
    eden_client::text_styles::use_test_text_styles();
    assert_eq!(style_row(99), eden_client::text_styles::text_styles()[14]);
    assert_eq!(
        style_row(u32::MAX),
        eden_client::text_styles::text_styles()[DEFAULT_STYLE as usize]
    );
}

fn texel(b: &Baked, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * b.size[0] + x) * 4) as usize;
    b.rgba[i..i + 4].try_into().unwrap()
}

fn look(effects: u32, colour: [u8; 4]) -> ResolvedRun {
    ResolvedRun {
        face: 0,
        effects,
        colour,
    }
}

#[test]
fn plain_band_is_the_ramp_quantised_to_4444() {
    eden_client::text_styles::use_test_text_styles();
    // 'h' is one 128-coverage pixel at row 3; 'a' a 5×2 solid block.
    let b = bake_band(
        &face(),
        &[('a', 0), ('h', 6)],
        &[],
        7,
        look(0, [200, 100, 50, 255]),
    );
    assert_eq!(b.size, [7, 12]);
    // Full coverage: C quantised: 200>>4=12 → 204, 100 → 6*17=102, 50 → 3*17=51.
    assert_eq!(texel(&b, 4, 4), [204, 102, 51, 255]);
    // 128 coverage: alpha 128 → 8*17 = 136.
    assert_eq!(texel(&b, 6, 3), [204, 102, 51, 136]);
    assert_eq!(texel(&b, 0, 0)[3], 0);
}

#[test]
fn hard_shadow_is_black_one_pixel_down_right_under_the_glyph() {
    eden_client::text_styles::use_test_text_styles();
    let b = bake_band(&face(), &[('a', 0)], &[], 6, look(effect::SHADOW, [255; 4]));
    // No padding: the band is the run's own width and line height.
    assert_eq!(b.size, [6, 12]);
    assert_eq!(texel(&b, 0, 3), [255; 4]);
    // Effect level 0xf0 → the client's 4-bit table:
    // (240 + 8) / 17 = 14 → 238.
    assert_eq!(texel(&b, 5, 5), [0, 0, 0, 238]);
    assert_eq!(texel(&b, 0, 5)[3], 0);
}

/// At twice the size the hard shadow sits two texels down and right, and
/// the band grows one texel right and down to hold it; at 1 it is
/// `bake_band`'s. Fails when the offset is left at 1.
#[test]
fn a_scaled_hard_shadow_moves_with_the_size() {
    eden_client::text_styles::use_test_text_styles();
    let run = look(effect::SHADOW, [255; 4]);
    let (one, pad) = bake_band_scaled(&face(), &[('a', 0)], &[], 6, run, 1);
    assert_eq!(pad, [0, 0]);
    assert_eq!(one.rgba, bake_band(&face(), &[('a', 0)], &[], 6, run).rgba);
    let (b, pad) = bake_band_scaled(&face(), &[('a', 0)], &[], 6, run, 2);
    assert_eq!((b.size, pad), ([7, 13], [0, 0]));
    assert_eq!(texel(&b, 0, 3), [255; 4]);
    assert_eq!(texel(&b, 6, 6), [0, 0, 0, 238], "two right, two down");
    assert_eq!(
        texel(&b, 1, 5)[3],
        0,
        "nothing one down-right of the left edge"
    );
}

/// The soft halo at twice the size reaches four texels, so the band gains
/// two each side and the glyph moves in by two (the draw undoes it).
#[test]
fn a_scaled_soft_halo_pads_the_band_on_every_side() {
    eden_client::text_styles::use_test_text_styles();
    let run = look(effect::SOFT_SHADOW, [255; 4]);
    let (b, pad) = bake_band_scaled(&face(), &[('a', 0)], &[], 8, run, 2);
    assert_eq!((b.size, pad), ([12, 16], [2, 2]));
    assert_eq!(texel(&b, 2, 5), [255; 4], "the glyph, two in");
    assert!(texel(&b, 0, 5)[3] > 0, "the halo reaches the new left edge");
}

#[test]
fn soft_shadow_is_a_centred_five_by_five_halo() {
    eden_client::text_styles::use_test_text_styles();
    let b = bake_band(
        &face(),
        &[('a', 0)],
        &[],
        8,
        look(effect::SOFT_SHADOW, [255; 4]),
    );
    // Two rows above the glyph: the 5×5 box meets 5 lit pixels → 1275/12 =
    // 106 → nibble 0x60 → alpha 96, black; 4444 makes it 6 × 17 = 102.
    assert_eq!(texel(&b, 2, 1), [0, 0, 0, 102]);
    // Three rows above: nothing in reach.
    assert_eq!(texel(&b, 2, 0)[3], 0);
    // The glyph itself stays the glyph colour.
    assert_eq!(texel(&b, 2, 3), [255; 4]);
}

#[test]
fn a_weak_soft_shadow_sum_is_dropped() {
    eden_client::text_styles::use_test_text_styles();
    // 'h' alone: box sum 128 → 10 → below 16, no nibble; and sums < 12 are 0.
    let b = bake_band(
        &face(),
        &[('h', 2)],
        &[],
        5,
        look(effect::SOFT_SHADOW, [255; 4]),
    );
    assert_eq!(texel(&b, 0, 1)[3], 0);
}

#[test]
fn outline_is_half_the_three_by_three_sum() {
    eden_client::text_styles::use_test_text_styles();
    let b = bake_band(
        &face(),
        &[('a', 1)],
        &[],
        7,
        look(effect::OUTLINE, [255; 4]),
    );
    // Corner (0, 2): one lit neighbour → 255/2 = 127 → 0x70 → alpha 112 →
    // 7 × 17 = 119 in 4444.
    assert_eq!(texel(&b, 0, 2), [0, 0, 0, 119]);
}

#[test]
fn bold_smears_right_and_widens_the_band() {
    eden_client::text_styles::use_test_text_styles();
    let b = bake_band(&face(), &[('1', 0)], &[], 4, look(effect::BOLD, [255; 4]));
    assert_eq!(b.size, [5, 12]);
    assert_eq!(texel(&b, 4, 3), [255; 4]);
}

#[test]
fn underline_and_strike_are_band_rows_that_take_the_effect() {
    eden_client::text_styles::use_test_text_styles();
    let b = bake_band(
        &face(),
        &[],
        &[],
        4,
        look(
            effect::UNDERLINE | effect::STRIKE | effect::SHADOW,
            [255; 4],
        ),
    );
    assert_eq!(texel(&b, 0, 11), [255; 4]);
    assert_eq!(texel(&b, 3, 6), [255; 4]);
    // The strike's shadow lands on row 7 (alpha 238: the 4-bit table).
    assert_eq!(texel(&b, 1, 7), [0, 0, 0, 238]);
    assert_eq!(texel(&b, 0, 7)[3], 0);
}

#[test]
fn a_mnemonic_underline_spans_its_glyph_on_the_underline_row() {
    eden_client::text_styles::use_test_text_styles();
    // `_a_b` under the flag: both armed, but a band underlines only its
    // first (`a` at 0, across its 5 columns), as the client does.
    let t = RichText::plain("_a_b");
    let l = laid_effects(&t, effect::MNEMONIC);
    let flags: Vec<bool> = l.lines[0].items.iter().map(|(i, _)| i.underline).collect();
    assert_eq!(flags, [true, true]);
    let b = bake_band(
        &face(),
        &[('a', 0), ('b', 6)],
        &[[0, 5]],
        11,
        look(0, [255; 4]),
    );
    assert_eq!(texel(&b, 0, 11), [255; 4]);
    assert_eq!(texel(&b, 4, 11), [255; 4]);
    assert_eq!(texel(&b, 5, 11)[3], 0);
    assert_eq!(texel(&b, 8, 11)[3], 0);
    // The same through `text`: one band, underline texels under `a` only.
    let mut res = crate::game::test_support::resources();
    res.insert_face(0, 0, 0, face());
    let req = TextRequest {
        extra_effects: effect::MNEMONIC,
        ..request(&t, RECT, LayoutFlags::NO_WRAP, &[])
    };
    let mut out = DrawList::new(DeviceRect::default());
    text(&mut out, &mut res, &req, &scale());
    let (uploads, _, _) = res.drain();
    let up = uploads.last().expect("one band");
    let b = Baked {
        size: up.size,
        rgba: up.rgba.to_vec(),
    };
    assert_eq!(b.size, [12, 12], "no column for the `_`");
    // Style 0's colour through the 4-bit table: `(v + 8) / 17 * 17`.
    let [r, g, bl, _] = style_row(0).colour;
    let quantised = |v: u8| u8::try_from((u16::from(v) + 8).div_euclid(17) * 17).unwrap();
    assert_eq!(
        texel(&b, 4, 11),
        [quantised(r), quantised(g), quantised(bl), 255]
    );
    assert_eq!(texel(&b, 7, 11)[3], 0);
}

#[test]
fn inverse_and_a_missing_converter_fall_back_as_the_client_does() {
    eden_client::text_styles::use_test_text_styles();
    let b = bake_band(
        &face(),
        &[('a', 0)],
        &[],
        5,
        look(effect::INVERSE, [255; 4]),
    );
    assert_eq!(texel(&b, 0, 3)[3], 0);
    assert_eq!(texel(&b, 0, 0)[3], 255);
    // Inverse + shadow has no converter: plain glyph.
    assert_eq!(
        Converter::of(effect::INVERSE | effect::SHADOW),
        Converter::Basic
    );
}

#[test]
fn anchor_rects_follow_their_run() {
    eden_client::text_styles::use_test_text_styles();
    let mut t = RichText::plain("a ");
    t.runs.push(TextRun {
        content: RunContent::Text(vec!['b']),
        style: RunStyle {
            anchor: Some(0),
            ..RunStyle::default()
        },
        break_before: Break::None,
        indent: 0,
        bullet: false,
    });
    let l = laid(&t, RECT, 0);
    let spans: Vec<(usize, [u32; 2])> = segments(&l.lines[0])
        .iter()
        .map(|s| (s.run, s.span))
        .collect();
    assert_eq!(spans, vec![(0, [0, 9]), (1, [9, 15])]);
    let req = request(&t, RECT, 0, &[]);
    let a = anchor_rects(&l, &t.runs, &req, LinePlacement::LineBox);
    assert_eq!(a.anchor_at([10.0 + 10.0, 25.0]), Some(0));
    assert_eq!(a.anchor_at([10.0 + 2.0, 25.0]), None);
}

/// A run's band starts at the pen where the run began, not at its first glyph's
/// ink, so the outline left of that glyph is kept. **Fails if** a band starts at the first
/// glyph's column again.
#[test]
fn a_runs_band_starts_where_its_pen_began() {
    eden_client::text_styles::use_test_text_styles();
    let item = |run, at, ch| Item {
        run,
        at,
        ch,
        underline: false,
    };
    let line = Line {
        items: vec![
            (
                item(0, 0, 'a'),
                Placed {
                    x: Some(1),
                    span: [1, 6],
                    end: 6,
                },
            ),
            (
                item(0, 1, ' '),
                Placed {
                    x: None,
                    span: [6, 12],
                    end: 12,
                },
            ),
            (
                item(1, 0, 'K'),
                Placed {
                    x: Some(13),
                    span: [13, 20],
                    end: 20,
                },
            ),
        ],
        origin: [0.0, 0.0],
    };
    let segs = segments(&line);
    let from: Vec<(usize, u32, [u32; 2])> =
        segs.iter().map(|s| (s.run, s.band_from, s.span)).collect();
    assert_eq!(from, vec![(0, 0, [1, 12]), (1, 12, [13, 20])]);
}

#[test]
fn two_requests_in_one_frame_at_two_places_are_two_bands() {
    eden_client::text_styles::use_test_text_styles();
    // A list's rows, an info block's lines: same frame, generation, length
    // and look, different text. Kept alike, the second drew the first.
    let mut res = crate::game::test_support::resources();
    res.insert_face(0, 0, 0, face());
    let (first, second) = (RichText::plain("ab"), RichText::plain("ba"));
    let row1 = request(&first, RECT, 0, &[]);
    let row2 = TextRequest {
        rect: Rect {
            y: RECT.y + 14.0,
            ..RECT
        },
        ..request(&second, RECT, 0, &[])
    };
    let mut out = DrawList::new(DeviceRect::default());
    text(&mut out, &mut res, &row1, &scale());
    text(&mut out, &mut res, &row2, &scale());
    assert_eq!(res.sheets().len(), 2);
    let texs: Vec<_> = out.draws().iter().map(|d| d.mesh.texture_id).collect();
    assert_eq!(texs.len(), 2);
    assert_ne!(texs[0], texs[1], "the second row draws its own band");
}

/// Moving text keeps its band: the bake does not read the screen place.
/// **Fails if** the band key holds the request's position again.
#[test]
fn same_text_at_another_place_reuses_its_band() {
    eden_client::text_styles::use_test_text_styles();
    let mut res = crate::game::test_support::resources();
    res.insert_face(0, 0, 0, face());
    let t = RichText::plain("ab");
    let moved = TextRequest {
        rect: Rect {
            x: RECT.x + 7.0,
            y: RECT.y + 14.0,
            ..RECT
        },
        ..request(&t, RECT, 0, &[])
    };
    let mut out = DrawList::new(DeviceRect::default());
    text(&mut out, &mut res, &request(&t, RECT, 0, &[]), &scale());
    text(&mut out, &mut res, &moved, &scale());
    assert_eq!(res.sheets().len(), 1, "a moved text is not baked again");
}

/// Equal texts share one band: drawn by another frame, under another
/// generation, and as two lines of one text. A band no frame drew is freed.
/// **Fails if** the key holds who draws a text, its counter or its line.
#[test]
fn equal_texts_share_a_band_and_an_undrawn_one_is_freed() {
    eden_client::text_styles::use_test_text_styles();
    let mut res = crate::game::test_support::resources();
    res.insert_face(0, 0, 0, face());
    let t = RichText::plain("aa");
    let req = request(&t, RECT, 0, &[]);
    let other = TextRequest {
        frame: FrameId(8),
        generation: 5,
        ..req
    };
    // Two characters wide: "aa" on each of its two lines.
    let twice = RichText::plain("aaaa");
    let narrow = Rect { w: 13.0, ..RECT };
    let lines = request(&twice, narrow, 0, &[]);
    let mut out = DrawList::new(DeviceRect::default());
    for (req, quads) in [(&req, 1), (&other, 2), (&lines, 4)] {
        text(&mut out, &mut res, req, &scale());
        let drawn: usize = out.draws().iter().map(|d| d.mesh.vertices.len()).sum();
        assert_eq!((res.sheets().len(), drawn), (1, 4 * quads));
    }
    assert_eq!(res.sheets().end_frame(), []);
    let new = RichText::plain("ab");
    text(&mut out, &mut res, &request(&new, RECT, 0, &[]), &scale());
    assert_eq!(res.sheets().end_frame().len(), 1, "the undrawn one goes");
    assert_eq!(res.sheets().len(), 1);
}

/// Each thing the bake reads beside the characters tells two bands apart:
/// the colour, an effect, the face's size, how far an effect reaches at one
/// face size (two interface sizes and a text adjust), and the face itself,
/// which may be replaced under its name. **Fails if** the key loses one.
#[test]
fn another_look_of_a_text_is_another_band() {
    eden_client::text_styles::use_test_text_styles();
    let mut res = crate::game::test_support::resources();
    res.insert_face(0, 0, 0, face());
    res.insert_face(0, 1, 0, face());
    let t = RichText::plain("ab");
    let req = request(&t, RECT, 0, &[]);
    let red = TextRequest {
        colour: Some([200, 1, 1, 255]),
        ..req
    };
    let shadow = TextRequest {
        extra_effects: effect::SHADOW,
        ..req
    };
    let mut stepped = scale();
    stepped.inputs.text_adjust = 1;
    let large = UiScale {
        chrome: 2.0,
        ..scale()
    };
    let looks = [
        ("the first", &req, scale()),
        ("a colour", &red, scale()),
        ("an effect", &shadow, scale()),
        ("a font size", &req, stepped),
        ("an effect's reach", &shadow, large),
    ];
    let mut out = DrawList::new(DeviceRect::default());
    for (bands, (what, req, scale)) in (1..).zip(&looks) {
        text(&mut out, &mut res, req, scale);
        assert_eq!(res.sheets().len(), bands, "{what}");
    }
    for (_, req, scale) in &looks {
        text(&mut out, &mut res, req, scale);
    }
    assert_eq!(res.sheets().len(), looks.len(), "each keeps its own");
    res.insert_face(0, 0, 0, face());
    text(&mut out, &mut res, &req, &scale());
    assert_eq!(res.sheets().len(), looks.len() + 1, "another face");
}

/// CJK characters render. With the retail archive (`EDEN_GAME_DAT`, the game
/// executable beside it or `EDEN_GAME_EXE`): the login screen's client strings in
/// Korean (1), Traditional Chinese (6), Simplified Chinese (7) and Japanese (8) come
/// back with code points past the western ranges, and laying them out at that language
/// finds a glyph for every one the language's face draws (the font lookup loads the
/// range on a miss). Counts only; no text is printed.
#[test]
fn retail_cjk_client_strings_find_their_glyphs() {
    use eden_client::ui_strings::{Language, StringService};
    eden_client::text_styles::use_test_text_styles();
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        announce_skip("EDEN_GAME_DAT unset");
        return;
    };
    let exe = std::env::var_os("EDEN_GAME_EXE").map_or_else(
        || dat.parent().expect("dat dir").join("Gw.exe"),
        std::path::PathBuf::from,
    );
    let art = match crate::game::ui_art::UiArt::open(&dat) {
        Ok(art) => art,
        Err(error) => {
            announce_skip(&format!("UiArt::open failed ({error})"));
            return;
        }
    };
    let mut res = Resources::new(art);
    // Login screen: "Log In", Create, Remember, Options.
    let ids = [0xad_u32, 0xae, 0xaf, 0x541];
    for language in [1_u8, 6, 7, 8] {
        let mut service = StringService::open(&dat, &exe, Language(language)).expect("strings");
        for &id in &ids {
            service.request(StringKey::Id(id));
        }
        let mut texts = Vec::new();
        let start = std::time::Instant::now();
        while texts.len() < ids.len() && start.elapsed().as_secs() < 30 {
            for landed in service.poll() {
                texts.push(landed.result.expect("string resolves"));
            }
            std::thread::yield_now();
        }
        assert_eq!(texts.len(), ids.len(), "language {language}");
        let mut s = scale();
        s.inputs.language = u32::from(language);
        let (mut wide, mut found, mut missing) = (0, 0, 0);
        for t in &texts {
            let rich = t.rich();
            let req = request(rich, RECT, LayoutFlags::NO_WRAP, &[]);
            let laid = lay_out(&mut res, &rich.runs, &req, &s).expect("base face");
            for (item, placed) in laid.lines.iter().flat_map(|l| &l.items) {
                if item.is_space() {
                    continue;
                }
                wide += usize::from(u32::from(item.ch) >= 0x1100);
                // Found AND inked: a blank 1x1 record would place too.
                let face = laid.runs[item.run].face.as_deref().expect("run face");
                let inked = face.glyphs.get(&item.ch).is_some_and(|g| {
                    let [x, y, w, h] = g.atlas.map(usize::from);
                    let aw = face.atlas_size[0] as usize;
                    (y..y + h).any(|r| {
                        face.coverage[r * aw + x..r * aw + x + w]
                            .iter()
                            .any(|&c| c > 0)
                    })
                });
                if placed.x.is_some() && inked {
                    found += 1;
                } else {
                    missing += 1;
                }
            }
        }
        println!("language {language}: {found} found, {missing} missing, {wide} past U+1100");
        assert!(
            wide > 0,
            "language {language}: no CJK code points came back"
        );
        assert_eq!(
            missing, 0,
            "language {language}: {missing} code points drew nothing"
        );
    }
}

/// The overflow census's text input: on a recording list, each drawn
/// string leaves its frame, its visible bounds (within the scissor) and
/// whether it wraps; on any other list, nothing. Fails without the record in
/// `text_runs`.
#[test]
fn a_drawn_string_records_its_visible_ink_on_a_recording_list() {
    eden_client::text_styles::use_test_text_styles();
    let mut res = crate::game::test_support::resources();
    res.insert_face(0, 0, 0, face());
    let t = RichText::plain("aaaaaaaaaa");
    let req = request(&t, RECT, LayoutFlags::NO_WRAP, &[]);
    let screen = SCREEN;
    let mut plain = DrawList::new(screen);
    text(&mut plain, &mut res, &req, &scale());
    assert_eq!(plain.take_text_inks(), Vec::new(), "not recording");
    let mut out = DrawList::recording(screen);
    // Ten 5-wide `a`s, spacing 1: 59 px from x 10; clipped at x 40.
    let clip = DeviceRect {
        x: 0.0,
        y: 0.0,
        w: 40.0,
        h: 800.0,
    };
    out.with_clip(clip, |l| {
        text(l, &mut res, &req, &scale());
    });
    let inks = out.take_text_inks();
    assert_eq!(inks.len(), 1, "{inks:?}");
    let ink = inks[0];
    assert_eq!((ink.frame, ink.wraps), (FrameId(7), false));
    assert!((ink.visible.x - 10.0).abs() < 0.01, "{:?}", ink.visible);
    assert!(
        (ink.visible.x + ink.visible.w - 40.0).abs() < 0.01,
        "the scissor: {:?}",
        ink.visible
    );
    let wrapping = request(&t, RECT, 0, &[]);
    text(&mut out, &mut res, &wrapping, &scale());
    assert!(out.take_text_inks()[0].wraps);
}

/// A one-line label's ink
/// shift: `a` lays out 6 wide (5 ink + the letter gap), so its ink sits half
/// a pixel right of the box's centre after the shift; the cap band (`H`:
/// rows 3..5 of a 12-row cell) moves down 2 to the cell's middle. Wrapped
/// text is not moved. Fails when the box's width is used for the ink's (dx 0).
#[test]
fn ink_centring_centres_the_glyphs_and_the_cap_band() {
    eden_client::text_styles::use_test_text_styles();
    let mut res = crate::game::test_support::resources();
    res.insert_face(0, 0, 0, face());
    let t = RichText::plain("a");
    let req = request(&t, RECT, LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE, &[]);
    assert_eq!(ink_centring(&mut res, &req, &scale()), [0.5, 2.0]);
    let long = RichText::plain("aaaa aaaa aaaa");
    let narrow = Rect { w: 12.0, ..RECT };
    let wrapped = request(&long, narrow, LayoutFlags::H_CENTRE, &[]);
    assert_eq!(ink_centring(&mut res, &wrapped, &scale()), [0.0, 0.0]);
}

/// A bar's readout ([`LayoutFlags::CAP_BAND`], the box one line high) centres
/// its cap band on the box: Larger (cell 26, `H` rows 2..17) and Large (22,
/// rows 1..13) move 3.5 texels, Normal (12, rows 1..10) 0.5; the cap band's
/// middle lands on the box's. The same text without the flag (a button's)
/// stays on its line box. Fails when the flag is ignored (the bar 0).
#[test]
fn a_bar_readout_centres_its_cap_band_on_the_bar() {
    eden_client::text_styles::use_test_text_styles();
    let shift = |cell: u16, top: u16, cap: u16, bar: bool| {
        let mut f = (*face()).clone();
        f.cell_height = cell;
        let mut g = glyph(0, 1, [0; 4], [1; 4], false);
        g.bearing_y = top;
        g.atlas[3] = cap;
        f.glyphs.insert(CAP_GLYPH, g);
        let f = Arc::new(f);
        let t = RichText::plain("192");
        let probe = request(&t, RECT, LayoutFlags::V_CENTRE, &[]);
        let fpx = lay_out_with(&mut |_, _| Some(Arc::clone(&f)), &t.runs, &probe, &scale())
            .unwrap()
            .fpx;
        let r = Rect {
            h: f32::from(cell) * fpx,
            ..RECT
        };
        let flags = LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP;
        let flags = if bar {
            flags | LayoutFlags::CAP_BAND
        } else {
            flags
        };
        let req = request(&t, r, flags, &[]);
        let l = lay_out_with(&mut |_, _| Some(Arc::clone(&f)), &t.runs, &req, &scale()).unwrap();
        let placement = LinePlacement::of(&l, &req, false);
        let [_, y] = line_start(&l, &l.lines[0], &req, placement);
        let dy = y - (r.y + l.lines[0].origin[1]);
        let mid = y + (f32::from(top) + f32::from(cap) * 0.5) * l.fpx;
        if bar {
            assert!((mid - (r.y + r.h * 0.5)).abs() < 1e-3, "cell {cell}: {mid}");
        }
        dy / l.fpx
    };
    assert_eq!(shift(26, 2, 15, true), 3.5, "a bar at Larger");
    assert_eq!(shift(26, 2, 15, false), 0.0, "a button at Larger");
    assert_eq!(shift(22, 1, 13, true), 3.5, "a bar at Large");
    assert_eq!(shift(12, 1, 9, true), 0.5, "a bar at Normal");
}

///Under the toolbox look a one-line
/// `V_CENTRE` text is drawn with its cap band (`H`: rows 3..5 of a 12-row
/// cell) on its box's middle, and the record carries the band; without the
/// look it keeps the line box (the band 2 px high) and records none.
/// Fails when the shift in `text_runs` is taken out.
#[test]
fn the_toolbox_look_centres_a_one_line_text_by_its_cap_band() {
    eden_client::text_styles::use_test_text_styles();
    let mut res = crate::game::test_support::resources();
    res.insert_face(0, 0, 0, face());
    let t = RichText::plain("aH");
    let r = Rect { h: 16.0, ..RECT };
    let req = request(&t, r, LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP, &[]);
    let screen = SCREEN;
    let mut out = DrawList::recording(screen);
    text(&mut out, &mut res, &req, &scale());
    let client = out.take_text_inks()[0].centring.expect("a one-liner");
    assert_eq!(
        client.placement,
        LinePlacement::LineBox,
        "the client's look"
    );
    out.set_toolbox_look(true);
    text(&mut out, &mut res, &req, &scale());
    let c = out.take_text_inks()[0]
        .centring
        .expect("a toolbox one-liner");
    let off = (c.cap.y + c.cap.h * 0.5) - (c.own.y + c.own.h * 0.5);
    assert!(off.abs() <= crate::game::overflow::OFF_CENTRE_PX, "{c:?}");
}

/// A line box one-liner at another interface size puts its cap middle where
/// Normal puts it, scaled, even when that size's face carries its cap
/// elsewhere in its cell: Normal's cap middle is 2 units above the box
/// middle, so at twice the size it is 4 px above (the size's own face
/// alone would put it 1 px above). Catches the anchor dropped from
/// `line_start`.
#[test]
fn a_line_box_one_liner_keeps_normals_cap_middle_at_every_size() {
    eden_client::text_styles::use_test_text_styles();
    let mut res = crate::game::test_support::resources();
    res.insert_face(0, 0, 0, face());
    let mut big = (*face()).clone();
    big.size_step = 4;
    big.cell_height = 24;
    if let Some(h) = big.glyphs.get_mut(&CAP_GLYPH) {
        h.bearing_y = 9;
        h.atlas[3] = 4;
    }
    res.insert_face(0, 4, 0, Arc::new(big));
    let t = RichText::plain("H");
    let r = Rect { h: 16.0, ..RECT };
    let req = request(&t, r, LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP, &[]);
    let screen = SCREEN;
    let s = UiScale {
        inputs: ScaleInputs::desktop(UiScaleLevel::Level4),
        chrome: 2.0,
        px_per_unit: 2.0,
        font_unit: 0.5,
        ..scale()
    };
    let mut out = DrawList::recording(screen);
    text(&mut out, &mut res, &req, &s);
    let c = out.take_text_inks()[0].centring.expect("a one-liner");
    assert_eq!(c.placement, LinePlacement::LineBox);
    assert!((c.ideal - c.anchor + 4.0).abs() < 1.0e-3, "{c:?}");
    let drawn = c.cap.y + c.cap.h * 0.5;
    assert!((drawn - c.ideal).abs() <= 0.5, "{c:?}");
}

/// Under the toolbox look a one-line `V_CENTRE`
/// text's links hit-test where they are drawn: [`anchors`] (the hit test a
/// control runs before drawing) gives the rects [`text_runs`] draws, cap
/// band shift included, at every level s-1..s4; and the shift is there (the
/// rect sits below the client look's). Catches a hit test that lays out without
/// the shift again.
#[test]
fn a_link_hits_where_it_is_drawn_at_every_scale() {
    eden_client::text_styles::use_test_text_styles();
    let mut res = crate::game::test_support::resources();
    for step in -2..=6 {
        res.insert_face(0, step, 0, face());
    }
    let mut t = RichText::plain("H ");
    t.runs.push(TextRun {
        content: RunContent::Text(vec!['a', 'b']),
        style: RunStyle {
            anchor: Some(0),
            ..RunStyle::default()
        },
        break_before: Break::None,
        indent: 0,
        bullet: false,
    });
    let r = Rect { h: 16.0, ..RECT };
    let req = request(&t, r, LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP, &[]);
    let screen = SCREEN;
    for level in [
        UiScaleLevel::Small,
        UiScaleLevel::Normal,
        UiScaleLevel::Large,
        UiScaleLevel::Larger,
        UiScaleLevel::Level3,
        UiScaleLevel::Level4,
    ] {
        let s = UiScale {
            inputs: ScaleInputs::desktop(level),
            ..scale()
        };
        let mut client = DrawList::new(screen);
        let plain = text(&mut client, &mut res, &req, &s);
        let mut out = DrawList::new(screen);
        out.set_toolbox_look(true);
        let drawn = text(&mut out, &mut res, &req, &s);
        assert_eq!(anchors(&out, &mut res, &req, &s), drawn, "{level:?}");
        assert_eq!(anchors(&client, &mut res, &req, &s), plain, "{level:?}");
        let y = |l: &TextLayout| l.anchors.first().map(|(_, r)| r.y);
        assert!(y(&drawn) > y(&plain), "{level:?}: the cap band shift");
    }
}

/// Without test styles the client's table stands: the frame default is
/// style 0, and an id past the last row reads the last.
#[test]
fn without_test_styles_the_clients_rows_stand() {
    let styles = eden_client::text_styles::text_styles();
    assert_eq!(style_row(u32::MAX), style_row(0));
    assert_eq!(Some(&style_row(0)), styles.first());
    assert_eq!(Some(&style_row(99)), styles.last());
    assert_ne!(style_row(0), eden_client::text_styles::FALLBACK_STYLE);
}

/// Resources holding the test face for every face index at `s`.
fn res_with_faces(s: &UiScale) -> Resources {
    let mut res = crate::game::test_support::resources();
    for f in 0..16 {
        res.insert_face(s.inputs.language, s.text_step(), f, face());
    }
    res
}

/// A layout's lines (items and origin bits), bullets and size, comparable.
type Shape = (
    Vec<(Vec<(Item, Placed)>, [u32; 2])>,
    Vec<[u32; 2]>,
    [u32; 2],
);

/// A layout's lines (items and origin bits), bullets and size, comparable.
fn shape(l: &Laid) -> Shape {
    let bits = |p: [f32; 2]| p.map(f32::to_bits);
    (
        l.lines
            .iter()
            .map(|line| (line.items.clone(), bits(line.origin)))
            .collect(),
        l.bullets.iter().copied().map(bits).collect(),
        bits(l.size),
    )
}

/// The layout cache: the same text at the same width laid out again is
/// taken from the cache, item for item and bit for bit as a fresh layout;
/// a new width, a new face or another text lays out again. **Fails if**
/// a cached layout differs from a fresh one or a changed key reuses one.
#[test]
fn a_cached_layout_equals_a_fresh_one_and_a_changed_key_lays_out_again() {
    eden_client::text_styles::use_test_text_styles();
    let s = scale();
    let mut res = res_with_faces(&s);
    let t = RichText::plain("aa aa aa aa aa aa aa aa aa aa");
    let rect = |w: f32| Rect::new(0.0, 0.0, w, 400.0);
    let at = |res: &mut Resources, w: f32| {
        let before = LAYOUTS.get();
        let l = lay_out(res, &t.runs, &request(&t, rect(w), 0, &[]), &s).unwrap();
        (shape(&l), LAYOUTS.get() - before)
    };
    let (fresh, ran) = at(&mut res, 60.0);
    assert_eq!(ran, 1);
    let (cached, ran) = at(&mut res, 60.0);
    assert_eq!((cached.clone(), ran), (fresh.clone(), 0), "from the cache");
    let direct = laid(&t, rect(60.0), 0);
    assert_eq!(cached, shape(&direct), "as a fresh layout");
    let (narrow, ran) = at(&mut res, 30.0);
    assert_eq!(ran, 1, "a new width");
    assert_ne!(narrow, fresh);
    res.insert_face(s.inputs.language, s.text_step(), 0, face());
    assert_eq!(at(&mut res, 60.0).1, 1, "a new face");
    let other = RichText::plain("aa aa aa aa aa aa aa aa aa ab");
    let before = LAYOUTS.get();
    let _ = lay_out(
        &mut res,
        &other.runs,
        &request(&other, rect(60.0), 0, &[]),
        &s,
    );
    assert_eq!(LAYOUTS.get() - before, 1, "another text");
}

/// A text drawn at a new place lays nothing out, and is the picture a
/// registry that never drew it elsewhere makes there (its lines, bullet and
/// link), at every interface size and in both looks. Its width and height
/// are taken as far less near side, another last bit at each place.
/// **Fails if** the place or that last bit is in the layout's key, or a
/// layout keeps the place it was first drawn at.
#[test]
fn a_moved_text_keeps_its_layout_and_is_the_text_drawn_there() {
    eden_client::text_styles::use_test_text_styles();
    let faces = || {
        let mut res = crate::game::test_support::resources();
        for step in -2..=6 {
            res.insert_face(0, step, 0, face());
        }
        res.insert_image(crate::game::ui_art::UiImage {
            file_id: LIST_IMAGE,
            width: 1,
            height: 1,
            rgba: vec![255; 4].into(),
        });
        res
    };
    let mut item = RichText::plain("aa H aa aa aa ");
    item.runs[0].bullet = true;
    item.runs[0].indent = 1;
    item.runs.push(TextRun {
        content: RunContent::Text(vec!['a', 'b']),
        style: RunStyle {
            anchor: Some(0),
            ..RunStyle::default()
        },
        break_before: Break::None,
        indent: 1,
        bullet: false,
    });
    let texts = [RichText::plain("aH"), item];
    let flags = [
        0,
        LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
        LayoutFlags::RIGHT | LayoutFlags::BOTTOM,
    ];
    let screen = DeviceRect {
        x: 0.0,
        y: 0.0,
        w: 1920.0,
        h: 1080.0,
    };
    let picture = |res: &mut Resources, t: &RichText, f: u32, s: &UiScale, at: [f32; 2], look| {
        let [x, y] = at;
        let rect = Rect::new(x, y, (x + 90.3) - x, (y + 30.7) - y);
        let mut out = DrawList::new(screen);
        out.set_toolbox_look(look);
        let links = text(&mut out, res, &request(t, rect, f, &[]), s);
        let places: Vec<[u32; 2]> = out
            .draws()
            .iter()
            .flat_map(|d| &d.mesh.vertices)
            .map(|v| [v.pos.x.to_bits(), v.pos.y.to_bits()])
            .collect();
        (places, links)
    };
    let mut k = 0.8_f32;
    for level in UiScaleLevel::ALL {
        let s = UiScale {
            inputs: ScaleInputs::desktop(level),
            chrome: k,
            px_per_unit: k,
            font_unit: 1.0 / k,
            ..scale()
        };
        k += 0.3;
        for (t, f) in texts.iter().flat_map(|t| flags.map(|f| (t, f))) {
            let mut res = faces();
            let first = picture(&mut res, t, f, &s, [3.0, 5.0], false);
            assert!(!first.0.is_empty(), "{level:?} {f:x}");
            let before = LAYOUTS.get();
            let places = [[3.0, 5.0], [3.7, 5.1], [411.3, 97.9], [700.1, 333.3]];
            let moved = places.map(|at| [false, true].map(|b| picture(&mut res, t, f, &s, at, b)));
            assert_eq!(LAYOUTS.get() - before, 0, "{level:?} {f:x}");
            assert_ne!(moved[3][0], first, "{level:?} {f:x}: it moved");
            let there =
                places.map(|at| [false, true].map(|b| picture(&mut faces(), t, f, &s, at, b)));
            assert_eq!(moved, there, "{level:?} {f:x}");
        }
    }
}

/// One text drawn in several looks in a frame is laid out once for each,
/// not again in every frame. **Fails if** two looks share a bucket of the
/// cache.
#[test]
fn a_text_in_two_looks_keeps_both_layouts() {
    eden_client::text_styles::use_test_text_styles();
    let s = scale();
    let mut res = res_with_faces(&s);
    let plain = RichText::plain("aa");
    let mut marked = plain.clone();
    marked.runs[0].style.colour = Some([9, 8, 7, 255]);
    let rect = Rect::new(0.0, 0.0, 100.0, 20.0);
    let of = |t| request(t, rect, 0, &[]);
    let looks = [
        of(&plain),
        TextRequest {
            colour: Some([1, 2, 3, 255]),
            ..of(&plain)
        },
        TextRequest {
            extra_effects: 1,
            ..of(&plain)
        },
        TextRequest {
            hovered_anchor: Some(0),
            ..of(&plain)
        },
        of(&marked),
    ];
    let before = LAYOUTS.get();
    for _ in 0..3 {
        for look in &looks {
            let _ = measure(&mut res, look, &s);
        }
        res.layouts.end_frame();
    }
    assert_eq!(LAYOUTS.get() - before, looks.len());
}

/// The cache holds at most [`LAYOUT_CACHE_CAP`] layouts, and a frame end
/// drops those the frame did not use. **Fails if** it grows past the cap
/// or keeps an unused layout.
#[test]
fn the_layout_cache_holds_its_cap_and_drops_unused_layouts() {
    eden_client::text_styles::use_test_text_styles();
    let s = scale();
    let mut res = res_with_faces(&s);
    let texts: Vec<RichText> = (0..=LAYOUT_CACHE_CAP)
        .map(|i| RichText::from_text(&i.to_string()))
        .collect();
    let rect = Rect::new(0.0, 0.0, 100.0, 20.0);
    for t in &texts {
        let _ = measure(&mut res, &request(t, rect, 0, &[]), &s);
    }
    assert_eq!(res.layouts.len(), LAYOUT_CACHE_CAP);
    res.layouts.end_frame();
    let kept = texts.first().unwrap();
    let _ = measure(&mut res, &request(kept, rect, 0, &[]), &s);
    res.layouts.end_frame();
    assert_eq!(res.layouts.len(), 1, "only the layout used in the frame");
}

/// Two texts of one window keep their distance while the window is dragged,
/// pixel by pixel: at Large (7/6) many of their places fall halfway between
/// two pixels, where the float noise of each chose its side.
///
/// Fails with the plain round in `snapped`.
#[test]
fn the_texts_of_a_dragged_window_move_together() {
    let heights = crate::game::test_support::heights();
    let scale = crate::game::UiScale::new(
        crate::game::ScaleInputs::desktop(crate::game::UiScaleLevel::Large),
        &heights,
        [1720, 1392],
    );
    let px = 1.0 / scale.px_per_unit;
    // The bar's name inset, and the name a tag of whole pixels and 6 on.
    for start in 0..24_u16 {
        let window = f32::from(start) * 0.5 + 3.0;
        let texts = [5.0, 5.0 + 41.0 * px + 6.0, 27.0, 27.0 + 38.0 * px + 6.0];
        let at = |step: u16| {
            let x = window + f32::from(step) * px;
            texts.map(|t| super::snapped([x + t, 0.0], &scale)[0])
        };
        let first = at(0);
        for step in 1..900 {
            let now = at(step);
            let moved = now.map(|x| x - first[0]);
            assert!(
                (0..4).all(|i| (now[i] - first[i] - f32::from(step)).abs() < 0.01),
                "from {window}, {step} px on: {moved:?}"
            );
        }
    }
}

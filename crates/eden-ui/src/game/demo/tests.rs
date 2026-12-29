use super::*;
use crate::game::scale::{ScaleInputs, UiScale, UiScaleLevel};
use crate::game::test_support::unit_tree as tree;

fn tree_at(level: UiScaleLevel) -> Tree {
    let heights = crate::game::test_support::stepped_heights();
    let inputs = ScaleInputs {
        level,
        text_adjust: 0,
        dpi_step: 0,
        language: 0,
    };
    Tree::new(UiScale::new(inputs, &heights, [1280, 800]))
}

fn inside(outer: Rect, r: Rect) -> bool {
    const E: f32 = 1e-3;
    r.x >= outer.x - E
        && r.y >= outer.y - E
        && r.x + r.w <= outer.x + outer.w + E
        && r.y + r.h <= outer.y + outer.h + E
}

fn overlap(a: Rect, b: Rect) -> bool {
    const E: f32 = 1e-3;
    a.x + E < b.x + b.w && b.x + E < a.x + a.w && a.y + E < b.y + b.h && b.y + E < a.y + a.h
}

#[test]
fn every_demo_frame_is_named_and_coded_in_creation_order() {
    let mut t = tree();
    let ids = build(&mut t);
    let root = t.root();
    assert_eq!(t.find_child_by_name(root, "GameUiDemo"), Some(ids.window));
    assert_eq!(
        t.find_child_by_name(root, "options"),
        Some(ids.options.window)
    );
    assert_eq!(
        t.find_child_by_name(root, "NpcDialog"),
        Some(ids.npc.window)
    );
    assert_eq!(t.child(ids.window, CHILD_CODE_BASE), Some(ids.tabs[0]));
    assert_eq!(
        t.find_child_by_name(ids.window, "Button1"),
        Some(ids.buttons[1])
    );
    assert_eq!(t.find_child_by_name(ids.window, "Tab3"), Some(ids.tabs[3]));
    let o = ids.options;
    assert_eq!(
        t.find_child_by_name(o.window, "Reflections"),
        Some(o.drops[0])
    );
    assert_eq!(t.find_child_by_name(o.window, "Gamma"), Some(o.slider));
    assert_eq!(t.find_child_by_name(o.window, "Ssao"), Some(o.checks[3]));
    assert_eq!(
        t.find_child_by_name(ids.npc.window, "Option2"),
        Some(ids.npc.options[2])
    );
    let gh = ids.guild_history;
    for w in [
        ids.window,
        o.window,
        ids.npc.window,
        ids.character,
        gh.window,
        gh.view,
        ids.name_entry.window,
    ] {
        let kids = t.children(w).to_vec();
        for (i, k) in kids.into_iter().enumerate() {
            assert!(t.name(k).is_some(), "{w:?} child {i} unnamed");
            let code = CHILD_CODE_BASE + u32::try_from(i).unwrap();
            assert_eq!(t.code(k), Some(code));
        }
    }
}

#[test]
fn the_character_window_hosts_the_paper_doll_viewport() {
    use crate::game::ViewportId;
    use crate::game::viewport::ViewportFrame;
    let mut t = tree_at(UiScaleLevel::Large);
    let ids = build(&mut t);
    let root = t.root();
    assert_eq!(t.find_child_by_name(root, "Character"), Some(ids.character));
    assert_eq!(t.find_child_by_name(ids.character, "Doll"), Some(ids.doll));
    let doll = *t
        .control_mut::<ViewportFrame>(ids.doll)
        .expect("a viewport");
    assert_eq!(doll, ViewportFrame::new(ViewportId(1), true));
    // It stretches with the window, down to the minimum and up.
    for size in [CHARACTER_MIN, [600.0, 700.0]] {
        let r = t.rect(ids.character).unwrap();
        t.set_rect(
            ids.character,
            Rect {
                w: size[0],
                h: size[1],
                ..r
            },
        );
        let (w, d) = (
            t.abs_rect(ids.character).unwrap(),
            t.abs_rect(ids.doll).unwrap(),
        );
        assert!(inside(w, d), "{size:?} {d:?} {w:?}");
        assert!(
            (w.w - d.w - 36.0).abs() < 1e-3 && (w.h - d.h - 38.0 - GRIP_CLEAR).abs() < 1e-3,
            "{d:?}"
        );
    }
}

#[test]
fn the_resize_check_box_drives_the_trees_resize_mode() {
    use crate::game::layout::ResizeMode;
    let mut t = tree();
    let ids = build(&mut t);
    let check = ids.options.resize_edges;
    let checked = |t: &mut Tree| t.control_mut::<CheckBox>(check).unwrap().checked();
    assert_eq!(t.resize_mode(), ResizeMode::Client);
    assert!(!checked(&mut t), "unchecked = Client");
    on_notify(&mut t, &ids, Notify::CheckedOn(check));
    assert_eq!(t.resize_mode(), ResizeMode::Edges);
    on_notify(&mut t, &ids, Notify::CheckedOff(check));
    assert_eq!(t.resize_mode(), ResizeMode::Client);
    // A loaded layout's mode shows in the box.
    t.set_resize_mode(ResizeMode::Edges);
    sync_resize_check(&mut t, &ids);
    assert!(checked(&mut t));
}

/// Retail lays every child out in its dialog's client rect (the frame less its border), and a
/// clipping dialog cuts its subtree there (a view frame clips its children). So no demo child may
/// reach into a window's border or caption, at any level.
#[test]
fn every_demo_child_sits_in_its_windows_client_rect() {
    let mut outside = Vec::new();
    for level in UiScaleLevel::ALL {
        let mut tree = tree_at(level);
        let ids = build(&mut tree);
        for window in [
            ids.window,
            ids.options.window,
            ids.npc.window,
            ids.character,
            ids.guild_history.window,
            ids.name_entry.window,
        ] {
            let frame = tree.abs_rect(window).unwrap();
            let [left, top, right, bottom] = tree.content_inset(window);
            let client = rect(
                frame.x + left,
                frame.y + top,
                frame.w - left - right,
                frame.h - top - bottom,
            );
            for &kid in tree.children(window) {
                let at = tree.abs_rect(kid).unwrap();
                if !inside(client, at) {
                    outside.push(format!(
                        "{level:?} {:?}/{:?} {at:?} outside {client:?}",
                        tree.name(window),
                        tree.name(kid)
                    ));
                }
            }
        }
    }
    assert!(outside.is_empty(), "{outside:#?}");
}

/// Clicks at `p` (device pixels = frame units here) and returns the notifies.
fn click(t: &mut Tree, p: [f32; 2]) -> Vec<Notify> {
    t.input(GameInput::PointerMoved(p));
    crate::game::test_support::click(t, p)
}

/// The close box is the dialog's own (x in [w − 24, w − 8), y in [2, 18)),
/// claimed before the caption, and it follows a resize.
#[test]
fn the_close_box_sits_where_the_client_hits_it() {
    let mut t = tree();
    let ids = build(&mut t);
    let w = t.abs_rect(ids.window).unwrap();
    let close = Notify::CloseClicked(ids.window);
    assert!(!click(&mut t, [w.x + w.w - 26.0, w.y + 10.0]).contains(&close));
    assert!(click(&mut t, [w.x + w.w - 23.5, w.y + 2.5]).contains(&close));
    t.set_visible(ids.window, true);
    t.set_rect(
        ids.window,
        Rect {
            w: 500.0,
            ..t.rect(ids.window).unwrap()
        },
    );
    let w = t.abs_rect(ids.window).unwrap();
    assert!(click(&mut t, [w.x + w.w - 8.5, w.y + 17.5]).contains(&close));
    assert!(!click(&mut t, [w.x + w.w - 7.5, w.y + 10.0]).contains(&close));
}

#[test]
fn the_options_default_stays_on_screen_at_every_level() {
    let mut t = tree_at(UiScaleLevel::Normal);
    let ids = build(&mut t);
    for level in UiScaleLevel::ALL {
        let heights = crate::game::test_support::stepped_heights();
        let inputs = ScaleInputs {
            level,
            text_adjust: 0,
            dpi_step: 0,
            language: 0,
        };
        let scale = UiScale::new(inputs, &heights, [1280, 800]);
        t.set_scale(scale);
        let r = t.rect(ids.options.window).unwrap();
        assert!(
            r.x >= 0.0 && r.x + r.w <= scale.screen[0] + 1e-3,
            "{level:?} {r:?}"
        );
        let [right, top] = OPTIONS_MARGIN;
        assert!((scale.screen[0] - (r.x + r.w) - right).abs() < 1e-3);
        assert!((r.y - top).abs() < 1e-3, "{level:?}: top edge kept");
    }
}

#[test]
fn buttons_and_check_boxes_carry_tips() {
    let mut t = tree();
    let ids = build(&mut t);
    let tips = build_demo_tips(&ids);
    let owners = ids
        .buttons
        .iter()
        .chain(&ids.options.checks)
        .chain([&ids.options.resize_edges]);
    for &id in owners {
        assert!(tips.is_registered(id), "{:?}", t.name(id));
    }
    assert!(!tips.is_registered(ids.window));
    assert!(!tips.is_registered(ids.options.drops[0]));
}

#[test]
fn guild_history_rows_scroll_inside_the_view_clear_of_the_bar() {
    let mut t = tree();
    let ids = build(&mut t);
    let gh = ids.guild_history;
    let root = t.root();
    assert_eq!(t.find_child_by_name(root, "GuildHistory"), Some(gh.window));
    assert_eq!(t.find_child_by_name(gh.window, "View"), Some(gh.view));
    assert!(t.control_mut::<ScrollView>(gh.view).is_some());
    let rows = t.children(gh.view).to_vec();
    assert_eq!(rows.len(), GH_ROWS);
    assert_eq!(t.find_child_by_name(gh.view, "Row29"), rows.last().copied());
    // Taller than the view (so it scrolls), each row short of the bar,
    // at the default and after a resize.
    for width in [GUILD_HISTORY_SIZE[0], 500.0] {
        let r = t.rect(gh.window).unwrap();
        t.set_rect(gh.window, Rect { w: width, ..r });
        let view = t.rect(gh.view).unwrap();
        let content = f32::from(u8::try_from(GH_ROWS).unwrap()) * GH_ROW_HEIGHT;
        assert!(content > view.h, "{content} {view:?}");
        for &row in &rows {
            let rr = t.rect(row).unwrap();
            let bar_x = view.w - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP;
            assert!(rr.x >= 0.0 && rr.right() <= bar_x + 1e-3, "{rr:?} {view:?}");
        }
    }
}

/// The rows are text frames, which the client mouse-disables,
/// so a wheel turned over a row reaches the view and scrolls it.
#[test]
fn the_wheel_over_a_guild_history_row_scrolls_the_view() {
    let mut t = tree();
    let ids = build(&mut t);
    let gh = ids.guild_history;
    let row = t.children(gh.view)[1];
    assert!(!t.mouse_enabled(row));
    let r = t.abs_rect(row).unwrap();
    let d = t.scale().to_device(Rect {
        x: r.x + 20.0,
        y: r.y + r.h / 2.0,
        w: 0.0,
        h: 0.0,
    });
    let pos = |t: &mut Tree| t.control_mut::<ScrollView>(gh.view).unwrap().pos();
    assert_eq!(pos(&mut t), 0);
    t.input(GameInput::Wheel {
        pos: [d.x, d.y],
        delta: -120.0,
    });
    for _ in 0..60 {
        t.advance(0.016);
    }
    assert!(pos(&mut t) > 0, "{}", pos(&mut t));
}

/// Plain text frames and panels take no mouse, as the client's;
/// controls and the label with a link do.
#[test]
fn plain_text_and_panels_are_mouse_disabled() {
    let mut t = tree();
    let ids = build(&mut t);
    let markup = t.find_child_by_name(ids.window, "TextMarkup").unwrap();
    assert!(t.mouse_enabled(markup), "the link needs hover");
    let page = t.find_child_by_name(ids.window, "Page").unwrap();
    let greeting = t.find_child_by_name(ids.npc.window, "Greeting").unwrap();
    let text0 = t.find_child_by_name(ids.window, "Text0").unwrap();
    let label = t
        .find_child_by_name(ids.name_entry.window, "NameLabel")
        .unwrap();
    for off in [page, greeting, text0, label] {
        assert!(!t.mouse_enabled(off), "{:?}", t.name(off));
    }
    for on in [
        ids.buttons[0],
        ids.tabs[0],
        ids.options.drops[0],
        ids.name_entry.edit,
    ] {
        assert!(t.mouse_enabled(on), "{:?}", t.name(on));
    }
}

#[test]
fn the_name_entry_window_holds_a_labelled_edit_box() {
    let mut t = tree();
    let ids = build(&mut t);
    let n = ids.name_entry;
    let root = t.root();
    assert_eq!(t.find_child_by_name(root, "NameEntry"), Some(n.window));
    assert_eq!(t.find_child_by_name(n.window, "NameEdit"), Some(n.edit));
    assert!(t.control_mut::<EditBox>(n.edit).is_some());
    let label = t.find_child_by_name(n.window, "NameLabel").unwrap();
    let (label, field) = (t.rect(label).unwrap(), t.rect(n.edit).unwrap());
    assert!(label.right() <= field.x, "{label:?} {field:?}");
    // The field stretches across with the window, down to the minimum.
    let win = t.rect(n.window).unwrap();
    t.set_rect(
        n.window,
        Rect {
            w: NAME_ENTRY_MIN[0],
            ..win
        },
    );
    let (win, field) = (t.rect(n.window).unwrap(), t.rect(n.edit).unwrap());
    assert!(
        field.w >= 100.0 && field.right() <= win.w,
        "{field:?} {win:?}"
    );
}

/// Every demo window's default lies wholly on a 1280×800 screen at every
/// level, whichever level the scene was built at.
#[test]
fn every_window_default_is_on_screen_at_every_level() {
    let heights = crate::game::test_support::stepped_heights();
    let scale_at = |level| {
        let inputs = ScaleInputs {
            level,
            text_adjust: 0,
            dpi_step: 0,
            language: 0,
        };
        UiScale::new(inputs, &heights, [1280, 800])
    };
    for built in [UiScaleLevel::Normal, UiScaleLevel::Level4] {
        let mut t = tree_at(built);
        build(&mut t);
        let windows = t.children(t.root()).to_vec();
        for level in UiScaleLevel::ALL {
            let scale = scale_at(level);
            t.set_scale(scale);
            let screen = Rect::new(0.0, 0.0, scale.screen[0], scale.screen[1]);
            for &w in &windows {
                let r = t.rect(w).unwrap();
                assert!(
                    inside(screen, r),
                    "built {built:?}, at {level:?}: {:?} {r:?} off {screen:?}",
                    t.name(w)
                );
            }
        }
    }
}

#[test]
fn the_code_layout_keeps_the_button_row_bottom_right_clear_of_the_grip() {
    let mut t = tree();
    let ids = build(&mut t);
    assert_eq!(button_layout(&t, &ids).validate(), Ok(()));
    let row = |t: &Tree| -> Vec<Rect> { ids.buttons.iter().map(|&b| t.rect(b).unwrap()).collect() };
    // x 22 / 130 / 238 in the 370-wide dialog: 32 from the frame's right
    // edge (border 14 + margin 18), 8 apart; 22 above its bottom (border
    // 16 + margin 6).
    let want: Vec<Rect> = [22.0, 130.0, 238.0]
        .into_iter()
        .map(|x| rect(x, 226.0, BUTTON_WIDTH, BUTTON_HEIGHT))
        .collect();
    assert_eq!(row(&t), want);
    let r = t.rect(ids.window).unwrap();
    t.set_rect(
        ids.window,
        Rect {
            w: r.w + 100.0,
            h: r.h + 40.0,
            ..r
        },
    );
    for (got, want) in row(&t).into_iter().zip(&want) {
        assert_eq!((got.x, got.y), (want.x + 100.0, want.y + 40.0));
    }
}

/// Children beat the grip in hit priority, so a child over the resize grip
/// makes the corner unusable. For every resizable window, at its default,
/// its minimum and a large size, no direct child meets `grip_rects`
/// (Client mode, the default: the one `GRIP_SIZE` box).
#[test]
fn no_child_covers_a_resizable_windows_grip() {
    for level in [
        UiScaleLevel::Small,
        UiScaleLevel::Normal,
        UiScaleLevel::Level4,
    ] {
        let mut t = tree_at(level);
        let ids = build(&mut t);
        let windows = [
            (ids.window, WINDOW_MIN),
            (ids.options.window, OPTIONS_MIN),
            (ids.character, CHARACTER_MIN),
            (ids.guild_history.window, GUILD_HISTORY_MIN),
            (ids.name_entry.window, NAME_ENTRY_MIN),
        ];
        for (win, min) in windows {
            let r0 = t.rect(win).unwrap();
            for [w, h] in [[r0.w, r0.h], min, [900.0, 700.0]] {
                t.set_rect(win, Rect { w, h, ..r0 });
                let grips = t.grip_rects(win);
                assert!(!grips.is_empty(), "{:?} has no grip", t.name(win));
                for kid in t.children(win).to_vec() {
                    let c = t.abs_rect(kid).unwrap();
                    for g in &grips {
                        assert!(
                            !overlap(c, *g),
                            "{level:?} {:?} at {w}x{h}: {:?} {c:?} covers the grip {g:?}",
                            t.name(win),
                            t.name(kid)
                        );
                    }
                }
            }
        }
    }
}

/// The real `NPCInteract` line (fileId 96337), and the section's size.
const NPC_FORM_TEXT: &str = "[GmView-Dialog]\nDefSize=1024,768\nNPCInteract=512,384,0,0,,0,100\n";

fn forms(text: &str) -> UiForms {
    UiForms::parse(text.as_bytes()).unwrap()
}

/// Every dialog style the screens and the demo use: a form-placed child at `0,0 lt` lands exactly
/// on the content corner, and one at the far corner `rb` stays inside the frame less the border: no
/// caller sets an inset, the window's client border does.
#[test]
fn form_placed_children_land_inside_every_dialog_styles_client_border() {
    use crate::game::forms::{SafeZone, place_form};
    let f = forms("[Dlg]\nDefSize=300,200\nA=0,0,40,20,lt\nB=260,180,40,20,rb\n");
    let styles = [
        0,                                   // login dialog, NPC dialog
        style::TRANSLUCENT,                  // captionless, tinted
        style::BUTTON_AREA,                  // captionless, 0x1: top 16
        style::CAPTION,                      // Options, Guild History
        style::CAPTION | style::TITLE_LARGE, // large title
        WINDOW_STYLE,                        // the demo dialog
        style::CAPTION | style::resizable([true, false]),
    ];
    for bits in styles {
        let mut tr = tree();
        let root = tr.root();
        let frame = rect(100.0, 50.0, 340.0, 260.0);
        let dlg = tr.add(
            root,
            FrameSpec::new(
                frame,
                Box::new(Window::new(plain(TITLE), source(TITLE), bits, [0; 4])),
            ),
        );
        let [left, top, right, bottom] = client_border(bits);
        let kid = |tr: &mut Tree, name: &'static str| {
            let c = tr.add(
                dlg,
                FrameSpec::new(rect(0.0, 0.0, 40.0, 20.0), Box::new(Panel::new(0, None))),
            );
            tr.set_identity(c, None, Some(name));
            c
        };
        let (near, far) = (kid(&mut tr, "A"), kid(&mut tr, "B"));
        place_form(&mut tr, dlg, &f, "Dlg", SafeZone::NONE).unwrap();
        let near = tr.abs_rect(near).unwrap();
        let corner = (frame.x + left, frame.y + top);
        assert_eq!((near.x, near.y), corner, "style {bits:#x}");
        let content = rect(
            corner.0,
            corner.1,
            frame.w - left - right,
            frame.h - top - bottom,
        );
        let far = tr.abs_rect(far).unwrap();
        assert!(
            inside(content, far),
            "style {bits:#x}: {far:?} outside {content:?}"
        );
    }
}

fn heights() -> crate::game::FaceHeights {
    crate::game::test_support::stepped_heights()
}

/// The levels at which some two window defaults overlap, for a scene
/// built at `built`, with or without the forms file.
fn overlapping_levels(built: UiScaleLevel, forms: Option<&UiForms>) -> Vec<UiScaleLevel> {
    let mut t = tree_at(built);
    build_with(&mut t, forms);
    let windows = t.children(t.root()).to_vec();
    let mut crowded = Vec::new();
    for level in UiScaleLevel::ALL {
        t.set_scale(UiScale::new(
            ScaleInputs::desktop(level),
            &heights(),
            [1280, 800],
        ));
        let rects: Vec<Rect> = windows.iter().map(|&w| t.rect(w).unwrap()).collect();
        let any = rects
            .iter()
            .enumerate()
            .any(|(i, &a)| rects[i + 1..].iter().any(|&b| overlap(a, b)));
        if any {
            crowded.push(level);
        }
    }
    crowded
}

/// No two demo windows' defaults overlap on 1280×800 at Small, Normal and
/// Large, with or without the forms file. The exempt set is pinned, so it
/// is measured, not assumed: on Larger the form-centred NPC dialog (320 ×
/// 176 in 960 × 600) meets the top-left dialog, and on Level 3 and 4 the
/// summed area also exceeds the screen. Anchoring keeps every gap
/// non-decreasing as the screen grows, so Large is the binding level.
#[test]
fn window_defaults_overlap_only_on_larger_level3_and_level4() {
    use UiScaleLevel::{Larger, Level3, Level4};
    let f = forms(NPC_FORM_TEXT);
    for built in [UiScaleLevel::Normal, Level4] {
        for fm in [None, Some(&f)] {
            assert_eq!(
                overlapping_levels(built, fm),
                [Larger, Level3, Level4],
                "built {built:?}, forms {}",
                fm.is_some()
            );
        }
    }
}

/// With the forms file the NPC dialog is placed by `NPCInteract`: the real
/// line centres it, exactly where the hand placement puts it, at every
/// level; a moved line moves it, so the form is what places it.
#[test]
fn the_npc_dialog_is_placed_by_its_form() {
    let real = forms(NPC_FORM_TEXT);
    let moved = forms("[GmView-Dialog]\nDefSize=1024,768\nNPCInteract=100,50,0,0,lt\n");
    let npc_at = |fm: Option<&UiForms>, level| {
        let mut t = tree_at(UiScaleLevel::Normal);
        let ids = build_with(&mut t, fm);
        t.set_scale(UiScale::new(
            ScaleInputs::desktop(level),
            &heights(),
            [1280, 800],
        ));
        (t.rect(ids.npc.window).unwrap(), t.rect(t.root()).unwrap())
    };
    for level in UiScaleLevel::ALL {
        let (by_form, screen) = npc_at(Some(&real), level);
        let (by_hand, _) = npc_at(None, level);
        assert_eq!(by_form, by_hand, "{level:?}");
        let [w, h] = NPC_SIZE;
        assert!(
            (by_form.x - (screen.w - w) / 2.0).abs() <= 1.0,
            "{level:?} {by_form:?}"
        );
        assert!(
            (by_form.y - (screen.h - h) / 2.0).abs() <= 1.0,
            "{level:?} {by_form:?}"
        );
    }
    let (r, _) = npc_at(Some(&moved), UiScaleLevel::Normal);
    assert_eq!(
        (r.x, r.y, r.w, r.h),
        (100.0, 50.0, NPC_SIZE[0], NPC_SIZE[1])
    );
}

/// At each window's minimum and at a large size, at scale levels −1, 1
/// and 4: every child stays inside its window, and no two children
/// overlap (the text panel, which holds the text lines, aside).
#[test]
fn anchored_children_fit_from_the_minimum_up() {
    for level in [
        UiScaleLevel::Small,
        UiScaleLevel::Large,
        UiScaleLevel::Level4,
    ] {
        let mut t = tree_at(level);
        let ids = build(&mut t);
        let windows = [
            (ids.window, ids.options.window, WINDOW_MIN),
            (ids.options.window, ids.npc.window, OPTIONS_MIN),
        ];
        for (win, next, min) in windows {
            for size in [min, [900.0, 700.0]] {
                let r = t.rect(win).unwrap();
                t.set_rect(
                    win,
                    Rect {
                        w: size[0],
                        h: size[1],
                        ..r
                    },
                );
                let outer = t.abs_rect(win).unwrap();
                let mut kids: Vec<(FrameId, Rect)> = Vec::new();
                for id in (win.0 + 1..next.0).map(FrameId) {
                    if t.control_mut::<Panel>(id).is_none() {
                        kids.push((id, t.abs_rect(id).unwrap()));
                    }
                }
                for &(id, c) in &kids {
                    assert!(
                        inside(outer, c),
                        "{level:?} {size:?} {id:?} {c:?} {outer:?}"
                    );
                }
                for (i, &(a, ra)) in kids.iter().enumerate() {
                    for &(b, rb) in &kids[i + 1..] {
                        assert!(!overlap(ra, rb), "{level:?} {size:?} {a:?} {b:?}");
                    }
                }
            }
        }
    }
}

/// Every file id the scene draws, at its authored size, as flat opaque art.
fn synthetic_resources() -> Resources {
    use crate::game::{UiGlyph, UiGlyphFace, UiImage};
    use std::{collections::BTreeMap, sync::Arc};
    let mut res = crate::game::test_support::resources();
    let sized: [(u32, [u32; 2]); 22] = [
        (134_713, [128, 32]),
        (134_715, [128, 32]),
        (300_838, [128, 32]),
        (122_681, [16, 16]),
        (122_683, [16, 16]),
        (134_729, [32, 16]),
        (134_730, [32, 32]),
        (134_699, [128, 32]),
        (205_451, [32, 16]),
        (134_731, [128, 32]),
        (293_020, [128, 128]),
        (134_733, [128, 16]),
        (134_714, [32, 32]),
        (134_720, [32, 32]),
        (134_721, [32, 32]),
        (134_722, [32, 32]),
        (134_700, [32, 32]),
        (134_702, [32, 32]),
        (195_338, [32, 32]),
        (134_703, [32, 32]),
        (134_704, [32, 32]),
        (134_705, [32, 32]),
    ];
    for (file_id, [width, height]) in sized {
        let len = usize::try_from(width * height * 4).unwrap();
        res.insert_image(UiImage {
            file_id,
            width,
            height,
            rgba: Arc::from(vec![200_u8; len]),
        });
    }
    // One 5×8 block glyph for every printable ASCII letter; no space.
    let mut glyphs = BTreeMap::new();
    for ch in ('!'..='~').filter(char::is_ascii_alphanumeric) {
        glyphs.insert(
            ch,
            UiGlyph {
                atlas: [0, 0, 5, 8],
                bearing_y: 2,
                advance: 5,
                kern_left: [0; 4],
                kern_width: [5; 4],
                kerned: ch.is_ascii_alphabetic(),
            },
        );
    }
    let face = Arc::new(UiGlyphFace {
        language: 0,
        size_step: 0,
        face: 0,
        extra_scale: 1.0,
        cell_height: 12,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [8, 8],
        coverage: Arc::from(vec![255_u8; 64]),
        glyphs,
    });
    for face_id in 0..8 {
        res.insert_face(0, 0, face_id, Arc::clone(&face));
    }
    res
}

#[test]
fn the_scene_draws_skins_text_and_a_hover_layer() {
    use crate::game::{Blend, GameInput};
    let mut t = tree();
    let mut res = synthetic_resources();
    let ids = build_demo(&mut t, &mut res);
    let first = t.frame(&mut res);
    assert!(first.draws.iter().all(|d| d.blend != Blend::Mod2x));
    // 13 skins + WHITE + one baked sheet per distinct (face, effects, colour).
    assert!(first.uploads.len() > 14, "{}", first.uploads.len());
    let sheets = res.sheets().len();
    assert!(sheets > 0);
    let glyph_quads: usize = first
        .draws
        .iter()
        .filter(|d| d.blend == Blend::Alpha)
        .map(|d| d.mesh.indices.len() / 6)
        .sum();
    assert!(glyph_quads > 100, "{glyph_quads}");

    // Hover button 1 (its absolute rect): the Mod2x layer appears.
    let b1 = t.abs_rect(ids.buttons[0]).unwrap();
    t.input(GameInput::PointerMoved([b1.x + 5.0, b1.y + 5.0]));
    let hovered = t.frame(&mut res);
    assert_eq!(
        hovered
            .draws
            .iter()
            .filter(|d| d.blend == Blend::Mod2x)
            .count(),
        1
    );
    // Sheets are baked once: the second frame uploads only the hover art.
    assert_eq!(hovered.uploads.len(), 1);
    assert_eq!(res.sheets().len(), sheets);
}

#[test]
fn the_shot_script_hovers_one_presses_one_and_disables_one() {
    use crate::game::Blend;
    let mut t = tree();
    let mut res = synthetic_resources();
    let ids = build_demo(&mut t, &mut res);
    t.set_enabled(ids.buttons[2], true);
    script_shot_states(&mut t, &ids);
    let pressed = t.control_mut::<Button>(ids.buttons[1]).unwrap().state();
    assert!(pressed.down());
    assert!(!t.is_enabled(ids.buttons[2]));
    let frame = t.frame(&mut res);
    let hovers = frame
        .draws
        .iter()
        .filter(|d| d.blend == Blend::Mod2x)
        .count();
    // Hover follows the tree's hover (`view.hovered`), so
    // only button 1 (under the pointer) draws it; button 2's scripted
    // `hovered` state no longer does.
    assert_eq!(hovers, 1);
    // The NPC dialog is captionless, not movable, and draws its options.
    assert!(t.control_mut::<DialogButton>(ids.npc.options[0]).is_some());
    assert!(
        t.control_mut::<DialogButton>(ids.npc.options[2])
            .and_then(|b| b.icon())
            .is_some()
    );
    // The Reflections list is open over the Options window.
    assert!(t.popup_of(ids.options.drops[0]).is_some());
    assert!(t.control_mut::<DropList>(ids.options.drops[1]).is_some());
    assert!(!t.is_enabled(ids.options.checks[2]));
}

/// The tabs, button 1, the Options and Guild History titles and "Name:"
/// show client strings: the first frame asks for each id, and the probe
/// reports the id.
#[test]
fn the_client_string_labels_are_asked_for_by_id() {
    use eden_client::ui_strings::StringKey;
    let mut t = tree();
    let mut res = synthetic_resources();
    let ids = build_demo(&mut t, &mut res);
    let asked = t.frame(&mut res).string_requests;
    let mut want: Vec<u32> = string_ids::TABS.to_vec();
    want.extend([
        string_ids::OPTIONS_TITLE,
        string_ids::GUILD_HISTORY_TITLE,
        string_ids::NAME_LABEL,
        string_ids::BUTTON0,
    ]);
    for id in want {
        assert!(asked.contains(&StringKey::Id(id)), "{id:#x} not asked");
    }
    assert_eq!(string_ids::BUTTON0, 0x1c3);
    let tab = t.control_mut::<Tab>(ids.tabs[0]).unwrap();
    assert_eq!(
        crate::game::Control::text_source(tab),
        TextSource::Authored(0x217)
    );
}

/// The dialog's notifies in a row: a tab unchecks the others, button two
/// toggles button three, Escape and the close box close the dialog (another
/// window's close box hides that window only), and [`reset_all`] brings every
/// window back.
#[test]
fn the_dialog_answers_its_notifies_and_reset_brings_the_windows_back() {
    let mut t = tree();
    let ids = build(&mut t);

    // A tab unchecks the others.
    let checked = |t: &mut Tree| -> Vec<bool> {
        ids.tabs
            .iter()
            .map(|&id| t.control_mut::<Tab>(id).unwrap().checked())
            .collect()
    };
    assert_eq!(checked(&mut t), [true, false, false, false]);
    on_notify(&mut t, &ids, Notify::CheckedOn(ids.tabs[2]));
    assert_eq!(checked(&mut t), [false, false, true, false]);
    // Button two toggles button three.
    assert!(!t.is_enabled(ids.buttons[2]));
    on_notify(&mut t, &ids, Notify::Activated(ids.buttons[1]));
    assert!(t.is_enabled(ids.buttons[2]));
    on_notify(&mut t, &ids, Notify::Activated(ids.buttons[1]));
    assert!(!t.is_enabled(ids.buttons[2]));
    // Escape closing the dialog is a close; another window's is none of it.
    assert_eq!(
        on_notify(&mut t, &ids, Notify::EscapeClosed(ids.window)),
        DemoEvent::Close
    );
    assert_eq!(
        on_notify(&mut t, &ids, Notify::EscapeClosed(ids.options.window)),
        DemoEvent::None
    );
    // The close box hides the dialog.
    assert!(t.visible(ids.window));
    assert_eq!(
        on_notify(&mut t, &ids, Notify::CloseClicked(ids.window)),
        DemoEvent::Close
    );
    assert!(!t.visible(ids.window));
    assert_eq!(
        on_notify(&mut t, &ids, Notify::Activated(ids.buttons[0])),
        DemoEvent::None
    );
    // Any other window's close box hides that window only.
    assert_eq!(
        on_notify(&mut t, &ids, Notify::CloseClicked(ids.options.window)),
        DemoEvent::None
    );
    assert!(!t.visible(ids.options.window));
    assert!(t.visible(ids.character));
    // Reset all: every window shown at its default.
    let windows = ids.windows();
    assert_eq!(windows.len(), DEMO_WINDOWS.len());
    let defaults: Vec<Rect> = windows.iter().map(|&w| t.rect(w).unwrap()).collect();
    for &w in &windows {
        let r = t.rect(w).unwrap();
        t.set_rect(
            w,
            Rect {
                x: r.x + 37.0,
                y: r.y + 11.0,
                ..r
            },
        );
        t.set_visible(w, false);
    }
    reset_all(&mut t);
    for (&w, &want) in windows.iter().zip(&defaults) {
        assert!(t.visible(w), "{w:?} shown");
        assert_eq!(t.rect(w), Some(want), "{w:?} at its default");
    }
}

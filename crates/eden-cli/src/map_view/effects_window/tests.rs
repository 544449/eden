use eden_client::skill::SkillId;

use super::*;

#[test]
fn a_row_plays_as_its_kind_with_the_windows_attach_and_loop() {
    assert_eq!(
        request_for(EffectKind::Effect, 7, Attach::Auto, true),
        PlayRequest {
            effect: ViewerEffect::Effect(7),
            looping: true,
            attach: None,
        }
    );
    assert_eq!(
        request_for(EffectKind::Effect, 7, Attach::InFront, false).effect,
        ViewerEffect::Ground(7)
    );
    assert_eq!(
        request_for(EffectKind::Effect, 7, Attach::Overhead, false).attach,
        Some(AttachPoint::Overhead)
    );
    assert_eq!(
        request_for(EffectKind::Aura, 3, Attach::Foot, false).attach,
        Some(AttachPoint::Ground)
    );
    // "In front" moves neither an aura nor a model off the dummy.
    let aura = request_for(EffectKind::Aura, 3, Attach::InFront, false);
    assert_eq!((aura.effect, aura.attach), (ViewerEffect::Aura(3), None));
    assert_eq!(
        request_for(EffectKind::Model, 500, Attach::InFront, false).effect,
        ViewerEffect::Model(500)
    );
}

#[test]
fn a_row_is_columns_with_its_first_user() {
    let index = EffectIndex::build(
        [(0, 0, 0), (1, 1100, 1101)],
        [(0, 39112, 0)],
        (1..=5).map(|s| (SkillId(s), [1, 0, 0, 0, 0, 0])),
    );
    assert_eq!(
        row_cells(&index, 0),
        ["1", "1", "effect", "1100", "", "", "s1 caster overhead +4"].map(String::from)
    );
    assert_eq!(users(&index, 0).len(), 5);
    assert_eq!(
        row_cells(&index, 1),
        ["0", "0", "aura", "39112", "", "", ""].map(String::from)
    );
    assert_eq!(row_cells(&index, 9), <[String; 7]>::default());
    // Named: the first user reads the skill's name.
    let named = index.with_skill_names([(1, "Fireball".to_owned())].into());
    assert_eq!(row_cells(&named, 0)[6], "Fireball (caster overhead) +4");
}

#[test]
fn the_header_sorts_rows_both_ways() {
    let index = EffectIndex::build(
        [(0, 0, 0), (1, 300, 0), (2, 100, 0), (3, 200, 0)],
        [(0, 50, 0)],
        [
            (SkillId(9), [3, 0, 0, 0, 0, 0]),
            (SkillId(4), [1, 0, 0, 0, 0, 0]),
        ],
    );
    let all = index.search(&Query::All, KindFilter::All, UsedBy::Any);
    let ids =
        |rows: &[usize]| -> Vec<u32> { rows.iter().map(|&r| index.entries()[r].id).collect() };
    let mut rows = all.clone();
    sort_rows(&index, &mut rows, 3, false);
    assert_eq!(
        ids(&rows),
        [0, 2, 3, 1],
        "by file: aura 0 (50), then 100, 200, 300"
    );
    sort_rows(&index, &mut rows, 0, true);
    assert_eq!(ids(&rows), [3, 2, 1, 0]);
    let mut rows = all;
    sort_rows(&index, &mut rows, 6, false);
    // "" (effect 2, aura 0) before "s4 ..." before "s9 ...".
    assert_eq!(ids(&rows), [2, 0, 1, 3]);
}

#[test]
fn a_model_row_names_its_uses_and_the_census_line() {
    use eden_client::effect_index::Emitters;
    let uses = Uses {
        maps: [(500, vec![(7, 3), (9, 1)])].into(),
        items: [(500, vec!["Fiery Staff".to_owned()])].into(),
        emitters: [(
            500,
            Emitters {
                clouds: 2,
                bolts: 1,
                ..Emitters::default()
            },
        )]
        .into(),
    };
    let index = EffectIndex::build([], [], []).with_uses(uses.clone());
    assert_eq!(
        row_cells(&index, 0),
        ["500", "1F4", "model", "500", "2", "1", "Fiery Staff +1"].map(String::from)
    );
    assert_eq!(users(&index, 0), ["Fiery Staff", "2 maps (4 placed)"]);
    let timings = Timings {
        maps: 1.3,
        files: 2.5,
        file_count: 4,
        map_count: 3,
        maps_failed: 1,
    };
    assert_eq!(
        census_line(&uses, timings),
        "uses: 2 of 3 maps (1 unread), 1 weapons; 1 of 4 files with emitters; 1.3 s maps, \
         2.5 s files"
    );
}

/// The stage in a session's detached view: the window works only while
/// detached; on the live map's agent layer a Play stands the dummy and
/// plays (never reloads the session's map); with no layer it refuses.
#[test]
fn stage_in_a_sessions_detached_view() {
    assert!(window_live(false, false), "the explorer");
    assert!(window_live(true, true), "a session, detached");
    assert!(!window_live(true, false), "a session's own view");
    assert_eq!(route(true, false, true), Route::StageThenPlay);
    assert_eq!(route(true, true, true), Route::Play);
    assert_eq!(route(false, false, true), Route::Refuse);
    assert_eq!(route(false, false, false), Route::Reload);
    assert_eq!(route(true, false, false), Route::StageThenPlay);
}

/// Each camera preset looks at the dummy's body point from its side: front
/// along the facing, side to its left, top from high; the eye above it.
#[test]
fn camera_presets_frame_the_dummy() {
    use crate::agent_view::viewer_play::DUMMY_FACING;
    use transport_row::CameraPreset;
    let basis = crate::map_controls::map_basis().expect("the map basis");
    let foot = [100.0, 200.0, -50.0];
    let body = AttachPoint::Body.at(foot, DUMMY_FACING);
    for preset in CameraPreset::ALL {
        let orbit = preset
            .orbit(basis, foot, DUMMY_FACING, None)
            .expect("an orbit");
        assert_eq!(orbit.focus(), body);
        let eye = orbit.eye();
        let away = [eye[0] - body[0], eye[1] - body[1]];
        let ahead = away[0] * DUMMY_FACING[0] + away[1] * DUMMY_FACING[1];
        let left = -away[0] * DUMMY_FACING[1] + away[1] * DUMMY_FACING[0];
        assert!(eye[2] < body[2], "{preset:?}: the eye is above (up is -z)");
        match preset {
            CameraPreset::Side => assert!(left > ahead.abs() * 10.0, "{preset:?}: {away:?}"),
            _ => assert!(ahead > left.abs() * 10.0, "{preset:?}: {away:?}"),
        }
    }
}

/// "frame" fits a box: the focus at its middle, far enough out for its half
/// diagonal (never closer than the floor), the turn and tilt kept.
#[test]
fn the_frame_camera_fits_the_box() {
    let basis = crate::map_controls::map_basis().expect("the map basis");
    let fit = transport_row::frame_orbit(basis, (0.5, 0.4), ([0.0; 3], [200.0, 0.0, 0.0]))
        .expect("an orbit");
    assert_eq!(fit.focus(), [100.0, 0.0, 0.0]);
    assert!((fit.distance() - 260.0).abs() < 1e-3);
    assert!((fit.yaw() - 0.5).abs() < 1e-6 && (fit.pitch() - 0.4).abs() < 1e-6);
    let small =
        transport_row::frame_orbit(basis, (0.0, 0.4), ([0.0; 3], [1.0; 3])).expect("an orbit");
    assert!((small.distance() - 150.0).abs() < 1e-3);
}

/// Solo plays one cloud alone (every other emitter off), mutes add, and a
/// new file starts clean; the bits go out only when they change.
#[test]
fn solo_and_mute_hold_the_right_emitters() {
    use crate::agent_view::viewer_play::authoring::{Authoring, AuthoringFrame, CloudView};
    let cloud = |first, emitters| CloudView {
        ghost: 0,
        cloud: 0,
        curves: eden_client::agent_model::clouds::CloudCurves::default(),
        emitters,
        first,
        texture: None,
        swatch: None,
        drag: 0.0,
        life: (1.0, 1.0),
        emitter: None,
    };
    let clouds = vec![cloud(0, 2), cloud(2, 1), cloud(3, 3)];
    assert_eq!(authoring::bits(2, 3), 0b11100);
    let mut mute = authoring::MuteState::default();
    assert_eq!(mute.effective(&clouds), 0);
    mute.solo = Some(1);
    assert_eq!(
        mute.effective(&clouds),
        0b11_1011,
        "all but cloud 1's emitter"
    );
    mute.solo = None;
    mute.muted = 0b10;
    assert_eq!(mute.effective(&clouds), 0b10);
    let frame = |file| AuthoringFrame {
        view: Some(std::sync::Arc::new(Authoring {
            file: Some(file),
            clouds: clouds.clone(),
            ..Authoring::default()
        })),
        spans: Vec::new(),
    };
    assert_eq!(
        mute.frame(&frame(7)),
        None,
        "a new file: reset, nothing held, nothing sent"
    );
    mute.muted = 0b1;
    assert_eq!(mute.frame(&frame(7)), Some(0b1));
    assert_eq!(mute.frame(&frame(7)), None, "unchanged");
    assert_eq!(mute.frame(&frame(8)), Some(0), "another file lets go");
}

/// Live edits go out once per change, "no change" is dropped, and a
/// Reset sends the cloud back as authored.
#[test]
fn live_edits_go_out_once_per_change() {
    use eden_client::agent_model::clouds::CloudEdit;
    let mut state = authoring::MuteState::default();
    let big = CloudEdit {
        size: 2.0,
        ..CloudEdit::NONE
    };
    state.set_edit(1, big);
    assert_eq!(state.edit_changes(), [(1, Some(big))]);
    assert!(state.edit_changes().is_empty(), "unchanged");
    state.set_edit(1, CloudEdit::NONE);
    assert!(state.edits.is_empty());
    assert_eq!(state.edit_changes(), [(1, None)]);
}

/// Favourites and recent plays round-trip through the file's text (a bad
/// line skipped); recent keeps the newest first, once each, at most 20;
/// back / forward walk the selections and a new one drops what was ahead.
#[test]
fn favourites_recent_and_history() {
    use browse::{Browse, Key, RECENT};
    let effect = |id| Key::Entry(EffectKind::Effect, id);
    assert_eq!(Key::parse("aura 3"), Some(Key::Entry(EffectKind::Aura, 3)));
    assert_eq!(Key::parse("skill 186"), Some(Key::Skill(186)));
    assert_eq!(Key::of_play(ViewerEffect::Ground(7)), effect(7));
    for bad in ["", "spark 1", "effect x", "effect"] {
        assert_eq!(Key::parse(bad), None, "{bad:?}");
    }
    let text = "fav effect 50\nfav skill 186\nnonsense\nrecent model 500\nrecent effect 50\n";
    let mut b = Browse::from_text(text);
    assert!(b.favourites.contains(&Key::Skill(186)) && b.favourites.contains(&effect(50)));
    assert_eq!(b.recent, [Key::Entry(EffectKind::Model, 500), effect(50)]);
    assert_eq!(Browse::from_text(&b.to_text()).to_text(), b.to_text());
    b.played(effect(50));
    assert_eq!(b.recent.front(), Some(&effect(50)));
    assert_eq!(b.recent.len(), 2, "once each");
    for id in 0..30 {
        b.played(effect(1000 + id));
    }
    assert_eq!(b.recent.len(), RECENT);
    assert_eq!(b.recent.front(), Some(&effect(1029)));
    b.toggle(effect(50));
    assert!(!b.favourites.contains(&effect(50)));
    // History: a, b, c; back twice; a new pick drops b and c.
    assert_eq!(b.can_go(), (false, false));
    for id in [1, 2, 3] {
        b.selected(effect(id));
    }
    b.selected(effect(3));
    assert_eq!(b.can_go(), (true, false));
    assert_eq!(b.go(-1), Some(effect(2)));
    assert_eq!(b.go(-1), Some(effect(1)));
    assert_eq!(b.go(-1), None);
    assert_eq!(b.go(1), Some(effect(2)));
    b.selected(effect(2));
    assert_eq!(
        b.can_go(),
        (true, true),
        "re-noting the place moves nothing"
    );
    b.selected(effect(9));
    assert_eq!(b.can_go(), (true, false));
    assert_eq!(b.go(-1), Some(effect(2)));
}

/// The Skills tab: rows by name or id, the roles set, the timeline lines.
#[test]
#[allow(clippy::assert_is_empty, reason = "test")]
fn the_skills_tab_finds_skills_and_shows_their_timeline() {
    use eden_client::effect_index::compose::{SkillListing, SkillShape, compose};
    let shape = |effects| SkillShape {
        activation: 1.0,
        effects,
        target: 5,
        flags: 0,
        aoe_range: 0.0,
    };
    let index = EffectIndex::build([], [], [])
        .with_skills([
            SkillListing {
                icon: 0,
                id: 186,
                profession: 6,
                shape: shape([355, 332, 0, 0, 344, 0]),
            },
            SkillListing {
                icon: 0,
                id: 884,
                profession: 6,
                shape: shape([10, 0, 11, 0, 0, 0]),
            },
            SkillListing {
                icon: 0,
                id: 5,
                profession: 1,
                shape: shape([0; 6]),
            },
        ])
        .with_skill_names(
            [
                (186, "Fireball".to_owned()),
                (884, "Searing Flames".to_owned()),
            ]
            .into(),
        );
    assert_eq!(
        index.skills().len(),
        2,
        "a skill with no effect word is left out"
    );
    let ids = |q: &str| -> Vec<u32> {
        skills_tab::rows(&index, &Query::parse(q))
            .into_iter()
            .map(|at| index.skills()[at].id)
            .collect()
    };
    assert_eq!(ids(""), [186, 884]);
    assert_eq!(ids("fire"), [186]);
    assert_eq!(ids("s884"), [884]);
    assert_eq!(ids("18"), [186]);
    assert!(ids("m1").is_empty());
    assert_eq!(
        skills_tab::cells(&index, 0),
        ["186", "Fireball", "E", "1.00", "co cb p1"].map(String::from)
    );
    let c = compose(&index.skills()[0].shape, 500.0, &[]);
    let lines = skills_tab::timeline_lines(&c);
    assert_eq!(lines[0], " 0.00 s caster overhead 355 0x163");
    assert_eq!(lines[2], " 1.00 s projectile 1    344 0x158");
    assert_eq!(lines[3], "target at 500, flight 0.50 s, hit 1.50 s");
}

/// The window's size goes to the list and the right column: no cap past
/// the starting size, a floor under it.
#[test]
fn the_layout_grows_with_the_window() {
    let footer = 30.0;
    let start = Layout::of(WIDTH, LIST_HEIGHT + footer, footer);
    assert_eq!(start, Layout::default());
    assert_eq!(start.columns(), COLUMNS.map(|(_, w)| w));
    let big = Layout::of(WIDTH + 1000.0, 1800.0, footer);
    assert!((big.list_height - (1800.0 - footer)).abs() < 1e-3);
    assert!((Layout::right(700.0) - 700.0).abs() < 1e-3);
    assert!((Layout::right(10.0) - inspector::WIDTH).abs() < 1e-3);
    assert!((big.columns()[6] - (COLUMNS[6].1 + 500.0)).abs() < 1e-3);
    let small = Layout::of(100.0, 10.0, footer);
    assert!((small.list_height - MIN_LIST_HEIGHT).abs() < 1e-3);
    assert!(small.extra.abs() < 1e-3);
}

/// The open window keeps its size, on both tabs, with rows to scroll and a
/// row selected.
///
/// Fails when `footer_height` is a point short (the window grows by it every
/// frame) or `WIDTH` is 860.
#[test]
fn the_window_keeps_its_size() {
    use eden_client::effect_index::compose::{SkillListing, SkillShape};
    let skill = |id| SkillListing {
        icon: 0,
        id,
        profession: 6,
        shape: SkillShape {
            activation: 1.0,
            effects: [355, 332, 0, 0, 344, 0],
            target: 5,
            flags: 0,
            aoe_range: 0.0,
        },
    };
    for skills_tab in [false, true] {
        let index = EffectIndex::build((0..200).map(|id| (id, 100 + id, 0)), [], [])
            .with_skills((1..200).map(skill));
        let mut window = EffectsWindow {
            index: IndexState::Ready(index),
            browse: browse::Browse::from_text(""),
            skills_tab,
            selected: Some(3),
            skill_selected: Some(3),
            ..EffectsWindow::default()
        };
        let list = crate::map_view::list::MapList::new();
        let ctx = egui::Context::default();
        let mut sizes = Vec::new();
        // A window that grows a point a frame shows it at once.
        for _ in 0..20 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(2560.0, 1440.0),
                )),
                ..egui::RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| window.show(ui, true, &list));
            output.textures_delta.clear();
            sizes.push(ctx.globally_used_rect().size());
        }
        // The frame's margins and lines come on top.
        assert!(
            (0.0..20.0).contains(&(sizes[2].x - WIDTH)),
            "skills tab {skills_tab}: opened at {:?}",
            sizes[2]
        );
        for size in &sizes[2..] {
            assert!(
                (*size - sizes[2]).length() < 0.1,
                "skills tab {skills_tab}: opened at {:?}, now {size:?}",
                sizes[2]
            );
        }
    }
}

/// The kept rows are those a new search finds, after each thing they depend on
/// changed (one at a time, or another would hide it); and are kept while
/// nothing did.
///
/// Fails when a field of `RowsFor` is left out, or `rows` is kept in
/// `set_index`.
#[test]
fn the_kept_rows_follow_every_cause() {
    use eden_client::effect_index::compose::{SkillListing, SkillShape};
    let skill = |id| SkillListing {
        icon: 0,
        id,
        profession: 6,
        shape: SkillShape {
            activation: 1.0,
            effects: [1, 0, 0, 0, 0, 0],
            target: 5,
            flags: 0,
            aoe_range: 0.0,
        },
    };
    let index = EffectIndex::build(
        [(0, 0, 0), (1, 300, 0), (2, 100, 0), (3, 200, 0)],
        [(0, 50, 0)],
        [(SkillId(9), [3, 0, 0, 0, 0, 0])],
    )
    .with_skills([skill(9), skill(12)]);
    let mut window = EffectsWindow {
        index: IndexState::Ready(index.clone()),
        browse: browse::Browse::from_text("fav effect 2\nfav skill 12\n"),
        ..EffectsWindow::default()
    };
    // (kind, id) of the rows, asked twice: the second time they are kept.
    let ids = |window: &mut EffectsWindow, search: &str| -> Vec<u32> {
        let query = Query::parse(search);
        let rows = window.rows(&query);
        assert!(Rc::ptr_eq(&rows, &window.rows(&query)), "kept");
        let IndexState::Ready(index) = &window.index else {
            return Vec::new();
        };
        let id = |&at: &usize| {
            if window.skills_tab {
                index.skills()[at].id
            } else {
                index.entries()[at].id
            }
        };
        rows.iter().map(id).collect()
    };
    assert_eq!(ids(&mut window, ""), [1, 2, 3, 0]);
    assert_eq!(ids(&mut window, "2"), [2, 3], "the query (id 2, file 200)");
    assert_eq!(ids(&mut window, ""), [1, 2, 3, 0]);
    window.kind = KindFilter::Only(EffectKind::Aura);
    assert_eq!(ids(&mut window, ""), [0], "the kind");
    window.kind = KindFilter::All;
    assert_eq!(ids(&mut window, ""), [1, 2, 3, 0]);
    window.used_by = UsedBy::Skill;
    assert_eq!(ids(&mut window, ""), [3], "used by");
    window.used_by = UsedBy::Any;
    window.sort = Some((3, false));
    assert_eq!(ids(&mut window, ""), [0, 2, 3, 1], "the sort");
    window.sort = Some((3, true));
    assert_eq!(ids(&mut window, ""), [1, 3, 2, 0], "its direction");
    window.sort = None;
    window.browse.only_favourites = true;
    assert_eq!(ids(&mut window, ""), [2], "favourites only");
    window
        .browse
        .favourites
        .insert(browse::Key::Entry(EffectKind::Effect, 1));
    assert_eq!(ids(&mut window, ""), [1, 2], "another favourite");
    window.skills_tab = true;
    assert_eq!(ids(&mut window, ""), [12], "the tab");
    window.browse.only_favourites = false;
    assert_eq!(ids(&mut window, ""), [9, 12]);
    window.skills_tab = false;
    // The census adds a model row.
    assert_eq!(ids(&mut window, "").len(), 4);
    let uses = Uses {
        items: [(500, vec!["Fiery Staff".to_owned()])].into(),
        emitters: [(
            500,
            eden_client::effect_index::Emitters {
                clouds: 2,
                ..Default::default()
            },
        )]
        .into(),
        ..Uses::default()
    };
    window.set_index(IndexState::Ready(index.with_uses(uses)));
    assert_eq!(ids(&mut window, "").len(), 5, "the uses arrived");
}

/// The explorer's exit: which one shows, and what an Esc does.
#[test]
fn the_explorer_exit_and_its_escape() {
    use super::super::exit_bar::{ARM_SECONDS, EscapeVerdict, ExitKind, kind, on_escape};
    assert_eq!(kind(true, true, false), Some(ExitKind::BackToGame));
    assert_eq!(
        kind(true, false, false),
        None,
        "a session's own view has none"
    );
    assert_eq!(kind(false, false, true), Some(ExitKind::ExitExplorer));
    assert_eq!(
        kind(false, false, false),
        None,
        "a single map viewer has none"
    );
    assert_eq!(ExitKind::BackToGame.label(), "Back to game");
    assert_eq!(
        on_escape(ExitKind::BackToGame, None, 5.0),
        EscapeVerdict::Exit
    );
    assert_eq!(
        on_escape(ExitKind::ExitExplorer, None, 5.0),
        EscapeVerdict::Arm
    );
    assert_eq!(
        on_escape(ExitKind::ExitExplorer, Some(4.0), 5.0),
        EscapeVerdict::Exit
    );
    let late = 5.0 + ARM_SECONDS + 0.1;
    assert_eq!(
        on_escape(ExitKind::ExitExplorer, Some(5.0), late),
        EscapeVerdict::Arm
    );
}

/// A held Esc (the phone's Back is one too) is one press for the explorer's
/// exit, however long it repeats; let go and pressed again it is the second.
#[test]
fn a_held_escape_is_one_press_for_the_explorer_s_exit() {
    use super::super::exit_bar::escape_pressed;
    let ctx = egui::Context::default();
    let mut presses = 0;
    let mut frame = |pressed: &[bool]| {
        let events = pressed
            .iter()
            .map(|&pressed| egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect();
        let input = egui::RawInput {
            events,
            ..egui::RawInput::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            presses += u32::from(ui.input(escape_pressed));
        });
        output.textures_delta.clear();
        presses
    };
    assert_eq!(frame(&[true]), 1);
    assert_eq!(frame(&[true, true]), 1, "held");
    assert_eq!(frame(&[]), 1);
    assert_eq!(frame(&[true]), 1, "still held");
    assert_eq!(frame(&[false]), 1, "let go");
    assert_eq!(frame(&[true]), 2, "the second press");
}

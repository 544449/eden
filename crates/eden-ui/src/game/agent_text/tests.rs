//! The name tag frames: the bound rect's centring and clamp, the upward stacking, the frame
//! lifecycle and the click.

#![allow(clippy::float_cmp, reason = "the cases' rects are exact in f32")]

use std::collections::BTreeMap;
use std::sync::Arc;

use eden_client::agent_model::AgentKind;
use eden_client::agent_text::names::synthetic_name;
use eden_client::agent_text::{NAME_EFFECTS, NameEvent, NameMessage, TagState};
use eden_client::chat::WireSink;
use eden_client::ui_strings::{Landed, StringKey, UiText, WireHandle, WireText};

use super::*;
use crate::game::scale::{ScaleInputs, UiScale, UiScaleLevel};
use crate::game::tree::input::GameInput;
use crate::game::ui_art::RichText;

/// The view the placement tests use, frame units.
const VIEW: [Unit; 2] = [800.0, 600.0];

#[test]
fn the_bound_rect_is_centred_on_the_point_and_kept_inside_the_sides() {
    let (rect, position) = bind_rect([400.0, 300.0], [40.0, 20.0], VIEW);
    assert_eq!(
        rect,
        UpRect {
            l: 380.0,
            b: 290.0,
            r: 420.0,
            t: 310.0
        }
    );
    assert_eq!(position, [380.0, 290.0]);
    // Past the right side: moved left to end 1 inside it.
    let (right, _) = bind_rect([795.0, 300.0], [40.0, 20.0], VIEW);
    assert_eq!((right.l, right.r), (759.0, 799.0));
    // Past the left side: moved right to start at 1.
    let (left, at) = bind_rect([5.0, 300.0], [40.0, 20.0], VIEW);
    assert_eq!((left.l, left.r, at[0]), (1.0, 41.0, 1.0));
    // No vertical clamp for the name tag.
    let (low, _) = bind_rect([400.0, 2.0], [40.0, 20.0], VIEW);
    assert_eq!(low.b, -8.0);
}

#[test]
fn the_frame_is_the_name_plus_two_wide_and_one_tall_capped_at_400() {
    assert_eq!(frame_size([50.0, 12.0]), [52.0, 13.0]);
    assert_eq!(frame_size([500.0, 12.0]), [402.0, 13.0]);
}

fn tag(x: Unit, y: Unit) -> Avoiding {
    let (rect, position) = bind_rect([x, y], [40.0, 20.0], VIEW);
    Avoiding { rect, position }
}

#[test]
fn overlapping_tags_stack_upward_from_the_lowest() {
    // The first registered is higher; the lower one is placed first and the
    // higher one moves up onto it.
    let mut tags = [tag(400.0, 305.0), tag(400.0, 300.0)];
    let order = avoid(&mut tags);
    assert_eq!(order, [1, 0], "bottom first");
    assert_eq!(tags[1].rect.b, 290.0, "the lowest stays");
    assert_eq!(tags[0].rect.b, tags[1].rect.t, "pushed onto it");
    assert_eq!(tags[0].position[1], 310.0);
    assert_eq!(tags[0].rect.t - tags[0].rect.b, 20.0, "same height");
    // Apart in x: untouched.
    let mut apart = [tag(100.0, 300.0), tag(400.0, 300.0)];
    avoid(&mut apart);
    assert_eq!(apart[0].rect.b, 290.0);
    assert_eq!(apart[1].rect.b, 290.0);
    // Touching edges do not overlap (`max < min`).
    let mut touching = [tag(400.0, 300.0), tag(400.0, 320.0)];
    avoid(&mut touching);
    assert_eq!(touching[1].rect.b, 310.0);
}

#[test]
fn a_tag_over_two_others_ends_on_the_higher_and_no_overlap_remains() {
    // A and B side by side (touching, B a little higher), C across both.
    let mut tags = [tag(380.0, 300.0), tag(420.0, 302.0), tag(400.0, 304.0)];
    let order = avoid(&mut tags);
    assert_eq!(order, [0, 1, 2]);
    assert_eq!(tags[1].rect.b, 292.0, "B only touches A");
    assert_eq!(tags[2].rect.b, tags[1].rect.t.max(tags[0].rect.t));
    for i in 0..3 {
        for j in 0..i {
            let (n, o) = (tags[order[i]].rect, tags[order[j]].rect);
            let both = n.l.max(o.l) < n.r.min(o.r) && n.b.max(o.b) < n.t.min(o.t);
            assert!(!both, "{i} overlaps {j}");
        }
    }
}

#[test]
fn equal_centres_keep_their_registration_order() {
    let mut tags = [tag(400.0, 300.0), tag(400.0, 300.0)];
    assert_eq!(avoid(&mut tags), [0, 1]);
    assert_eq!(tags[1].rect.b, tags[0].rect.t);
}

#[test]
fn a_zero_alpha_colour_leaves_the_style_colour() {
    assert_eq!(text_colour(0x0011_2233), None);
    assert_eq!(text_colour(0xC0FF_0000), Some([0xFF, 0, 0, 0xC0]));
}

/// Hands out handles and records releases.
#[derive(Default)]
struct Sink {
    next: u64,
    released: Vec<WireHandle>,
}

impl WireSink for Sink {
    fn submit(&mut self, _text: WireText) -> WireHandle {
        self.next = self.next.wrapping_add(1);
        WireHandle(self.next)
    }

    fn release(&mut self, handle: WireHandle) {
        self.released.push(handle);
    }
}

fn scale() -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &crate::game::test_support::heights(),
        [800, 600],
    )
}

/// Every glyph 5 wide, cell 12, for every face at language 0.
fn res() -> Resources {
    res_at(&scale())
}

/// [`res`] at `scale`'s text step.
fn res_at(scale: &UiScale) -> Resources {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces_at(&mut res, scale.text_step(), 12);
    res
}

fn land(res: &mut Resources, handle: WireHandle) {
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key: StringKey::Wire(handle),
        epoch,
        result: Ok(Arc::new(UiText::from_rich(RichText::plain("Gwen")))),
    });
}

fn name() -> WireText {
    synthetic_name(&AgentKind::Npc { model_file_id: 9 }).expect("valid")
}

fn message(agent: u32, state: TagState, clickable: bool) -> NameMessage {
    NameMessage {
        agent,
        backing: clickable,
        clickable,
        name: name(),
        state,
        colour: 0xFF00_FF00,
        style: 0,
        effects: NAME_EFFECTS,
    }
}

fn centre() -> BTreeMap<u32, TagInput> {
    BTreeMap::from([(
        7,
        TagInput {
            ndc: Some([0.0, 0.0]),
            opacity: 0.8,
        },
    )])
}

/// Agent 7's tag shown at `scale`: asked for by the first placement, its name
/// landed, shown by the second.
fn shown_tag_at(
    scale: UiScale,
    state: TagState,
    clickable: bool,
) -> (Tree, Resources, Sink, AgentNames, FrameId) {
    let (mut tree, mut res, mut sink) = (Tree::new(scale), res_at(&scale), Sink::default());
    let mut names = AgentNames::default();
    names.apply(
        &mut tree,
        &mut sink,
        NameEvent::Show(message(7, state, clickable)),
    );
    names.place(&mut tree, &mut res, &centre());
    land(&mut res, WireHandle(1));
    names.place(&mut tree, &mut res, &centre());
    let frame = names.frame(7).expect("a frame");
    (tree, res, sink, names, frame)
}

/// [`shown_tag_at`] the [`scale`].
fn shown_tag(state: TagState, clickable: bool) -> (Tree, Resources, Sink, AgentNames, FrameId) {
    shown_tag_at(scale(), state, clickable)
}

/// A 32 × 32 white image as `file_id`.
fn insert_art(res: &mut Resources, file_id: u32) {
    res.insert_image(crate::game::UiImage {
        file_id,
        width: 32,
        height: 32,
        rgba: Arc::from(vec![255_u8; 32 * 32 * 4]),
    });
}

/// The device bounds of what a frame draws with `file_id`'s texture.
fn art_bounds(tree: &mut Tree, res: &mut Resources, file_id: u32) -> Option<[f32; 4]> {
    let (tex, _) = res.image(file_id).expect("inserted");
    let drawn = tree.frame(res);
    let v: Vec<_> = drawn
        .draws
        .iter()
        .filter(|d| d.mesh.texture_id == tex.texture_id())
        .flat_map(|d| d.mesh.vertices.iter().map(|v| v.pos))
        .collect();
    (!v.is_empty()).then(|| {
        let f =
            |g: fn(&egui::Pos2) -> f32, m: fn(f32, f32) -> f32, s: f32| v.iter().map(g).fold(s, m);
        [
            f(|p| p.x, f32::min, f32::INFINITY),
            f(|p| p.y, f32::min, f32::INFINITY),
            f(|p| p.x, f32::max, f32::NEG_INFINITY),
            f(|p| p.y, f32::max, f32::NEG_INFINITY),
        ]
    })
}

#[test]
fn a_tag_shows_once_its_name_lands_and_is_centred_on_its_anchor() {
    let (mut tree, mut res, mut sink) = (Tree::new(scale()), res(), Sink::default());
    let mut names = AgentNames::default();
    names.apply(
        &mut tree,
        &mut sink,
        NameEvent::Show(message(7, TagState::Hovered, true)),
    );
    let frame = names.frame(7).expect("a frame");
    assert_eq!(tree.layer(frame), -6);
    assert_eq!(tree.code(frame), Some(CHILD_ID_BASE + 7));
    names.place(&mut tree, &mut res, &centre());
    assert!(!tree.visible(frame), "the name has not landed");
    land(&mut res, WireHandle(1));
    names.place(&mut tree, &mut res, &centre());
    assert!(tree.visible(frame));
    let rect = tree.rect(frame).expect("rect");
    let tag = tree.control_mut::<NameTag>(frame).expect("tag");
    assert!((tag.opacity() - 0.8).abs() < 1e-6);
    let name = tag.name;
    assert_eq!([rect.w, rect.h], frame_size(name));
    let root = tree.rect(tree.root()).expect("root");
    // Centred in x on the view's middle: the bound rect is 1 wider.
    let mid = [root.w * 0.5, root.h * 0.5];
    assert!(
        (rect.x + f32::midpoint(name[0], BIND_PAD) - mid[0]).abs() < 1e-3,
        "{rect:?}"
    );
    // Its bound rect is centred on the middle (y-up); the frame sits 1 lower.
    let bottom = root.h - (rect.y + rect.h);
    let want = mid[1] - f32::midpoint(name[1], BIND_PAD) - FRAME_PAD_H;
    assert!((bottom - want).abs() < 1e-3, "{rect:?}");
    // Off screen: hidden.
    let off = BTreeMap::from([(
        7,
        TagInput {
            ndc: None,
            opacity: 1.0,
        },
    )]);
    names.place(&mut tree, &mut res, &off);
    assert!(!tree.visible(frame));
}

/// A tag that stands still or only moves leaves the tree's layout alone.
///
/// Fails when `place` uses `set_rect`: a pass is counted.
#[test]
fn placing_a_tag_again_makes_no_layout_pass() {
    let (mut tree, mut res, _, mut names, frame) = shown_tag(TagState::Hovered, true);
    assert!(tree.visible(frame));
    tree.settle_layout();
    let (passes, first) = (tree.layout_passes(), tree.rect(frame));
    names.place(&mut tree, &mut res, &centre());
    tree.settle_layout();
    assert_eq!(tree.layout_passes(), passes, "standing still");
    let mut moved = centre();
    moved.get_mut(&7).expect("the tag").ndc = Some([0.25, 0.25]);
    names.place(&mut tree, &mut res, &moved);
    tree.settle_layout();
    assert_eq!(tree.layout_passes(), passes, "moved");
    assert_ne!(tree.rect(frame), first);
}

#[test]
fn an_update_takes_the_new_look_and_releases_the_old_name_and_a_hide_removes_the_frame() {
    let (mut tree, mut sink) = (Tree::new(scale()), Sink::default());
    let mut names = AgentNames::default();
    names.apply(
        &mut tree,
        &mut sink,
        NameEvent::Show(message(7, TagState::Hovered, true)),
    );
    let frame = names.frame(7).expect("a frame");
    names.apply(
        &mut tree,
        &mut sink,
        NameEvent::Update(message(7, TagState::Plain, false)),
    );
    assert_eq!(tree.layer(frame), -8);
    assert!(
        !tree.mouse_enabled(frame),
        "not clickable: out of the hit test"
    );
    assert_eq!(sink.released, [WireHandle(1)]);
    names.apply(
        &mut tree,
        &mut sink,
        NameEvent::Update(message(9, TagState::Plain, true)),
    );
    assert!(
        names.frame(9).is_none(),
        "an update without a frame is dropped"
    );
    names.apply(&mut tree, &mut sink, NameEvent::Hide(7));
    assert!(names.is_empty());
    assert!(tree.rect(frame).is_none(), "removed");
    assert_eq!(sink.released, [WireHandle(1), WireHandle(2)]);
}

/// A tag checks the clickable flag itself, so a press that reaches a non-clickable tag (the mouse
/// flag aside) posts nothing.
#[test]
fn the_tag_posts_only_while_clickable() {
    let scale = scale();
    let view = FrameView::new(FrameId(1), Rect::new(0.0, 0.0, 10.0, 10.0), &scale);
    let press = |double| ButtonEvent {
        button: MouseButton::Primary,
        pressed: true,
        pos: [1.0, 1.0],
        inside: true,
        double,
    };
    let mut plain = NameTag::new(&message(7, TagState::Plain, false), WireHandle(1));
    assert_eq!(plain.button(&view, press(false)), None);
    let mut clickable = NameTag::new(&message(7, TagState::Plain, true), WireHandle(1));
    assert_eq!(
        clickable.button(&view, press(true)),
        Some(Notify::ClickAgent {
            agent: 7,
            double: true
        })
    );
    let right = ButtonEvent {
        button: MouseButton::Secondary,
        ..press(false)
    };
    assert_eq!(clickable.button(&view, right), None);
    assert_eq!(clickable.event(&view, FrameEvent::Enter), None);
}

#[test]
fn a_press_on_a_clickable_tag_selects_its_agent_and_a_plain_one_lets_it_through() {
    let (mut tree, _, mut sink, mut names, frame) = shown_tag(TagState::Plain, true);
    let rect = tree.scale().to_device(tree.rect(frame).expect("rect"));
    let at = [rect.x + rect.w * 0.5, rect.y + rect.h * 0.5];
    assert!(tree.wants_pointer(at));
    let press = tree.input(GameInput::PointerButton {
        pos: at,
        primary: true,
        pressed: true,
    });
    assert_eq!(
        press,
        [Notify::ClickAgent {
            agent: 7,
            double: false
        }]
    );
    let _ = tree.input(GameInput::PointerButton {
        pos: at,
        primary: true,
        pressed: false,
    });
    names.apply(
        &mut tree,
        &mut sink,
        NameEvent::Update(message(7, TagState::Plain, false)),
    );
    assert!(!tree.wants_pointer(at), "the click reaches the world");
    // `close` hands every name back.
    names.close(&mut tree, &mut sink);
    assert!(names.is_empty());
    assert_eq!(sink.released.len(), 2);
}

/// A moving agent's tag is hit where it was last placed, the rect on
/// screen: the game layer takes a frame's presses before that frame places
/// the tags again. Once the next placement moves it, the old spot lets the
/// press through and the new one takes it.
#[test]
fn a_moving_tag_takes_the_press_where_it_was_drawn() {
    let (mut tree, mut res, _, mut names, _) = shown_tag(TagState::Plain, true);
    let centre_of = |tree: &Tree, names: &AgentNames| {
        let frame = names.frame(7).expect("a frame");
        let rect = tree.scale().to_device(tree.rect(frame).expect("rect"));
        [rect.x + rect.w * 0.5, rect.y + rect.h * 0.5]
    };
    let drawn = centre_of(&tree, &names);
    let press = |tree: &mut Tree, pos| {
        let notifies = tree.input(GameInput::PointerButton {
            pos,
            primary: true,
            pressed: true,
        });
        let _ = tree.input(GameInput::PointerButton {
            pos,
            primary: true,
            pressed: false,
        });
        notifies
    };
    let clicked = [Notify::ClickAgent {
        agent: 7,
        double: false,
    }];
    assert_eq!(press(&mut tree, drawn), clicked, "the drawn rect");
    // The next frame's placement: the agent ran a quarter screen right.
    let moved = BTreeMap::from([(
        7,
        TagInput {
            ndc: Some([0.5, 0.0]),
            opacity: 0.8,
        },
    )]);
    names.place(&mut tree, &mut res, &moved);
    let now = centre_of(&tree, &names);
    assert!(!tree.wants_pointer(drawn), "the old spot lets it through");
    assert_eq!(press(&mut tree, now), clicked, "the new rect");
}

/// A clickable tag takes the press but not the wheel, so the wheel over it reaches the game view's
/// camera.
#[test]
fn the_wheel_passes_a_clickable_tag_to_the_world() {
    let (mut tree, _, _, _, frame) = shown_tag(TagState::Plain, true);
    let rect = tree.scale().to_device(tree.rect(frame).expect("rect"));
    let at = [rect.x + rect.w * 0.5, rect.y + rect.h * 0.5];
    assert!(tree.wants_pointer(at), "the press is the tag's");
    assert!(!tree.wants_wheel(at), "the wheel is the world's");
    assert!(
        tree.input(GameInput::Wheel {
            pos: at,
            delta: 1.0
        })
        .is_empty(),
        "the tag uses no wheel"
    );
}

/// A right or middle press over a
/// clickable tag is the game view's (the camera orbits / zooms), and the
/// tree holds it as a look; a left press there still selects. Over empty
/// world the same, and over an ordinary window. Fails when the default of
/// `Control::takes_other_buttons` is true: the right press is then the tag's.
#[test]
fn a_right_or_middle_drag_over_a_tag_is_the_cameras() {
    use super::super::{FrameSpec, MouseButton, Rect};
    use crate::game::widgets::window_frame::{Window, style};
    let (mut tree, _, _, _, frame) = shown_tag(TagState::Plain, true);
    let rect = tree.scale().to_device(tree.rect(frame).expect("rect"));
    let at = [rect.x + rect.w * 0.5, rect.y + rect.h * 0.5];
    for button in [MouseButton::Secondary, MouseButton::Middle] {
        assert!(!tree.wants_press(at, button), "{button:?} is the world's");
        let notes = tree.input(GameInput::Button {
            pos: at,
            button,
            pressed: true,
        });
        assert!(notes.is_empty(), "{button:?}: no select");
        assert!(tree.look_point().is_some(), "{button:?}: a look");
        let _ = tree.input(GameInput::Button {
            pos: at,
            button,
            pressed: false,
        });
        assert!(tree.look_point().is_none());
    }
    assert!(
        tree.wants_press(at, MouseButton::Primary),
        "left: the tag's"
    );
    let press = tree.input(GameInput::PointerButton {
        pos: at,
        primary: true,
        pressed: true,
    });
    assert_eq!(
        press,
        [Notify::ClickAgent {
            agent: 7,
            double: false
        }]
    );
    let _ = tree.input(GameInput::PointerButton {
        pos: at,
        primary: true,
        pressed: false,
    });
    // Empty world: the camera's.
    assert!(!tree.wants_press([5.0, 5.0], MouseButton::Secondary));
    // A window lets a right press through.
    let root = tree.root();
    let win = tree.add(
        root,
        FrameSpec::new(
            Rect::new(0.0, 0.0, 200.0, 200.0),
            Box::new(Window::new(
                crate::game::ui_art::RichText::from_text("W"),
                crate::game::TextSource::Runtime,
                style::CAPTION,
                [0; 4],
            )),
        ),
    );
    let w = tree.scale().to_device(tree.rect(win).expect("rect"));
    let inside = [w.x + w.w * 0.5, w.y + w.h * 0.5];
    assert!(!tree.wants_press(inside, MouseButton::Secondary));
    assert!(tree.wants_press(inside, MouseButton::Primary));
}

/// Far overlapping tags: two tags on one anchor are pushed apart by the avoidance pass, off their
/// models; the pointer on the upper one makes THAT agent the tag hover, the lower one its own, and
/// a plain (non-clickable) tag its own too, out of the hit test (OURS,
/// [`AgentNames::hovered_agent`]). Catches the hover read from the wrong tag or not at all.
#[test]
fn the_pointer_on_the_upper_of_two_pushed_apart_tags_hovers_that_agent() {
    let (mut tree, mut res, mut sink) = (Tree::new(scale()), res(), Sink::default());
    let mut names = AgentNames::default();
    for agent in [7, 9] {
        names.apply(
            &mut tree,
            &mut sink,
            NameEvent::Show(message(agent, TagState::Plain, true)),
        );
    }
    let both = |ndc| {
        BTreeMap::from([7, 9].map(|agent| {
            (
                agent,
                TagInput {
                    ndc: Some(ndc),
                    opacity: 1.0,
                },
            )
        }))
    };
    names.place(&mut tree, &mut res, &both([0.0, 0.0]));
    land(&mut res, WireHandle(1));
    land(&mut res, WireHandle(2));
    names.place(&mut tree, &mut res, &both([0.0, 0.0]));
    let rect = |tree: &Tree, names: &AgentNames, agent| {
        let frame = names.frame(agent).expect("a frame");
        tree.scale().to_device(tree.rect(frame).expect("rect"))
    };
    let (seven, nine) = (rect(&tree, &names, 7), rect(&tree, &names, 9));
    assert!(
        seven.y + seven.h <= nine.y || nine.y + nine.h <= seven.y,
        "pushed apart: {seven:?} {nine:?}"
    );
    let ((upper, top), (lower, bottom)) = if seven.y < nine.y {
        ((7, seven), (9, nine))
    } else {
        ((9, nine), (7, seven))
    };
    let centre = |r: crate::game::scale::DeviceRect| [r.x + r.w * 0.5, r.y + r.h * 0.5];
    assert_eq!(names.hovered_agent(&mut tree), None, "no pointer yet");
    let _ = tree.input(GameInput::PointerMoved(centre(top)));
    assert_eq!(names.hovered_agent(&mut tree), Some(upper));
    let _ = tree.input(GameInput::PointerMoved(centre(bottom)));
    assert_eq!(names.hovered_agent(&mut tree), Some(lower));
    // A tag made plain (transient-only, not clickable) is still hovered.
    names.apply(
        &mut tree,
        &mut sink,
        NameEvent::Update(message(lower, TagState::Plain, false)),
    );
    let _ = tree.input(GameInput::PointerMoved([0.0, 0.0]));
    assert_eq!(names.hovered_agent(&mut tree), None, "off every tag");
    let _ = tree.input(GameInput::PointerMoved(centre(bottom)));
    assert_eq!(names.hovered_agent(&mut tree), Some(lower));
}

/// The pointer entering an UNHOVERED tag at any edge of its drawn rect hovers
/// it, at interface size Normal and Level 4, for a clickable tag and a
/// transient-only (not clickable) one. Catches a tag that hovers only near its
/// centre (the world pick's area) or only once already hovered: the transient
/// tag not hovered at all, or a hit rect smaller than the drawn one, or the
/// hover lost when the tag becomes clickable under a still pointer.
#[test]
fn the_pointer_at_any_edge_of_an_unhovered_tag_hovers_it() {
    for level in [UiScaleLevel::Normal, UiScaleLevel::Level4] {
        for clickable in [true, false] {
            let scale = UiScale::new(
                ScaleInputs::desktop(level),
                &crate::game::test_support::heights(),
                [800, 600],
            );
            let (mut tree, _, mut sink, mut names, frame) =
                shown_tag_at(scale, TagState::Plain, clickable);
            let r = tree.scale().to_device(tree.rect(frame).expect("rect"));
            assert!(r.w > 4.0 && r.h > 4.0, "{level:?}: {r:?}");
            let (mid_x, mid_y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
            let edges = [
                ("left", [r.x + 1.0, mid_y]),
                ("right", [r.x + r.w - 1.0, mid_y]),
                ("top", [mid_x, r.y + 1.0]),
                ("bottom", [mid_x, r.y + r.h - 1.0]),
                ("top-left", [r.x + 1.0, r.y + 1.0]),
                ("bottom-right", [r.x + r.w - 1.0, r.y + r.h - 1.0]),
            ];
            for (edge, at) in edges {
                let _ = tree.input(GameInput::PointerMoved([0.0, 0.0]));
                assert_eq!(names.hovered_agent(&mut tree), None, "{level:?}: off");
                let _ = tree.input(GameInput::PointerMoved(at));
                assert_eq!(
                    names.hovered_agent(&mut tree),
                    Some(7),
                    "{level:?} clickable {clickable}: the {edge} edge {at:?} of {r:?}"
                );
            }
            // The hover makes a transient tag clickable before the pointer
            // moves again: still its hover.
            names.apply(
                &mut tree,
                &mut sink,
                NameEvent::Update(message(7, TagState::Hovered, true)),
            );
            assert_eq!(
                names.hovered_agent(&mut tree),
                Some(7),
                "{level:?}: made clickable"
            );
        }
    }
}

/// A title widens the frame to the wider line and adds its height and `5`.
#[test]
fn a_title_grows_the_frame_by_itself_and_five() {
    assert_eq!(frame_size_titled([50.0, 12.0], None), [52.0, 13.0]);
    assert_eq!(
        frame_size_titled([50.0, 12.0], Some([80.0, 10.0])),
        [82.0, 12.0 + 10.0 + 5.0 + 1.0]
    );
    assert_eq!(
        frame_size_titled([500.0, 12.0], Some([80.0, 10.0]))[0],
        402.0
    );
}

/// The hit test: the whole frame without a title, else the name line (the top, top-down) with 10 of
/// slack.
#[test]
fn a_titled_tag_hits_only_on_its_name_line() {
    let name = [50.0, 12.0];
    assert!(name_hit([1.0, 26.0], name, false));
    assert!(
        !name_hit([1.0, 26.0], name, true),
        "the title, under the name"
    );
    assert!(name_hit([1.0, 5.0], name, true), "the name");
    assert!(!name_hit([70.0, 5.0], name, true), "past the name");
}

/// A title keeps its text in the sink while set, the same title again submits nothing, a new one
/// releases the old, the placed frame is the titled size grown downward (the y-up position is
/// lowered by `frame h − name h`) with the name line kept on the anchor, and the hide releases
/// it.
#[test]
fn a_title_is_kept_placed_under_the_name_and_released() {
    let (mut tree, mut res, mut sink, mut names, frame) = shown_tag(TagState::Hovered, true);
    let plain = tree.rect(frame).expect("rect");
    names.set_title(&mut tree, &mut sink, 7, Some((name(), 0)));
    assert_eq!(sink.next, 2, "the title's text submitted");
    names.set_title(&mut tree, &mut sink, 7, Some((name(), 0)));
    assert_eq!(sink.next, 2, "the same title: nothing");
    // Until its text lands the tag keeps its plain size.
    names.place(&mut tree, &mut res, &centre());
    assert_eq!(tree.rect(frame), Some(plain));
    land(&mut res, WireHandle(2));
    names.place(&mut tree, &mut res, &centre());
    let titled = tree.rect(frame).expect("rect");
    let tag = tree.control_mut::<NameTag>(frame).expect("tag");
    assert!(tag.titled());
    let want = frame_size_titled(tag.name, tag.title_size);
    assert_eq!([titled.w, titled.h], want);
    assert!(titled.h > plain.h);
    // The frame grows downward: its top, the name line, stays.
    assert!((titled.y - plain.y).abs() < 1e-3, "the name line stays");
    names.set_title(&mut tree, &mut sink, 7, Some((name(), 0xFF00_0000)));
    assert_eq!(sink.released, [WireHandle(2)], "a new colour: re-set");
    names.set_title(&mut tree, &mut sink, 7, None);
    assert_eq!(sink.released, [WireHandle(2), WireHandle(3)]);
    names.set_title(&mut tree, &mut sink, 7, Some((name(), 0)));
    names.apply(&mut tree, &mut sink, NameEvent::Hide(7));
    assert_eq!(sink.released.len(), 4, "the name and the title");
}

/// A ground item's sections as title lines: each kept in the sink, shown
/// once every line lands, the stack as wide as its widest line and as tall
/// as the lines together; one line fewer re-sets them all; the hide
/// releases each. Fails on the height when only the first line is measured.
#[test]
#[allow(clippy::similar_names, reason = "fixture names")]
fn title_lines_stack_under_the_name() {
    let (mut tree, mut res, mut sink, mut names, frame) = shown_tag(TagState::Hovered, true);
    names.set_title(&mut tree, &mut sink, 7, Some((name(), 0)));
    // A text lands once asked for: placed, landed, placed.
    names.place(&mut tree, &mut res, &centre());
    land(&mut res, WireHandle(2));
    names.place(&mut tree, &mut res, &centre());
    let one = tree
        .control_mut::<NameTag>(frame)
        .and_then(|t| t.title_size)
        .expect("one line");
    let three = vec![(name(), 0xFF00_0001), (name(), 0xFF00_0002), (name(), 0)];
    names.set_title_lines(&mut tree, &mut sink, 7, three.clone());
    assert_eq!(sink.released, [WireHandle(2)]);
    assert_eq!(sink.next, 5, "three texts submitted");
    names.set_title_lines(&mut tree, &mut sink, 7, three);
    assert_eq!(sink.next, 5, "the same lines: nothing");
    names.place(&mut tree, &mut res, &centre());
    for h in 3..5 {
        land(&mut res, WireHandle(h));
    }
    names.place(&mut tree, &mut res, &centre());
    assert_eq!(
        tree.control_mut::<NameTag>(frame)
            .and_then(|t| t.title_size),
        None,
        "a line still to land"
    );
    land(&mut res, WireHandle(5));
    names.place(&mut tree, &mut res, &centre());
    let stack = tree
        .control_mut::<NameTag>(frame)
        .and_then(|t| t.title_size)
        .expect("three lines");
    assert!((stack[0] - one[0]).abs() < 1e-3, "{stack:?}");
    assert!((stack[1] - 3.0 * one[1]).abs() < 1e-3, "{stack:?}");
    names.set_title_lines(&mut tree, &mut sink, 7, vec![(name(), 0)]);
    assert_eq!(sink.released.len(), 4, "the three re-set");
    names.apply(&mut tree, &mut sink, NameEvent::Hide(7));
    assert_eq!(sink.released.len(), 6, "the name and the line");
}

/// A backed tag with its title shown draws the art 143005 as a nine-slice over the frame grown 7 ×
/// 9 on every side; without the title it keeps the solid box (no art). Fails with the solid box for
/// every backed tag.
#[test]
fn a_titled_tag_draws_the_title_box_art_grown_seven_by_nine() {
    let (mut tree, mut res, mut sink, mut names, frame) = shown_tag(TagState::Hovered, true);
    insert_art(&mut res, TITLE_BACKING_ART);
    assert_eq!(
        art_bounds(&mut tree, &mut res, TITLE_BACKING_ART),
        None,
        "no title: the solid box"
    );
    names.set_title(&mut tree, &mut sink, 7, Some((name(), 0)));
    names.place(&mut tree, &mut res, &centre());
    land(&mut res, WireHandle(2));
    names.place(&mut tree, &mut res, &centre());
    let r = tree.abs_rect(frame).expect("rect");
    let want = title_backing_rect(r);
    let got = art_bounds(&mut tree, &mut res, TITLE_BACKING_ART).expect("the title box");
    let d = tree.scale().to_device(want);
    for (g, w) in got.into_iter().zip([d.x, d.y, d.x + d.w, d.y + d.h]) {
        assert!((g - w).abs() < 1.0, "{got:?} vs {want:?}");
    }
    assert_eq!(want.w, r.w + 14.0);
    assert_eq!(want.h, r.h + 18.0);
}

/// A tag whose agent's status has bit 31 draws the marker art (379423) in a square of its height
/// right of it, raised 2 and grown 5 (flag `0x200`); without the bit, none. Fails when `set_status`
/// does not store the bit.
#[test]
fn status_bit_31_draws_the_marker_right_of_the_tag() {
    let (mut tree, mut res, _, mut names, frame) = shown_tag(TagState::Hovered, true);
    insert_art(&mut res, STATUS_MARKER_ART);
    names.set_status(&mut tree, 7, 0x10);
    assert_eq!(
        art_bounds(&mut tree, &mut res, STATUS_MARKER_ART),
        None,
        "no bit 31: no marker"
    );
    names.set_status(&mut tree, 7, STATUS_MARKER_BIT | 0x10);
    let r = tree.abs_rect(frame).expect("rect");
    let want = status_marker_rect(r);
    assert_eq!(want.x, r.x + r.w - 2.0);
    assert_eq!(want.y, r.y - 7.0);
    assert_eq!((want.w, want.h), (r.h + 10.0, r.h + 10.0));
    let got = art_bounds(&mut tree, &mut res, STATUS_MARKER_ART).expect("the marker");
    let d = tree.scale().to_device(want);
    for (g, w) in got.into_iter().zip([d.x, d.y, d.x + d.w, d.y + d.h]) {
        assert!((g - w).abs() < 1.0, "{got:?} vs {want:?}");
    }
}

/// The badges' size: `count · 64` wide, or `64 + 16 · (count − 1)` tight; scaled down to fit (an
/// axis of 0 unbounded), never up. Catches the tight width taken as `count · 16`, or a scale above
/// 1.
#[test]
fn the_badge_list_is_64_a_badge_or_16_apart_tight_and_shrinks_to_fit() {
    assert_eq!(badge_natural(3, false), [192.0, 64.0]);
    assert_eq!(badge_natural(3, true), [96.0, 64.0]);
    assert_eq!(badge_natural(1, true), [64.0, 64.0]);
    assert_eq!(badge_natural(0, true), [0.0, 64.0]);
    assert_eq!(badge_native(3, true, [0.0, 0.0]), [96.0, 64.0]);
    assert_eq!(badge_native(3, true, [376.0, 12.0]), [18.0, 12.0]);
    assert_eq!(badge_native(3, false, [96.0, 0.0]), [96.0, 32.0]);
    assert_eq!(
        badge_native(1, true, [500.0, 500.0]),
        [64.0, 64.0],
        "never enlarged"
    );
}

/// For a 20 × 12 name with three badges and no title, the frame is `20 + 4 + 18 + 2` wide; the list
/// starts at `x = 23`, `2` above the frame, `44 − 1 − 20 + 12` wide and `16` high; its badges are
/// 16 square, 4 apart, filling the height. Catches the list placed at the name's left, its height
/// left at the name's, or the loose 48 step.
#[test]
fn three_badges_sit_right_of_the_name_and_overlap_four_apart() {
    let name = [20.0, 12.0];
    let native = badge_native(3, true, [NAME_WIDTH_MAX - (20.0 + BADGE_GAP), 12.0]);
    let frame = frame_size_badged(name, None, Some(native));
    assert_eq!(frame, [44.0, 13.0]);
    let list = badge_rect(frame[0], name, 3);
    assert_eq!(list, Rect::new(23.0, -2.0, 35.0, 16.0));
    assert_eq!(badge_icons(3, true, [list.w, list.h]), (16.0, 4.0, 0.0));
    // Loose (a title shows): 12 apart.
    assert_eq!(badge_icons(3, false, [192.0, 16.0]), (16.0, 12.0, 0.0));
    // A title wider than the line wins, as without badges.
    assert_eq!(
        frame_size_badged(name, Some([80.0, 10.0]), Some(native))[0],
        82.0
    );
}

/// A placed tag with badges is the badged size; an update keeps them; a zero word takes them away.
/// Catches an update dropping the host's badges (they would blink off on every name update), or a
/// tag that keeps its width after the word clears.
#[test]
fn badges_widen_the_placed_tag_survive_an_update_and_clear() {
    use eden_client::qol::beta_modes::BetaModes;
    let (mut tree, mut res, mut sink, mut names, frame) = shown_tag(TagState::Hovered, true);
    let plain = tree.rect(frame).expect("rect");
    names.set_badges(&mut tree, 7, BetaModes(0x7));
    names.place(&mut tree, &mut res, &centre());
    let badged = tree.rect(frame).expect("rect");
    let tag = tree.control_mut::<NameTag>(frame).expect("tag");
    let n = tag.name;
    let native = badge_native(3, true, [NAME_WIDTH_MAX - (n[0] + BADGE_GAP), n[1]]);
    assert_eq!(
        [badged.w, badged.h],
        frame_size_badged(n, None, Some(native))
    );
    assert!(badged.w > plain.w);
    names.apply(
        &mut tree,
        &mut sink,
        NameEvent::Update(message(7, TagState::Hovered, true)),
    );
    let tag = tree.control_mut::<NameTag>(frame).expect("tag");
    assert_eq!(tag.badges(), BetaModes(0x7), "kept across an update");
    names.set_badges(&mut tree, 7, BetaModes::NONE);
    land(&mut res, WireHandle(2));
    names.place(&mut tree, &mut res, &centre());
    assert_eq!(tree.rect(frame).map(|r| r.w), Some(plain.w));
}

/// A title backing at a fractional position draws from a whole device
/// pixel, so its one-texel top line is never lost between pixels.
/// Fails without the snap.
#[test]
fn a_title_backing_lands_on_whole_pixels() {
    let scale = scale();
    let r = super::pixel_snapped(Rect::new(10.37, 20.71, 50.0, 30.0), &scale);
    let k = scale.px_per_unit;
    assert!(((r.x * k) - (r.x * k).round()).abs() < 1e-4, "{r:?}");
    assert!(((r.y * k) - (r.y * k).round()).abs() < 1e-4, "{r:?}");
    assert!((r.w - 50.0).abs() < 1e-6 && (r.h - 30.0).abs() < 1e-6);
    assert!((r.y - 20.71).abs() <= 0.5 / k + 1e-4, "moved under a pixel");
}

/// The target's glyph and the list's are two frames: both placed, apart,
/// and each goes alone.
#[test]
fn the_target_glyph_and_the_list_glyph_both_show() {
    let (mut tree, mut res, _, mut names, _) = shown_tag(TagState::Hovered, true);
    names.set_target_glyph(&mut tree, Some((7, TARGET_BUTTON)));
    names.set_glyph(&mut tree, Some((7, 3)));
    let (_, target) = names.target_glyph().expect("target glyph");
    let (_, list) = names.glyph().expect("list glyph");
    assert_ne!(target, list);
    names.place(&mut tree, &mut res, &centre());
    let (a, b) = (
        tree.rect(target).expect("rect"),
        tree.rect(list).expect("rect"),
    );
    assert!(tree.visible(target) && tree.visible(list));
    assert!(
        a.y + a.h <= b.y + 1e-3 || b.y + b.h <= a.y + 1e-3,
        "apart: {a:?} {b:?}"
    );
    names.set_target_glyph(&mut tree, None);
    assert!(tree.rect(target).is_none() && tree.rect(list).is_some());
}

/// The agent glyph sits on its agent's anchor, pushed above the agent's tag there, hides without an
/// anchor and goes with `None`.
#[test]
fn the_agent_glyph_stacks_above_its_agents_tag() {
    let (mut tree, mut res, _, mut names, _) = shown_tag(TagState::Hovered, true);
    names.set_glyph(&mut tree, Some((7, 3)));
    let (agent, glyph) = names.glyph().expect("a glyph");
    assert_eq!(agent, 7);
    assert_eq!(tree.layer(glyph), GLYPH_LAYER);
    names.place(&mut tree, &mut res, &centre());
    let tag = tree.rect(names.frame(7).expect("tag")).expect("rect");
    let g = tree.rect(glyph).expect("rect");
    assert!(tree.visible(glyph));
    assert_eq!([g.w, g.h], [GLYPH_SIZE, GLYPH_SIZE]);
    assert!(g.y + g.h <= tag.y + 1e-3, "above the tag: {g:?} {tag:?}");
    // The same agent keeps the frame; another replaces it.
    names.set_glyph(&mut tree, Some((7, 3)));
    assert_eq!(names.glyph().map(|(_, f)| f), Some(glyph));
    let off = BTreeMap::from([(
        7,
        TagInput {
            ndc: None,
            opacity: 1.0,
        },
    )]);
    names.place(&mut tree, &mut res, &off);
    assert!(!tree.visible(glyph));
    names.set_glyph(&mut tree, None);
    assert!(names.glyph().is_none());
    assert!(tree.rect(glyph).is_none(), "removed");
}

/// A party mark is its text and figure plus 4, centred on its anchor, kept
/// clear of a name tag there, hovers and clicks its agent, is made anew for
/// another size and goes when no longer given. Fails when the marks are left
/// out of the avoid pass (over the tag).
#[test]
fn a_party_mark_shows_over_its_anchor_clear_of_the_tags() {
    use party_mark::{PartyMark, mark_rects, mark_size};
    assert_eq!(mark_size([5.0, 12.0], true), [26.0, 20.0]);
    assert_eq!(mark_size([40.0, 12.0], false), [44.0, 16.0]);
    let [text, figure] = mark_rects(Rect::new(10.0, 20.0, 26.0, 20.0), [5.0, 12.0]);
    assert_eq!(text, Rect::new(12.0, 24.0, 5.0, 12.0));
    assert_eq!(figure, Rect::new(18.0, 22.0, 16.0, 16.0));

    let (mut tree, mut res, mut sink) = (Tree::new(scale()), res(), Sink::default());
    let mut names = AgentNames::default();
    let six = PartyMark::Party(6);
    let at = |mark, ndc| BTreeMap::from([(7, (mark, ndc))]);
    names.set_marks(&mut tree, at(six, Some([0.0, 0.0])));
    let (_, frame) = names.mark(7).expect("a mark");
    assert_eq!(tree.layer(frame), -8);
    names.place(&mut tree, &mut res, &BTreeMap::new());
    assert!(!tree.visible(frame), "its text has not landed");
    let epoch = res.strings().epoch();
    res.strings().land(Landed {
        key: StringKey::numbered(4, &[6]).expect("one number"),
        epoch,
        result: Ok(Arc::new(UiText::from_rich(RichText::plain("6")))),
    });
    names.place(&mut tree, &mut res, &BTreeMap::new());
    assert!(tree.visible(frame));
    let alone = tree.rect(frame).expect("rect");
    let root = tree.rect(tree.root()).expect("root");
    let middle = alone.x + f32::midpoint(alone.w, BIND_PAD);
    assert!((middle - root.w * 0.5).abs() < 1e-3, "{alone:?}");

    // A tag on the same point: they do not overlap.
    names.apply(
        &mut tree,
        &mut sink,
        NameEvent::Show(message(7, TagState::Plain, true)),
    );
    names.place(&mut tree, &mut res, &centre());
    land(&mut res, WireHandle(1));
    names.place(&mut tree, &mut res, &centre());
    let tag = tree.rect(names.frame(7).expect("tag")).expect("rect");
    let mark = tree.rect(frame).expect("rect");
    assert!(
        mark.y + mark.h <= tag.y + 1e-3 || tag.y + tag.h <= mark.y + 1e-3,
        "{mark:?} over {tag:?}"
    );

    let px = tree.scale().px_per_unit;
    let over = [(mark.x + 3.0) * px, (mark.y + 3.0) * px];
    let _ = tree.input(GameInput::PointerMoved(over));
    assert_eq!(names.hovered_agent(&mut tree), Some(7));

    names.set_marks(&mut tree, at(PartyMark::Party(5), None));
    let (_, five) = names.mark(7).expect("a mark");
    assert_ne!(five, frame, "made anew");
    names.set_marks(&mut tree, BTreeMap::new());
    assert!(names.mark(7).is_none());
}

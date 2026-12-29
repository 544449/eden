//! The map viewer's prop selection, its wireframe box and
//! its properties window (an explorer tool). In any viewer without a live
//! session: the explorer (`EDEN_MAP=list`) and `EDEN_MAP=<id>` with its list,
//! where captures are taken.
//!
//! - **Select**: Alt + left click on the map. The cursor's world ray
//!   (`eden_render::camera::view_ray`, as the triage capture casts it) is
//!   crossed with every prop part (`crate::triage::ray_mesh`: box, then each
//!   triangle, two-sided; a posed prop's template under its instance's
//!   palette); the nearest hit names the instance. A plain click stays the
//!   camera's and the walk's. Alt + click on nothing clears the selection.
//! - **Wireframe**: the instance's world box in yellow and the part picked in
//!   the window's list in cyan, twelve edges each, projected through the
//!   frame's camera and painted on an egui background layer over the 3D image
//!   (not depth-tested). `eden-render` has no line-overlay draw, so it lives
//!   here, in the explorer's own overlay path. It shows parts that are hidden,
//!   faded or cut out, and touches no material. A posed instance's boxes follow
//!   its pose every frame.
//! - **Properties**: the model, the map prop index, the box, and each part
//!   (geoset, band, blend, depth write, alpha test, layer-0 texture, whether
//!   the sun lights it). Clicking a row picks that part. Closing the window
//!   clears the selection; a new selection replaces it.
//! - **Focus**: the window's "Focus" button, `F` with a prop
//!   selected, or Alt + double-click: the focus eases to the box centre, the
//!   arm fitted to the box (kept when it already fits;
//!   `map_controls::ClickGlide::focus_on`). Selecting alone never moves the
//!   camera; clearing leaves the focus where it is.
//!
//! - **Hover** (while Alt is held: the hover shows what Alt + click
//!   would select): the same pick, boxes first and triangles only for the
//!   box hits nearest-first, rerun only when the pointer pixel or the camera
//!   moved (a drag keeps what it started over); releasing Alt clears it. The hovered prop takes the
//!   agents' hover effect (`prop_hover`, model effect 5; parts drawn by
//!   translated DX9S passes are not lit); the selection keeps its box. The
//!   window prints the pick's cost.
//!
//! - **Animation** (the prop clock's API): a posed prop's tag, flags, the server's
//!   `270`, the playing sequence and tick, the vis tracks' hidden geosets,
//!   the sequence list, and the override picker
//!   (`Default | Idle | Sequence0 | Sequence(id) | Frozen(tick)`,
//!   `PropClock::set_prop_override`; a refusal is shown). A static prop has
//!   none. The "prop fade" and "prop idle" rows are the list's (`list.rs`).
//! - **Effects** (`triage::prop_effects`): the prop's particle clouds and
//!   lightning bolts with live count, state and why not, a per-prop on / off
//!   per kind (`set_prop_effect`); the map lamps that light it with a lamp
//!   switch; its placed sounds (one row per instance, a per-prop switch). The
//!   viewer-wide particles / lightning / sounds rows are the list's.
//! - **Physics** (`physics.rs`): a show toggle per kind (cylinders, collision
//!   mesh, pathing; the overlay switches the Props window shares) with the
//!   selected prop's numbers once the map's physics is read, the 0xB collision
//!   walls (blocking / portal) under the collision kind. "physics: all props"
//!   is the list's row.

use eden_client::map_content::geometry::{MapProps, PartDrawState, PropPartRef};
use eden_client::props::animation::{
    InstanceState, PropAnimation, SequenceOverride, SequenceTimeline,
};
use eden_client::props::effects::EffectKind;

use crate::triage::{Mesh, Skin, ray_box, ray_mesh};

/// The instance box's colour.
const INSTANCE_COLOUR: egui::Color32 = egui::Color32::from_rgb(255, 210, 40);
/// The picked part's box colour.
const PART_COLOUR: egui::Color32 = egui::Color32::from_rgb(40, 220, 255);
/// The box lines' width, in points.
const LINE_WIDTH: f32 = 2.0;

/// One part of the selected instance, as the window lists it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PartInfo {
    /// Index in `MapProps` (a posed prop's template).
    pub(crate) index: usize,
    /// The geoset in the model.
    pub(crate) geoset: u32,
    pub(crate) band: u8,
    /// `D3DBLEND (src, dst)`, `None` opaque.
    pub(crate) blend: Option<(u32, u32)>,
    pub(crate) depth_write: bool,
    /// `(GEQUAL, reference)`.
    pub(crate) alpha_test: Option<(bool, f32)>,
    /// The layer-0 texture's file id.
    pub(crate) texture: Option<u32>,
    /// The sun lights it (no `PROP_NO_DIRECTIONAL_FLAG`).
    pub(crate) sun: bool,
    /// Its world box (posed: as posed now).
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
}

/// The selected prop instance.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Selected {
    /// The model's file id.
    pub(crate) model_id: u32,
    /// The map's prop index.
    pub(crate) instance: usize,
    /// The posed-animation instance, when it is posed per frame.
    pub(crate) posed: Option<usize>,
    /// Its world box: the union of its parts' boxes.
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
    pub(crate) parts: Vec<PartInfo>,
}

/// The union of `boxes`; `None` when empty or not finite.
fn union(boxes: impl Iterator<Item = ([f32; 3], [f32; 3])>) -> Option<([f32; 3], [f32; 3])> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for (min, max) in boxes {
        for ((l, h), (a, b)) in lo
            .iter_mut()
            .zip(hi.iter_mut())
            .zip(min.into_iter().zip(max))
        {
            *l = l.min(a);
            *h = h.max(b);
        }
    }
    lo.iter()
        .chain(&hi)
        .all(|v| v.is_finite())
        .then_some((lo, hi))
}

/// A box's centre and half-diagonal.
#[must_use]
pub(crate) fn sphere((min, max): ([f32; 3], [f32; 3])) -> ([f32; 3], f32) {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    let centre = [
        f32::midpoint(x0, x1),
        f32::midpoint(y0, y1),
        f32::midpoint(z0, z1),
    ];
    let half = [(x1 - x0) * 0.5, (y1 - y0) * 0.5, (z1 - z0) * 0.5];
    (centre, half[0].hypot(half[1]).hypot(half[2]))
}

/// What the explorer keeps of the selection across frames.
#[derive(Debug, Default)]
pub(crate) struct SelectHost {
    pub(crate) selected: Option<Selected>,
    /// The row picked in the window's part list (an index into `parts`).
    pub(crate) part: Option<usize>,
    /// The window's Focus button was pressed (taken after the pass).
    pub(crate) focus_asked: bool,
    /// The part under the pointer (`(MapProps index, posed instance)`), for
    /// the hover highlight (`MapClock::prop_hover`, set in `select_frame`).
    pub(crate) hover: Option<(usize, Option<usize>)>,
    /// What the hover pick last ran for: `(pixel, eye, focus)`; it reruns
    /// only when one of them changed.
    hover_for: Option<([u32; 2], [f32; 3], [f32; 3])>,
    /// The last hover pick's cost and the worst since the map loaded.
    pub(crate) hover_cost: (std::time::Duration, std::time::Duration),
    /// The map the selection belongs to: a new map clears it.
    map: Option<u32>,
    /// A posed selection's state this frame (`PropAnimation::instance_state`:
    /// tag, flags, sequence, tick, the sequence list, the override).
    pub(crate) state: Option<InstanceState>,
    /// An override picked in the window, for `PropClock::set_prop_override`
    /// after the pass.
    pub(crate) override_request: Option<SequenceOverride>,
    /// The window's freeze tick (`SequenceOverride::Frozen`).
    frozen_tick: i32,
    /// The last override the clock refused (the prop's model cannot play it).
    refused: Option<SequenceOverride>,
    /// The selection's effects this frame (`triage::prop_effects`).
    pub(crate) effects: Option<crate::prop_clock::PropEffectsInfo>,
    /// A per-prop effect, item or lamp switch picked in the window, applied
    /// after the pass.
    pub(crate) effect_request: Option<EffectAsk>,
    /// Whether the map's lamps light the selected prop
    /// (`PropLamps::lamps_on`), this frame.
    pub(super) lamps_on: bool,
    /// The last per-prop switch: its kind, state and how many instances it
    /// set (0: the prop has none of that kind).
    effect_set: Option<(EffectKind, bool, usize)>,
    /// The posed selection's clip this frame (`PropAnimation::timeline`).
    pub(crate) timeline: Option<SequenceTimeline>,
    /// A timeline control used in the window, applied after the pass.
    pub(crate) timeline_request: Option<TimelineAsk>,
}

/// What the window's timeline asks of the clip
/// (`PropAnimation::set_once` / `set_paused` / `seek`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimelineAsk {
    /// Once (hold the last frame) or loop.
    Once(bool),
    /// Pause or play.
    Paused(bool),
    /// Move to a tick (the scrub bar, rewind).
    Seek(i32),
    /// Pause, then move by this many ticks (the step buttons).
    Step(i32),
}

/// `ask` on posed instance `at`. A step pauses, then seeks from the current
/// tick. `false`: no such instance or no clip.
pub(crate) fn apply_timeline(animation: &mut PropAnimation, at: usize, ask: TimelineAsk) -> bool {
    match ask {
        TimelineAsk::Once(once) => animation.set_once(at, once),
        TimelineAsk::Paused(paused) => animation.set_paused(at, paused),
        TimelineAsk::Seek(tick) => animation.seek(at, tick),
        TimelineAsk::Step(by) => {
            let Some(now) = animation.timeline(at).map(|t| t.time) else {
                return false;
            };
            animation.set_paused(at, true) && animation.seek(at, now.saturating_add(by))
        }
    }
}

/// The tick at fraction `f` of the scrub bar (0 at its
/// left edge, 1 at its right), clamped into `[start, end]`.
#[must_use]
pub(crate) fn scrub_tick(t: &SequenceTimeline, f: f32) -> i32 {
    let span = t.end.saturating_sub(t.start).max(0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "points to ticks"
    )]
    let into = (f.clamp(0.0, 1.0) * span as f32).round() as i32;
    t.start.saturating_add(into.clamp(0, span))
}

/// A model clip's ticks per second (1/100000 s).
const TICKS_PER_SECOND: i32 = 100_000;
/// A step's ticks (one 30 fps frame).
#[allow(
    clippy::integer_division,
    reason = "a whole tick count: 30 steps a second"
)]
pub(crate) const STEP_TICKS: i32 = TICKS_PER_SECOND / 30;

/// Ticks as seconds, for the readout.
fn tick_seconds(tick: i32) -> f64 {
    f64::from(tick) / f64::from(TICKS_PER_SECOND)
}
/// The scrub bar's height, points.
const SCRUB_H: f32 = 18.0;

/// The clip's controls. Once / loop, play / pause,
/// rewind, step back and forward; then a scrub bar over `[start, end]` with
/// the loop point (orange) and the current tick (white) marked, where a
/// click or drag seeks; then the readout (selectable text).
fn timeline_ui(ui: &mut egui::Ui, t: &SequenceTimeline) -> Option<TimelineAsk> {
    let mut asked = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(t.once, "once")
            .on_hover_text("play once and hold the last frame")
            .clicked()
        {
            asked = Some(TimelineAsk::Once(true));
        }
        if ui
            .selectable_label(!t.once, "loop")
            .on_hover_text("wrap back to the loop point")
            .clicked()
        {
            asked = Some(TimelineAsk::Once(false));
        }
        ui.separator();
        if ui.button(if t.paused { "play" } else { "pause" }).clicked() {
            asked = Some(TimelineAsk::Paused(!t.paused));
        }
        if ui
            .button("rewind")
            .on_hover_text("to the sequence's start")
            .clicked()
        {
            asked = Some(TimelineAsk::Seek(t.start));
        }
        if ui
            .small_button("<")
            .on_hover_text("pause and step back")
            .clicked()
        {
            asked = Some(TimelineAsk::Step(-STEP_TICKS));
        }
        if ui
            .small_button(">")
            .on_hover_text("pause and step forward")
            .clicked()
        {
            asked = Some(TimelineAsk::Step(STEP_TICKS));
        }
    });
    let width = ui.available_width().max(60.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, SCRUB_H), egui::Sense::click_and_drag());
    let span = t.end.saturating_sub(t.start).max(1);
    #[allow(clippy::cast_precision_loss, reason = "ticks to points")]
    let x_of = |tick: i32| {
        rect.left()
            + rect.width() * (tick.saturating_sub(t.start) as f32 / span as f32).clamp(0.0, 1.0)
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, egui::Color32::from_gray(40));
    let loop_x = x_of(t.loop_point);
    painter.line_segment(
        [
            egui::pos2(loop_x, rect.top()),
            egui::pos2(loop_x, rect.bottom()),
        ],
        egui::Stroke::new(2.0, egui::Color32::from_rgb(230, 150, 60)),
    );
    let now_x = x_of(t.time);
    painter.rect_filled(
        egui::Rect::from_min_max(rect.left_top(), egui::pos2(now_x, rect.bottom())),
        3.0,
        egui::Color32::from_rgb(70, 110, 160),
    );
    painter.line_segment(
        [
            egui::pos2(now_x, rect.top()),
            egui::pos2(now_x, rect.bottom()),
        ],
        egui::Stroke::new(2.0, egui::Color32::WHITE),
    );
    if (response.clicked() || response.dragged())
        && let Some(p) = response.interact_pointer_pos()
    {
        let f = (p.x - rect.left()) / rect.width().max(1.0);
        asked = Some(TimelineAsk::Seek(scrub_tick(t, f)));
    }
    ui.label(format!(
        "tick {} ({:.3} s) in [{}, {}] ({:.3} s long), loop point {}, {}{}",
        t.time,
        tick_seconds(t.time.saturating_sub(t.start)),
        t.start,
        t.end,
        tick_seconds(t.end.saturating_sub(t.start)),
        t.loop_point,
        if t.once { "once" } else { "looping" },
        if t.paused { ", paused" } else { "" }
    ));
    asked
}

/// Which part a ray crossed: `(MapProps index, posed instance)`.
type HitKey = (usize, Option<usize>);

/// A part's ray mesh in its own space (triage's `mesh_of`).
fn mesh_of(part: PropPartRef<'_>) -> Mesh<'_> {
    let (desc, vertices, indices, min, max, _, _) = part;
    Mesh {
        stride: usize::from(desc.stride.get()),
        position_at: usize::from(desc.position_offset),
        uv_at: desc.texcoord0_offset.map(|at| usize::from(at.get())),
        vertices,
        indices,
        min,
        max,
        transform: None,
        skin: None,
    }
}

/// The parts posed per instance (their static copies are model space).
fn templates(posed: &PropAnimation) -> std::collections::BTreeSet<usize> {
    (0..posed.instance_count())
        .filter_map(|i| posed.instance_parts(i))
        .flat_map(|(range, _)| range)
        .collect()
}

/// The nearest prop part `origin + t·dir` crosses: static parts as baked,
/// posed ones under each instance's palette (triage's `parts`, props only).
/// Boxes first; triangles only for the box hits, nearest box entry first,
/// stopping once a box starts beyond the best triangle hit (the hover pick
/// runs this on every pointer move).
fn nearest(
    props: &MapProps,
    posed: &PropAnimation,
    (origin, dir): ([f32; 3], [f32; 3]),
) -> Option<(f32, HitKey)> {
    let templates = templates(posed);
    let mut boxed: Vec<(f32, HitKey, Mesh<'_>)> = Vec::new();
    let mut index = 0_usize;
    while let Some(part) = props.part(index) {
        if !templates.contains(&index) {
            let mesh = mesh_of(part);
            if let Some((enter, _)) = ray_box(origin, dir, mesh.min, mesh.max) {
                boxed.push((enter, (index, None), mesh));
            }
        }
        index = index.saturating_add(1);
    }
    for instance in 0..posed.instance_count() {
        let Some((range, _)) = posed.instance_parts(instance) else {
            continue;
        };
        for (k, template) in range.enumerate() {
            let (Some(part), Some((palette, (min, max)))) =
                (props.part(template), posed.part_pose(instance, k))
            else {
                continue;
            };
            let Some((enter, _)) = ray_box(origin, dir, min, max) else {
                continue;
            };
            let group_at = part.0.group_offset.map(|at| usize::from(at.get()));
            let mesh = Mesh {
                min,
                max,
                skin: Some(Skin { palette, group_at }),
                ..mesh_of(part)
            };
            boxed.push((enter, (template, Some(instance)), mesh));
        }
    }
    boxed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut best: Option<(f32, HitKey)> = None;
    for (enter, key, mesh) in &boxed {
        if best.is_some_and(|(t, _)| *enter > t) {
            break;
        }
        if let Some(hit) = ray_mesh(origin, dir, mesh)
            && best.is_none_or(|(t, _)| hit.t < t)
        {
            best = Some((hit.t, *key));
        }
    }
    best
}

/// One part's row, its box `(min, max)`.
fn part_info(props: &MapProps, index: usize, (min, max): ([f32; 3], [f32; 3])) -> Option<PartInfo> {
    let origin = props.part_origin(index)?;
    let state = props.part_state(index).unwrap_or(PartDrawState::OPAQUE);
    let (_, _, _, _, _, texture, alpha_test) = props.part(index)?;
    Some(PartInfo {
        index,
        geoset: origin.geoset,
        band: state.band,
        blend: state.blend,
        depth_write: state.depth_write,
        alpha_test,
        texture,
        sun: !props.part_no_directional(index),
        min,
        max,
    })
}

/// The instance `key` names, with every part of it and its box.
fn selection(props: &MapProps, posed: &PropAnimation, (index, pose): HitKey) -> Option<Selected> {
    let origin = props.part_origin(index)?;
    let (instance, parts) = if let Some(i) = pose {
        let (range, _) = posed.instance_parts(i)?;
        let parts: Vec<PartInfo> = range
            .enumerate()
            .filter_map(|(k, template)| {
                let (_, bounds) = posed.part_pose(i, k)?;
                part_info(props, template, bounds)
            })
            .collect();
        (posed.prop_index(i).unwrap_or(origin.instance), parts)
    } else {
        let templates = templates(posed);
        let mut parts = Vec::new();
        let mut at = 0_usize;
        while let Some((_, _, _, min, max, _, _)) = props.part(at) {
            let same = props
                .part_origin(at)
                .is_some_and(|o| o.instance == origin.instance && o.model_id == origin.model_id);
            if same && !templates.contains(&at) {
                parts.extend(part_info(props, at, (min, max)));
            }
            at = at.saturating_add(1);
        }
        (origin.instance, parts)
    };
    let (min, max) = union(parts.iter().map(|p| (p.min, p.max)))?;
    Some(Selected {
        model_id: origin.model_id,
        instance,
        posed: pose,
        min,
        max,
        parts,
    })
}

/// The map's prop `prop_index` (`PartOrigin::instance`): a posed instance's
/// first template part, else its first static part.
pub(super) fn by_index(
    props: &MapProps,
    posed: &PropAnimation,
    prop_index: usize,
) -> Option<Selected> {
    let posed_key = (0..posed.instance_count()).find_map(|i| {
        (posed.prop_index(i) == Some(prop_index))
            .then(|| posed.instance_parts(i))
            .flatten()
            .map(|(range, _)| (range.start, Some(i)))
    });
    let key = posed_key.or_else(|| {
        let templates = templates(posed);
        let mut at = 0_usize;
        while props.part(at).is_some() {
            if !templates.contains(&at)
                && props
                    .part_origin(at)
                    .is_some_and(|o| o.instance == prop_index)
            {
                return Some((at, None));
            }
            at = at.saturating_add(1);
        }
        None
    })?;
    selection(props, posed, key)
}

/// The prop under the ray `(origin, dir)`, if any.
#[must_use]
pub(crate) fn pick(
    props: &MapProps,
    posed: &PropAnimation,
    ray: ([f32; 3], [f32; 3]),
) -> Option<Selected> {
    let (_, key) = nearest(props, posed, ray)?;
    selection(props, posed, key)
}

/// The box's twelve edges, as corner index pairs (corner `i` takes `max` on
/// axis `k` when bit `k` of `i` is set).
const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// The box's edges in window points through `view_proj` (an edge with an end
/// behind the eye is left out).
#[must_use]
pub(crate) fn box_lines(
    view_proj: &[f32; 16],
    (min, max): ([f32; 3], [f32; 3]),
    size: egui::Vec2,
) -> Vec<[egui::Pos2; 2]> {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    let corner = |i: usize| {
        [
            if i & 1 != 0 { x1 } else { x0 },
            if i & 2 != 0 { y1 } else { y0 },
            if i & 4 != 0 { z1 } else { z0 },
        ]
    };
    EDGES
        .iter()
        .filter_map(|&(a, b)| {
            Some([
                project(view_proj, corner(a), size)?,
                project(view_proj, corner(b), size)?,
            ])
        })
        .collect()
}

/// One part's row cell text.
fn row_cells(p: &PartInfo) -> [String; 8] {
    [
        p.index.to_string(),
        p.geoset.to_string(),
        p.band.to_string(),
        p.blend
            .map_or_else(|| "opaque".to_owned(), |(s, d)| format!("{s}/{d}")),
        if p.depth_write { "write" } else { "-" }.to_owned(),
        p.alpha_test.map_or_else(
            || "-".to_owned(),
            |(geq, r)| format!("{} {r:.3}", if geq { "GEQUAL" } else { "LEQUAL" }),
        ),
        p.texture.map_or_else(|| "-".to_owned(), |t| t.to_string()),
        if p.sun { "yes" } else { "no" }.to_owned(),
    ]
}

/// A switch the Effects section asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectAsk {
    /// Every effect of a kind on this prop (`PropClock::set_prop_effect`).
    Kind(EffectKind, bool),
    /// One item, `(kind, index)` (`PropClock::set_prop_effect_item`).
    Item((EffectKind, usize), bool),
    /// The map's lamps on this prop (`PropLamps::set`).
    Lamps(bool),
}

/// An effect kind's word in the window.
const fn kind_word(kind: EffectKind) -> &'static str {
    match kind {
        EffectKind::Particles => "particles",
        EffectKind::Bolts => "lightning",
        EffectKind::Sounds => "sounds",
        EffectKind::Cloth => "cloth",
    }
}

/// The window's Effects section (`PropEffectsInfo`): per kind its effects with
/// live count, state and why not, and a per-prop on / off; the map lamps that
/// light the prop with its lamp switch; its placed sounds with their per-prop
/// switch. The switch the user picked, if any.
#[allow(clippy::too_many_lines, reason = "one egui panel")]
fn effects_ui(
    ui: &mut egui::Ui,
    info: Option<&crate::prop_clock::PropEffectsInfo>,
    (last, lamps_on): (Option<(EffectKind, bool, usize)>, bool),
) -> Option<EffectAsk> {
    let Some(info) = info else {
        ui.weak("reading...");
        return None;
    };
    let mut asked = None;
    // The cloth's viewer-wide state, from its rows (the
    // info carries the other kinds' own flags).
    let cloth_on = !info.effects.iter().any(|e| {
        e.kind == EffectKind::Cloth
            && e.why_not == Some(eden_client::props::effects::OFF_FOR_EVERY_PROP)
    });
    for (kind, viewer_on) in [
        (EffectKind::Particles, info.particles_on),
        (EffectKind::Bolts, info.bolts_on),
        (EffectKind::Sounds, info.sounds_on),
        (EffectKind::Cloth, cloth_on),
    ] {
        let of_kind: Vec<_> = info.effects.iter().filter(|e| e.kind == kind).collect();
        let drawing = of_kind.iter().filter(|e| e.active).count();
        // A sound row is the instance's placed sounds as one (switched per
        // prop, no single item), counted in its playing sequence; a cloth piece
        // switches with its prop.
        let sounds = matches!(kind, EffectKind::Sounds | EffectKind::Cloth);
        let (unit, doing) = match kind {
            EffectKind::Particles => ("sprites", "drawing"),
            EffectKind::Bolts => ("triangles", "drawing"),
            EffectKind::Sounds => ("placed sounds in its sequence", "playing"),
            // Off: the rest mesh on the posed skeleton (never missing).
            EffectKind::Cloth => ("vertices", "simulated"),
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(kind_word(kind));
            ui.label(format!("{} ({drawing} {doing})", of_kind.len()));
            if !viewer_on {
                ui.weak("off viewer-wide (Maps ▸ Viewer)");
            }
            if !of_kind.is_empty() {
                if ui
                    .small_button("on")
                    .on_hover_text("this prop's effects of this kind draw")
                    .clicked()
                {
                    asked = Some(EffectAsk::Kind(kind, true));
                }
                if ui
                    .small_button("off")
                    .on_hover_text("this prop's effects of this kind do not draw")
                    .clicked()
                {
                    asked = Some(EffectAsk::Kind(kind, false));
                }
            }
        });
        for e in of_kind {
            ui.horizontal(|ui| {
                // The item's own switch (`set_prop_effect_item`).
                if !sounds {
                    let mut on = e.item_on;
                    if ui
                        .checkbox(&mut on, "")
                        .on_hover_text("this item draws")
                        .changed()
                    {
                        asked = Some(EffectAsk::Item((kind, e.index), on));
                    }
                }
                ui.label(format!(
                    "#{} (instance {}): {} {unit}, {}",
                    e.index,
                    e.instance,
                    e.live,
                    if e.active {
                        doing.to_owned()
                    } else {
                        format!("not {doing}: {}", e.why_not.unwrap_or("-"))
                    }
                ));
            });
        }
    }
    if let Some((kind, on, set)) = last {
        ui.weak(format!(
            "last switch: {} {} ({set} instances)",
            kind_word(kind),
            if on { "on" } else { "off" }
        ));
    }
    ui.horizontal(|ui| {
        ui.strong(format!("lights: {} map lamps over it", info.lights.len()));
        // The map's lamps on this prop (`PropLamps`).
        let mut on = lamps_on;
        if ui
            .checkbox(&mut on, "lit")
            .on_hover_text("the map's lamps light this prop")
            .changed()
        {
            asked = Some(EffectAsk::Lamps(on));
        }
    });
    for (index, lamp) in &info.lights {
        let [r, g, b] = lamp.colour;
        ui.label(format!(
            "  lamp {index}: colour {r:.2} {g:.2} {b:.2} x {:.2}, range {}",
            lamp.intensity,
            lamp.far
                .map_or_else(|| "unbounded".to_owned(), |far| format!("{far:.0}"))
        ));
    }
    asked
}

/// What the Physics section shows and switches: `PhysicsHost`'s overlay
/// switches (by value; `show` hands them back), the selected prop's physics,
/// the read's status and the overlay's last cost.
pub(crate) struct PhysicsRows<'a> {
    pub(crate) overlay: PhysicsOverlay,
    pub(crate) selected: Option<&'a eden_client::props::physics::PropPhysics>,
    pub(crate) status: Option<String>,
    pub(crate) cost: (usize, std::time::Duration),
}

impl<'a> PhysicsRows<'a> {
    /// The rows of `host`.
    pub(crate) fn of(host: &'a super::physics::PhysicsHost) -> Self {
        Self {
            overlay: host.overlay,
            selected: host.selected(),
            status: host.status(),
            cost: host.cost,
        }
    }
}

use super::physics::{PhysicsOverlay, project, projection};

/// The window's Physics section (`PhysicsHost`): a show toggle per kind (the
/// overlay's switches, the same ones the Props window sets) with the selected
/// prop's numbers for that kind, the read's status, and the overlay's cost. The
/// map's physics is read when a kind is first on.
fn physics_ui(ui: &mut egui::Ui, physics: &mut PhysicsRows<'_>, prop_index: usize) {
    let p = physics.selected.filter(|p| p.prop_index == prop_index);
    let read = p.is_some();
    let missing = p.and_then(|p| p.missing);
    let cylinders: Vec<String> = p.map_or_else(Vec::new, |p| {
        p.cylinders
            .iter()
            .map(|c| {
                format!(
                    "kind {}: radius {:.1}, z {:.1} .. {:.1} (height {:.1})",
                    c.kind,
                    c.radius,
                    c.z_top,
                    c.z_bottom,
                    (c.z_bottom - c.z_top).abs()
                )
            })
            .collect()
    });
    let planes: Vec<u32> = p.map_or_else(Vec::new, |p| {
        let mut ids: Vec<u32> = p.prop_planes.iter().map(|o| o.plane).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    });
    let counts = p.map(|p| {
        (
            format!("{} records", p.cylinders.len()),
            format!(
                "{} triangles, {} edges",
                p.collision_triangles,
                p.collision_edges.len()
            ),
            format!(
                "{} prop-plane / {} ground trapezoids, {} obstacle circles",
                p.prop_planes.len(),
                p.ground.len(),
                p.obstacles.len()
            ),
            {
                let portals = p.collision_walls.iter().filter(|w| w.portal).count();
                format!(
                    "{} walls: {} blocking, {portals} portal",
                    p.collision_walls.len(),
                    p.collision_walls.len().saturating_sub(portals)
                )
            },
        )
    });
    let pending = || "-".to_owned();
    egui::Grid::new("prop_select_physics_rows").show(ui, |ui| {
        let overlay = &mut physics.overlay;
        ui.checkbox(&mut overlay.cylinders, "cylinders");
        ui.label(counts.as_ref().map_or_else(pending, |c| c.0.clone()));
        ui.end_row();
        ui.checkbox(&mut overlay.collision, "collision mesh");
        ui.label(counts.as_ref().map_or_else(pending, |c| c.1.clone()));
        ui.end_row();
        ui.checkbox(&mut overlay.pathing, "pathing");
        ui.label(counts.as_ref().map_or_else(pending, |c| c.2.clone()));
        ui.end_row();
        // The 0xB collision walls draw with the collision kind (blocking
        // magenta, portal pale violet).
        ui.label("  0xB walls");
        ui.label(counts.as_ref().map_or_else(pending, |c| c.3.clone()));
        ui.end_row();
    });
    if !cylinders.is_empty() {
        egui::CollapsingHeader::new(format!("cylinders ({})", cylinders.len()))
            .id_salt("prop_select_cylinders")
            .show(ui, |ui| {
                for line in &cylinders {
                    ui.label(line);
                }
            });
    }
    if !planes.is_empty() {
        let ids: Vec<String> = planes.iter().map(u32::to_string).collect();
        ui.label(format!("its path planes: {}", ids.join(", ")));
    }
    if let Some(why) = missing {
        ui.label(format!("missing: {why}"));
    }
    if let Some(status) = physics.status.as_ref() {
        ui.label(status);
    } else if !read {
        ui.weak("turn a kind on: the map's physics is read then");
    }
    if physics.overlay.any() {
        let (segments, took) = physics.cost;
        ui.weak(format!(
            "overlay: {segments} lines, {:.2} ms",
            took.as_secs_f64() * 1e3
        ));
    }
}

/// The override's words in the window.
fn override_words(with: SequenceOverride) -> String {
    match with {
        SequenceOverride::Default => "default".to_owned(),
        SequenceOverride::Idle => "idle".to_owned(),
        SequenceOverride::Sequence0 => "sequence 0".to_owned(),
        SequenceOverride::Sequence(id) => format!("sequence id {id}"),
        SequenceOverride::Frozen(tick) => format!("frozen at {tick}"),
    }
}

/// The window's animation section (the prop clock's `InstanceState`): tag
/// and flags, the playing sequence and tick, the override picker and the
/// sequence list. The override the user picked, if any.
fn animation_ui(
    ui: &mut egui::Ui,
    state: Option<&InstanceState>,
    frozen_tick: &mut i32,
    refused: Option<SequenceOverride>,
) -> Option<SequenceOverride> {
    let Some(s) = state else {
        ui.label("static: not posed per frame (no sequence, no override)");
        return None;
    };
    let mut asked = None;
    ui.label(format!(
        "tag {}, flags {:#x}{}",
        s.tag.map_or_else(|| "none".to_owned(), |t| t.to_string()),
        s.flags,
        s.server
            .map_or_else(String::new, |(sequence, flags)| format!(
                ", server 270: sequence {sequence} flags {flags:#x}"
            ))
    ));
    ui.label(format!(
        "playing: sequence {} (id {}), tick {}{}",
        s.sequence_index
            .map_or_else(|| "-".to_owned(), |i| i.to_string()),
        s.sequence_id
            .map_or_else(|| "-".to_owned(), |i| i.to_string()),
        s.tick.map_or_else(|| "-".to_owned(), |t| t.to_string()),
        if s.idle { ", offline idle" } else { "" }
    ));
    if s.vis_runs {
        let hidden: Vec<String> = s.hidden_geosets.iter().map(u32::to_string).collect();
        ui.label(format!(
            "vis tracks hide geosets: {}",
            if hidden.is_empty() {
                "none".to_owned()
            } else {
                hidden.join(", ")
            }
        ));
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("override ({}):", override_words(s.overridden)));
        for with in [
            SequenceOverride::Default,
            SequenceOverride::Idle,
            SequenceOverride::Sequence0,
        ] {
            if ui
                .selectable_label(s.overridden == with, override_words(with))
                .clicked()
            {
                asked = Some(with);
            }
        }
        if ui
            .button("freeze at")
            .on_hover_text("hold the playing clip at this tick")
            .clicked()
        {
            asked = Some(SequenceOverride::Frozen(*frozen_tick));
        }
        if ui
            .small_button("now")
            .on_hover_text("the clip's current tick")
            .clicked()
            && let Some(tick) = s.tick
        {
            *frozen_tick = tick;
        }
        ui.add(egui::DragValue::new(frozen_tick));
    });
    if let Some(with) = refused {
        ui.colored_label(
            egui::Color32::from_rgb(230, 120, 80),
            format!("refused: {}", override_words(with)),
        );
    }
    egui::CollapsingHeader::new(format!("sequences ({})", s.sequences.len()))
        .id_salt("prop_select_sequences")
        .show(ui, |ui| {
            egui::Grid::new("prop_select_sequence_list")
                .striped(true)
                .show(ui, |ui| {
                    for head in ["#", "id", "start", "end"] {
                        ui.strong(head);
                    }
                    ui.end_row();
                    for (index, &(id, start, end)) in s.sequences.iter().enumerate() {
                        let playing =
                            s.sequence_index.and_then(|i| usize::try_from(i).ok()) == Some(index);
                        if ui
                            .selectable_label(playing, index.to_string())
                            .on_hover_text("play this sequence (override)")
                            .clicked()
                        {
                            asked = Some(SequenceOverride::Sequence(id));
                        }
                        ui.label(id.to_string());
                        ui.label(start.to_string());
                        ui.label(end.to_string());
                        ui.end_row();
                    }
                });
        });
    asked
}

impl SelectHost {
    /// A new selection (or none): the picked row goes with the old one.
    pub(crate) fn set(&mut self, selected: Option<Selected>) {
        self.selected = selected;
        self.part = None;
        self.state = None;
        self.override_request = None;
        self.refused = None;
        self.effects = None;
        self.effect_request = None;
        self.effect_set = None;
        self.timeline = None;
        self.timeline_request = None;
    }

    /// The selection's box as focus asks for it.
    #[must_use]
    pub(crate) fn focus_box(&self) -> Option<([f32; 3], [f32; 3])> {
        self.selected.as_ref().map(|s| (s.min, s.max))
    }

    /// Re-reads a posed selection's boxes from the current pose (a static
    /// one never moves).
    pub(crate) fn follow_pose(&mut self, posed: &PropAnimation) {
        let Some(selected) = self.selected.as_mut() else {
            return;
        };
        let Some(i) = selected.posed else {
            return;
        };
        for (k, part) in selected.parts.iter_mut().enumerate() {
            if let Some((_, (min, max))) = posed.part_pose(i, k) {
                part.min = min;
                part.max = max;
            }
        }
        if let Some((min, max)) = union(selected.parts.iter().map(|p| (p.min, p.max))) {
            selected.min = min;
            selected.max = max;
        }
    }

    /// The wireframe for the frame's `view_proj` (`size`: the window in
    /// points): the instance box, then the picked part's box over it.
    #[must_use]
    pub(crate) fn wireframe(
        &self,
        view_proj: &[f32; 16],
        size: egui::Vec2,
    ) -> Vec<egui::epaint::ClippedShape> {
        let Some(selected) = self.selected.as_ref() else {
            return Vec::new();
        };
        let clip_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
        let mut boxes = vec![((selected.min, selected.max), INSTANCE_COLOUR)];
        if let Some(p) = self.part.and_then(|k| selected.parts.get(k)) {
            boxes.push(((p.min, p.max), PART_COLOUR));
        }
        boxes
            .into_iter()
            .flat_map(|(bounds, colour)| {
                box_lines(view_proj, bounds, size)
                    .into_iter()
                    .map(move |line| {
                        egui::epaint::ClippedShape::new(
                            clip_rect,
                            egui::Shape::line_segment(line, egui::Stroke::new(LINE_WIDTH, colour)),
                        )
                    })
            })
            .collect()
    }

    /// Inside the egui pass: the properties window. Closing it clears the
    /// selection. `physics`: what the overlay host (`physics.rs`) holds, whose
    /// switches the Physics section shares with the Props window; the switches
    /// come back as the window leaves them.
    #[allow(clippy::too_many_lines, reason = "one egui panel")]
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        mut physics: PhysicsRows<'_>,
    ) -> PhysicsOverlay {
        let Some(selected) = self.selected.as_ref() else {
            return physics.overlay;
        };
        let (cost, worst) = self.hover_cost;
        let state = self.state.as_ref();
        let refused = self.refused;
        let frozen_tick = &mut self.frozen_tick;
        let effects = self.effects.as_ref();
        let effect_set = self.effect_set;
        let lamps_on = self.lamps_on;
        let timeline = self.timeline;
        let mut timeline_asked = None;
        let mut effect_asked = None;
        let mut asked = None;
        let mut open = true;
        let mut focus = false;
        let mut picked = self.part;
        egui::Window::new("Prop (Eden)")
            .open(&mut open)
            .resizable(true)
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.label(format!(
                    "model {} ({:#x}), prop {}{}",
                    selected.model_id,
                    selected.model_id,
                    selected.instance,
                    if selected.posed.is_some() {
                        ", posed"
                    } else {
                        ""
                    }
                ));
                ui.label(format!(
                    "box {:.0},{:.0},{:.0} .. {:.0},{:.0},{:.0}",
                    selected.min[0],
                    selected.min[1],
                    selected.min[2],
                    selected.max[0],
                    selected.max[1],
                    selected.max[2]
                ));
                focus = ui
                    .button("Focus")
                    .on_hover_text("F, or Alt + double-click")
                    .clicked();
                ui.weak(format!(
                    "hover pick: last {:.0} us, worst {:.0} us",
                    cost.as_secs_f64() * 1e6,
                    worst.as_secs_f64() * 1e6
                ));
                ui.separator();
                asked = animation_ui(ui, state, frozen_tick, refused);
                if let Some(t) = timeline.as_ref() {
                    timeline_asked = timeline_ui(ui, t);
                }
                ui.separator();
                // The prop's effects and its physical side.
                egui::CollapsingHeader::new("Effects")
                    .id_salt("prop_select_effects")
                    .default_open(true)
                    .show(ui, |ui| {
                        effect_asked = effects_ui(ui, effects, (effect_set, lamps_on));
                    });
                egui::CollapsingHeader::new("Physics")
                    .id_salt("prop_select_physics")
                    .default_open(true)
                    .show(ui, |ui| physics_ui(ui, &mut physics, selected.instance));
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("prop_select_parts_scroll")
                    .max_height(320.0)
                    .show(ui, |ui| {
                        egui::Grid::new("prop_select_parts")
                            .striped(true)
                            .show(ui, |ui| {
                                for head in [
                                    "part",
                                    "geoset",
                                    "band",
                                    "blend",
                                    "depth",
                                    "alpha test",
                                    "texture",
                                    "sun",
                                ] {
                                    ui.strong(head);
                                }
                                ui.end_row();
                                for (k, p) in selected.parts.iter().enumerate() {
                                    let cells = row_cells(p);
                                    let line = cells.join("  ");
                                    let [first, rest @ ..] = cells;
                                    let row = ui.selectable_label(picked == Some(k), first);
                                    // The row's cells, copied
                                    // from its menu (the other cells are labels).
                                    super::list::copy_menu(
                                        &row,
                                        &line,
                                        u32::try_from(k).unwrap_or(u32::MAX),
                                    );
                                    if row.clicked() {
                                        picked = if picked == Some(k) { None } else { Some(k) };
                                    }
                                    for cell in rest {
                                        ui.label(cell);
                                    }
                                    ui.end_row();
                                }
                            });
                    });
            });
        self.part = picked;
        self.focus_asked |= focus;
        if asked.is_some() {
            self.override_request = asked;
        }
        if effect_asked.is_some() {
            self.effect_request = effect_asked;
        }
        if timeline_asked.is_some() {
            self.timeline_request = timeline_asked;
        }
        if !open {
            self.set(None);
        }
        physics.overlay
    }

    /// The map in view is `map`: a different one clears the selection, the
    /// hover and the hover cost.
    fn on_map(&mut self, map: Option<u32>) {
        if self.map != map {
            *self = Self {
                map,
                ..Self::default()
            };
        }
    }

    /// The hover pick for `pixel` seen from `(eye, focus)`, rerun only when
    /// one of them changed; `ray` casts it.
    fn hover_at(
        &mut self,
        at: ([u32; 2], [f32; 3], [f32; 3]),
        pick: impl FnOnce() -> Option<(usize, Option<usize>)>,
    ) {
        if self.hover_for == Some(at) {
            return;
        }
        self.hover_for = Some(at);
        let began = std::time::Instant::now();
        self.hover = pick();
        let cost = began.elapsed();
        self.hover_cost = (cost, self.hover_cost.1.max(cost));
    }

    /// The pointer left the map (or a button is down): no hover.
    fn hover_off(&mut self) {
        self.hover = None;
        self.hover_for = None;
    }
}

/// The ray through window pixel `pixel` of `extent`, seen from `orbit` with
/// the viewer's field of view `fov_y`.
fn pixel_ray(
    orbit: &eden_render::controls::Orbit,
    fov_y: f32,
    extent: [u32; 2],
    pixel: [u32; 2],
) -> Option<([f32; 3], [f32; 3])> {
    use crate::map_controls::pixels;
    let view = crate::map_controls::pick_view_at(orbit, extent, fov_y);
    eden_render::camera::view_ray(
        &view,
        [pixels(pixel[0]), pixels(pixel[1])],
        [pixels(extent[0]), pixels(extent[1])],
    )
}

impl super::MapView {
    /// After steering, in a viewer with no live session (the explorer, or
    /// `EDEN_MAP=<id>` with its list: captures come from the
    /// latter): Alt + click selects the prop under the pointer (on nothing:
    /// clears), Alt + double-click selects and focuses, `F` or the window's
    /// button focuses the selection; the hover pick on a pointer or camera
    /// move; a posed selection follows its pose.
    #[allow(clippy::too_many_lines, reason = "one egui panel")]
    pub(super) fn select_frame(&mut self, ctx: &egui::Context, steering: Option<&egui::Response>) {
        let viewer = self.session_world.is_none();
        let map = self
            .content
            .as_ref()
            .filter(|_| viewer)
            .map(|content| content.file_id);
        self.select.on_map(map);
        // The window's override (`PropClock::set_prop_override`).
        if let (Some(with), Some(prop)) = (
            self.select.override_request.take(),
            self.select.selected.as_ref().map(|s| s.instance),
        ) {
            let taken = self.clock.props.set_prop_override(prop, with);
            self.select.refused = (!taken).then_some(with);
        }
        // The window's per-prop effect, item and lamp switches
        // (`set_prop_effect`, `set_prop_effect_item`, `PropLamps::set`).
        if let (Some(ask), Some(prop)) = (
            self.select.effect_request.take(),
            self.select.selected.as_ref().map(|s| s.instance),
        ) {
            match ask {
                EffectAsk::Kind(kind, on) => {
                    let set = if kind == EffectKind::Sounds {
                        self.clock.props.set_prop_sound(prop, on)
                    } else {
                        self.clock.props.set_prop_effect(prop, kind, on)
                    };
                    self.select.effect_set = Some((kind, on, set));
                }
                EffectAsk::Item(item, on) => {
                    let set = self.clock.props.set_prop_effect_item(prop, item, on);
                    self.select.effect_set = Some((item.0, on, set));
                }
                EffectAsk::Lamps(on) => {
                    if let (Some(content), Some(scene)) = (
                        self.content.as_ref(),
                        self.renderer
                            .as_mut()
                            .and_then(eden_render::WindowUi::scene),
                    ) {
                        let _parts = self.clock.prop_lamps.set(
                            scene,
                            (content, &self.clock.props),
                            prop,
                            on,
                        );
                    }
                }
            }
        }
        // The window's clip controls.
        if let (Some(ask), Some(at)) = (
            self.select.timeline_request.take(),
            self.select.selected.as_ref().and_then(|s| s.posed),
        ) {
            let _taken = apply_timeline(self.clock.props.animation_mut(), at, ask);
        }
        let (Some(content), Some(orbit)) = (self.content.as_ref().filter(|_| viewer), self.orbit)
        else {
            return;
        };
        let posed = self.clock.props.animation();
        self.select.follow_pose(posed);
        self.select.timeline = self
            .select
            .selected
            .as_ref()
            .and_then(|s| s.posed)
            .and_then(|i| posed.timeline(i));
        self.select.state = self
            .select
            .selected
            .as_ref()
            .and_then(|s| s.posed)
            .and_then(|i| posed.instance_state(i));
        self.select.effects = self.select.selected.as_ref().map(|s| {
            crate::triage::prop_effects(&self.clock.props, content, s.instance, orbit.eye())
        });
        self.select.lamps_on = self
            .select
            .selected
            .as_ref()
            .is_none_or(|s| self.clock.prop_lamps.lamps_on(s.instance));
        let extent = [self.size.width, self.size.height];
        let ppp = ctx.pixels_per_point();
        let alt = ctx.input(|input| input.modifiers.alt);
        let click = steering.filter(|r| alt && r.clicked_by(egui::PointerButton::Primary));
        let mut focus = std::mem::take(&mut self.select.focus_asked);
        if let Some(response) = click {
            let ray = response
                .interact_pointer_pos()
                .and_then(|pos| crate::map_controls::pointer_pixel(pos, ppp, extent))
                .and_then(|pixel| pixel_ray(&orbit, self.fov_y, extent, pixel));
            let picked = ray.and_then(|ray| pick(&content.props, posed, ray));
            focus |= picked.is_some() && response.double_clicked_by(egui::PointerButton::Primary);
            self.select.set(picked);
        }
        focus |= self.select.selected.is_some()
            && !ctx.egui_wants_keyboard_input()
            && ctx.input(|input| input.modifiers.is_none() && input.key_pressed(egui::Key::F));
        if focus && let Some(bounds) = self.select.focus_box() {
            let (centre, radius) = sphere(bounds);
            self.glide.focus_on(&orbit, centre, radius, self.fov_y);
        }
        // The hover shows the pick, so it runs only while Alt (the
        // select modifier) is held; releasing Alt clears it, and without Alt
        // the pick costs nothing.
        let pointer = if alt {
            self.hover_pointer(ctx, steering)
        } else {
            crate::world_ui::HoverPointer::Elsewhere
        };
        match pointer {
            crate::world_ui::HoverPointer::Over {
                pixel,
                buttons: false,
            } => {
                let fov_y = self.fov_y;
                let props = &content.props;
                self.select
                    .hover_at((pixel, orbit.eye(), orbit.focus()), || {
                        pixel_ray(&orbit, fov_y, extent, pixel)
                            .and_then(|ray| nearest(props, posed, ray))
                            .map(|(_, key)| key)
                    });
            }
            // A drag keeps what it started over (no pick while it steers).
            crate::world_ui::HoverPointer::Over { buttons: true, .. } => {}
            crate::world_ui::HoverPointer::Elsewhere => self.select.hover_off(),
        }
        // The hovered part's map prop, lit with the agents' hover effect
        // (`prop_hover`, model effect 5); the selection keeps its box.
        let hovered = self.select.hover.and_then(|(index, pose)| match pose {
            Some(at) => posed.prop_index(at),
            None => content.props.part_origin(index).map(|o| o.instance),
        });
        if hovered != self.clock.prop_hover.hovered()
            && let Some(scene) = self
                .renderer
                .as_mut()
                .and_then(eden_render::WindowUi::scene)
        {
            let effects = crate::agent_view::effects::model_effect_table(content);
            if let Err(error) = self.clock.prop_hover.set(
                scene,
                (content, &self.clock.props),
                effects.as_deref(),
                hovered,
            ) {
                tracing::warn!(%error, "prop hover not drawn");
            }
        }
    }

    /// Selects the map's prop `prop_index` (`PartOrigin::instance`, the
    /// index the triage capture and the properties window print), and with
    /// `focus` eases the camera onto it as `F` does. Whether it exists; an
    /// unknown index leaves the selection as it was. For the Props window.
    pub(crate) fn select_prop(&mut self, prop_index: usize, focus: bool) -> bool {
        let Some(content) = self
            .content
            .as_ref()
            .filter(|_| self.session_world.is_none())
        else {
            return false;
        };
        self.select.on_map(Some(content.file_id));
        let Some(selected) = by_index(&content.props, self.clock.props.animation(), prop_index)
        else {
            return false;
        };
        let bounds = (selected.min, selected.max);
        self.select.set(Some(selected));
        if focus && let Some(orbit) = self.orbit {
            let (centre, radius) = sphere(bounds);
            self.glide.focus_on(&orbit, centre, radius, self.fov_y);
        }
        true
    }

    /// The selected prop's map index, for a list to scroll to its row.
    #[must_use]
    pub(crate) fn selected_prop(&self) -> Option<usize> {
        self.select.selected.as_ref().map(|s| s.instance)
    }

    /// After the frame's camera is set: the wireframe under every egui
    /// shape (the panels and windows stay on top), projected through the
    /// camera the 3D frame is drawn with.
    pub(super) fn select_wireframe(&self, output: &mut egui::FullOutput) {
        if self.select.selected.is_none() {
            return;
        }
        let extent = [self.size.width, self.size.height];
        let ppp = output.pixels_per_point;
        let Some((view_proj, size)) = self
            .orbit
            .and_then(|orbit| projection((&orbit, self.fov_y), extent, ppp))
        else {
            return;
        };
        let shapes = self.select.wireframe(&view_proj, size);
        output.shapes.splice(0..0, shapes);
    }
}

#[cfg(test)]
mod tests;

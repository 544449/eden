//! Form placement: a forms-file section applied to a window and its children.
//!
//! The data is `eden_client::ui_forms` (fileId 96337). This module is the
//! client's two placement functions and the glue onto [`Tree`]:
//!
//! - [`form_size`] is the client's form size rule.
//! - [`form_position`] is the client's form position rule.
//! - [`default_rect`] is the at-defaults part of the client's rect build (steps
//!   2–4): size from the form, else the frame's own; raised to the minimum;
//!   then positioned.
//! - [`add_form_window`] and [`bind_children`] put the result on the tree, as
//!   the client binds a form's controls to children by name hash
//!   ([`Tree::find_child_by_hash`]).
//! - [`place_form`] is the one call a screen makes to place its children from a
//!   named section, e.g. `[UiCharSelect]` or `[ActDlgLogin]`.
//!
//! # The math
//!
//! All in **integer top-down** coordinates. `W × H` is the parent's size, or
//! the root's when the control has lock `s`; `D` is the form's `DefSize`; `s`
//! is the control spec and `fs` the frame's size. Halvings are unsigned shifts,
//! sums wrap in 32 bits.
//!
//! | Locks | x | Locks | y |
//! |---|---|---|---|
//! | `l`, `lr` | `s.x` (+ inset if `lz`) | `t`, `tb` | `s.y` (+ top inset if `tz`; for `tb`, if **`bz`**) |
//! | `r` | `W + s.w + s.x − D.w − fs.w` (− inset if `rz`) | `b` | `H − D.h + s.y + s.h − fs.h` (− inset if `bz`) |
//! | `h` | `W/2 − fs.w/2 + s.x` | `v` | `H/2 − fs.h/2 + s.y` |
//! | none | `W/2 − D.w/2 + s.x + s.w/2 − fs.w/2` | none | same in y |
//!
//! Then, for lock `s`, the parent's origin is subtracted. The size get returns the
//! spec size, except that `lr` (with a non-zero width) grows it by `W − D.w`,
//! minus the `lz`/`rz` insets and floored at 1, and `tb` likewise in y. A zero
//! spec size stays zero ("the frame's own size").
//!
//! `ScaleMode = contain` replaces both: `k = min(W/D.w, H/D.h)` (0 when
//! `W = H = 0`), size `k · s.size`, position `(W − D.w·k)/2 + k·s.x`
//! (letterboxed). With `h` the scaled x is `D.w/2 − s.w/2 + s.x`; with `v`
//! the scaled y is `D.h/2 − fs.h/2 + s.y` (**the spec width but the frame
//! height**, as written). At exactly `k == 1` the `h`/`v` terms are skipped.
//!
//! # Details
//!
//! - Scaled: `y = (int)(k_y · s.h)` beside `x = (int)(k_x · s.w)`; mode 1
//!   (contain) makes both `min(W/D.w, H/D.h)`, any other non-zero mode keeps
//!   `W/D.w` and `H/D.h` apart (Eden builds contain only); `W = H = 0` leaves
//!   both factors 0.
//! - The float-to-unsigned conversion requires `≥ 0` and floors, so the root
//!   size to `W × H` under lock `s` truncates; the other float-to-int
//!   conversions are `(int)` casts, toward zero.
//! - On desktop the safe zone is `{0, 0, 1, 1}`, so [`SafeZone::NONE`] is the client's value.
//! - The per-frame minimum replaces the form's minimum size **per axis** where it is non-zero (the
//!   form is asked only when an axis is 0), then the size is `max(size, min)`.
//!
//! # Where Eden differs
//!
//! The client re-runs the position getter on every layout pass while a frame is at
//! defaults. Eden places the default once and hands the tree a
//! [`FramePosition`] anchored by the lock letters ([`anchor_flags`]). For `l`,
//! `r`, `lr` and the unlocked centre that re-resolves to the same rect up to
//! integer rounding of the halvings. It is **not** the same for `s` (the tree
//! anchors to the parent, not the screen) or for `contain` (the tree does not
//! rescale), which stay at their first placement.

pub mod plain;

use eden_client::ui_forms::{UiForm, UiFormControl, UiForms, locks};

use super::layout::{FramePosition, frame_flags};
use super::scale::{Rect, Unit};
use super::tree::{FrameId, Tree, frame_name_hash, spec::FrameSpec};

/// The display safe zone, as fractions of the root: the left and bottom
/// insets and the right and top edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SafeZone {
    /// Left inset, a fraction of the root width.
    pub left: f32,
    /// Bottom inset, a fraction of the root height.
    pub bottom: f32,
    /// Right edge, a fraction of the root width (1 = no inset).
    pub right: f32,
    /// Top edge, a fraction of the root height (1 = no inset).
    pub top: f32,
}

impl SafeZone {
    /// The static value `{0, 0, 1, 1}`: no inset anywhere. The desktop
    /// client's value (module docs).
    pub const NONE: Self = Self {
        left: 0.0,
        bottom: 0.0,
        right: 1.0,
        top: 1.0,
    };
}

impl Default for SafeZone {
    fn default() -> Self {
        Self::NONE
    }
}

/// What a placement is measured against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormSpace {
    /// The parent's content size, frame units (`Coord2u`).
    pub parent: [u32; 2],
    /// The root (screen) size, frame units.
    pub root: [Unit; 2],
    /// The parent's origin, subtracted under lock `s` (`Coord2i`).
    pub origin: [i32; 2],
    /// The safe zone.
    pub safe: SafeZone,
}

/// `(int)` of a float, as the client converts: truncation toward zero,
/// saturating where C would be undefined.
#[allow(
    clippy::cast_possible_truncation,
    reason = "the client's (int) conversion"
)]
fn trunc(v: f32) -> i32 {
    v as i32
}

/// The float-to-unsigned conversion (assumed: truncation).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the client's (unsigned) conversion"
)]
fn trunc_u(v: f32) -> u32 {
    v as u32
}

#[allow(clippy::cast_precision_loss, reason = "frame sizes are far below 2^24")]
fn float(v: u32) -> f32 {
    v as f32
}

#[allow(
    clippy::cast_precision_loss,
    reason = "frame coordinates are far below 2^24"
)]
fn float_i(v: i32) -> f32 {
    v as f32
}

/// `v` rounded when it is within float noise of an integer, else `v`.
fn snap_ulp(v: Unit) -> Unit {
    let r = v.round();
    if (v - r).abs() < 1e-3 { r } else { v }
}

fn has(locks: u32, bit: u32) -> bool {
    locks & bit != 0
}

/// `W × H`: the root under lock `s`, else the parent.
fn reference(ctl: &UiFormControl, space: &FormSpace) -> [u32; 2] {
    if has(ctl.locks, locks::SCREEN) {
        space.root.map(trunc_u)
    } else {
        space.parent
    }
}

/// The safe-zone insets in frame units, each `(int)`-converted as the client
/// does: `[left, right, bottom, top]`.
fn insets(space: &FormSpace) -> [i32; 4] {
    let [rw, rh] = space.root;
    let s = space.safe;
    [
        trunc(s.left * rw),
        trunc(rw * (1.0 - s.right)),
        trunc(s.bottom * rh),
        trunc(rh * (1.0 - s.top)),
    ]
}

/// The contain factor `min(W/D.w, H/D.h)`, 0 when `W = H = 0`. `None` for a
/// zero `DefSize`, which the client refuses.
fn contain_factor(form: &UiForm, [w, h]: [u32; 2]) -> Option<f32> {
    let [dw, dh] = form.def_size.map(u32::from);
    if dw == 0 || dh == 0 {
        return None;
    }
    if w == 0 && h == 0 {
        return Some(0.0);
    }
    Some((float(w) / float(dw)).min(float(h) / float(dh)))
}

/// The form's size (see the module docs): the control's size in
/// frame units. A zero component means "the frame's own size".
pub fn form_size(form: &UiForm, ctl: &UiFormControl, space: &FormSpace) -> [u32; 2] {
    let [w, h] = reference(ctl, space);
    let [sw, sh] = ctl.size.map(u32::from);
    if form.contain {
        let k = contain_factor(form, [w, h]).unwrap_or(0.0);
        return [trunc_u(k * float(sw)), trunc_u(k * float(sh))];
    }
    let [dw, dh] = form.def_size.map(u32::from);
    let [inset_l, inset_r, inset_b, inset_t] = insets(space);
    let stretch = |span: u32, reference: u32, design: u32, cuts: [(u32, i32); 2]| {
        let mut v = span
            .wrapping_add(reference)
            .wrapping_sub(design)
            .cast_signed();
        for (bit, inset) in cuts {
            if has(ctl.locks, bit) {
                v = v.wrapping_sub(inset);
            }
        }
        if v < 2 { 1 } else { v.cast_unsigned() }
    };
    let mut out = [sw, sh];
    if sw != 0 && has(ctl.locks, locks::LEFT) && has(ctl.locks, locks::RIGHT) {
        out[0] = stretch(
            sw,
            w,
            dw,
            [(locks::LEFT_SAFE, inset_l), (locks::RIGHT_SAFE, inset_r)],
        );
    }
    if sh != 0 && has(ctl.locks, locks::TOP) && has(ctl.locks, locks::BOTTOM) {
        out[1] = stretch(
            sh,
            h,
            dh,
            [(locks::BOTTOM_SAFE, inset_b), (locks::TOP_SAFE, inset_t)],
        );
    }
    out
}

/// The form's position (see the module docs): the control's top-left
/// corner, top-down, relative to the parent's content, for a frame of `size`.
pub fn form_position(
    form: &UiForm,
    ctl: &UiFormControl,
    space: &FormSpace,
    size: [u32; 2],
) -> [i32; 2] {
    let [w, h] = reference(ctl, space);
    let [x, y] = if form.contain {
        contain_position(form, ctl, [w, h], size)
    } else {
        edge_position(form, ctl, space, [w, h], size)
    };
    if has(ctl.locks, locks::SCREEN) {
        [
            x.wrapping_sub(space.origin[0]),
            y.wrapping_sub(space.origin[1]),
        ]
    } else {
        [x, y]
    }
}

#[allow(clippy::many_single_char_names, reason = "the client's own W, H, x, y")]
fn edge_position(
    form: &UiForm,
    ctl: &UiFormControl,
    space: &FormSpace,
    [w, h]: [u32; 2],
    [fw, fh]: [u32; 2],
) -> [i32; 2] {
    let l = ctl.locks;
    let [dw, dh] = form.def_size.map(u32::from);
    let [px, py] = ctl.pos.map(|p| i32::from(p).cast_unsigned());
    let [sw, sh] = ctl.size.map(u32::from);
    let [inset_l, inset_r, inset_b, inset_t] = insets(space);

    let x = if has(l, locks::LEFT) {
        let x = px.cast_signed();
        if has(l, locks::LEFT_SAFE) {
            x.wrapping_add(inset_l)
        } else {
            x
        }
    } else if has(l, locks::RIGHT) {
        let x = w
            .wrapping_add(sw)
            .wrapping_add(px)
            .wrapping_sub(dw)
            .wrapping_sub(fw)
            .cast_signed();
        if has(l, locks::RIGHT_SAFE) {
            x.wrapping_sub(inset_r)
        } else {
            x
        }
    } else if has(l, locks::H_CENTRE) {
        ((w >> 1).wrapping_sub(fw >> 1).wrapping_add(px)).cast_signed()
    } else {
        ((w >> 1)
            .wrapping_sub(dw >> 1)
            .wrapping_add(px)
            .wrapping_add(sw >> 1)
            .wrapping_sub(fw >> 1))
        .cast_signed()
    };

    let y = if has(l, locks::TOP) {
        let y = py.cast_signed();
        // `tb` tests `bz` (0x80), `t` tests `tz` (0x400); both add the top
        // inset, as the client does.
        let safe = if has(l, locks::BOTTOM) {
            locks::BOTTOM_SAFE
        } else {
            locks::TOP_SAFE
        };
        if has(l, safe) {
            y.wrapping_add(inset_t)
        } else {
            y
        }
    } else if has(l, locks::BOTTOM) {
        let y = h
            .wrapping_sub(dh)
            .wrapping_add(py)
            .wrapping_add(sh)
            .wrapping_sub(fh)
            .cast_signed();
        if has(l, locks::BOTTOM_SAFE) {
            y.wrapping_sub(inset_b)
        } else {
            y
        }
    } else if has(l, locks::V_CENTRE) {
        ((h >> 1).wrapping_sub(fh >> 1).wrapping_add(py)).cast_signed()
    } else {
        ((h >> 1)
            .wrapping_sub(dh >> 1)
            .wrapping_add(py)
            .wrapping_add(sh >> 1)
            .wrapping_sub(fh >> 1))
        .cast_signed()
    };
    [x, y]
}

fn contain_position(
    form: &UiForm,
    ctl: &UiFormControl,
    [w, h]: [u32; 2],
    [_, fh]: [u32; 2],
) -> [i32; 2] {
    let [px, py] = ctl.pos.map(i32::from);
    // The client refuses a zero DefSize; Eden keeps the control's position.
    let Some(k) = contain_factor(form, [w, h]) else {
        return [px, py];
    };
    let [dw, dh] = form.def_size.map(u32::from);
    #[allow(clippy::float_cmp, reason = "the client compares with 1.0 exactly")]
    let (bx, by) = if k == 1.0 {
        (px, py)
    } else {
        let l = ctl.locks;
        let sw = u32::from(ctl.size[0]);
        let bx = if has(l, locks::H_CENTRE) {
            (dw >> 1)
                .wrapping_sub(sw >> 1)
                .wrapping_add(px.cast_unsigned())
                .cast_signed()
        } else {
            px
        };
        let by = if has(l, locks::V_CENTRE) {
            (dh >> 1)
                .wrapping_sub(fh >> 1)
                .wrapping_add(py.cast_unsigned())
                .cast_signed()
        } else {
            py
        };
        (trunc(k * float_i(bx)), trunc(k * float_i(by)))
    };
    // C's `/ 2` on an int: truncation toward zero.
    let half = |span: u32, design: u32| trunc(float(span) - float(design) * k).wrapping_div(2);
    [half(w, dw).wrapping_add(bx), half(h, dh).wrapping_add(by)]
}

/// The lock letters as the tree's anchor flags ([`frame_flags`]): `l`, `r`,
/// `t`, `b` keep that edge; both of an axis stretch; neither (`h`, `v`, or
/// none) centres. A `contain` form centres both axes (its letterbox is
/// centred). See "Where Eden differs".
pub fn anchor_flags(form: &UiForm, ctl: &UiFormControl) -> u32 {
    if form.contain {
        return 0;
    }
    [
        (locks::LEFT, frame_flags::LEFT),
        (locks::RIGHT, frame_flags::RIGHT),
        (locks::TOP, frame_flags::TOP),
        (locks::BOTTOM, frame_flags::BOTTOM),
    ]
    .into_iter()
    .filter(|(lock, _)| has(ctl.locks, *lock))
    .fold(0, |acc, (_, flag)| acc | flag)
}

/// The at-defaults rect the rect build gives a form-placed frame: the form size
/// (a zero axis takes `native`, the frame's own size), raised to the minimum
/// (per axis: `frame_min` where non-zero, else the form's `SizeMin`), then
/// [`form_position`]. Top-down, relative to the parent's content.
pub fn default_rect(
    form: &UiForm,
    ctl: &UiFormControl,
    space: &FormSpace,
    native: [Unit; 2],
    frame_min: [Unit; 2],
) -> Rect {
    let [sw, sh] = form_size(form, ctl, space);
    let [nw, nh] = native;
    // Per axis: the frame's own minimum where non-zero, else the form's.
    let axis = |own: Unit, form: u16| match trunc_u(own) {
        0 => u32::from(form),
        own => own,
    };
    let [mw, mh] = [
        axis(frame_min[0], ctl.min[0]),
        axis(frame_min[1], ctl.min[1]),
    ];
    // The size stays `f32` (a native size keeps its fraction); only
    // the position math takes it truncated.
    let own = |size: u32, native: Unit, min: u32| {
        let size = if size == 0 { native } else { float(size) };
        size.max(float(min))
    };
    let [w, h] = [own(sw, nw, mw), own(sh, nh, mh)];
    let [x, y] = form_position(form, ctl, space, [trunc_u(w), trunc_u(h)]);
    Rect::new(float_i(x), float_i(y), w, h)
}

/// The space a child of `parent` is placed in.
fn space_of(tree: &Tree, parent: FrameId, safe: SafeZone) -> FormSpace {
    let root = tree.rect(tree.root()).unwrap_or_default();
    // The content size: what `add_anchored` and relayout resolve against.
    let [pw, ph] = tree.content_size(parent);
    // One parent rect gives `W`/`H`, the origin lock `s` subtracts (top-down)
    // and the origin the result is placed from: Eden's content rect (the frame
    // rect less its content inset).
    let frame = tree.abs_rect(parent).unwrap_or_default();
    let [inset_l, inset_t, _, _] = tree.content_inset(parent);
    FormSpace {
        parent: [trunc_u(pw), trunc_u(ph)],
        root: [root.w, root.h],
        origin: [trunc(frame.x + inset_l), trunc(frame.y + inset_t)],
        safe,
    }
}

/// Adds a window placed by form `form`'s control `control`: its default rect
/// becomes `spec.rect` (the spec's own size is the native size), its minimum
/// ([`Tree::set_min_size`]) the form's `SizeMin` where the spec's nonclient
/// has none, and the lock
/// letters become its default anchor ([`Tree::set_default_anchor`]). A saved
/// placement still wins, as for any window.
///
/// # Errors
///
/// The spec, unchanged, when the form has no such control.
pub fn add_form_window(
    tree: &mut Tree,
    parent: FrameId,
    mut spec: FrameSpec,
    form: &UiForm,
    control: &'static str,
    safe: SafeZone,
) -> Result<FrameId, FrameSpec> {
    let Some(ctl) = form.control(control) else {
        return Err(spec);
    };
    let space = space_of(tree, parent, safe);
    let frame_min = spec.nonclient.map_or([0.0; 2], |n| n.min);
    spec.rect = default_rect(form, ctl, &space, [spec.rect.w, spec.rect.h], frame_min);
    // The rect build step 3: the frame's own minimum if it has one, else the
    // form's SizeMin, held by the tree on every relayout and resize.
    let form_min = !(frame_min[0] > 0.0 && frame_min[1] > 0.0) && ctl.min != [0, 0];
    let flags = anchor_flags(form, ctl);
    let id = tree.add(parent, spec);
    if form_min {
        tree.set_min_size(id, ctl.min.map(f32::from));
    }
    tree.set_default_anchor(id, flags);
    Ok(id)
}

/// The form's set: every control of `form` that names a direct child of
/// `parent` (by [`frame_name_hash`], so case-insensitively) is placed at its
/// default rect and anchored by its lock letters. Returns the children bound,
/// in form order; a control with no such child is skipped, as the client's
/// lookup returns null.
///
/// The rect is the client's integer math on the truncated parent size; the
/// anchor is taken against the parent's exact size, so the child sits on
/// that rect now and keeps its edge distances from there.
pub fn bind_children(
    tree: &mut Tree,
    parent: FrameId,
    form: &UiForm,
    safe: SafeZone,
) -> Vec<FrameId> {
    let space = space_of(tree, parent, safe);
    let size = tree.content_size(parent);
    let mut bound = Vec::new();
    for ctl in &form.controls {
        let Some(child) = tree.find_child_by_hash(parent, frame_name_hash(&ctl.name)) else {
            continue;
        };
        // The frame's current size stands in for the native size. An anchor
        // re-resolve can leave it a float ulp under an integer, which the
        // integer math would truncate a whole unit; snap that back.
        let native = tree
            .rect(child)
            .map_or([0.0; 2], |r| [r.w, r.h].map(snap_ulp));
        let rect = default_rect(form, ctl, &space, native, [0.0; 2]);
        let flags = anchor_flags(form, ctl);
        // The rect build step 3 on every pass: the form's SizeMin as the frame's
        // own minimum (a zero pair leaves the frame's as it is).
        if ctl.min != [0, 0] {
            tree.set_min_size(child, ctl.min.map(f32::from));
        }
        tree.set_position(child, FramePosition::from_rect(rect, size, flags));
        bound.push(child);
    }
    bound
}

/// [`place_form`]'s refusal: the forms file has no section by that name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoSuchForm;

impl std::fmt::Display for NoSuchForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the forms file has no such form")
    }
}

impl std::error::Error for NoSuchForm {}

/// Places section `form` of the forms file onto `parent`'s direct children by
/// name, as [`bind_children`] does. This is the call a screen makes after
/// creating its children, e.g. the character select's `UiCharSelect`.
///
/// Children resolve in the parent's **content** rect, as the client's do: the
/// frame rect is inset by the frame's client border. A skinned parent must
/// therefore carry that border as its [`Tree::set_content_inset`] (e.g. the
/// login dialog's: y-up `{14, 16, 14, 10}`, top-down `[14, 10, 14, 16]`); with
/// none, children land on the outer edge.
///
/// The rects are the client's for the tree's current root size and UI scale.
/// Until the next call the anchors keep each child's edge distances, which
/// matches the client within one frame unit (the client re-truncates the
/// parent size each pass). **Call it again after [`Tree::set_scale`] or a
/// parent resize** to land on the client's rects exactly. A second call is
/// idempotent.
///
/// # Errors
///
/// [`NoSuchForm`] when `forms` has no section `form`; nothing is placed.
pub fn place_form(
    tree: &mut Tree,
    parent: FrameId,
    forms: &UiForms,
    form: &'static str,
    safe: SafeZone,
) -> Result<Vec<FrameId>, NoSuchForm> {
    let form = forms.form(form).ok_or(NoSuchForm)?;
    Ok(bind_children(tree, parent, form, safe))
}

#[cfg(test)]
mod tests;

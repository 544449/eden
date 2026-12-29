//! The floaters' frames: the model number,
//! the model text and the float, one frame per floater over the game frame,
//! created from an `eden_client::floaters::Spawn`, laid out once at birth (base
//! scale, stacking) and then advanced and re-placed on its agent every frame
//! until its spline ends.
//!
//! | Here | What it does |
//! |---|---|
//! | [`Floaters::spawn`] | makes a floater's frame (layer −8) |
//! | [`Floaters::frame`] | births, ages and places them each frame |
//! | [`Floater`]'s draw | builds the number from its glyphs |
//!
//! Assumed: the number's glyph block is centred on its frame, the skill name
//! hangs 20 under the frame's bottom, and the model text draws its text at
//! native size (the pop scale moves only its rect).

use std::collections::BTreeMap;

use eden_client::chat::WireSink;
use eden_client::floaters::{
    self as rules, Bounds, LINE_PAD, LINE_ROWS, LINE_START, MODEL_PAD, ModelState, NAME_DROP,
    NAME_STYLE, NUMBER_HEIGHT, NUMBER_RISE_BASE, SPLINE_TEXT, SkillMode, Spawn, Stacker,
    TEXT_EFFECTS, TEXT_RISE_BASE,
};
use eden_client::ui_strings::{StringKey, WireHandle};

use super::agent_text::{BIND_PAD, bind_rect, text_colour};
use super::inspect::TextSource;
use super::measure::{Measure, label_size};
use super::screens::loading::faded;
use super::strings::TextSlot;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::tree::{Tree, control::Control, control::FrameView, spec::FrameSpec};
use super::{Blend, DrawList, FrameId, Rect, Resources, Unit};

/// The model number's layer; the other two take the same (assumed).
pub const LAYER: i32 = -8;

/// The opaque white the glyphs and the icon are drawn with.
const WHITE: [u8; 4] = [0xff; 4];

/// One drawn agent as the floaters read it this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatAnchor {
    /// The model float's anchor (`0.75·h + 12` up) in NDC; `None`: hidden.
    pub model: Option<[f32; 2]>,
    /// The float's (`h + 12` up).
    pub line: Option<[f32; 2]>,
    /// The eye's squared distance to the agent.
    pub dist_sq: f32,
}

/// What a birth reads besides the anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatPrefs {
    /// Pref value 7, `FloaterScale` (0..=100).
    pub floater_scale: u32,
}

/// What a floater shows.
#[derive(Debug)]
enum Look {
    /// The model number: the glyphs on `atlas`, an icon, or a name.
    Number {
        glyphs: Vec<u8>,
        atlas: u32,
        icon: Option<u32>,
        name: Option<(LabelText, Option<[u8; 4]>)>,
    },
    /// The model text / the float: one text line.
    Text {
        label: LabelText,
        colour: Option<[u8; 4]>,
        style: u32,
    },
}

/// How a floater moves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    /// The model float on spline `spline`, at age `t`.
    Model {
        spline: usize,
        t: f32,
        s0: f32,
        dy0: f32,
        state: ModelState,
    },
    /// The float on row `row`.
    Line { row: usize, dy: f32, alpha: u8 },
}

/// One floater frame's control.
#[derive(Debug)]
pub struct Floater {
    agent: u32,
    look: Look,
    motion: Motion,
    /// OURS: the motion aged while unborn (its text not landed): when it
    /// ends, the floater goes unshown, as a shown one would by then.
    unborn: Motion,
    /// The coded line's handle, released with the frame.
    handle: Option<WireHandle>,
    /// Laid out.
    born: bool,
    /// The sideways offset stacking gave it.
    dx: Unit,
    /// The last bound rect (y-up), for the others' stacking.
    bounds: Bounds,
    /// The model's or the text's native size, frame units.
    native: [Unit; 2],
    /// The skill name's native size (number with a name).
    name_size: [Unit; 2],
    /// A number's amount, for GWToolbox's combined numbers
    /// ([`Floaters::take_number`]); `None` for a text.
    amount: Option<i32>,
}

impl Floater {
    /// The agent it rises over.
    #[must_use]
    pub const fn agent(&self) -> u32 {
        self.agent
    }

    /// Its current alpha, `0..=1`.
    #[must_use]
    pub fn alpha(&self) -> f32 {
        match self.motion {
            Motion::Model { state, .. } => state.alpha,
            Motion::Line { alpha, .. } => f32::from(alpha) / 255.0,
        }
    }

    const fn is_line(&self) -> bool {
        matches!(self.motion, Motion::Line { .. })
    }

    /// The frame size: a model's `native · s0`; a line's text `+ 3`.
    fn frame_size(&self) -> [Unit; 2] {
        match self.motion {
            Motion::Model { s0, .. } => [self.native[0] * s0, self.native[1] * s0],
            Motion::Line { .. } => [self.native[0] + BIND_PAD, self.native[1] + BIND_PAD],
        }
    }

    /// The offset over the anchor: `(dx, dy)`.
    const fn offset(&self) -> [Unit; 2] {
        let dy = match self.motion {
            Motion::Model { state, .. } => state.dy,
            Motion::Line { dy, .. } => dy,
        };
        [self.dx, dy]
    }

    /// One frame's age; `false` when it is done.
    fn advance(&mut self, dt: f32) -> bool {
        advance_motion(&mut self.motion, dt)
    }

    /// One frame's wait for the text; `false` when its lifetime is over.
    fn wait(&mut self, dt: f32) -> bool {
        advance_motion(&mut self.unborn, dt)
    }

    fn draw_number(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        scale: f32,
    ) {
        let Look::Number {
            glyphs,
            atlas,
            icon,
            name,
        } = &self.look
        else {
            return;
        };
        let rect = view.rect;
        let (cx, cy) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        let width = self.native[0];
        let left = cx - width * scale * 0.5;
        let size = rules::GLYPH_SIZE * scale;
        let top = if name.is_some() {
            rect.y + (NUMBER_HEIGHT * scale - size) * 0.5
        } else {
            cy - size * 0.5
        };
        if let Some((tex, _)) = res.image(*atlas) {
            let mut x = left;
            for &g in glyphs {
                let quad = Rect::new(x, top, size, size);
                out.push_quad(
                    view.scale.to_device(quad),
                    rules::glyph_uv(g),
                    tex,
                    WHITE,
                    Blend::Alpha,
                );
                x += rules::GLYPH_ADVANCE * scale;
            }
        }
        if let Some((tex, _)) = icon.and_then(|file| res.image(file)) {
            #[allow(clippy::cast_precision_loss, reason = "a few glyphs")]
            let digits = glyphs.len() as f32 * rules::GLYPH_ADVANCE;
            let quad = Rect::new(left + (digits + rules::ICON_GAP) * scale, top, size, size);
            out.push_quad(
                view.scale.to_device(quad),
                [0.0, 0.0, 1.0, 1.0],
                tex,
                WHITE,
                Blend::Alpha,
            );
        }
        if let Some((label, colour)) = name {
            let [w, h] = self.name_size;
            let line = Rect::new(cx - w * 0.5, rect.y + rect.h + NAME_DROP - h, w, h);
            draw_label(view, out, res, label, *colour, NAME_STYLE, line);
        }
    }
}

/// One text line at `rect`, as the text control draws it.
fn draw_label(
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
    label: &LabelText,
    colour: Option<[u8; 4]>,
    style: u32,
    rect: Rect,
) {
    let Some((now, generation)) = label.resolve(res) else {
        return;
    };
    let slots = now.slots();
    let req = TextRequest {
        text: now.rich(),
        rect,
        style,
        extra_effects: TEXT_EFFECTS,
        colour,
        flags: LayoutFlags(LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots: &slots,
        frame: view.id,
        generation,
    };
    let _ = text::frame_layer_text(out, res, &req, view);
}

impl Control for Floater {
    fn kind(&self) -> &'static str {
        "agent_floater"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if !self.born {
            return;
        }
        faded(self.alpha(), out, |out| match (&self.look, self.motion) {
            (Look::Number { .. }, Motion::Model { state, .. }) => {
                self.draw_number(view, out, res, state.scale);
            }
            (
                Look::Text {
                    label,
                    colour,
                    style,
                },
                _,
            ) => {
                let [w, h] = self.native;
                let r = view.rect;
                let line = Rect::new(r.x + (r.w - w) * 0.5, r.y + (r.h - h) * 0.5, w, h);
                draw_label(view, out, res, label, *colour, *style, line);
            }
            _ => {}
        });
    }
}

/// What a number needs of the skill table: the icon and the name.
pub trait SkillLook {
    /// The skill icon file id.
    fn icon(&self, skill: u32) -> Option<u32>;
    /// The skill's name string id.
    fn name(&self, skill: u32) -> Option<u32>;
}

/// The floaters, oldest first (both kinds in one list), with the stacking bit
/// and an optional hold.
#[derive(Debug, Default)]
pub struct Floaters {
    frames: Vec<FrameId>,
    stacker: Stacker,
    /// **OURS** (the headless shot): every floater stays at this age.
    hold: Option<f32>,
}

impl Floaters {
    /// **OURS**: floaters born from now stay at age `t` seconds (`None`:
    /// they age with the frames).
    pub fn set_hold(&mut self, t: Option<f32>) {
        self.hold = t;
    }

    /// How many are up (born or waiting for their text).
    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Whether none are.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// GWToolbox's `combine_overhead_numbers`
    /// (`GameSettings.cpp` 983–992): agent `agent`'s live number floater
    /// goes, and its amount is returned for the new one to add. A number holds
    /// no coded line.
    pub fn take_number(&mut self, tree: &mut Tree, agent: u32) -> Option<i32> {
        let at = self.frames.iter().rposition(|&f| {
            tree.control_mut::<Floater>(f)
                .is_some_and(|c| c.agent == agent && c.amount.is_some())
        })?;
        let frame = self.frames.remove(at);
        let amount = tree.control_mut::<Floater>(frame).and_then(|c| c.amount);
        tree.remove(frame);
        amount
    }

    /// A frame for `spawn`, hidden until its birth (`relation_foe(agent)`: the
    /// relation agent none, unknown or an enemy).
    pub fn spawn(
        &mut self,
        tree: &mut Tree,
        sink: &mut dyn WireSink,
        spawn: Spawn,
        skills: Option<&dyn SkillLook>,
        relation_foe: &dyn Fn(u32) -> bool,
    ) {
        let amount = match &spawn {
            Spawn::Number(n) => Some(n.amount),
            Spawn::Text(_) | Spawn::Line(_) => None,
        };
        let (agent, look, motion, handle) = match spawn {
            Spawn::Number(n) => {
                let foe = n.relation_agent == 0 || relation_foe(n.relation_agent);
                let (icon, name) = match n.skill {
                    Some((skill, SkillMode::Icon)) => (skills.and_then(|s| s.icon(skill)), None),
                    Some((skill, SkillMode::Name)) => (
                        None,
                        skills.and_then(|s| s.name(skill)).map(|id| {
                            (LabelText::client(id), text_colour(rules::name_colour(foe)))
                        }),
                    ),
                    None => (None, None),
                };
                let look = Look::Number {
                    glyphs: rules::glyphs(n.amount),
                    atlas: rules::atlas_file(n.ty, n.amount, foe),
                    icon,
                    name,
                };
                let motion = model_motion(rules::number_spline(n.amount), NUMBER_RISE_BASE);
                (n.agent, look, motion, None)
            }
            Spawn::Text(t) => {
                let look = Look::Text {
                    label: LabelText::client(t.string_id),
                    colour: text_colour(t.colour),
                    style: t.style,
                };
                (
                    t.agent,
                    look,
                    model_motion(SPLINE_TEXT, TEXT_RISE_BASE),
                    None,
                )
            }
            Spawn::Line(l) => {
                let handle = sink.submit(l.text);
                let look = Look::Text {
                    label: LabelText::Client(TextSlot::new(StringKey::Wire(handle))),
                    colour: text_colour(l.colour),
                    style: l.style,
                };
                let motion = Motion::Line {
                    row: l.row,
                    dy: LINE_START,
                    alpha: 0,
                };
                (l.agent, look, motion, Some(handle))
            }
        };
        let floater = Floater {
            agent,
            look,
            motion,
            unborn: motion,
            handle,
            born: false,
            dx: 0.0,
            bounds: Bounds::default(),
            native: [0.0, 0.0],
            name_size: [0.0, 0.0],
            amount,
        };
        let spec = FrameSpec::new(Rect::new(0.0, 0.0, 0.0, 0.0), Box::new(floater));
        let frame = tree.add(tree.root(), spec);
        tree.set_identity(frame, Some(rules_child_id(agent)), None);
        tree.set_layer(frame, LAYER);
        tree.set_mouse_enabled(frame, false);
        tree.set_visible(frame, false);
        self.frames.push(frame);
    }

    /// One frame: each born floater ages by `dt` (its end destroys it) and
    /// is re-placed on its agent's anchor; then each unborn one whose text
    /// has landed is born (base scale, first rect, stacking). A floater
    /// whose agent is not drawn, or is past [`rules::RANGE`] at birth, goes;
    /// so does one whose text has not landed within its lifetime.
    /// Returns the coded lines' handles the gone ones held, for the caller
    /// to release (`WireSink::release`).
    #[must_use]
    #[allow(clippy::too_many_lines, reason = "one frame's age, birth and stacking")]
    pub fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        anchors: &BTreeMap<u32, FloatAnchor>,
        prefs: FloatPrefs,
        dt: f32,
    ) -> Vec<WireHandle> {
        let Some(root) = tree.rect(tree.root()) else {
            return Vec::new();
        };
        let view = [root.w, root.h];
        let ui = *tree.scale();
        let dt = if self.hold.is_some() { 0.0 } else { dt };
        let mut gone = Vec::new();
        // Age and place the born ones.
        for &frame in &self.frames {
            let Some(f) = tree.control_mut::<Floater>(frame) else {
                gone.push(frame);
                continue;
            };
            if !f.born {
                continue;
            }
            if !f.advance(dt) {
                gone.push(frame);
                continue;
            }
            let anchor = anchors.get(&f.agent).copied();
            let ndc = anchor.and_then(|a| if f.is_line() { a.line } else { a.model });
            match ndc {
                Some(ndc) => {
                    let (rect, size) = place(f, ndc, view);
                    f.bounds = rect;
                    set_frame(tree, frame, rect, size, view);
                }
                None => tree.set_visible(frame, false),
            }
        }
        // Births, against every floater already up.
        let mut others: Vec<Bounds> = Vec::new();
        for &frame in &self.frames {
            if let Some(f) = tree.control_mut::<Floater>(frame)
                && f.born
                && !gone.contains(&frame)
            {
                others.push(f.bounds);
            }
        }
        let frames = self.frames.clone();
        for frame in frames {
            if gone.contains(&frame) {
                continue;
            }
            let Some(f) = tree.control_mut::<Floater>(frame) else {
                continue;
            };
            if f.born {
                continue;
            }
            let anchor = anchors.get(&f.agent).copied();
            let Some(anchor) = anchor.filter(|a| a.dist_sq <= rules::RANGE * rules::RANGE) else {
                gone.push(frame);
                continue;
            };
            if !measure(f, res, &ui) {
                if !f.wait(dt) {
                    gone.push(frame);
                }
                continue;
            }
            if let Motion::Model {
                s0,
                spline,
                t,
                dy0,
                state,
            } = &mut f.motion
            {
                *s0 = rules::base_scale(ui.chrome, prefs.floater_scale, Some(anchor.dist_sq));
                *t = self.hold.unwrap_or(0.0);
                if let Some(next) = rules::model_state(*spline, *t, *s0, *dy0) {
                    *state = next;
                }
            } else if let (Motion::Line { row, dy, alpha }, Some(hold)) = (&mut f.motion, self.hold)
                && let Some(r) = LINE_ROWS.get(*row)
            {
                *dy = LINE_START + r.speed * hold;
                *alpha = rules::line_alpha(r, *dy).unwrap_or(0);
            }
            let ndc = if f.is_line() {
                anchor.line
            } else {
                anchor.model
            };
            let mut rect = Bounds::default();
            if let Some(ndc) = ndc {
                rect = place(f, ndc, view).0;
            }
            if f.is_line() {
                self.stacker
                    .prevent(&mut rect, &mut f.dx, &others, LINE_PAD);
            } else if others.len() == 1 && !others.iter().any(Bounds::valid) {
                let w = f.frame_size()[0];
                rules::shift_right(&mut rect, &mut f.dx, w + MODEL_PAD);
            } else if !others.is_empty() {
                self.stacker
                    .prevent(&mut rect, &mut f.dx, &others, MODEL_PAD);
            }
            f.born = true;
            let placed = ndc.map(|ndc| place(f, ndc, view));
            if let Some((r, _)) = placed {
                f.bounds = r;
            }
            others.push(f.bounds);
            match placed {
                Some((r, size)) => set_frame(tree, frame, r, size, view),
                None => tree.set_visible(frame, false),
            }
        }
        gone.into_iter()
            .filter_map(|frame| self.remove(tree, frame))
            .collect()
    }

    fn remove(&mut self, tree: &mut Tree, frame: FrameId) -> Option<WireHandle> {
        let handle = tree
            .control_mut::<Floater>(frame)
            .and_then(|f| f.handle.take());
        tree.remove(frame);
        self.frames.retain(|&f| f != frame);
        handle
    }

    /// Every floater goes (a map change); the handles to release.
    #[must_use]
    pub fn close(&mut self, tree: &mut Tree) -> Vec<WireHandle> {
        self.frames
            .clone()
            .into_iter()
            .filter_map(|frame| self.remove(tree, frame))
            .collect()
    }
}

/// One frame of `motion`'s age; `false` when it is done.
fn advance_motion(motion: &mut Motion, dt: f32) -> bool {
    match motion {
        Motion::Model {
            spline,
            t,
            s0,
            dy0,
            state,
        } => {
            *t += dt;
            match rules::model_state(*spline, *t, *s0, *dy0) {
                Some(next) => {
                    *state = next;
                    true
                }
                None => false,
            }
        }
        Motion::Line { row, dy, alpha } => {
            let Some(r) = LINE_ROWS.get(*row) else {
                return false;
            };
            *dy += r.speed * dt;
            match rules::line_alpha(r, *dy) {
                Some(a) => {
                    *alpha = a;
                    true
                }
                None => false,
            }
        }
    }
}

/// The floater frames' id for `agent`.
const fn rules_child_id(agent: u32) -> u32 {
    agent.wrapping_add(0x100_0000)
}

fn model_motion(spline: usize, dy0: f32) -> Motion {
    Motion::Model {
        spline,
        t: 0.0,
        s0: 1.0,
        dy0,
        state: ModelState {
            scale: 0.0,
            alpha: 0.0,
            dy: dy0,
        },
    }
}

/// The native size once the text is measurable: a number's `16c (+42)` by
/// `52` (with a name, `max(w, name w)` by `52 + name h`); a text's line.
/// `false` while a text has not landed.
fn measure(f: &mut Floater, res: &mut Resources, ui: &super::UiScale) -> bool {
    let line = |label: &LabelText, style: u32, res: &mut Resources| {
        label_size(
            res,
            ui,
            label,
            &[],
            Measure::line(style).effects(TEXT_EFFECTS),
        )
    };
    match &f.look {
        Look::Number {
            glyphs, icon, name, ..
        } => {
            #[allow(clippy::cast_precision_loss, reason = "a few glyphs")]
            let mut w = glyphs.len() as f32 * rules::GLYPH_ADVANCE;
            let mut h = NUMBER_HEIGHT;
            if icon.is_some() {
                w += rules::ICON_WIDTH;
            }
            if let Some((label, _)) = name {
                let Some(size) = line(label, NAME_STYLE, res) else {
                    return false;
                };
                f.name_size = size;
                w = w.max(size[0]);
                h += size[1];
            }
            f.native = [w, h];
            true
        }
        Look::Text { label, style, .. } => match line(label, *style, res) {
            Some(size) => {
                f.native = size;
                true
            }
            None => false,
        },
    }
}

/// The frame-rect bind with the offset: the rect centred on the anchor's point
/// plus `(dx, dy)`, kept inside the view's sides; and the frame size.
fn place(f: &Floater, ndc: [f32; 2], view: [Unit; 2]) -> (Bounds, [Unit; 2]) {
    let [dx, dy] = f.offset();
    let point = [
        f32::midpoint(ndc[0], 1.0) * view[0] + dx,
        f32::midpoint(ndc[1], 1.0) * view[1] + dy,
    ];
    let size = f.frame_size();
    let (rect, _) = bind_rect(point, size, view);
    (
        Bounds {
            l: rect.l,
            b: rect.b,
            r: rect.r,
            t: rect.t,
        },
        size,
    )
}

fn set_frame(tree: &mut Tree, frame: FrameId, rect: Bounds, size: [Unit; 2], view: [Unit; 2]) {
    tree.set_rect(frame, Rect::new(rect.l, view[1] - rect.t, size[0], size[1]));
    tree.set_visible(frame, true);
}

#[cfg(test)]
mod tests {
    use eden_client::chat::WireSink;
    use eden_client::floaters::{FloaterType, NumberSpawn, Spawn};
    use eden_client::ui_strings::{WireHandle, WireText};

    use super::Floaters;

    struct Sink;

    impl WireSink for Sink {
        fn submit(&mut self, _text: WireText) -> WireHandle {
            WireHandle(1)
        }

        fn release(&mut self, _handle: WireHandle) {}
    }

    fn number(agent: u32, amount: i32) -> Spawn {
        Spawn::Number(NumberSpawn {
            agent,
            ty: FloaterType::Health,
            amount,
            relation_agent: 0,
            skill: None,
        })
    }

    /// `CombineFloaters`: `take_number` hands back agent 5's number and
    /// destroys its frame; agent 6's stays.
    #[test]
    fn a_taken_number_leaves_with_its_amount() {
        let mut tree = crate::game::test_support::tree([800, 600]);
        let mut floaters = Floaters::default();
        for spawn in [number(5, -40), number(6, -7)] {
            floaters.spawn(&mut tree, &mut Sink, spawn, None, &|_| true);
        }
        assert_eq!(floaters.take_number(&mut tree, 5), Some(-40));
        assert_eq!(floaters.len(), 1);
        assert_eq!(floaters.take_number(&mut tree, 5), None);
        assert_eq!(floaters.take_number(&mut tree, 6), Some(-7));
    }
}

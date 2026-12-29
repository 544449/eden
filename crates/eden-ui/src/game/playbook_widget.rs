//! GWToolbox's Current Playbook widget (`Widgets/PlaybookWidget.cpp` `Draw`
//! at `048730134`): on no background, in "Text color" with a black shadow,
//! the nearest instruction's name at the top left (a smaller font), its lines
//! below it (wrapped), then "N away" with "Show distance"; while more than one
//! instruction is in range `<` and `>` at the top right step through them, and
//! "Show playbooks button" adds a button that opens the Playbooks window.
//! Without an instruction: "No playbook entry", or "No playbook for this map
//! or build" when no playbook applies.
//!
//! The rules are `eden_client::qol::playbook`'s; the host decides what it
//! shows and when it is open. **OURS**: the client's faces at the step whose
//! digits are as tall as GWToolbox's (as `super::favor`), Eden's place, the
//! buttons are the client's standard buttons with text.
//!
//! Source: layout and behaviour from GWToolbox++ `PlaybookWidget.cpp` (MIT).

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::alcohol::{AlcoholFrame, Step, plain};
use super::layout::frame_flags;
use super::strings::StringState;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::window_frame;
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// The frame name.
pub const FRAME_NAME: &str = "EdenPlaybook";
/// `min_width` and a first height, device px at 1× (**OURS** height).
pub const DEFAULT_SIZE: [Unit; 2] = [300.0, 160.0];
/// Where it opens (**OURS**): under the Favor widget's place.
pub const DEFAULT_RECT: Rect = Rect::new(16.0, 350.0, DEFAULT_SIZE[0], DEFAULT_SIZE[1]);
/// The title's share of the text size (`title_scale`).
const TITLE_SHARE: f32 = 0.75;
/// `TextShadowed`'s offset, px.
const SHADOW_PX: f32 = 1.0;
/// The gap between the header buttons and the text below, units.
const GAP: Unit = 2.0;

/// What the widget shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaybookView {
    /// The instruction's name; `None` without one.
    pub title: Option<String>,
    /// Its lines.
    pub lines: Vec<String>,
    /// "N away" ("Show distance"), game units.
    pub distance: Option<u32>,
    /// The message without an instruction ([`EdenText::PlaybookNone`] or
    /// [`EdenText::PlaybookNoEntry`]).
    pub message: Option<EdenText>,
    /// More than one instruction in range: `<` and `>`.
    pub cycle: bool,
    /// "Show playbooks button".
    pub button: bool,
    /// "Text size", px.
    pub text_px: u32,
    /// "Text color", RGBA.
    pub colour: [u8; 4],
}

/// What a press on the widget asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybookAction {
    /// `<`: the previous instruction in range.
    Previous,
    /// `>`: the next one.
    Next,
    /// The Playbooks button: open the window.
    Open,
}

#[derive(Debug)]
struct PlaybookFrame {
    view: PlaybookView,
    generation: u32,
    title_step: Step,
    line_step: Step,
}

fn eden(res: &mut Resources, text: EdenText, num: Option<u32>) -> Option<(RichText, u32)> {
    let key = StringKey::Eden { text, num };
    let rich = match res.strings().get(key) {
        StringState::Ready(t) => t.rich().clone(),
        StringState::Pending | StringState::Failed(_) => return None,
    };
    Some((rich, res.strings().version(key)))
}

impl Control for PlaybookFrame {
    fn kind(&self) -> &'static str {
        "eden_playbook"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // The text stays in the frame (`ImGui` clips to its window).
        out.with_clip(view.scale.to_device(view.rect), |out| {
            self.body(view, out, res);
        });
    }
}

impl PlaybookFrame {
    /// The title, the lines and the distance, top down.
    fn body(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let bw = button::native_height(view.scale);
        #[allow(clippy::cast_precision_loss, reason = "a pixel size up to 48")]
        let px = self.view.text_px as f32;
        let v = &self.view;
        let buttons = v.cycle || v.button;
        let reserved = if buttons { bw * 3.0 } else { 0.0 };
        let mut y = r.y;
        if let Some(title) = &v.title {
            let h = AlcoholFrame::line(
                out,
                res,
                view,
                &plain(title),
                Rect::new(r.x, y, (r.w - reserved).max(0.0), r.h),
                px * TITLE_SHARE,
                SHADOW_PX,
                &self.title_step,
                self.generation,
                v.colour,
            );
            y += h.max(if buttons { bw } else { 0.0 }) + GAP;
        } else if buttons {
            y += bw + GAP;
        }
        let wrap = LayoutFlags(0);
        let put =
            |out: &mut DrawList, res: &mut Resources, rich: &RichText, generation, y: &mut Unit| {
                let rest = (r.bottom() - *y).max(0.0);
                *y += AlcoholFrame::lines(
                    out,
                    res,
                    view,
                    (rich, Rect::new(r.x, *y, r.w, rest), wrap),
                    px,
                    SHADOW_PX,
                    &self.line_step,
                    generation,
                    v.colour,
                );
            };
        if let Some(message) = v.message {
            if let Some((rich, version)) = eden(res, message, None) {
                put(out, res, &rich, version, &mut y);
            }
            return;
        }
        for line in &v.lines {
            put(out, res, &plain(line), self.generation, &mut y);
        }
        if let Some(d) = v.distance
            && let Some((rich, version)) = eden(res, EdenText::PlaybookAway, Some(d))
        {
            put(out, res, &rich, version, &mut y);
        }
    }
}

/// The open widget.
#[derive(Debug)]
pub struct PlaybookWidget {
    /// Its frame.
    pub frame: FrameId,
    /// `<`, `>` and the Playbooks button, when shown.
    buttons: [Option<FrameId>; 3],
}

impl PlaybookWidget {
    /// Opens it at [`DEFAULT_RECT`] (its size in device px, as GWToolbox's).
    #[must_use]
    pub fn open(tree: &mut Tree, view: &PlaybookView) -> Self {
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let size_unit = super::text_size::gwtb_unit(tree.scale());
        let size = [DEFAULT_SIZE[0] / size_unit, DEFAULT_SIZE[1] / size_unit];
        let rect = Rect::new(DEFAULT_RECT.x, DEFAULT_RECT.y, size[0], size[1]);
        let frame = PlaybookFrame {
            view: view.clone(),
            generation: 0,
            title_step: Step::default(),
            line_step: Step::default(),
        };
        let least = super::window_styles::GWTB_MIN_PX / unit;
        let frame =
            window_frame::add_toolbox_widget(tree, rect, Box::new(frame), [least; 2], FRAME_NAME);
        let mut out = Self {
            frame,
            buttons: [None; 3],
        };
        out.place_buttons(tree, view);
        out
    }

    /// The header buttons the view asks for, at the frame's top right.
    fn place_buttons(&mut self, tree: &mut Tree, view: &PlaybookView) {
        for b in self.buttons.iter_mut().filter_map(Option::take) {
            tree.remove(b);
        }
        let w = tree.rect(self.frame).map_or(0.0, |r| r.w);
        let bh = button::native_height(tree.scale());
        let wanted = [(view.cycle, "<"), (view.cycle, ">"), (view.button, "...")];
        let mut x = w;
        for (slot, &(on, label)) in self.buttons.iter_mut().zip(&wanted).rev() {
            if !on {
                continue;
            }
            x -= bh;
            let b = Button::new(
                LabelText::Authored(RichText::from_text(label)),
                TextSource::Runtime,
                ButtonSkin::Standard,
            );
            *slot = Some(tree.add_anchored(
                self.frame,
                FrameSpec::new(Rect::new(x, 0.0, bh, bh), Box::new(b)),
                frame_flags::RIGHT | frame_flags::TOP,
            ));
        }
    }

    /// Re-projects `view`.
    pub fn update(&mut self, tree: &mut Tree, view: &PlaybookView) {
        let buttons_changed = {
            let Some(f) = tree.control_mut::<PlaybookFrame>(self.frame) else {
                return;
            };
            if f.view == *view {
                return;
            }
            let changed = (f.view.cycle, f.view.button) != (view.cycle, view.button);
            f.view = view.clone();
            f.generation = f.generation.wrapping_add(1);
            changed
        };
        if buttons_changed {
            self.place_buttons(tree, view);
        }
    }

    /// A press of one of its buttons.
    #[must_use]
    pub fn on_notify(&self, notify: Notify) -> Option<PlaybookAction> {
        let Notify::Activated(id) = notify else {
            return None;
        };
        let at = self.buttons.iter().position(|b| *b == Some(id))?;
        [
            PlaybookAction::Previous,
            PlaybookAction::Next,
            PlaybookAction::Open,
        ]
        .get(at)
        .copied()
    }

    /// What it shows (tests, shots).
    #[must_use]
    pub fn view(&self, tree: &mut Tree) -> Option<PlaybookView> {
        tree.control_mut::<PlaybookFrame>(self.frame)
            .map(|f| f.view.clone())
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

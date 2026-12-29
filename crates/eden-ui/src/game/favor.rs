//! GWToolbox's Favor of the Gods overlay (`FavorTracker::Draw`): the skill's
//! name over the favor left, in "Text color" (white) with a black shadow, on
//! no background.
//! **OURS**: an Eden feature ported from GWToolbox; shown from the Options
//! (`EdenPref::FavorWidget`, hidden by default as GWToolbox's widgets). The
//! rules are `eden_client::favor`'s; the host decides when it is open.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`, `Widgets/FavorTracker.cpp`) |
//! |---|---|
//! | [`DEFAULT_SIZE`] | `SetNextWindowSize(200, 60, FirstUseEver)` `:203` |
//! | the label | `GetSkillName(Favor_of_the_Gods)` at `text_size × 0.55` `:208`–`:211` |
//! | the value | `favor_str` at `text_size` (24) `:213`–`:214`, both `TextShadowed` |
//!
//! Eden's divergences: the client's bitmap faces at the step whose digits are
//! as tall as GWToolbox's (`super::alcohol`'s line); no tooltip; the place is
//! Eden's and is not saved.
//!
//! Source: layout from GWToolbox++ `FavorTracker.cpp` (`origin/dev`
//! `090f4ef59`).

use eden_client::ui_strings::StringKey;

use super::alcohol::{AlcoholFrame, Step, plain};
use super::strings::StringState;
use super::widgets::window_frame;
use super::{Control, DrawList, FrameId, FrameView, Rect, Resources, Tree, Unit};

/// The frame name.
pub const FRAME_NAME: &str = "EdenFavor";
/// `SetNextWindowSize(ImVec2(200.0f, 60.0f))`, device px at 1×.
pub const DEFAULT_SIZE: [Unit; 2] = [200.0, 60.0];
/// Where it opens (**OURS**): under the Alcohol widget's place.
pub const DEFAULT_RECT: Rect = Rect::new(16.0, 280.0, DEFAULT_SIZE[0], DEFAULT_SIZE[1]);
/// `Settings::text_size`'s default (the
/// "Text size" row, [`FavorView::text_px`]).
pub const TEXT_PX: u32 = 24;
/// The label's share of it (`text_size * 0.55f`).
const LABEL_SHARE: f32 = 0.55;
/// `TextShadowed`'s offset, px.
const SHADOW_PX: f32 = 1.0;

/// The value line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FavorValue {
    /// A client string (the time: `TimeToEncString`).
    Key(StringKey),
    /// Literal text (`"{done}/20"`).
    Plain(String),
}

/// What the overlay shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FavorView {
    /// The skill's name.
    pub label: Option<StringKey>,
    /// The favor left.
    pub value: FavorValue,
    /// "Text size" (`text_size`), GWToolbox px.
    pub text_px: u32,
    /// "Text color" (`text_color`), RGBA; the shadow stays black.
    pub colour: [u8; 4],
}

/// The overlay's one frame.
#[derive(Debug)]
struct FavorFrame {
    view: FavorView,
    /// Bumped when the value changes (the band key).
    generation: u32,
    label_step: Step,
    value_step: Step,
}

/// `key`'s runs and version, once landed.
fn resolve(res: &mut Resources, key: StringKey) -> Option<(eden_client::ui_art::RichText, u32)> {
    let rich = match res.strings().get(key) {
        StringState::Ready(t) => t.rich().clone(),
        StringState::Pending | StringState::Failed(_) => return None,
    };
    Some((rich, res.strings().version(key)))
}

impl Control for FavorFrame {
    fn kind(&self) -> &'static str {
        "eden_favor"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let mut y = r.y;
        #[allow(clippy::cast_precision_loss, reason = "a pixel size up to 48")]
        let text_px = self.view.text_px as f32;
        if let Some((rich, version)) = self.view.label.and_then(|k| resolve(res, k)) {
            y += AlcoholFrame::line(
                out,
                res,
                view,
                &rich,
                Rect::new(r.x, y, r.w, r.h),
                text_px * LABEL_SHARE,
                SHADOW_PX,
                &self.label_step,
                version,
                self.view.colour,
            );
        }
        let value = match &self.view.value {
            FavorValue::Key(k) => resolve(res, *k),
            FavorValue::Plain(s) => Some((plain(s), self.generation)),
        };
        if let Some((rich, generation)) = value {
            let rest = (r.bottom() - y).max(0.0);
            let _ = AlcoholFrame::line(
                out,
                res,
                view,
                &rich,
                Rect::new(r.x, y, r.w, rest),
                text_px,
                SHADOW_PX,
                &self.value_step,
                generation,
                self.view.colour,
            );
        }
    }
}

/// The open overlay.
#[derive(Debug)]
pub struct FavorWidget {
    /// Its frame.
    pub frame: FrameId,
}

impl FavorWidget {
    /// Opens it at [`DEFAULT_RECT`] (its size in device px, as GWToolbox's).
    #[must_use]
    pub fn open(tree: &mut Tree, view: &FavorView) -> Self {
        let unit = super::text_size::gwtb_unit(tree.scale());
        let size = [DEFAULT_SIZE[0] / unit, DEFAULT_SIZE[1] / unit];
        let rect = Rect::new(DEFAULT_RECT.x, DEFAULT_RECT.y, size[0], size[1]);
        let frame = FavorFrame {
            view: view.clone(),
            generation: 0,
            label_step: Step::default(),
            value_step: Step::default(),
        };
        // GWToolbox's widget resizes (`GetWinFlags()`, no
        // `NoResize`; `window_styles::GWTB`), down to `ImGui`'s least size;
        // its body draws in the frame's rect, the body moves it.
        let least = super::window_styles::GWTB_MIN_PX / tree.scale().px_per_unit.max(f32::EPSILON);
        let frame =
            window_frame::add_toolbox_widget(tree, rect, Box::new(frame), [least; 2], FRAME_NAME);
        Self { frame }
    }

    /// Re-projects `view`.
    pub fn update(&self, tree: &mut Tree, view: &FavorView) {
        if let Some(f) = tree.control_mut::<FavorFrame>(self.frame)
            && f.view != *view
        {
            f.view = view.clone();
            f.generation = f.generation.wrapping_add(1);
        }
    }

    /// What it shows (tests, shots).
    #[must_use]
    pub fn view(&self, tree: &mut Tree) -> Option<FavorView> {
        tree.control_mut::<FavorFrame>(self.frame)
            .map(|f| f.view.clone())
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

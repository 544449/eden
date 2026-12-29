//! The experience bar, a pure projection of what
//! `eden_client::player_stats` computes. The in-game clock is
//! [`super::game_clock`].
//!
//! - [`XpBar`]: the bar labelled "Level: N" (`0x335`), its full length the level's span, its
//!   fill the XP into it, no sweep; default rect `16,104 200x13` top-left.
//! - The button: "Spend Attribute Points" (`0x336`), shown while there are points to spend.
//! - A press on the bar targets yourself.
//!
//! The bar is drawn in skin 4 (`XP_SKIN`: the green
//! fill 205430 under the 205438 frame, as the party bars draw theirs).
//!
//! Eden's divergences: the button is re-placed by each update, not when the bar is
//! resized ([`button_rect`]); the tooltip (`0x306` / `0x307`, the XP left,
//! [`XpBarFrame::tip`]) is drawn by the bar while hovered, not as a popup; no
//! vertical orientation; no Ctrl-click alert (`CtoS 35` value 2).
//! **GWToolbox's**, an Eden: Interface option (`EdenPref::XpProgressLabel`,
//! default on): past level 20 the label is "cur / max xp"
//! (`GameSettings::SetXpBarLabel`, `df4d30ba3`; [`XpLabel::Progress`]).
//!
//! Source: the progress label is transcribed from GWToolbox `GameSettings.cpp` (`df4d30ba3`).

use eden_client::player_stats::XpLabel;
use eden_client::ui_strings::StringKey;

use super::party::bar as party_bar;
use super::skin::image_uv;
use super::strings::{TextSlot, shown};
use super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::widgets::button::{Button, ButtonSkin};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};

/// `LevelProgress`'s default rect at 1024 × 768 (`[GmView]`
/// `LevelProgress = 16,104,200,13,lt`).
pub const XP_RECT: Rect = Rect::new(16.0, 104.0, 200.0, 13.0);
/// The level-up button's least width (raised to the bar's, [`button_rect`]);
/// the height entry is unused (the native height is).
pub const BUTTON_SIZE: [Unit; 2] = [160.0, 20.0];
/// The bar's fill skin: 4, the green fill 205430.
const XP_SKIN: u8 = 4;
/// A fill texture's side, texels (`party::bar`'s `FILL_TEXELS`, 16).
const FILL_TEXELS: Unit = 16.0;
/// The label colour (the loading bar's, `0xfff0f0f0`).
const LABEL_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// Untinted.
const WHITE: [u8; 4] = [0xff; 4];

/// The bar, its fill and the "Level: N" label.
#[derive(Debug)]
pub struct XpBarFrame {
    max: u32,
    curr: u32,
    label: TextSlot,
    /// GWToolbox's progress label's tail, " xp" (`0x308`).
    suffix: Option<TextSlot>,
    /// The controlled agent a press selects.
    agent: Option<u32>,
    /// The mobile interface is on: a tap is a click, which selects nothing.
    tap: bool,
    /// The level (the tooltip's string).
    level: u32,
    /// The tooltip's slot: its XP-left line holds while a new count lands.
    tip_slots: super::widgets::tooltip::TipSlots,
}

/// From this level the tooltip counts toward a skill point (`0x307`).
const MAX_LEVEL: u32 = eden_client::player_stats::MAX_LEVEL;

impl XpBarFrame {
    /// The fill, `0..=1`.
    #[must_use]
    pub fn fraction(&self) -> f32 {
        if self.max == 0 {
            return 0.0;
        }
        #[allow(clippy::cast_precision_loss, reason = "a fill fraction")]
        let f = self.curr as f32 / self.max as f32;
        f.clamp(0.0, 1.0)
    }
}

impl Control for XpBarFrame {
    fn kind(&self) -> &'static str {
        "xp_bar"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.draw_bar(view, out, res);
        // The experience tip while hovered.
        if view.pointer.is_some()
            && let Some(key) = self.tip()
        {
            super::widgets::tooltip::draw_line_tip_kept(
                out,
                res,
                view.scale,
                view.rect,
                &super::widgets::tooltip::TipPlacement::default(),
                &[(key, None)],
                &self.tip_slots,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if self.tap {
            let click = matches!(ev, FrameEvent::Release { inside: true });
            return click.then_some(Notify::Activated(view.id));
        }
        let agent = self.agent?;
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::SelectAgent { agent })
    }
}

impl XpBarFrame {
    /// The experience tip: string `0x306` below level 20, else `0x307`, with
    /// the XP left in
    /// the level's span (`max − curr`). `None` before the level is known.
    #[must_use]
    pub fn tip(&self) -> Option<StringKey> {
        use eden_client::player_stats::text::XP_TIPS;
        let [next_level, skill_point] = XP_TIPS;
        if self.level == 0 {
            return None;
        }
        let id = if self.level < MAX_LEVEL {
            next_level
        } else {
            skill_point
        };
        StringKey::numbered(id, &[self.max.saturating_sub(self.curr)])
    }

    fn draw_bar(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let bar = view.rect;
        // Skin [`XP_SKIN`]: its fill texture inside a border of 2 all round,
        // the frame template over the bar (the
        // party bars' drawing, `party::bar`).
        let b = party_bar::BAR_BORDER;
        let client = Rect::new(
            bar.x + b,
            bar.y + b,
            (bar.w - 2.0 * b).max(0.0),
            (bar.h - 2.0 * b).max(0.0),
        );
        let art = party_bar::fill_source(XP_SKIN).and_then(|s| party_bar::FILL_ART.get(s).copied());
        if let Some((tex, size)) = art.and_then(|a| res.image(a)) {
            let [s0, t0, s1, t1] = image_uv([0, 0], size, size);
            let span = s1 - s0;
            for (quad, u0, u1) in party_bar::fill_quads(client, self.fraction()) {
                let uv = [
                    s0 + span * (u0 / FILL_TEXELS),
                    t0,
                    s0 + span * (u1 / FILL_TEXELS),
                    t1,
                ];
                out.push_quad(view.scale.to_device(quad), uv, tex, WHITE, Blend::Alpha);
            }
        }
        // The frame template before the label, so the label's
        // top row (a 14-px cell centred in the 13-unit bar reaches the 2-px
        // border) is not drawn over. Assumed: the client's label is over its
        // frame.
        super::skin::nine_slice(
            out,
            res,
            party_bar::FRAME_ART,
            bar,
            view.scale,
            WHITE,
            Blend::Alpha,
        );
        if let Some((text, mut generation)) = shown(&self.label, res.strings()) {
            let mut rich = text.rich().clone();
            if let Some((tail, g)) = self.suffix.as_ref().and_then(|s| shown(s, res.strings())) {
                rich.runs.extend(tail.rich().runs.iter().cloned());
                // Both are monotonic, so the sum is.
                generation = generation.wrapping_add(g);
            }
            let req = TextRequest {
                text: &rich,
                rect: bar,
                style: u32::MAX,
                extra_effects: effect::SOFT_SHADOW,
                colour: Some(LABEL_COLOUR),
                flags: LayoutFlags(
                    LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
                ),
                hovered_anchor: None,
                slots: &[],
                frame: view.id,
                generation,
            };
            let _ = text::frame_text(out, res, &req, view);
        }
    }
}

/// What the experience bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XpView {
    /// `(max, curr)` (`eden_client::player_stats::xp_bar`).
    pub bar: (u32, u32),
    /// The level, for the tooltip.
    pub level: u32,
    /// The label (`eden_client::player_stats::xp_label`).
    pub label: XpLabel,
    /// The Spend Attribute Points button shows.
    pub level_up: bool,
    /// The controlled agent (a press targets it).
    pub agent: Option<u32>,
}

/// The level-up button's rect for the bar at `bar` on a `screen`: at
/// least as wide as the bar, on the inner side — under the bar (1 apart)
/// when the bar's centre is in the screen's upper half, else over it; flush
/// with its right edge when the centre is in the right half, else its left.
/// The height is the button's native height (`button::native_height`:
/// one default line + the button's client border); the
/// width floor [`BUTTON_SIZE`]`[0]` stands in for its native width (the label
/// is not measured here; the bar's 200 is wider either way).
#[must_use]
pub fn button_rect(bar: Rect, screen: [Unit; 2], scale: &super::UiScale) -> Rect {
    let w = BUTTON_SIZE[0].max(bar.w);
    let h = super::widgets::button::native_height(scale);
    let right_half = bar.x + bar.w * 0.5 > screen[0] * 0.5;
    let upper_half = bar.y + bar.h * 0.5 < screen[1] * 0.5;
    let x = if right_half { bar.x + bar.w - w } else { bar.x };
    let y = if upper_half {
        bar.y + bar.h + 1.0
    } else {
        bar.y - 1.0 - h
    };
    Rect::new(x, y, w, h)
}

/// The open experience bar.
#[derive(Debug)]
pub struct XpBar {
    /// The bar.
    pub bar: FrameId,
    /// The level-up button.
    pub button: FrameId,
}

impl XpBar {
    /// Opens the bar for `view`.
    pub fn open(tree: &mut Tree, view: &XpView) -> Self {
        let root = tree.root();
        let bar = tree.add(
            root,
            FrameSpec::new(
                XP_RECT,
                Box::new(XpBarFrame {
                    max: view.bar.0,
                    curr: view.bar.1,
                    label: TextSlot::new(label_key(view.label)),
                    suffix: suffix(view.label),
                    agent: view.agent,
                    tap: false,
                    level: view.level,
                    tip_slots: super::widgets::tooltip::TipSlots::default(),
                }),
            ),
        );
        tree.set_identity(bar, None, Some("LevelProgress"));
        // Its saved HUD row.
        tree.set_hud_key(bar, super::layout::hud::LEVEL_PROGRESS);
        let screen = tree.rect(root).unwrap_or_default();
        let button_rect = button_rect(XP_RECT, [screen.w, screen.h], &tree.scale().clone());
        let id = eden_client::player_stats::text::SPEND_POINTS;
        let button = tree.add(
            root,
            FrameSpec::new(
                button_rect,
                Box::new(Button::new(
                    LabelText::client(id),
                    TextSource::Authored(id),
                    ButtonSkin::Standard,
                )),
            ),
        );
        let out = Self { bar, button };
        out.update(tree, view);
        out
    }

    /// Re-projects `view`: the label is re-keyed only when its key changes
    /// (the client's on a level change; GWToolbox's on an XP change too).
    pub fn update(&self, tree: &mut Tree, view: &XpView) {
        let tap = tree.is_mobile();
        if let Some(b) = tree.control_mut::<XpBarFrame>(self.bar) {
            let key = label_key(view.label);
            if b.label.key() != key {
                b.label.set_key(key);
            }
            if b.suffix.is_some() != matches!(view.label, XpLabel::Progress { .. }) {
                b.suffix = suffix(view.label);
            }
            (b.max, b.curr) = view.bar;
            b.agent = view.agent;
            b.tap = tap;
            b.level = view.level;
        }
        // The button follows the bar wherever it went (a
        // saved row, the mobile placement). On the mobile interface that is
        // over the stat bars, which paint above it: the bar has layer 0, they
        // layer 1, so the client hides the button under them too.
        if let Some(bar) = tree.rect(self.bar) {
            let screen = tree.rect(tree.root()).unwrap_or_default();
            let at = button_rect(bar, [screen.w, screen.h], &tree.scale().clone());
            if tree.rect(self.button) != Some(at) {
                tree.set_rect(self.button, at);
            }
        }
        tree.set_visible(self.button, view.level_up);
    }

    /// Closes both frames.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.button);
        tree.remove(self.bar);
    }
}

/// "Level: N", or GWToolbox's "cur / max" (`text_encode(0x7a1e, 1, cur, 2,
/// max)`).
fn label_key(label: XpLabel) -> StringKey {
    use eden_client::player_stats::text::{LEVEL, XP_PROGRESS};
    let (id, key) = match label {
        XpLabel::Level(level) => (LEVEL, StringKey::numbered(LEVEL, &[level])),
        XpLabel::Progress { curr, max } => {
            (XP_PROGRESS, StringKey::numbered(XP_PROGRESS, &[curr, max]))
        }
    };
    key.unwrap_or(StringKey::Id(id))
}

/// The progress label's " xp" tail (string `0x308`).
fn suffix(label: XpLabel) -> Option<TextSlot> {
    matches!(label, XpLabel::Progress { .. })
        .then(|| TextSlot::new(StringKey::Id(eden_client::player_stats::text::XP_SUFFIX)))
}

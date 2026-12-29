//! The hair stylist's host (`eden_ui::game::hair_stylist`): `StoC
//! InteractUi` kind 3 opens it; it keeps the worn look, the previewed one and
//! the credits (`StoC 15`, features 101 and 102), and sends one
//! `SetAppearance` only on the yes of its confirm box after Apply's press.
//!
//! The client's Apply: with the extreme check on it asks one extreme makeover
//! credit, else one makeover credit (an extreme one when no plain one is left);
//! with the credit a yes/no box (`87543` / `87544`), without one a
//! single-button box (`87741`). The yes sends the modified appearance and
//! closes the window.
//!
//! While [`TRANSFORM_LIVE`] is off and the session is not the mock, Apply's
//! press shows a plain message and sends nothing.

use eden_client::armory::style::{self, StyleChange};
use eden_client::game_order::GameOrder;
use eden_client::session::flow::TRANSFORM_LIVE;
use eden_client::ui_creation::AppearanceProperty;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_client::vendor::unlock_skill::FeatureTable;
use eden_link::game::{ItemMessage, MiscMessage};
use eden_ui::game::dlg_msg::{ConfirmBox, ConfirmText, ERROR_BUTTON, MsgBox};
use eden_ui::game::hair_stylist::{DIALOG_CODE, HairNotify, HairStylistWindow, HairView, text};
use eden_ui::game::{Notify, Tree};

/// `StoC InteractUi`'s kind that opens the hair stylist.
pub(crate) const INTERACT_HAIR: u8 = 3;
/// The makeover credit's account feature.
pub(crate) const FEATURE_MAKEOVER: u32 = 101;
/// The extreme makeover credit's account feature.
pub(crate) const FEATURE_EXTREME: u32 = 102;
/// The boxes' button labels: yes and no.
const YES: u32 = 25;
const NO: u32 = 26;
/// The size's stops (`-8..=7`) and the lowest.
const HEIGHT_STOPS: u32 = 16;
const HEIGHT_MIN: i8 = -8;

/// The host between frames.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the open request, the two checks and the send switch, each its own"
)]
pub(crate) struct HairHost {
    /// Kind 3 came: open on the next frame.
    open: bool,
    window: Option<HairStylistWindow>,
    /// The controlled player's worn appearance word.
    worn: Option<u32>,
    /// The previewed word (the extreme makeover's sex flip included).
    look: Option<u32>,
    extreme: bool,
    helm: bool,
    features: FeatureTable,
    /// The yes/no box over Apply.
    confirm: Option<ConfirmBox>,
    /// A one-button box (no credit, or the switched-off message).
    note: Option<MsgBox>,
    /// Sends are allowed (the switch on, or the mock session).
    live: bool,
    seed: u32,
    orders: Vec<GameOrder>,
    dirty: bool,
    /// A map load came: the window goes at the next frame (the game view's
    /// children are destroyed).
    map_closed: bool,
}

impl HairHost {
    /// A host whose Apply sends only when `live` (the switch, or the mock).
    pub(crate) fn new(live: bool) -> Self {
        Self {
            live: live || TRANSFORM_LIVE,
            seed: 0x9e37_79b9,
            ..Self::default()
        }
    }

    /// A map load.
    pub(crate) fn map_loaded(&mut self) {
        self.open = false;
        self.map_closed = true;
    }

    /// One item-feed message.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        match *m {
            ItemMessage::InteractUi { kind, .. } if kind == INTERACT_HAIR => {
                self.open = true;
                self.dirty = true;
            }
            ItemMessage::Account(MiscMessage::AccountFeature {
                feature,
                values: [a, b],
            }) => {
                self.features
                    .set(u32::from(feature), u32::from(a), u32::from(b));
                self.dirty = true;
            }
            _ => {}
        }
    }

    /// The controlled player's worn word (the Armory's subject), each frame.
    pub(crate) fn set_worn(&mut self, word: Option<u32>) {
        if self.worn != word {
            self.worn = word;
            if self.look.is_none() || self.window.is_none() {
                self.look = word;
            }
            self.dirty = true;
        }
    }

    /// The previewed word while the window is open (the `Preview` doll's).
    pub(crate) fn preview(&self) -> Option<u32> {
        self.window.as_ref().and(self.look)
    }

    /// The previewed word while open (every strip's face dolls).
    pub(crate) fn face_request(&self) -> Option<u32> {
        self.window.as_ref().and(self.look)
    }

    /// The helm check (the `Preview` doll leaves the head piece out when off).
    pub(crate) const fn helm(&self) -> bool {
        self.helm
    }

    /// Whether the window is open.
    #[cfg(test)]
    pub(crate) fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// The orders since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }

    fn view(&self) -> HairView {
        let look = self.look.and_then(style::style_view);
        let picks = look
            .as_ref()
            .map_or([(0, None); 4], |v| v.picks.map(|p| (p.count, p.selected)));
        let changed = self.look.is_some() && self.look != self.worn;
        let credits = [
            self.features.remain(FEATURE_MAKEOVER),
            self.features.remain(FEATURE_EXTREME),
        ];
        let short = if self.extreme {
            credits[1] == 0
        } else {
            credits == [0, 0]
        };
        HairView {
            picks,
            height: look.map_or(0, |v| v.height),
            extreme: self.extreme,
            helm: self.helm,
            credits,
            changed,
            short,
        }
    }

    /// Opens, updates or closes the window; reads the confirm box's answer.
    pub(crate) fn frame(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        if std::mem::take(&mut self.map_closed) {
            self.close(tree);
        }
        if std::mem::take(&mut self.open) && self.window.is_none() {
            self.look = self.worn;
            self.extreme = false;
            self.helm = true;
            let view = self.view();
            self.window = Some(HairStylistWindow::open(tree, forms, &view));
            self.dirty = false;
        }
        if let Some(answer) = self.confirm.as_ref().and_then(|c| c.take_answer(tree)) {
            if let Some(c) = self.confirm.take() {
                c.close(tree);
            }
            if answer {
                self.transform(tree);
            }
        }
        if std::mem::take(&mut self.dirty) {
            let view = self.view();
            if let Some(w) = self.window.as_mut() {
                w.update(tree, &view);
            }
        }
    }

    /// The window's notify; `true` when it was the window's or a box's.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        if let Some(b) = self.note.as_ref()
            && b.owns(n)
        {
            if b.pressed(n).is_some()
                && let Some(b) = self.note.take()
            {
                b.close(tree);
            }
            return true;
        }
        let Some(hn) = self.window.as_ref().and_then(|w| w.notify(tree, n)) else {
            return false;
        };
        self.apply(tree, hn);
        true
    }

    /// A window notify, applied. Only [`HairNotify::Apply`] can lead to a
    /// send, and only through the confirm box's yes.
    pub(crate) fn apply(&mut self, tree: &mut Tree, hn: HairNotify) {
        match hn {
            HairNotify::Pick { pick, index } => {
                let property = AppearanceProperty::PICKERS.get(pick).copied();
                self.change(
                    property.and_then(|p| self.look.and_then(|w| style::pick(w, p, index))),
                );
            }
            HairNotify::Height(h) => self.change(Some(StyleChange::Height(h))),
            HairNotify::Extreme(on) => {
                if on != self.extreme {
                    self.extreme = on;
                    let sex = self.look.and_then(style::style_view).map(|v| v.sex);
                    self.change(sex.map(|s| StyleChange::Sex(u8::from(s == 0))));
                }
            }
            HairNotify::Helm(on) => self.helm = on,
            HairNotify::Random => {
                self.randomize();
                let view = self.view();
                if let Some(w) = self.window.as_mut() {
                    w.update(tree, &view);
                    w.scroll_to_picks(tree);
                }
            }
            HairNotify::Apply => self.ask(tree),
            HairNotify::Close => self.close(tree),
        }
        self.dirty = true;
    }

    fn change(&mut self, change: Option<StyleChange>) {
        if let (Some(word), Some(change)) = (self.look, change)
            && let Some(next) = style::restyle(word, change)
        {
            self.look = Some(next);
        }
    }

    /// `Random`: every pick and the size at random, the preview only.
    fn randomize(&mut self) {
        let Some(view) = self.look.and_then(style::style_view) else {
            return;
        };
        for (property, options) in AppearanceProperty::PICKERS.iter().zip(view.picks) {
            let n = u32::from(options.count.max(1));
            let index = u8::try_from(self.next_random().checked_rem(n).unwrap_or(0)).unwrap_or(0);
            let change = self.look.and_then(|w| style::pick(w, *property, index));
            self.change(change);
        }
        let stop = i8::try_from(self.next_random().checked_rem(HEIGHT_STOPS).unwrap_or(0));
        let size = stop.unwrap_or(0).saturating_add(HEIGHT_MIN);
        self.change(Some(StyleChange::Height(size)));
    }

    fn next_random(&mut self) -> u32 {
        // xorshift32 (OURS: the preview's pick only).
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        x
    }

    /// Apply's press: the switched-off message, the no-credit box or the
    /// confirm box. Nothing is sent here.
    fn ask(&mut self, tree: &mut Tree) {
        if self.confirm.is_some() || self.note.is_some() {
            return;
        }
        if !self.live {
            let text = StringKey::Eden {
                text: eden_client::eden_text::EdenText::HairTransformNotSent,
                num: None,
            };
            self.note = Some(MsgBox::open(tree, "HairNotSent", text, &[ERROR_BUTTON]));
            return;
        }
        let plain = self.features.remain(FEATURE_MAKEOVER);
        let extreme = self.features.remain(FEATURE_EXTREME);
        let (body, credit) = if self.extreme || plain == 0 {
            (text::CONFIRM_EXTREME, extreme)
        } else {
            (text::CONFIRM, plain)
        };
        if credit == 0 {
            self.note = Some(MsgBox::open(
                tree,
                "HairNoCredit",
                StringKey::Id(text::NO_CREDITS),
                &[ERROR_BUTTON],
            ));
            return;
        }
        let text = ConfirmText {
            body,
            yes: YES,
            no: NO,
        };
        self.confirm = Some(ConfirmBox::open(tree, text, DIALOG_CODE, "HairConfirm"));
    }

    /// The confirm box's yes: the one send, then the window closes.
    fn transform(&mut self, tree: &mut Tree) {
        if !self.live {
            return;
        }
        if let Some(appearance) = self.look {
            self.orders.push(GameOrder::SetAppearance { appearance });
        }
        self.close(tree);
    }

    fn close(&mut self, tree: &mut Tree) {
        if let Some(c) = self.confirm.take() {
            c.close(tree);
        }
        if let Some(b) = self.note.take() {
            b.close(tree);
        }
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        self.look = self.worn;
    }

    /// A shot page's pick: option `index` of strip `pick`, scrolled into view.
    pub(crate) fn shot_pick(&mut self, tree: &mut Tree, pick: usize, index: u8) {
        self.apply(tree, HairNotify::Pick { pick, index });
        let view = self.view();
        if let Some(w) = self.window.as_mut() {
            w.update(tree, &view);
            w.scroll_to_picks(tree);
        }
    }

    /// A shot page's end: the window and its boxes closed.
    pub(crate) fn close_shot(&mut self, tree: &mut Tree) {
        self.close(tree);
    }

    /// The shot page: open over `worn` with invented credits.
    pub(crate) fn open_shot(&mut self, tree: &mut Tree, forms: Option<&UiForms>, worn: u32) {
        self.worn = Some(worn);
        self.features.set(FEATURE_MAKEOVER, 2, 0);
        self.features.set(FEATURE_EXTREME, 1, 0);
        self.open = true;
        self.frame(tree, forms);
    }
}

#[cfg(test)]
mod tests;

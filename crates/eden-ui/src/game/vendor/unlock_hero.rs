//! The Priest of Balthazar's hero unlock page (service 14), a page of the
//! unlock window behind its "Unlock Hero" tab. The rules are
//! `eden_client::vendor::unlock_hero`'s.
//!
//! - [`UnlockHeroFrames::open`]: the help `0xd4f5`, the balance (`0xffffeab8`), the footer, the
//!   list, Unlock `0x88e6`, Exit `0x3c7`.
//! - [`page_layout`]: the help at the top, the balance, Exit then Unlock at the bottom right,
//!   the footer over them, the list in the rest.
//! - a row: the label, the status (right), the selection (behind).
//! - the card: the model 96 wide on the left, the name and the profession on top, the
//!   description in the rest; under the list while a hero is selected.
//!
//! The card's model is drawn as scene [`CARD_DOLL`] on the posse
//! doll path (the host's subject: the hero's composite); the name is style 8,
//! the profession style 7.
//!
//! Eden's divergences: the doll's camera is the posse framing; the card's height
//! is its texts' and the model no taller (the client's model stands 64 taller
//! than the card); the row height is the merchant row's 28 (assumed).

use eden_client::ui_strings::StringKey;
use eden_client::vendor::unlock_hero::text;

use super::super::measure::{Measure, label_size};
use super::super::skills_window::parts::{BOX_BORDER, BorderBox};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::label::Label;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::{
    Control, DrawList, FrameId, FrameView, Notify, Rect, Resources, TextSource, Tree, Unit,
    ViewportId,
};
use super::unlock_skill::BUTTON_W;
use super::{GOLD_LABEL, ROW_H, RowFrame, add, button, label};

/// The model's width on the card.
pub const MODEL_W: Unit = 96.0;
/// The card's model scene, drawn through the posse doll path.
pub const CARD_DOLL: ViewportId = ViewportId(0x2400);
/// The card's doll's frame style.
const DOLL_STYLE: u32 = 0x4000;
/// The gap between the footer and the buttons, in text lines.
const FOOTER_GAP_LINES: Unit = 0.5;
/// The gap between the list and the card (half a text line).
const CARD_GAP_LINES: Unit = 0.5;
/// The row label's left inset.
const ROW_INSET: Unit = 4.0;
/// The selection's insets in a row (1 off the top and bottom).
const SELECTION_INSETS: [Unit; 4] = [0.0, 1.0, 0.0, 1.0];
/// A row's name colour, and the selected row's.
const NAME_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
const SELECTED_NAME_COLOUR: [u8; 4] = GOLD_LABEL;
/// The card's name style.
const NAME_STYLE: u32 = 8;
/// The card's profession style.
const PROFESSION_STYLE: u32 = 7;

/// One row as the list shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeroRowView {
    /// The hero.
    pub hero: u16,
    /// String `0xdbc6` with the name (10) and the profession (11).
    pub label: StringKey,
    /// The status: "(Unlocked)" or the cost.
    pub status: StringKey,
    /// Its colour.
    pub status_colour: [u8; 4],
    /// The row is selected.
    pub selected: bool,
}

/// The card for the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeroCardView {
    /// The name.
    pub name: StringKey,
    /// The profession.
    pub profession: StringKey,
    /// The description.
    pub description: StringKey,
}

/// What the hero page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnlockHeroView {
    /// String `0x42e` with the balance.
    pub balance: StringKey,
    /// The rows, in order.
    pub rows: Vec<HeroRowView>,
    /// The card; `None` hides it.
    pub card: Option<HeroCardView>,
    /// The footer and its colour; `None` hides it.
    pub footer: Option<(StringKey, [u8; 4])>,
    /// Unlock is enabled.
    pub unlock_enabled: bool,
}

/// A notify the page took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockHeroNotify {
    /// A row picked: its hero.
    Row(u16),
    /// Unlock clicked while enabled.
    Unlock,
    /// Taken, nothing to do.
    Consumed,
}

/// The page's rects in its body.
#[derive(Clone, Debug, PartialEq)]
pub struct HeroPageRects {
    /// The help.
    pub help: Rect,
    /// The balance.
    pub balance: Rect,
    /// The list's bordered box.
    pub list: Rect,
    /// The card; `None` without a selection.
    pub card: Option<Rect>,
    /// The footer.
    pub footer: Rect,
    /// Unlock.
    pub unlock: Rect,
}

/// The page's layout in `body`: the help `help_h` tall, the default text `line`,
/// the push buttons `button_h` tall, the card `card_h` tall (`None`: no
/// selection).
#[must_use]
pub fn page_layout(
    body: Rect,
    help_h: Unit,
    line: Unit,
    button_h: Unit,
    card_h: Option<Unit>,
) -> HeroPageRects {
    let mut top = body.y;
    let help = Rect::new(body.x, top, body.w, help_h);
    // A text line stays free over and under the balance.
    top += help_h + line;
    let balance = Rect::new(body.x, top, body.w, line);
    top += line * 2.0;
    let mut bottom = body.y + body.h - button_h;
    let unlock = Rect::new(body.x + body.w - BUTTON_W * 2.0, bottom, BUTTON_W, button_h);
    bottom -= line * FOOTER_GAP_LINES + line;
    let footer = Rect::new(body.x, bottom, body.w, line);
    bottom -= line;
    let card = card_h.map(|h| {
        let h = h.min((bottom - top).max(0.0));
        bottom -= h;
        let r = Rect::new(body.x, bottom, body.w, h);
        bottom -= line * CARD_GAP_LINES;
        r
    });
    let list = Rect::new(body.x, top, body.w, (bottom - top).max(0.0));
    HeroPageRects {
        help,
        balance,
        list,
        card,
        footer,
        unlock,
    }
}

/// The page's root: draws nothing, passes the mouse to its children.
#[derive(Debug)]
struct Pane;

impl Control for Pane {
    fn kind(&self) -> &'static str {
        "vendor_unlock_hero"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// One row's frames.
#[derive(Debug)]
struct RowFrames {
    frame: FrameId,
    hero: u16,
    label: FrameId,
    status: FrameId,
}

/// The card's frames.
#[derive(Debug)]
struct CardFrames {
    frame: FrameId,
    /// The hero's model ([`CARD_DOLL`]).
    model: FrameId,
    name: FrameId,
    profession: FrameId,
    description: FrameId,
}

/// The hero page's frames, under the unlock window.
#[derive(Debug)]
pub struct UnlockHeroFrames {
    pane: FrameId,
    help: FrameId,
    balance: FrameId,
    list_box: FrameId,
    list: FrameId,
    rows: Vec<RowFrames>,
    card: CardFrames,
    card_shown: bool,
    footer: FrameId,
    unlock: FrameId,
    help_h: Option<Unit>,
    desc_h: Option<Unit>,
    desc: Option<StringKey>,
}

/// A label in `style` with `flags`.
fn styled(tree: &mut Tree, parent: FrameId, style: u32, flags: u32) -> FrameId {
    let id = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(StringKey::Id(0))),
            TextSource::Runtime,
            style,
            0,
            LayoutFlags(flags),
        )),
    );
    tree.set_mouse_enabled(id, false);
    id
}

impl UnlockHeroFrames {
    /// The page's frames under `window`, hidden.
    #[must_use]
    pub fn open(tree: &mut Tree, window: FrameId) -> Self {
        let pane = add(tree, window, Box::new(Pane));
        tree.set_mouse_enabled(pane, false);
        let help = label(tree, pane, StringKey::Id(text::HELP), 0);
        let balance = label(
            tree,
            pane,
            StringKey::Id(0),
            LayoutFlags::RIGHT | LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE,
        );
        if let Some(l) = tree.control_mut::<Label>(balance) {
            l.set_colour(Some(GOLD_LABEL));
        }
        let list_box = add(tree, pane, Box::new(BorderBox));
        tree.set_mouse_enabled(list_box, false);
        let list = add(tree, pane, Box::new(ScrollView::new(0.0)));
        let frame = add(tree, pane, Box::new(Pane));
        tree.set_mouse_enabled(frame, false);
        // The doll; its camera takes drags.
        let model = add(
            tree,
            frame,
            Box::new(super::super::viewport::ViewportFrame::from_style(
                CARD_DOLL, DOLL_STYLE,
            )),
        );
        let centre = LayoutFlags::H_CENTRE | LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE;
        let name = styled(tree, frame, NAME_STYLE, centre);
        let profession = styled(tree, frame, PROFESSION_STYLE, centre);
        let description = styled(tree, frame, u32::MAX, 0);
        let footer = label(
            tree,
            pane,
            StringKey::Id(0),
            LayoutFlags::RIGHT | LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE,
        );
        let unlock = button(tree, pane, text::UNLOCK);
        tree.set_visible(pane, false);
        Self {
            pane,
            help,
            balance,
            list_box,
            list,
            rows: Vec::new(),
            card: CardFrames {
                frame,
                model,
                name,
                profession,
                description,
            },
            card_shown: false,
            footer,
            unlock,
            help_h: None,
            desc_h: None,
            desc: None,
        }
    }

    /// Whether the page shows.
    #[must_use]
    pub fn shown(&self, tree: &Tree) -> bool {
        tree.visible(self.pane)
    }

    /// Unlock.
    #[must_use]
    pub const fn unlock_button(&self) -> FrameId {
        self.unlock
    }

    /// Scrolls the list to `hero`'s row.
    pub fn reveal(&self, tree: &mut Tree, hero: u16) {
        if let Some(r) = self.rows.iter().find(|r| r.hero == hero) {
            super::reveal_row(tree, self.list, r.frame);
        }
    }

    /// The rows' frames, in order (tests, shots).
    #[must_use]
    pub fn row_frames(&self) -> Vec<FrameId> {
        self.rows.iter().map(|r| r.frame).collect()
    }

    /// A row's status frame (tests).
    #[must_use]
    pub fn row_status(&self, at: usize) -> Option<FrameId> {
        self.rows.get(at).map(|r| r.status)
    }

    /// The card's model frame (tests, the shot's probe).
    #[must_use]
    pub const fn card_model(&self) -> FrameId {
        self.card.model
    }

    /// Whether the card shows (tests).
    #[must_use]
    pub fn card_shown(&self, tree: &Tree) -> bool {
        tree.visible(self.card.frame)
    }

    /// The footer (tests).
    #[must_use]
    pub const fn footer(&self) -> FrameId {
        self.footer
    }

    /// Shows `view` (or hides the page for `None`).
    pub fn update(&mut self, tree: &mut Tree, view: Option<&UnlockHeroView>) {
        tree.set_visible(self.pane, view.is_some());
        let Some(view) = view else {
            return;
        };
        if let Some(l) = tree.control_mut::<Label>(self.balance) {
            l.set_key(view.balance);
        }
        if self
            .rows
            .iter()
            .map(|r| r.hero)
            .ne(view.rows.iter().map(|r| r.hero))
        {
            for r in self.rows.drain(..) {
                tree.remove(r.frame);
            }
            for v in &view.rows {
                let frame = add(tree, self.list, Box::new(RowFrame::plain(SELECTION_INSETS)));
                let label = label(
                    tree,
                    frame,
                    StringKey::Id(0),
                    LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
                );
                let status = label_right(tree, frame);
                self.rows.push(RowFrames {
                    frame,
                    hero: v.hero,
                    label,
                    status,
                });
            }
        }
        for (r, v) in self.rows.iter().zip(&view.rows) {
            if let Some(f) = tree.control_mut::<RowFrame>(r.frame) {
                f.selected = v.selected;
            }
            if let Some(l) = tree.control_mut::<Label>(r.label) {
                l.set_key(v.label);
                l.set_colour(Some(if v.selected {
                    SELECTED_NAME_COLOUR
                } else {
                    NAME_COLOUR
                }));
            }
            if let Some(l) = tree.control_mut::<Label>(r.status) {
                l.set_key(v.status);
                l.set_colour(Some(v.status_colour));
            }
        }
        self.card_shown = view.card.is_some();
        if let Some(c) = view.card {
            for (id, key) in [
                (self.card.name, c.name),
                (self.card.profession, c.profession),
                (self.card.description, c.description),
            ] {
                if let Some(l) = tree.control_mut::<Label>(id) {
                    l.set_key(key);
                }
            }
            // The label draws the old text until the new one lands: the old
            // height holds as long (`measure`).
            self.desc = Some(c.description);
        }
        tree.set_visible(self.footer, view.footer.is_some());
        if let (Some((key, colour)), Some(l)) =
            (view.footer, tree.control_mut::<Label>(self.footer))
        {
            l.set_key(key);
            l.set_colour(Some(colour));
        }
        tree.set_enabled(self.unlock, view.unlock_enabled);
    }

    /// The help's and the card description's wrapped heights at `width`;
    /// `true` when one changed.
    pub fn measure(&mut self, tree: &Tree, res: &mut Resources, width: Unit) -> bool {
        let scale = *tree.scale();
        let wrapped = |res: &mut Resources, text: &LabelText, w: Unit| {
            label_size(res, &scale, text, &[], Measure::wrapped(u32::MAX, w))
                .map(|s| s[1])
                .filter(|&h| h > 0.0)
        };
        let help = wrapped(res, &LabelText::client(text::HELP), width);
        let mut changed = false;
        if help.is_some() && help != self.help_h {
            self.help_h = help;
            changed = true;
        }
        if let Some(key) = self.desc {
            let desc = wrapped(
                res,
                &LabelText::Client(TextSlot::new(key)),
                (width - MODEL_W).max(0.0),
            );
            if desc.is_some() && desc != self.desc_h {
                self.desc_h = desc;
                changed = true;
            }
        }
        changed
    }

    /// Lays the page out in `body` (the window's client space).
    pub fn layout(&self, tree: &mut Tree, body: Rect) {
        tree.set_rect(self.pane, body);
        let scale = *tree.scale();
        let line = super::super::screens::char_select::text_height(u32::MAX, &scale);
        let name_h = super::super::screens::char_select::text_height(NAME_STYLE, &scale);
        let button_h = super::super::widgets::button::native_height(&scale);
        let desc_h = self.desc_h.unwrap_or(line);
        let profession_h =
            super::super::screens::char_select::text_height(PROFESSION_STYLE, &scale);
        let card_h = self.card_shown.then_some(name_h + profession_h + desc_h);
        let local = Rect::new(0.0, 0.0, body.w, body.h);
        let r = page_layout(local, self.help_h.unwrap_or(line), line, button_h, card_h);
        tree.set_rect(self.help, r.help);
        tree.set_rect(self.balance, r.balance);
        tree.set_rect(self.footer, r.footer);
        tree.set_rect(self.unlock, r.unlock);
        tree.set_rect(self.list_box, r.list);
        let [bl, bt, br, bb] = BOX_BORDER;
        let list = Rect::new(
            r.list.x + bl,
            r.list.y + bt,
            (r.list.w - bl - br).max(0.0),
            (r.list.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, list);
        let row_w = (list.w - BAR_WIDTH - CONTENT_GAP).max(0.0);
        let half = (row_w * 0.5).max(0.0);
        let mut y: Unit = 0.0;
        for row in &self.rows {
            tree.set_rect(row.frame, Rect::new(0.0, y, row_w, ROW_H));
            y += ROW_H;
            tree.set_rect(
                row.label,
                Rect::new(ROW_INSET, 0.0, (row_w - half - ROW_INSET).max(0.0), ROW_H),
            );
            tree.set_rect(
                row.status,
                Rect::new(half, 0.0, (half - ROW_INSET).max(0.0), ROW_H),
            );
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
        }
        let c = &self.card;
        tree.set_visible(c.frame, r.card.is_some());
        if let Some(rect) = r.card {
            tree.set_rect(c.frame, rect);
            tree.set_rect(c.model, Rect::new(0.0, 0.0, MODEL_W.min(rect.w), rect.h));
            let text_w = (rect.w - MODEL_W).max(0.0);
            tree.set_rect(c.name, Rect::new(MODEL_W, 0.0, text_w, name_h));
            tree.set_rect(
                c.profession,
                Rect::new(MODEL_W, name_h, text_w, profession_h),
            );
            let top = name_h + profession_h;
            tree.set_rect(
                c.description,
                Rect::new(MODEL_W, top, text_w, (rect.h - top).max(0.0)),
            );
        }
    }

    /// A notify for the page while it shows.
    pub fn notify(&self, tree: &Tree, n: Notify) -> Option<UnlockHeroNotify> {
        if !self.shown(tree) {
            return None;
        }
        let Notify::Activated(id) = n else {
            return None;
        };
        if id == self.unlock {
            return Some(if tree.is_enabled(id) {
                UnlockHeroNotify::Unlock
            } else {
                UnlockHeroNotify::Consumed
            });
        }
        self.rows
            .iter()
            .find(|r| r.frame == id)
            .map(|r| UnlockHeroNotify::Row(r.hero))
    }
}

/// A right-aligned status label.
fn label_right(tree: &mut Tree, parent: FrameId) -> FrameId {
    label(
        tree,
        parent,
        StringKey::Id(0),
        LayoutFlags::RIGHT | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page_view(selected: u16, description: u32) -> UnlockHeroView {
        UnlockHeroView {
            balance: StringKey::Id(1),
            rows: (1..=2)
                .map(|hero| HeroRowView {
                    hero,
                    label: StringKey::Id(2),
                    status: StringKey::Id(3),
                    status_colour: [0xff; 4],
                    selected: hero == selected,
                })
                .collect(),
            card: Some(HeroCardView {
                name: StringKey::Id(4),
                profession: StringKey::Id(5),
                description: StringKey::Id(description),
            }),
            footer: None,
            unlock_enabled: false,
        }
    }

    /// Another hero's description lands frames later: until then the list and
    /// the card keep the size of the text still shown. Fails if `desc_h` is
    /// reset on the new key.
    #[test]
    fn another_hero_keeps_the_list_steady_until_its_text_lands() {
        use crate::game::test_support;
        const LONG: u32 = 1001;
        const SHORT: u32 = 1002;
        let mut t = test_support::tree([1280, 800]);
        let mut res = test_support::resources();
        test_support::insert_ascii_faces(&mut res);
        let land = |res: &mut Resources, id: u32, text: &str| {
            use eden_client::ui_strings::{Landed, UiText};
            let key = StringKey::Id(id);
            let strings = res.strings();
            let _ = strings.get(key);
            let epoch = strings.epoch();
            strings.land(Landed {
                key,
                epoch,
                result: Ok(std::sync::Arc::new(UiText::from_rich(
                    eden_client::ui_art::RichText::from_text(text),
                ))),
            });
        };
        let root = t.root();
        let mut page = UnlockHeroFrames::open(&mut t, root);
        let body = Rect::new(0.0, 0.0, 400.0, 500.0);
        let mut show = |t: &mut Tree, res: &mut Resources, v: &UnlockHeroView| {
            page.update(t, Some(v));
            page.layout(t, body);
            if page.measure(t, res, body.w) {
                page.layout(t, body);
            }
            (t.rect(page.list), t.rect(page.card.frame))
        };
        land(&mut res, LONG, &"word ".repeat(60));
        let long = show(&mut t, &mut res, &page_view(1, LONG));
        let pending = show(&mut t, &mut res, &page_view(2, SHORT));
        assert_eq!(pending, long, "the old text's size");
        land(&mut res, SHORT, "word");
        let short = show(&mut t, &mut res, &page_view(2, SHORT));
        assert!(
            short.0.expect("list").h > long.0.expect("list").h + 12.0,
            "{short:?} {long:?}"
        );
    }

    /// The selected hero's name is gold, the others' white.
    #[test]
    fn the_selected_hero_s_name_is_gold() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let root = t.root();
        let mut page = UnlockHeroFrames::open(&mut t, root);
        page.update(&mut t, Some(&page_view(2, 6)));
        let colours: Vec<_> = page
            .rows
            .iter()
            .map(|r| t.control_mut::<Label>(r.label).and_then(|l| l.colour()))
            .collect();
        assert_eq!(colours, [Some([0xf0, 0xf0, 0xf0, 0xff]), Some(GOLD_LABEL)]);
    }

    /// The page: help, the balance with a free line over and under it; Unlock
    /// left of Exit at the bottom, the footer half a line over them and a line
    /// under the rest; the card under the list with a selection; the list in
    /// the rest. **Fails if** the balance touches the help or the list.
    #[test]
    fn the_hero_page_stacks_both_ways() {
        let body = Rect::new(0.0, 0.0, 600.0, 500.0);
        let r = page_layout(body, 30.0, 14.0, 24.0, None);
        assert_eq!(r.balance, Rect::new(0.0, 44.0, 600.0, 14.0));
        assert_eq!(r.unlock, Rect::new(400.0, 476.0, BUTTON_W, 24.0));
        assert_eq!(r.footer, Rect::new(0.0, 455.0, 600.0, 14.0));
        assert_eq!(r.card, None);
        assert_eq!(r.list, Rect::new(0.0, 72.0, 600.0, 441.0 - 72.0));
        let c = page_layout(body, 30.0, 14.0, 24.0, Some(100.0));
        assert_eq!(c.card, Some(Rect::new(0.0, 341.0, 600.0, 100.0)));
        assert_eq!(c.list.y + c.list.h, 334.0);
    }
}

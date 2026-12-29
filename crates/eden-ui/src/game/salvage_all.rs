//! GWToolbox's "Salvage All?" prompt (`InventoryManager.cpp` 2137-2238):
//! the items Salvage All would take, each a check box ticked by default
//! with its coloured name (the item's coded name), grouped under its bag's
//! name, a "Wiki" button beside each; "Select All" over them; "Are you
//! sure?", then "OK" (only while one is ticked) and "Cancel". While the
//! job runs the prompt is "Salvaging items..." with "Cancel".
//!
//! The rows scroll when the screen is too short for them. The host (`eden-cli`
//! `inventory_feed`) owns the items, the names and the job.
//!
//! Eden-original glue.

use eden_client::eden_text::EdenText;
use eden_client::ui_strings::StringKey;

use super::form::Form;
use super::layout::frame_flags;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenSalvageAll";
/// `WindowPadding`, units.
const PAD: Unit = 8.0;
/// An item spacing.
const GAP: Unit = super::form::ROW_GAP;
/// The content's width, units: room for a long item name, its box and
/// "Wiki" (GWToolbox fits the longest name; **OURS**: a fixed width).
const WIDTH: Unit = 520.0;
/// "Wiki"'s width (`wiki_btn_width`, 50 px; at least its label).
const WIKI_W: Unit = 60.0;
/// The screen's edge kept free above and below the window, units.
const SCREEN_MARGIN: Unit = 24.0;
/// The toolbox tables' window style (caption, close box).
const WINDOW_STYLE: u32 = super::daily_quests::WINDOW_STYLE;
/// `TextDisabled`'s colour (`ImGuiCol_TextDisabled`, 0.5 grey).
const DISABLED: [u8; 4] = [0x80, 0x80, 0x80, 0xff];

/// One item to list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SalvageAllItem {
    /// The item id.
    pub item: u32,
    /// Its carried bag, 0 backpack .. 3 bag 2.
    pub bag: usize,
    /// Its coded name.
    pub name: Option<StringKey>,
}

/// What a notify did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SalvageAllNotify {
    /// Not the prompt's.
    Pass(Notify),
    /// Taken (a box ticked, "Select All").
    Consumed,
    /// "OK": salvage these, in order.
    Ok(Vec<u32>),
    /// "Cancel" or the close box.
    Cancel,
    /// An item's "Wiki".
    Wiki(u32),
}

/// One listed item's controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    item: u32,
    check: FrameId,
    wiki: FrameId,
}

/// The open prompt.
#[derive(Debug)]
pub struct SalvageAllPrompt {
    /// The window.
    pub window: FrameId,
    select_all: Option<FrameId>,
    rows: Vec<Row>,
    ok: Option<FrameId>,
    cancel: FrameId,
}

/// The carried bags' names, as `bag_names[index + 1]`.
const BAG_NAMES: [EdenText; 4] = [
    EdenText::AccountInvBagBackpack,
    EdenText::AccountInvBagBeltPouch,
    EdenText::AccountInvBagBag1,
    EdenText::AccountInvBagBag2,
];

fn eden(text: EdenText, num: Option<u32>) -> LabelText {
    LabelText::Client(TextSlot::new(StringKey::Eden { text, num }))
}

fn button(text: EdenText) -> Box<Button> {
    Box::new(Button::new(
        eden(text, None),
        TextSource::Runtime,
        ButtonSkin::Standard,
    ))
}

fn line(text: LabelText, colour: Option<[u8; 4]>) -> Box<Label> {
    let mut l = Label::new(
        text,
        TextSource::Runtime,
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE),
    );
    l.set_colour(colour);
    Box::new(l)
}

/// The captioned, modal window `h` tall (at most the screen less its
/// margins), centred.
fn open_window(tree: &mut Tree, h: Unit) -> FrameId {
    use super::widgets::window_frame::{Window, client_border};
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    let size = [left + WIDTH + right, top + h + bottom];
    let screen = tree.scale().screen;
    let mut spec = FrameSpec::new(
        Rect::new(
            ((screen[0] - size[0]) * 0.5).trunc(),
            ((screen[1] - size[1]) * 0.5).trunc(),
            size[0],
            size[1],
        ),
        Box::new(Window::new(
            eden(EdenText::SalvageAllTitle, None),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )),
    );
    spec.modal = true;
    let root = tree.root();
    let window = tree.add(root, spec);
    tree.set_identity(window, None, Some(FRAME_NAME));
    window
}

impl SalvageAllPrompt {
    /// The prompt over `items` (each ticked), in their order.
    #[allow(clippy::too_many_lines, reason = "the dialog and its rows")]
    pub fn open(tree: &mut Tree, items: &[SalvageAllItem]) -> Self {
        let form = Form::at(tree.scale());
        let pitch = form.pitch();
        // The rows: a bag's name where the bag changes, then the item.
        let mut lines = 0usize;
        let mut bag = None;
        for i in items {
            if bag != Some(i.bag) {
                bag = Some(i.bag);
                lines = lines.saturating_add(1);
            }
            lines = lines.saturating_add(1);
        }
        #[allow(clippy::cast_precision_loss, reason = "a few rows")]
        let rows_h = pitch * lines as Unit;
        let head = 3.0 * pitch;
        let foot = 2.0 * pitch;
        let fit = tree.scale().screen[1] - 2.0 * SCREEN_MARGIN - 60.0;
        let view_h = rows_h.min(fit - head - foot - 2.0 * PAD).max(pitch);
        let window = open_window(tree, PAD + head + view_h + foot + PAD);
        let inner = WIDTH - 2.0 * PAD;
        let top = frame_flags::LEFT | frame_flags::TOP;
        let mut y = PAD;
        let n = u32::try_from(items.len()).unwrap_or(u32::MAX);
        let about = if n == 1 {
            EdenText::SalvageAllAboutOne
        } else {
            EdenText::SalvageAllAbout
        };
        for (text, colour) in [
            (eden(about, Some(n)), None),
            (eden(EdenText::SalvageAllUntick, None), Some(DISABLED)),
        ] {
            let id = tree.add_anchored(
                window,
                FrameSpec::new(form.row(PAD, y, inner), line(text, colour)),
                top,
            );
            tree.set_mouse_enabled(id, false);
            y += pitch;
        }
        let select_all = tree.add_anchored(
            window,
            FrameSpec::new(
                form.row(PAD, y, inner),
                Box::new(CheckBox::new(
                    eden(EdenText::SalvageAllSelectAll, None),
                    TextSource::Runtime,
                    true,
                )),
            ),
            top,
        );
        y += pitch;
        let view = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, y, WIDTH, view_h),
                Box::new(ScrollView::new(rows_h)),
            ),
            top,
        );
        let rows_w = WIDTH - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP;
        let wiki_x = rows_w - PAD - WIKI_W;
        let mut rows = Vec::new();
        let mut ry = 0.0;
        let mut bag = None;
        for i in items {
            if bag != Some(i.bag) {
                bag = Some(i.bag);
                let name = BAG_NAMES.get(i.bag).copied().unwrap_or(BAG_NAMES[0]);
                let id = tree.add_anchored(
                    view,
                    FrameSpec::new(
                        form.row(PAD, ry, wiki_x - PAD),
                        line(eden(name, None), None),
                    ),
                    top,
                );
                tree.set_mouse_enabled(id, false);
                ry += pitch;
            }
            let label = i.name.map_or_else(
                || LabelText::Authored(eden_client::ui_art::RichText::default()),
                |k| LabelText::Client(TextSlot::new(k)),
            );
            let check = tree.add_anchored(
                view,
                FrameSpec::new(
                    form.row(PAD, ry, wiki_x - GAP - PAD),
                    Box::new(CheckBox::new(label, TextSource::Runtime, true)),
                ),
                top,
            );
            let wiki = tree.add_anchored(
                view,
                FrameSpec::new(
                    form.row(wiki_x, ry, WIKI_W),
                    button(EdenText::SalvageAllWiki),
                ),
                top,
            );
            rows.push(Row {
                item: i.item,
                check,
                wiki,
            });
            ry += pitch;
        }
        y += view_h;
        let sure = tree.add_anchored(
            window,
            FrameSpec::new(
                form.row(PAD, y, inner),
                line(eden(EdenText::SalvageAllSure, None), None),
            ),
            top,
        );
        tree.set_mouse_enabled(sure, false);
        y += pitch;
        let half = (inner - GAP) * 0.5;
        // Enter (and Space) press "OK" (`IsKeyDown(Space / Enter)`).
        let ok_button = Button::new(
            eden(EdenText::SalvageAllOk, None),
            TextSource::Runtime,
            ButtonSkin::Standard,
        )
        .with_style(super::widgets::button::style::DEFAULT);
        let ok = tree.add_anchored(
            window,
            FrameSpec::new(form.row(PAD, y, half), Box::new(ok_button)),
            top,
        );
        let cancel = tree.add_anchored(
            window,
            FrameSpec::new(
                form.row(PAD + half + GAP, y, half),
                button(EdenText::SalvageAllCancel),
            ),
            top,
        );
        Self {
            window,
            select_all: Some(select_all),
            rows,
            ok: Some(ok),
            cancel,
        }
    }

    /// The running prompt: "Salvaging items..." and "Cancel".
    pub fn open_running(tree: &mut Tree) -> Self {
        let form = Form::at(tree.scale());
        let pitch = form.pitch();
        let window = open_window(tree, PAD + 2.0 * pitch + PAD);
        let top = frame_flags::LEFT | frame_flags::TOP;
        let text = tree.add_anchored(
            window,
            FrameSpec::new(
                form.row(PAD, PAD, WIDTH - 2.0 * PAD),
                line(eden(EdenText::SalvageAllRunning, None), None),
            ),
            top,
        );
        tree.set_mouse_enabled(text, false);
        // `Button("Cancel", ImVec2(120, 0))`.
        let cancel = tree.add_anchored(
            window,
            FrameSpec::new(
                form.row(PAD, PAD + pitch, 120.0),
                button(EdenText::SalvageAllCancel),
            ),
            top,
        );
        Self {
            window,
            select_all: None,
            rows: Vec::new(),
            ok: None,
            cancel,
        }
    }

    /// The ticked items, in order.
    pub fn ticked(&self, tree: &mut Tree) -> Vec<u32> {
        self.rows
            .iter()
            .filter(|r| {
                tree.control_mut::<CheckBox>(r.check)
                    .is_some_and(|c| c.checked())
            })
            .map(|r| r.item)
            .collect()
    }

    /// "OK" shown while an item is ticked (`has_items_to_salvage`).
    fn sync_ok(&self, tree: &mut Tree) {
        if let Some(ok) = self.ok {
            let any = !self.ticked(tree).is_empty();
            tree.set_visible(ok, any);
        }
    }

    /// Routes `n`.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> SalvageAllNotify {
        match n {
            Notify::CheckedOn(id) | Notify::CheckedOff(id) if Some(id) == self.select_all => {
                // "Select All": every item takes its state.
                let on = matches!(n, Notify::CheckedOn(_));
                for r in &self.rows {
                    if let Some(c) = tree.control_mut::<CheckBox>(r.check) {
                        c.set_checked(on);
                    }
                }
                self.sync_ok(tree);
                SalvageAllNotify::Consumed
            }
            Notify::CheckedOn(id) | Notify::CheckedOff(id)
                if self.rows.iter().any(|r| r.check == id) =>
            {
                self.sync_ok(tree);
                SalvageAllNotify::Consumed
            }
            Notify::Activated(id) if Some(id) == self.ok => SalvageAllNotify::Ok(self.ticked(tree)),
            Notify::Activated(id) if id == self.cancel => SalvageAllNotify::Cancel,
            Notify::Activated(id) => self
                .rows
                .iter()
                .find(|r| r.wiki == id)
                .map_or(SalvageAllNotify::Pass(n), |r| {
                    SalvageAllNotify::Wiki(r.item)
                }),
            // Escape (the close box's press): with an item ticked it unticks
            // every item, else it cancels.
            Notify::CloseClicked(id) | Notify::EscapeClosed(id) if id == self.window => {
                if self.ticked(tree).is_empty() {
                    return SalvageAllNotify::Cancel;
                }
                for c in self
                    .select_all
                    .iter()
                    .chain(self.rows.iter().map(|r| &r.check))
                {
                    if let Some(c) = tree.control_mut::<CheckBox>(*c) {
                        c.set_checked(false);
                    }
                }
                self.sync_ok(tree);
                SalvageAllNotify::Consumed
            }
            _ => SalvageAllNotify::Pass(n),
        }
    }

    /// Whether this is the running prompt ("Salvaging items...").
    #[must_use]
    pub const fn running(&self) -> bool {
        self.ok.is_none()
    }

    /// Box `check`'s item name and its description (the tip), once
    /// composed.
    pub fn set_name(tree: &mut Tree, check: FrameId, name: StringKey, tip: Option<StringKey>) {
        if let Some(c) = tree.control_mut::<CheckBox>(check) {
            c.set_label(LabelText::Client(TextSlot::new(name)));
            c.set_tip(tip.into_iter().collect());
        }
    }

    /// The listed items' controls, for tests: `(item, box, wiki)`.
    #[must_use]
    pub fn rows(&self) -> Vec<(u32, FrameId, FrameId)> {
        self.rows
            .iter()
            .map(|r| (r.item, r.check, r.wiki))
            .collect()
    }

    /// "Select All", "OK" and "Cancel", for tests.
    #[must_use]
    pub const fn buttons(&self) -> (Option<FrameId>, Option<FrameId>, FrameId) {
        (self.select_all, self.ok, self.cancel)
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

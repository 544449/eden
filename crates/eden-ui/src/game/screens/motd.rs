//! The login screen's message of the day. What it lists is `eden_client::login_motd`'s.
//!
//! - [`Motd::show`]: `Announce` (text `0x81e2`, style 8) over the `List`: one item per entry, the
//!   first expanded; a non-empty list fades the frame in over 0.25 s, an empty one leaves it unseen
//! - [`MotdEntry`]: the expander (image list 193142), the header (text style 7, `0xfff0f0f0`) and
//!   the body, shown when expanded
//! - [`entry_layout`]: texts measured at width 310; header + 20 high, plus body + 10 expanded; the
//!   expander at `(0, 7)`, the header at `(20, 10)`, the body under it at `(20, header + 20)`
//! - [`Motd::toggle`]: the expander's or the header's click toggles the body
//! - [`MotdFrame`]: backdrop fileId 192406; a border of 16 on every side
//!
//! `[Motd]` (`DefSize 380, 340`): `Announce 0,0`, `List 0,20,380,320,tlbr`,
//! inside the 16-unit border; the frame's native height is the
//! `DefSize` plus that border.
//! A body's link is drawn and opens nothing, as `UrlSupport`. Pending: the
//! toggle's sound.

use eden_client::login_motd::{FileItem, MotdItem, text as mtext};

use super::super::measure::{self, Measure};
use super::super::skills_window::parts::{EXPAND_ART, ImageList};
use super::super::skin;
use super::super::text::{self as game_ui_text, LabelText, LayoutFlags, TextRequest, effect};
use super::super::ui_art::RichText;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};
use super::char_select::text_height;

/// The width the item measures its texts at.
pub const TEXT_W: Unit = 310.0;
/// `[Motd] List`'s top.
pub const LIST_Y: Unit = 20.0;
/// The header's text style.
pub const HEADER_STYLE: u32 = 7;
/// The header's colour.
pub const HEADER: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The backdrop template.
pub const BACKDROP: u32 = 192_406;
/// The border: 16 on every side.
pub const BORDER: Unit = 16.0;
/// The fade-in's length, seconds.
pub const FADE: f32 = 0.25;
/// `[Motd]`'s `DefSize`.
pub const SIZE: [Unit; 2] = [380.0, 340.0];
/// The expander's side.
const EXPANDER: Unit = 16.0;
/// `Announce`'s text style.
const ANNOUNCE_STYLE: u32 = 8;

/// One item's rects, top-down in a `[w, h]` item.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntryRects {
    /// The item's height.
    pub height: Unit,
    /// The expander.
    pub expander: Rect,
    /// The header.
    pub header: Rect,
    /// The body (zero-height when collapsed).
    pub body: Rect,
}

/// An item's layout for a header and a body of the given sizes (measured at
/// [`TEXT_W`]). From the item's bottom: the body at 10, the header 10 over it (at 10
/// collapsed), the expander level with the header's top less 3.
#[must_use]
pub fn entry_layout(header: [Unit; 2], body: [Unit; 2], expanded: bool) -> EntryRects {
    let height = header[1] + 20.0 + if expanded { body[1] + 10.0 } else { 0.0 };
    EntryRects {
        height,
        expander: Rect::new(0.0, 7.0, EXPANDER, EXPANDER),
        header: Rect::new(20.0, 10.0, header[0], header[1]),
        body: if expanded {
            Rect::new(20.0, header[1] + 20.0, body[0], body[1])
        } else {
            Rect::new(20.0, header[1] + 20.0, body[0], 0.0)
        },
    }
}

/// One MOTD item: the expander, the header and, expanded, the body.
#[derive(Debug)]
pub struct MotdEntry {
    header: LabelText,
    body: LabelText,
    /// The body shows.
    pub expanded: bool,
    /// The rects of the last layout, item-local.
    rects: EntryRects,
}

impl MotdEntry {
    fn new(header: LabelText, body: LabelText, expanded: bool) -> Self {
        Self {
            header,
            body,
            expanded,
            rects: entry_layout([0.0; 2], [0.0; 2], expanded),
        }
    }
}

impl Control for MotdEntry {
    fn kind(&self) -> &'static str {
        "motd_entry"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Authored(0)
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let at = |r: Rect| r.translate([view.rect.x, view.rect.y]);
        let list = ImageList {
            file: EXPAND_ART,
            cell: [16, 16],
            sheet: [32, 32],
        };
        let cell = u32::from(self.expanded)
            .saturating_mul(2)
            .saturating_add(u32::from(view.hovered));
        list.draw(cell, at(self.rects.expander), view, out, res);
        for (label, rect, style, effects, colour) in [
            (
                &self.header,
                self.rects.header,
                HEADER_STYLE,
                effect::UNDERLINE | effect::SHADOW,
                Some(HEADER),
            ),
            (&self.body, self.rects.body, u32::MAX, 0, None),
        ] {
            if rect.h <= 0.0 {
                continue;
            }
            let Some((now, generation)) = label.resolve(res) else {
                continue;
            };
            let slots = now.slots();
            let req = TextRequest {
                text: now.rich(),
                rect: at(rect),
                style,
                extra_effects: effects,
                colour,
                flags: LayoutFlags(0),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation,
            };
            game_ui_text::frame_text(out, res, &req, view);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press([x, y]) = ev else {
            return None;
        };
        // The expander or the header: the body takes no toggle.
        let header = self.rects.header;
        let hit = |r: Rect| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
        (hit(self.rects.expander) || hit(header)).then_some(Notify::Activated(view.id))
    }
}

/// The motd's own drawing: the backdrop template over the frame (its opacity
/// is the frame's, so an empty MOTD shows none of it).
#[derive(Debug, Default)]
pub struct MotdFrame;

impl Control for MotdFrame {
    fn kind(&self) -> &'static str {
        "motd"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nine_slice(
            out,
            res,
            BACKDROP,
            view.rect,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }
}

/// The MOTD's frames.
#[derive(Debug)]
pub struct Motd {
    /// The `Motd` frame.
    pub frame: FrameId,
    /// `Announce`.
    pub announce: FrameId,
    /// `List`.
    pub list: FrameId,
    /// The items, in order.
    pub entries: Vec<FrameId>,
}

impl Motd {
    /// Builds the MOTD on `frame` for the MOTD file's items (`file`, listed
    /// first) and `items`: an empty list leaves the frame at opacity 0, a
    /// non-empty one fades it in.
    pub fn show(
        tree: &mut Tree,
        res: &mut Resources,
        frame: FrameId,
        file: &[FileItem],
        items: &[MotdItem],
    ) -> Self {
        for child in tree.children(frame).to_vec() {
            tree.remove(child);
        }
        let announce = tree.add(
            frame,
            FrameSpec::new(
                Rect::default(),
                Box::new(Label::new(
                    LabelText::client(mtext::ANNOUNCE),
                    TextSource::Authored(mtext::ANNOUNCE),
                    ANNOUNCE_STYLE,
                    0,
                    LayoutFlags(LayoutFlags::NO_WRAP),
                )),
            ),
        );
        tree.set_identity(announce, Some(0), Some("Announce"));
        tree.set_mouse_enabled(announce, false);
        let list = tree.add(
            frame,
            FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
        );
        tree.set_identity(list, Some(1), Some("List"));
        let texts = file
            .iter()
            .map(|f| {
                (
                    LabelText::Authored(RichText::from_text(&f.header)),
                    LabelText::Authored(RichText::from_text(&f.text)),
                )
            })
            .chain(
                items
                    .iter()
                    .map(|i| (LabelText::client(i.header), LabelText::client(i.text))),
            );
        let entries = texts
            .enumerate()
            .map(|(n, (header, body))| {
                tree.add(
                    list,
                    FrameSpec::new(
                        Rect::default(),
                        Box::new(MotdEntry::new(header, body, n == 0)),
                    ),
                )
            })
            .collect::<Vec<_>>();
        let any = !entries.is_empty();
        let motd = Self {
            frame,
            announce,
            list,
            entries,
        };
        tree.set_opacity(frame, 0.0);
        if any {
            tree.fade(frame, 0.0, 1.0, FADE, 0);
        }
        motd.layout(tree, res);
        motd
    }

    /// `[Motd]`'s placement and every item's size, measured now.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let outer = tree.rect(self.frame).unwrap_or_default();
        let w = (outer.w - 2.0 * BORDER).max(0.0);
        let h = (outer.h - 2.0 * BORDER).max(0.0);
        let line = text_height(ANNOUNCE_STYLE, &scale);
        tree.set_rect(self.announce, Rect::new(BORDER, BORDER, w, line));
        let list = Rect::new(BORDER, BORDER + LIST_Y, w, (h - LIST_Y).max(0.0));
        tree.set_rect(self.list, list);
        let mut y = 0.0;
        let mut sizes = Vec::with_capacity(self.entries.len());
        for &e in &self.entries {
            let Some(entry) = tree.control_mut::<MotdEntry>(e) else {
                continue;
            };
            let header = measure::label_size(
                res,
                &scale,
                &entry.header,
                &[],
                Measure::wrapped(HEADER_STYLE, TEXT_W),
            )
            .unwrap_or([0.0, text_height(HEADER_STYLE, &scale)]);
            let body = measure::label_size(
                res,
                &scale,
                &entry.body,
                &[],
                Measure::wrapped(u32::MAX, TEXT_W),
            )
            .unwrap_or([0.0, 0.0]);
            let rects = entry_layout(header, body, entry.expanded);
            entry.rects = rects;
            sizes.push((e, rects.height));
        }
        let bar = tree.control_mut::<ScrollView>(self.list).is_some_and(|v| {
            let total: Unit = sizes.iter().map(|&(_, h)| h).sum();
            v.set_content_height(total);
            v.fit(list);
            v.shows_bar(list.h)
        });
        let row_w = if bar {
            (w - BAR_WIDTH - CONTENT_GAP).max(0.0)
        } else {
            w
        };
        for (e, height) in sizes {
            tree.set_rect(e, Rect::new(0.0, y, row_w, height));
            y += height;
        }
    }

    /// An item's click: its body shows or hides, and the list re-lays.
    /// `true` when `n` was one of the items'.
    pub fn toggle(&self, tree: &mut Tree, res: &mut Resources, n: Notify) -> bool {
        let Notify::Activated(id) = n else {
            return false;
        };
        if !self.entries.contains(&id) {
            return false;
        }
        if let Some(e) = tree.control_mut::<MotdEntry>(id) {
            e.expanded = !e.expanded;
        }
        self.layout(tree, res);
        true
    }
}

#[cfg(test)]
mod tests;

//! The guild window's parts: Eden's own layout for a run without the game's
//! archive, the form-rect helper, and the composite row control the lists use.

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::super::forms::plain::PlainForms;
use super::super::forms::{FormSpace, SafeZone, default_rect};
use super::super::skin;
use super::super::strings::{Shown, TextSlot, shown, slot_values};
use super::super::text::{self, LayoutFlags, SlotValue, TextRequest};
use super::super::widgets::drop_list::SELECTION;
use super::super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameView, MouseButton, Notify, Rect,
    Resources, Unit,
};

/// Eden's own layout, for a run without the game's archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[GuildNav] 340 440
24 TxtGuild~ BtnTravel~:130
40 TxtStatus~
* Pages
[GuildRoster] 320 340
* Members
[GuildStatus] 320 340
150 MOTD
* History
[GuildHistory] 300 160
18 TxtTitle
* ListEvents
[GuildMotd] 310 140
18 TxtTitle
* EditMessage
16 TxtAuthor
28 . BtnEdit~:96 BtnSubmit~:96 BtnCancel~:96
[GuildAlliance-IncomingInvites] 320 340
*
150 InviteList
[GuildAllianceMember] 300 52
13 Tabard:26 TxtTitle~
13 Tabard:26 TxtFaction~
13 Tabard:26 TxtJoinDate~
[GuildInviteEdit] 300 24
24 BtnInvite:24 EditInvite Gold:70
[GuildInvitationList] 300 160
20 TxtHeader
* ListInvites
[GuildInvitationList-Accept] 300 160
20 TxtHeader
* ListInvites
28 . BtnAccept~:140
[GuildInvitationList-AcceptDecline] 300 160
20 TxtHeader
* ListInvites
28 . BtnAccept~:140 BtnDecline~:140
[GuildInvitation] 300 38
14 .:2 TxtGuild~ TxtTime~:90
14 .:2 TxtInviter~
[GuildInviteIncoming-Guilded] 320 340
* InviteGuest
[GuildInviteIncoming-Unguilded] 340 440
24 TxtCreateTitle~
50 TxtCreate~
150 InviteMember
* InviteGuest",
);

/// Form `form`'s control `control` placed in a parent of `size` for a frame
/// of `native` size: the rect build's at-defaults rect (`forms::default_rect`),
/// relative to the parent's content. `None` when the form or the control is
/// missing.
#[must_use]
pub fn form_rect(
    forms: &UiForms,
    form: &'static str,
    control: &'static str,
    size: [Unit; 2],
    native: [Unit; 2],
    root: [Unit; 2],
) -> Option<Rect> {
    let form = forms.form(form)?;
    let ctl = form.control(control)?;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a non-negative frame size, truncated as the client's float-to-unsigned does"
    )]
    let parent = size.map(|v| v.max(0.0) as u32);
    let space = FormSpace {
        parent,
        root,
        origin: [0, 0],
        safe: SafeZone::NONE,
    };
    Some(default_rect(form, ctl, &space, native, [0.0; 2]))
}

/// One text of a [`Composite`].
#[derive(Debug)]
pub struct Item {
    slot: TextSlot,
    /// Where, relative to the frame.
    pub rect: Rect,
    /// The text style (`u32::MAX`: the frame default).
    pub style: u32,
    /// Extra effects.
    pub effects: u32,
    /// The colour, or the style's own.
    pub colour: Option<[u8; 4]>,
    /// Layout flags.
    pub flags: u32,
}

impl Item {
    /// One line of `key` in the default style.
    #[must_use]
    pub fn new(key: StringKey) -> Self {
        Self {
            slot: TextSlot::new(key),
            rect: Rect::default(),
            style: u32::MAX,
            effects: 0,
            colour: None,
            flags: LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
        }
    }

    /// The same in `colour`.
    #[must_use]
    pub const fn colour(mut self, colour: [u8; 4]) -> Self {
        self.colour = Some(colour);
        self
    }

    /// The same with `effects`.
    #[must_use]
    pub const fn effects(mut self, effects: u32) -> Self {
        self.effects = effects;
        self
    }

    /// The same in text style `style`.
    #[must_use]
    pub const fn style(mut self, style: u32) -> Self {
        self.style = style;
        self
    }

    /// The same with layout `flags`.
    #[must_use]
    pub const fn flags(mut self, flags: u32) -> Self {
        self.flags = flags;
        self
    }

    /// The key shown.
    #[must_use]
    pub fn key(&self) -> StringKey {
        self.slot.key()
    }

    /// The text's width on one line (`None` until it lands).
    pub fn measure_width(
        &self,
        view_scale: &super::super::UiScale,
        res: &mut Resources,
    ) -> Option<Unit> {
        let (t, generation) = shown(&self.slot, res.strings())?;
        let slots = wire_slots(&t);
        let req = TextRequest {
            text: t.rich(),
            rect: Rect::new(0.0, 0.0, Unit::INFINITY, 0.0),
            style: self.style,
            extra_effects: self.effects,
            colour: self.colour,
            flags: LayoutFlags(self.flags | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &slots,
            frame: super::super::FrameId(0),
            generation,
        };
        Some(text::measure(res, &req, view_scale)[0])
    }

    /// The text's measured height at `width` (`None` until it lands).
    pub fn measure(
        &self,
        width: Unit,
        view_scale: &super::super::UiScale,
        res: &mut Resources,
    ) -> Option<Unit> {
        let (t, generation) = shown(&self.slot, res.strings())?;
        let slots = wire_slots(&t);
        let req = TextRequest {
            text: t.rich(),
            rect: Rect::new(0.0, 0.0, width, 0.0),
            style: self.style,
            extra_effects: self.effects,
            colour: self.colour,
            flags: LayoutFlags(self.flags & !LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &slots,
            frame: super::super::FrameId(0),
            generation,
        };
        Some(text::measure(res, &req, view_scale)[1])
    }
}

/// A resolved string's literal parameters as the layout's slots: a wire
/// string's names (`%str1%` …, a member's, an author's, a history event's)
/// are its params, drawn only when the request carries them (without them
/// every name drew blank; the party bar's fix, `party::bar`).
fn wire_slots(t: &Shown) -> Vec<SlotValue<'_>> {
    match t {
        Shown::Text(resolved) => slot_values(resolved),
        Shown::Digits(_) => Vec::new(),
    }
}

/// A guild's cape as a flat picture, twice as high as wide, centred in the
/// frame: the picture the host staged as `key`, nothing until it is there.
#[derive(Debug, Default)]
pub struct CapePicture {
    /// The picture's image id.
    pub key: Option<u32>,
}

impl Control for CapePicture {
    fn kind(&self) -> &'static str {
        "guild_cape"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(key) = self.key.filter(|&k| res.image_known(k)) else {
            return;
        };
        let r = view.rect;
        let w = r.w.min(r.h * 0.5);
        let h = w * 2.0;
        let at = Rect::new(r.x + (r.w - w) * 0.5, r.y + (r.h - h) * 0.5, w, h);
        skin::image(out, res, key, None, at, view.scale, [0xff; 4], Blend::Alpha);
    }
}

/// A list row or a text block: texts at their rects, the selection art when
/// chosen, a press reported as `Notify::Activated` when clickable.
#[derive(Debug, Default)]
pub struct Composite {
    /// The texts.
    pub items: Vec<Item>,
    /// Chosen (the selected template: selection art, the rect grown by 2, as the
    /// quest log's rows).
    pub selected: bool,
    /// A press activates it.
    pub clickable: bool,
    /// A double click is reported ([`Notify::DoubleClicked`]).
    pub doubles: bool,
}

impl Composite {
    /// Shows `items`, each keeping the slot of the old item at its place,
    /// re-keyed: a changed text holds until its new key lands (the `strings`
    /// module doc's hold), where fresh items blanked a ticking status.
    ///
    /// An item given with no rect of its own keeps the rect the
    /// last layout gave the old item at its place: the layout owns the
    /// rects, a text change does not (the client re-adds a frame's content
    /// against the frame's current rect). A re-text that zeroed every rect
    /// until the next layout would draw a status line one letter per line.
    pub fn retext(&mut self, items: Vec<Item>) {
        let mut old = std::mem::take(&mut self.items).into_iter();
        self.items = items
            .into_iter()
            .map(|mut item| {
                let key = item.slot.key();
                let before = old.next();
                if item.rect == Rect::default()
                    && let Some(o) = before.as_ref()
                {
                    item.rect = o.rect;
                }
                item.slot = TextSlot::renew(before.map(|o| o.slot), key);
                item
            })
            .collect();
    }
}

/// The selection art grows the frame's rect by 2 on each side.
const SELECTION_GROW: Unit = 2.0;

impl Control for Composite {
    fn kind(&self) -> &'static str {
        "guild_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        if self.selected {
            let g = SELECTION_GROW;
            skin::nine_slice(
                out,
                res,
                SELECTION[1],
                Rect::new(r.x - g, r.y - g, r.w + 2.0 * g, r.h + 2.0 * g),
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        for item in &self.items {
            let Some((t, generation)) = shown(&item.slot, res.strings()) else {
                continue;
            };
            let slots = wire_slots(&t);
            // An item no layout has placed yet draws over the
            // frame's own rect, the rect the client's content add is given,
            // never a zero-wide column (one letter per line).
            let at = if item.rect == Rect::default() {
                r
            } else {
                item.rect.translate([r.x, r.y])
            };
            let req = TextRequest {
                text: t.rich(),
                rect: at,
                style: item.style,
                extra_effects: item.effects,
                colour: item.colour,
                flags: LayoutFlags(item.flags),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation,
            };
            let _ = text::frame_text(out, res, &req, view);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        (self.clickable && matches!(ev, FrameEvent::Press(_))).then_some(Notify::Activated(view.id))
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        (self.doubles && ev.button == MouseButton::Primary && ev.pressed && ev.double)
            .then_some(Notify::DoubleClicked(view.id))
    }
}

/// The row's drop-menu button, `32 × 16`: it draws [`MENU_ARROW_ART`] cell 0,
/// or 2 while disabled; Eden draws the menu highlight over it under the
/// pointer.
#[derive(Debug, Default)]
pub struct MenuArrow;

/// The button's native size.
pub const MENU_ARROW: [Unit; 2] = [32.0, 16.0];
/// The button's image list.
pub const MENU_ARROW_ART: u32 = 151_338;
/// Its cells: enabled, disabled.
const MENU_ARROW_CELLS: [u32; 2] = [0, 2];

impl Control for MenuArrow {
    fn kind(&self) -> &'static str {
        "guild_member_menu"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let list = super::super::skills_window::parts::ImageList {
            file: MENU_ARROW_ART,
            cell: [32, 16],
            sheet: [64, 32],
        };
        let [enabled, disabled] = MENU_ARROW_CELLS;
        let cell = if view.enabled { enabled } else { disabled };
        list.draw(cell, view.rect, view, out, res);
        if view.hovered && view.enabled {
            skin::image(
                out,
                res,
                super::super::skills_window::parts::MENU_HIGHLIGHT,
                None,
                view.rect,
                view.scale,
                [0xff; 4],
                Blend::Mod2x,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

#[cfg(test)]
mod tests {
    use super::{Composite, Item};
    use crate::game::Rect;
    use eden_client::ui_strings::StringKey;

    /// The shared rule: a re-text keeps every laid-out item's
    /// rect at its place (whatever the window: guild status, MOTD author,
    /// roster rows, observer texts), an item given its own rect takes it,
    /// and an item past the old count starts unplaced (it draws over the
    /// frame's rect until a layout places it).
    #[test]
    fn a_retext_keeps_the_laid_out_rects() {
        let placed = [
            Rect::new(0.0, 0.0, 300.0, 40.0),
            Rect::new(0.0, 40.0, 300.0, 12.0),
        ];
        let mut c = Composite {
            items: placed
                .iter()
                .map(|&r| Item {
                    rect: r,
                    ..Item::new(StringKey::Id(1))
                })
                .collect(),
            ..Composite::default()
        };
        let own = Rect::new(5.0, 5.0, 10.0, 10.0);
        c.retext(vec![
            Item::new(StringKey::Id(2)),
            Item {
                rect: own,
                ..Item::new(StringKey::Id(3))
            },
            Item::new(StringKey::Id(4)),
        ]);
        let rects: Vec<Rect> = c.items.iter().map(|i| i.rect).collect();
        assert_eq!(rects, vec![placed[0], own, Rect::default()]);
    }
}

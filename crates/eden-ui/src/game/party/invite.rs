//! The party window's invitations.
//!
//! | Here | Client |
//! |---|---|
//! | the sent list | list 5 of the roster, one item per invited party |
//! | the join panel | the received invitations; [`ACCEPT`], [`DECLINE`] under them |
//! | the buttons | shown to the leader, enabled while leader and an invitation is selected; a click sends ([`super::PartyAction::AcceptInvite`] / [`super::PartyAction::DeclineInvite`]) and disables both |
//! | the selection | the first invitation that arrives is selected; when the selected one goes, the next after it, else the one before, else none. A sent invitation's selection just clears |
//! | Kick on a sent invitation | cancels the invitation (the leader only): `CtoS 157` |
//! | [`InviteEntry`] | selection, name (the first player), count ([`COUNT`], over 1) |
//! | the entry's rects | 200 × 22 by design, from a form in file 96337 ([`entry_rects`]) |
//!
//! | the selection's look | the recessed selection control over the form's `Selection` rect: a dark strip, no frame; the name and the count turn [`CHOSEN`], else [`PLAIN`] |
//!
//! Eden's divergences: no member tooltip; the count's text is left in its box
//! (its style is not known). [`ENTRY_HEIGHT`] is the form's design height.

use eden_client::ui_strings::StringKey;

use super::super::skin;
use super::super::strings::{Shown, TextSlot, shown, slot_values};
use super::super::text::{self, LayoutFlags, TextRequest, effect};
use super::super::widgets::drop_list::selection_art;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, Unit,
};
use super::ready;

/// The join panel's button 1, "Accept".
pub const ACCEPT: u32 = 0x4c3;
/// Its button 2, "Decline".
pub const DECLINE: u32 = 0x4c4;
/// The count's text, `%num1%` the party's roster count.
pub const COUNT: u32 = 0x4c5;
/// An entry's height: the form's design height, 22.
pub const ENTRY_HEIGHT: Unit = 22.0;
/// The form's design width, the one the width and right-edge locks measure
/// from.
const FORM_WIDTH: Unit = 200.0;
/// The design height left under the selection (22 − 20).
const SELECTION_BOTTOM: Unit = 2.0;
/// The name's x (both forms).
const NAME_X: Unit = 5.0;
/// The name's width beside a count (it grows with the entry).
const NAME_W_COUNT: Unit = 173.0;
/// The name's width without a count (it grows with the entry).
const NAME_W_NO_COUNT: Unit = 193.0;
/// The count's x and width (held to the right edge).
const COUNT_X: Unit = 176.0;
/// See [`COUNT_X`].
const COUNT_W: Unit = 20.0;

/// The entry's rects in `r` from its form (`forms.rs`' lock math; the
/// height-0 labels centred down, as an unlocked y with `s.y` at the design
/// middle): `[selection, name, count]`, `count` placed only `with_count`.
pub fn entry_rects(r: Rect, with_count: bool) -> [Rect; 3] {
    let grow = r.w - FORM_WIDTH;
    let selection = Rect::new(r.x, r.y, r.w, (r.h - SELECTION_BOTTOM).max(0.0));
    let name_w = if with_count {
        NAME_W_COUNT
    } else {
        NAME_W_NO_COUNT
    };
    let name = Rect::new(r.x + NAME_X, r.y, (name_w + grow).max(0.0), r.h);
    let count = Rect::new(r.x + COUNT_X + grow, r.y, COUNT_W, r.h);
    [selection, name, count]
}
/// The join panel's button width.
pub const BUTTON_WIDTH: Unit = 100.0;

/// One invitation as the host sees it: the other party.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InviteView {
    /// The party id (`452`–`457`'s `u16`).
    pub party: u32,
    /// Its first player's name, if known.
    pub name: Option<StringKey>,
    /// That player's profession tag, if known.
    pub tag: Option<StringKey>,
    /// The party's roster count: players, heroes, henchmen.
    pub count: u32,
}

/// The party's invitations, both ways.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Invites {
    /// The parties the local one invited, in order.
    pub sent: Vec<InviteView>,
    /// The parties that invited the local one, in order.
    pub received: Vec<InviteView>,
}

/// The received selection over the new list `now`: the selection kept while its
/// party is still listed; when it went, the next party after it in `before`,
/// else the one before it, that is still listed; with nothing selected, the
/// first party when the list grew from empty.
pub fn next_received(selected: Option<u32>, before: &[u32], now: &[u32]) -> Option<u32> {
    match selected {
        Some(p) if now.contains(&p) => Some(p),
        Some(p) => {
            let at = before.iter().position(|&q| q == p)?;
            let (head, tail) = before.split_at(at);
            tail.iter()
                .skip(1)
                .find(|q| now.contains(q))
                .or_else(|| head.iter().rev().find(|q| now.contains(q)))
                .copied()
        }
        None if before.is_empty() => now.first().copied(),
        None => None,
    }
}

/// One invitation's row; a press selects it.
#[derive(Debug)]
pub struct InviteEntry {
    party: u32,
    name: Option<TextSlot>,
    tag: Option<TextSlot>,
    count: Option<TextSlot>,
    selected: bool,
}

impl InviteEntry {
    /// The row for `v`.
    pub fn new(v: &InviteView) -> Self {
        let mut entry = Self {
            party: v.party,
            name: None,
            tag: None,
            count: None,
            selected: false,
        };
        entry.set(v);
        entry
    }

    /// Shows `v` (the slots keep their generations).
    pub fn set(&mut self, v: &InviteView) {
        self.party = v.party;
        set_slot(&mut self.name, v.name);
        set_slot(&mut self.tag, v.tag);
        let count = (v.count > 1)
            .then(|| StringKey::numbered(COUNT, &[v.count]))
            .flatten();
        set_slot(&mut self.count, count);
    }

    /// The party it shows.
    pub fn party(&self) -> u32 {
        self.party
    }

    /// Draws selected.
    pub fn set_selected(&mut self, selected: bool) {
        self.selected = selected;
    }

    /// The labels' colour.
    pub fn colour(&self) -> [u8; 4] {
        if self.selected { CHOSEN } else { PLAIN }
    }

    /// One label in `at`, cut at `clip` (its form rect stops its text);
    /// returns its width, 0 while it loads.
    fn label(
        &self,
        slot: &TextSlot,
        at: Rect,
        clip: Rect,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) -> Unit {
        let Some((text, generation)) = shown(slot, res.strings()) else {
            return 0.0;
        };
        let slots = match &text {
            Shown::Text(resolved) => slot_values(resolved),
            Shown::Digits(_) => Vec::new(),
        };
        let req = TextRequest {
            text: text.rich(),
            rect: at,
            style: u32::MAX,
            extra_effects: effect::SHADOW,
            colour: Some(self.colour()),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        let width = text::measure(res, &req, view.scale)[0];
        text::client_text(out, res, &req, view, clip);
        width
    }
}

/// The labels of the selected invitation (cream).
pub const CHOSEN: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The labels of the others.
pub const PLAIN: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The selection art reaches this far past its rect.
const SELECTION_GROW: Unit = 2.0;
/// The gap between the tag and the name.
const TAG_GAP: Unit = 6.0;

fn set_slot(slot: &mut Option<TextSlot>, key: Option<StringKey>) {
    match (slot.as_mut(), key) {
        (Some(s), Some(k)) => s.set_key(k),
        (_, k) => *slot = k.map(TextSlot::new),
    }
}

impl Control for InviteEntry {
    fn kind(&self) -> &'static str {
        "party_invite_entry"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let [selection, name_prof, count_box] = entry_rects(view.rect, self.count.is_some());
        let mut at = name_prof;
        if let Some(art) = selection_art(self.selected, view.hovered) {
            let g = SELECTION_GROW;
            skin::nine_slice(
                out,
                res,
                art,
                Rect::new(
                    selection.x - g,
                    selection.y - g,
                    selection.w + 2.0 * g,
                    selection.h + 2.0 * g,
                ),
                view.scale,
                ready::UNTINTED,
                Blend::Alpha,
            );
        }
        if let Some(count) = &self.count {
            self.label(count, count_box, count_box, view, out, res);
        }
        if let Some(tag) = &self.tag {
            let w = self.label(tag, at, name_prof, view, out, res);
            if w > 0.0 {
                let past = w + TAG_GAP;
                at = Rect::new(at.x + past, at.y, (at.w - past).max(0.0), at.h);
            }
        }
        if let Some(name) = &self.name {
            self.label(name, at, name_prof, view, out, res);
        }
    }

    /// A press selects the row.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// The party invite button: the "+" (art 301079 and 152636). One cell of the
/// button list on layer 0 — 8 disabled, else 7 while pushed (assumed, as the
/// ready button's), else 6 — and, hovered and enabled, the highlight (152636
/// cell 0, op `0xe`) on layer 5; tip `0x10bfa`.
#[derive(Debug, Default)]
pub struct InviteButton {
    state: crate::game::widgets::button::ButtonState,
}

/// The "+" cells: up, pushed, disabled.
const INVITE_CELLS: [u32; 3] = [6, 7, 8];

impl crate::game::Control for InviteButton {
    fn kind(&self) -> &'static str {
        "party_invite"
    }

    fn draw(
        &self,
        view: &crate::game::FrameView<'_>,
        out: &mut crate::game::DrawList,
        res: &mut crate::game::Resources,
    ) {
        let [up, pushed, disabled] = INVITE_CELLS;
        let cell = crate::game::skin::ImageCell {
            index: if !view.enabled {
                disabled
            } else if self.state.press == crate::game::widgets::button::Press::Down {
                pushed
            } else {
                up
            },
            cell: ready::ICON_CELL,
            sheet: ready::ICON_SHEET,
        };
        crate::game::skin::image(
            out,
            res,
            ready::ICONS,
            Some(cell),
            view.rect,
            view.scale,
            ready::UNTINTED,
            crate::game::Blend::Alpha,
        );
        if view.enabled && self.state.hovered {
            crate::game::skin::image(
                out,
                res,
                ready::HIGHLIGHT,
                None,
                view.rect,
                view.scale,
                ready::UNTINTED,
                crate::game::Blend::Mod2x,
            );
        }
    }

    fn event(
        &mut self,
        view: &crate::game::FrameView<'_>,
        ev: crate::game::FrameEvent,
    ) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

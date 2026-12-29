//! The party window in a town or outpost. A pure projection of a
//! [`PartyView`], re-read on every event: nothing here holds party state.
//!
//! | Here | Client |
//! |---|---|
//! | [`PartyWindow::open`] | the window of style [`WINDOW_STYLE`] where parties form |
//! | [`title`] | [`TITLE`] with the roster count and the mission's party size |
//! | [`window_height`] | on every member-count change the height is `max(minimum height, native)`; the minimum keeps [`MANAGE_MIN`] for the manage frame; the native height is the formation's ([`native_heights`]) |
//! | [`layout`] | half a line, then the hard mode row at the top; half a line, the join panel, half a line and its gap at the bottom; Search, the mission, Leave, Kick stacked up above them; the manage frame fills; in it the invite row on the bottom, 2, the roster view fills; the invite row: the 22² button left, the edit at its own height along the bottom; a player row: the ready button left, then top-down the bar, each hero's row, the hero picker; a hero row: the commander button or 20, 2, the bar; the picker 20 in |
//! | the buttons | Kick [`text::KICK`], Leave [`text::LEAVE`], Search [`text::SEARCH`] |
//! | the mission button | where the party can ready; shown to the leader while membership is unlocked; its label is [`mission_label`] |
//! | the hero picker | item 0 [`text::ADD_HERO`] |
//! | [`hard_mode`] | normal, hard, the label |
//! | [`bar`] | a member's health bar |
//! | [`ready`] | the ready menu button |
//! | [`commander`] | the button on the local player's hero rows |
//! | [`invite`] | the sent invitations in the roster (list 5) and the join panel's received ones with Accept / Decline |
//! | [`allies`] | the roster's lists 3 (pets) and 4 (allies), each under its group header, between the henchmen and the sent invitations |
//! | a double click on a bar | the agent's default world action ([`Notify::ActAgent`]) |
//!
//! Eden's divergences: henchmen are plain bars after the rows, as are the pets
//! and allies and the minion lists ([`minions_shown`]: the minion list window's two lists under
//! the roster, 2 below its lists; the client's row layouts for these are not
//! known), no party name line, the join panel's inner layout (its rows, then
//! Accept over Decline) is Eden's, no observer frame, no assist buttons or
//! profession icons, the member selection's highlight is the bar's target ring
//! ([`MemberSelection`]), the hero picker leaves disabled heroes out (the
//! client greys them), the invite edit has no prompt (Eden's edit draws none).
//! The window is placed by the forms file's `GmView-Party` and keyed
//! preference-window id `0x4c` ([`PartyWindow::open_placed`], [`WINDOW_KEY`]);
//! the buttons are check-skin buttons ([`BUTTON_SIZE`]); without a forms file
//! the window takes the retail form's numbers ([`FORM_RECT`]). The hero
//! commander button shows its hero's number and opens or closes the hero's
//! commander panel ([`commander`]). A zero query height is unbounded for the
//! roster view, so the window grows with the roster ([`native_heights`]).
//!
//! The party signal: only the controlled player's row has the ready button;
//! another member's bar shows a tick ([`ready::TICK_ART`]) while they signal,
//! left of their name, which starts past it even while it is hidden; the bar
//! starts at the row's left.
//!
//! Source: GWCA is named only as the call GWToolbox's tick toggle goes through.

pub mod allies;
pub mod bar;
pub mod commander;
mod demo;
pub mod hard_mode;
pub mod invite;
mod layout;
pub mod mission_frame;
mod notify;
pub mod observe;
mod open;
pub mod ready;
mod rows;
mod select;
mod selection;
mod tags;
mod update;
mod view;

#[cfg(test)]
mod tests;

use crate::game::skills_window::parts::header_h;
use crate::game::widgets::drop_list::{self};
use crate::game::widgets::edit_box::EditBox;
use crate::game::widgets::scroll_view::ScrollView;
use crate::game::widgets::window_frame::{client_border, style};
use crate::game::{FrameId, Notify, Rect, Tree, Unit};
pub use demo::{demo_allies_view, demo_view};
use eden_client::ui_strings::StringKey;
pub use invite::InviteButton;
use layout::roster_height;
pub use layout::{
    BUTTON_SIZE, DEFAULT_LINE, GAP_HEIGHT, HERO_GAP, HERO_INSET, INVITE_BUTTON, INVITE_GAP, Layout,
    MINIONS_GAP, PICKER_HEIGHT, PICKER_INSET, RowHeights, RowLayout, RowShape, SectionLayout,
    Shape, button_size, layout, layout_with, line_height, minions_shown, native_heights,
    row_layout, window_height,
};
pub(super) use layout::{invite_rects, roster_row_width};
use open::add_window;
pub(super) use open::invite_edit;
pub use selection::{INVITE_NO_NAME, InviteTarget, MemberSelection, PartyAction, PartyNotify};
pub use tags::{PROFESSION_ABBREVIATIONS, hero_pick_label, profession_tag, tag};
pub use view::{BarView, PartyView, PlayerRow, title};

pub use allies::Section;
pub use bar::{BarFill, MemberBar};
pub use invite::{InviteEntry, InviteView, Invites};
pub use ready::ReadyButton;

/// The invite edit's style flags.
pub const INVITE_EDIT_STYLE: u32 = 0x92_e100;
/// The window's style where parties form: caption, resizable.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::resizable([true, true]);
/// "Party Formation (%num1%/%num2%)".
pub const TITLE: u32 = 0xcb64;
/// `[GmView-Party] Party = 808, 250, 200, 0, tr, 200, 240` (forms file
/// 96337): x, y, width, height (0: the native height) at [`FORM_DEF_SIZE`],
/// locked top-right. The rect without a forms file. The client sets its own
/// minimum only where parties do not form, so the form's [`FORM_MIN`] holds
/// until the first window size update ([`PartyWindow::open_placed`] runs one).
pub const FORM_RECT: [Unit; 4] = [808.0, 250.0, 200.0, 0.0];
/// `[GmView-Party] DefSize = 1024, 768`.
pub const FORM_DEF_SIZE: [Unit; 2] = [1024.0, 768.0];
/// `[GmView-Party] Party`'s `SizeMin`: 200 × 240.
pub const FORM_MIN: [Unit; 2] = [200.0, 240.0];
/// The hero picker's open list height cap: longer lists scroll.
pub const HERO_LIST_MAX_HEIGHT: Unit = 150.0;
/// The min window size's height: the formation's native height less its
/// manage frame's, `+ 50.0 + 50.0`.
pub const MANAGE_MIN: Unit = 100.0;
/// The min window size's width, kept.
pub const MIN_WIDTH: Unit = 200.0;
/// The window's placement key: preference-window id `0x4c`.
pub const WINDOW_KEY: super::layout::WindowKey = super::layout::WindowKey(0x4c);
/// The forms section and control that place the window.
pub const FORM: (&str, &str) = ("GmView-Party", "Party");

/// The client strings.
pub mod text {
    /// Kick.
    pub const KICK: u32 = 0x4b9;
    /// Leave.
    pub const LEAVE: u32 = 0x4bc;
    /// Search.
    pub const SEARCH: u32 = 0xe1d2;
    /// The hero picker's first item, "Add a Hero".
    pub const ADD_HERO: u32 = 0xc56b;
    /// A hero entry's template, `%str1% %str2%` (the profession
    /// tag, the name).
    pub const HERO_PICK: u32 = 0x4c6;
    /// The mission button: "Enter Mission".
    pub const ENTER_MISSION: u32 = 0x7acd;
    /// "Enter Battle" ([`super::mission::FLAG_BATTLE`]).
    pub const ENTER_BATTLE: u32 = 0x7acc;
    /// "Begin Challenge" ([`super::mission::TYPE_CHALLENGE`]).
    pub const BEGIN_CHALLENGE: u32 = 0x8f5d;
    /// "Cancel" (membership locked).
    pub const CANCEL: u32 = 0x18;
    /// "Select Mission" ([`super::mission::FLAG_SELECT`]).
    pub const SELECT_MISSION: u32 = 0x4be;
    /// "Guild Battle" ([`super::mission::TYPE_GUILD_HALL`]).
    pub const GUILD_BATTLE: u32 = 0xf147;
}

/// The map's mission data row as the mission button reads it
/// (its type and flags).
pub mod mission {
    /// The types whose outposts form parties for a start.
    pub const READY_TYPES: u32 = 0x9bf3;
    /// A flag that takes the start away.
    pub const FLAG_NO_READY: u32 = 0x100_0000;
    /// "Select Mission": the redirect list.
    pub const FLAG_SELECT: u32 = 0x10_0000;
    /// "Enter Battle" instead of "Enter Mission".
    pub const FLAG_BATTLE: u32 = 0x4_0000;
    /// "Begin Challenge".
    pub const TYPE_CHALLENGE: u32 = 9;
    /// The guild battle selector's types.
    pub const BATTLE_SELECTOR_TYPES: [u32; 2] = [TYPE_GUILD_HALL, 0xf];
    /// A guild hall.
    pub const TYPE_GUILD_HALL: u32 = 4;

    /// The mission button registers the party for a guild battle, and
    /// withdraws a registered one.
    pub const fn is_guild_battle(kind: u32, flags: u32) -> bool {
        kind == TYPE_GUILD_HALL && flags & FLAG_SELECT == 0
    }
}

/// The mission button's label for a map of `kind` with `flags`, or `None` for
/// no button. The mission selector ([`mission::FLAG_SELECT`]) is "Select
/// Mission" ([`text::SELECT_MISSION`]; its click asks for the list). A guild
/// hall's is "Guild Battle" ([`text::GUILD_BATTLE`]): its click registers the
/// party, which opens the battle guide. The hero battle selector has no button:
/// the guide has no texts for its battles.
pub fn mission_label(kind: u32, flags: u32, locked: bool) -> Option<u32> {
    let ready = 1_u32
        .checked_shl(kind)
        .is_some_and(|bit| bit & mission::READY_TYPES != 0)
        && flags & mission::FLAG_NO_READY == 0;
    let battle = mission::BATTLE_SELECTOR_TYPES.contains(&kind);
    let guild = mission::is_guild_battle(kind, flags);
    if !ready || (battle && !guild && flags & mission::FLAG_SELECT == 0) {
        return None;
    }
    Some(if locked {
        text::CANCEL
    } else if flags & mission::FLAG_SELECT != 0 {
        text::SELECT_MISSION
    } else if guild {
        text::GUILD_BATTLE
    } else if kind == mission::TYPE_CHALLENGE {
        text::BEGIN_CHALLENGE
    } else if flags & mission::FLAG_BATTLE != 0 {
        text::ENTER_BATTLE
    } else {
        text::ENTER_MISSION
    })
}

/// One row's frames.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowFrames {
    player: u32,
    me: bool,
    ready: Option<FrameId>,
    bar: FrameId,
    heroes: Vec<FrameId>,
    /// The heroes' commander buttons (the local row's).
    commanders: Vec<FrameId>,
    picker: Option<FrameId>,
}

/// One roster section's frames: its group header and its bars.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SectionFrames {
    header: FrameId,
    bars: Vec<FrameId>,
    /// Each bar's pet button (the pets section only).
    buttons: Vec<Option<FrameId>>,
}

/// The open window's frames.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent control states")]
pub struct PartyWindow {
    /// The dialog.
    pub window: FrameId,
    /// Kick, Leave, Search.
    buttons: [FrameId; 3],
    /// The mission button.
    mission: FrameId,
    /// The hard mode row's normal button, hard button and label.
    hard_mode: [FrameId; 3],
    /// The join panel's gap.
    gap: FrameId,
    /// The join panel's border.
    join: FrameId,
    invite_button: FrameId,
    invite_edit: FrameId,
    /// The invite row's manual target, [`PartyWindow::set_invite_target`].
    invite_target: Option<InviteTarget>,
    /// `+` follows the name and the target: from the first of either on
    /// ([`Self::update_invite_button`]).
    invite_followed: bool,
    view: FrameId,
    rows: Vec<RowFrames>,
    /// The hero picker's heroes as last listed (`None`: not listed
    /// since the rows were built).
    picks: Option<Vec<(u32, StringKey)>>,
    /// The henchman bars.
    henchmen: Vec<FrameId>,
    /// The pet and ally sections ([`allies`]).
    sections: [SectionFrames; 2],
    /// The sections collapsed by their headers; open at creation.
    closed: [bool; 2],
    /// The minion frame's lists while shown, in [`MinionSection`]'s order.
    minions: Option<[SectionFrames; 2]>,
    /// The minion lists collapsed by their headers.
    minions_closed: [bool; 2],
    /// The sent invitations' rows (in the roster view).
    sent: Vec<FrameId>,
    /// The join panel's rows (window children).
    received: Vec<FrameId>,
    /// The join panel's Accept and Decline.
    answer: [FrameId; 2],
    /// The selected sent invitation's party.
    sent_selected: Option<u32>,
    /// The sent parties as last projected.
    sent_parties: Vec<u32>,
    /// The manual target's party ([`PartyWindow::set_target_party`]).
    target_party: Option<u32>,
    /// The selected received invitation's party.
    received_selected: Option<u32>,
    /// The received parties as last projected.
    received_parties: Vec<u32>,
    /// Accept or Decline was clicked: both stay disabled until the
    /// invitations or the selection change (re-enables).
    answered: bool,
    /// Whether the player led the party as last projected.
    leader: bool,
    shape: Shape,
    /// The roster count as last projected: a change re-sizes the window
    /// ([`Self::update_window_size`]).
    count: u32,
    /// The window size [`Self::relayout_if_resized`] last laid out for.
    laid: Option<[Unit; 2]>,
    /// GWToolbox's "Tick is a toggle" ([`Self::set_tick_toggle`]).
    tick_toggle: bool,
    /// Each roster bar's agent and its member selection
    /// as last projected.
    members: Vec<(u32, MemberSelection)>,
    /// The selected member and its bar's agent. One roster
    /// selection: it and [`Self::sent_selected`] replace each other.
    member_selected: Option<(u32, MemberSelection)>,
    /// The manual target as last set ([`Self::set_selected`]).
    target: Option<u32>,
    /// The local player's id (the player id, the `me` row).
    me: Option<u32>,
    /// Whether membership was locked as last projected.
    locked: bool,
    /// The instance type is 0 ([`PartyView::signals`]): bars draw the
    /// member selection, a press or a target on a member selects it.
    outpost: bool,
    /// The window was last sized with the formation's controls.
    formation: bool,
}

impl RowFrames {
    /// The player's bar, then the heroes'.
    fn bars(&self) -> impl Iterator<Item = FrameId> {
        std::iter::once(self.bar).chain(self.heroes.iter().copied())
    }

    /// Every frame of the row.
    fn frames(&self) -> impl Iterator<Item = FrameId> {
        (self.ready.into_iter().chain(self.bars()))
            .chain(self.commanders.iter().copied())
            .chain(self.picker)
    }

    /// Places them by `laid`, the row's top at `y`.
    fn place(&self, tree: &mut Tree, y: Unit, laid: &RowLayout) {
        let ready = self.ready.zip(laid.ready);
        let picker = self.picker.zip(laid.picker);
        let heroes = self.heroes.iter().copied().zip(laid.heroes.iter().copied());
        let commanders = self.commanders.iter().copied();
        for (id, r) in (ready.into_iter().chain([(self.bar, laid.bar)]))
            .chain(heroes)
            .chain(commanders.zip(laid.commanders.iter().copied()))
            .chain(picker)
        {
            set_rect(tree, id, Rect::new(r.x, r.y + y, r.w, r.h));
        }
    }
}

impl SectionFrames {
    /// The bars and the pet buttons: what the header shows and hides.
    fn rows(&self) -> impl Iterator<Item = FrameId> {
        (self.bars.iter().chain(self.buttons.iter().flatten())).copied()
    }

    fn place(&self, tree: &mut Tree, laid: &SectionLayout) {
        if let Some(r) = laid.header {
            set_rect(tree, self.header, r);
        }
        place(tree, &self.bars, &laid.bars);
        for (id, r) in self.buttons.iter().zip(&laid.buttons) {
            if let (Some(id), Some(r)) = (id, r) {
                set_rect(tree, *id, *r);
            }
        }
    }
}

/// Places `ids` at `rects`, in order.
fn place(tree: &mut Tree, ids: &[FrameId], rects: &[Rect]) {
    for (&id, &r) in ids.iter().zip(rects) {
        set_rect(tree, id, r);
    }
}

/// Each bar of `ids` with an agent: the agent and the bar's absolute rect.
fn agents_at(tree: &mut Tree, ids: Vec<FrameId>) -> Vec<(u32, Rect)> {
    ids.into_iter()
        .filter_map(|id| {
            let agent = tree.control_mut::<MemberBar>(id)?.agent()?;
            Some((agent, tree.abs_rect(id)?))
        })
        .collect()
}

/// Each commander button of `ids` checked while its agent's panel is `open`.
fn check_open<'a>(
    tree: &mut Tree,
    ids: impl Iterator<Item = &'a FrameId>,
    open: &dyn Fn(u32) -> bool,
) {
    for &id in ids {
        if let Some(b) = tree.control_mut::<commander::CommanderButton>(id) {
            b.checked = b.agent.is_some_and(open);
        }
    }
}

impl PartyWindow {
    /// GWToolbox's "Tick is a toggle" (`GameSettings.cpp` 1824,
    /// GWCA `PartyMgr.cpp`, its tick button callback): a click on the local
    /// ready button flips the tick (`PartyMgr::Tick(!GetIsPlayerTicked())`,
    /// the same signal the menu sets) instead of opening the menu.
    pub fn set_tick_toggle(&mut self, on: bool) {
        self.tick_toggle = on;
    }

    /// Kick.
    #[must_use]
    pub const fn kick_button(&self) -> FrameId {
        self.buttons[0]
    }

    /// Leave.
    #[must_use]
    pub const fn leave_button(&self) -> FrameId {
        self.buttons[1]
    }

    /// Search.
    #[must_use]
    pub const fn search_button(&self) -> FrameId {
        self.buttons[2]
    }

    /// The selected member.
    #[must_use]
    pub fn member_selected(&self) -> Option<MemberSelection> {
        self.member_selected.map(|(_, m)| m)
    }

    /// (GWToolbox's Bonds widget, `GetAgentHealthBarPosition`):
    /// each bar with an agent, its agent and absolute rect, in window order
    /// (each player's bar and its heroes', then the henchmen).
    pub fn bar_rects(&self, tree: &mut Tree) -> Vec<(u32, Rect)> {
        let ids = (self.rows.iter().flat_map(RowFrames::bars))
            .chain(self.henchmen.iter().copied())
            .collect();
        agents_at(tree, ids)
    }

    /// The allies section's bars shown now (list 4,
    /// not the pets: GWToolbox's Skill Monitor skips pets and draws allies
    /// only with `show_non_party_members`), by agent, absolute rects.
    pub fn ally_bar_rects(&self, tree: &mut Tree) -> Vec<(u32, Rect)> {
        let ids: Vec<FrameId> = Section::Allies
            .of(&self.sections)
            .bars
            .iter()
            .copied()
            .filter(|&id| tree.visible(id))
            .collect();
        agents_at(tree, ids)
    }

    /// The client fills the agent name in when a player is selected in an
    /// outpost: the target's coded name, or [`INVITE_NO_NAME`] without one,
    /// becomes the edit's **prompt**: shown while nothing is typed, typed text
    /// untouched; no target clears it.
    pub fn set_invite_target(
        &mut self,
        tree: &mut Tree,
        target: Option<InviteTarget>,
        name: Option<StringKey>,
    ) {
        self.invite_target = target;
        self.invite_followed = true;
        let prompt = target.map(|_| name.unwrap_or(StringKey::Id(INVITE_NO_NAME)));
        if let Some(edit) = tree.control_mut::<EditBox>(self.invite_edit) {
            edit.set_prompt(prompt);
        }
        self.update_invite_button(tree);
    }

    /// The invite row's manual target.
    #[must_use]
    pub const fn invite_target(&self) -> Option<InviteTarget> {
        self.invite_target
    }

    /// The invite edit's prompt key (a probe for tests).
    pub fn invite_prompt(&self, tree: &mut Tree) -> Option<StringKey> {
        tree.control_mut::<EditBox>(self.invite_edit)
            .and_then(|e| e.prompt_key())
    }

    /// The invite row's `+` button (a probe for tests).
    #[must_use]
    pub const fn invite_button(&self) -> FrameId {
        self.invite_button
    }

    /// The invite: the edit's typed name. The units are typed text: they go
    /// nowhere but the caller.
    /// The text stays: an invite only reads it (20 units); the edit is emptied
    /// on submit and by the party search, never by an invite.
    pub fn take_invite(&self, tree: &mut Tree) -> Vec<u16> {
        tree.control_mut::<EditBox>(self.invite_edit)
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// On every size change (a grip drag's included): [`Self::layout`] again
    /// when the window's size is not the one last laid out for.
    pub fn relayout_if_resized(&mut self, tree: &mut Tree) {
        if tree.is_mobile() {
            self.update_window_size(tree);
        }
        let Some(r) = tree.rect(self.window) else {
            return;
        };
        let size = [r.w, r.h];
        if self.laid.map(|s| s.map(f32::to_bits)) != Some(size.map(f32::to_bits)) {
            self.laid = Some(size);
            self.layout(tree);
        }
    }

    /// Places every frame for the window's current size.
    pub fn layout(&self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let client = Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        );
        let l = layout_with(client, &self.shape, RowHeights::on(tree));
        let fixed = [
            (self.mission, l.mission),
            (self.gap, l.gap),
            (self.join, l.join),
            (self.invite_button, Some(l.invite[0])),
            (self.invite_edit, Some(l.invite[1])),
            (self.view, Some(l.view)),
        ];
        let hard_mode = l.hard_mode.map(hard_mode::row_rects);
        for (id, r) in (self.buttons.into_iter().zip(l.buttons))
            .chain(fixed)
            .chain(
                hard_mode
                    .into_iter()
                    .flat_map(|r| self.hard_mode.into_iter().zip(r.map(Some))),
            )
            .chain(self.answer.into_iter().zip(l.answer))
        {
            if let Some(r) = r {
                set_rect(tree, id, r);
            }
        }
        let content = roster_height(&self.shape, header_h(tree));
        place(tree, &self.henchmen, &l.henchmen);
        for (frames, laid) in self.sections.iter().zip(&l.sections) {
            frames.place(tree, laid);
        }
        place(tree, &self.sent, &l.sent);
        if let (Some(frames), Some(laid)) = (&self.minions, &l.minions) {
            for (frames, laid) in frames.iter().zip(laid) {
                frames.place(tree, laid);
            }
        }
        place(tree, &self.received, &l.received);
        if let Some(v) = tree.control_mut::<ScrollView>(self.view) {
            v.set_content_height(content);
        }
        for (row, (y, laid)) in self.rows.iter().zip(&l.rows) {
            row.place(tree, *y, laid);
        }
    }

    /// Each commander button is checked while its hero's commander panel is
    /// open (`open`).
    pub fn set_commanders_open(&self, tree: &mut Tree, open: &dyn Fn(u32) -> bool) {
        let ids = self.rows.iter().flat_map(|r| &r.commanders);
        check_open(tree, ids, open);
    }

    /// Each pet button is checked while its pet's panel is open (`open`):
    /// the panel's create checks it, its close unchecks it.
    pub fn set_pets_open(&self, tree: &mut Tree, open: &dyn Fn(u32) -> bool) {
        let ids = Section::Pets.of(&self.sections).buttons.iter().flatten();
        check_open(tree, ids, open);
    }

    /// The hero picker, on the local player's row.
    fn picker(&self) -> Option<FrameId> {
        self.rows.iter().find_map(|r| r.picker)
    }

    /// Opens the hero list, as a press on the picker does (the shot page).
    pub fn open_hero_list(&mut self, tree: &mut Tree) {
        if let Some(picker) = self.picker() {
            let _ = self.notify(tree, Notify::Activated(picker));
        }
    }

    /// The open hero list as wide as its longest name
    /// ([`drop_list::widen_open`]).
    pub fn widen_hero_list(&self, tree: &mut Tree, res: &mut super::Resources) {
        if let Some(picker) = self.picker() {
            drop_list::widen_open(tree, res, picker);
        }
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// The ready menu's width. Assumed: the client's is the widest row (2 + 23
/// button + 4 + text + 2) plus the tooltip border — which Eden does not measure
/// here.
pub const MENU_WIDTH: Unit = 120.0;

/// Sets `id`'s rect when it changed.
fn set_rect(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}

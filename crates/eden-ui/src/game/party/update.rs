//! A new view projected onto the open window.

use super::layout::{Shape, minions_shown};
use super::open::add;
use super::selection::MemberSelection;
use super::view::{PartyView, title};
use super::{
    InviteEntry, InviteView, MemberBar, PartyWindow, ReadyButton, Section, commander, hard_mode,
    invite, text,
};
use crate::game::text::LabelText;
use crate::game::widgets::button::Button;
use crate::game::widgets::drop_list::DropList;
use crate::game::widgets::edit_box::EditBox;
use crate::game::widgets::label::Label;
use crate::game::widgets::window_frame::Window;
use crate::game::{FrameId, Tree};
use eden_client::ui_strings::StringKey;

impl PartyWindow {
    /// Re-projects `view`: the title, each row's bars and ready flag, and the
    /// rows themselves when the membership's shape changed.
    #[allow(clippy::too_many_lines, reason = "one window's parts, in order")]
    pub fn update(&mut self, tree: &mut Tree, view: &PartyView) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_key(title(view));
        }
        let mut shape = Shape::of(view);
        shape.closed = self.closed;
        shape.minions = minions_shown(tree.is_mobile(), view.explorable)
            .then(|| view.minions.each_ref().map(Vec::len));
        shape.minions_closed = self.minions_closed;
        let same = self.rows.len() == view.players.len()
            && self
                .rows
                .iter()
                .zip(&view.players)
                .all(|(r, p)| r.player == p.player && r.me == p.me);
        // A hero picker, a hero bar, or a fixed control (Kick, Leave, the
        // mission, hard mode, the invite row) that comes or goes re-sizes the
        // window too: the
        // client sizes it once its party is assigned, with these in place; Eden
        // can open before they arrive. So does an invitation: the join panel,
        // shown or hidden, tells the party frame, which sizes the window, and a
        // sent one changes the roster's native size. OURS: a second received
        // one too, or the panel would take its row from the roster.
        let fixed = |s: &Shape| {
            let invites = (s.received, s.answer, s.sent);
            let controls = (s.kick, s.leave, s.mission, s.hard_mode, s.no_invite);
            (controls, invites)
        };
        let fixed_changed = shape.rows != self.shape.rows || fixed(&shape) != fixed(&self.shape);
        if shape != self.shape || !same {
            for row in self.rows.drain(..) {
                for id in row.frames() {
                    tree.remove(id);
                }
            }
            for id in self.henchmen.drain(..) {
                tree.remove(id);
            }
            for p in &view.players {
                self.rows.push(self.build_row(tree, p, view));
            }
            self.picks = None;
            for h in &view.henchmen {
                let id = self.bar_frame(tree, h);
                self.henchmen.push(id);
            }
            self.rebuild_sections(tree, view);
            self.shape = shape;
        }
        // The client re-sizes the window on the member-count messages. Eden stands in a
        // change of the roster count for those messages (they are not modelled);
        // [`Self::open_placed`] runs it once.
        let count = view.count();
        // The client builds the window anew for each map, so a formation that comes
        // or goes (an explorable, a map where parties do not form) sizes it again
        // too.
        let formation = !self.shape.no_formation;
        if count != self.count || formation != self.formation || fixed_changed {
            self.count = count;
            self.formation = formation;
            self.update_window_size(tree);
        }
        let section_bars = self
            .sections
            .iter()
            .zip(&view.sections)
            .flat_map(|(f, v)| f.bars.iter().zip(v));
        let minion_bars = self
            .minions
            .iter()
            .flatten()
            .zip(&view.minions)
            .flat_map(|(f, v)| f.bars.iter().zip(v));
        for (&id, bar) in self
            .henchmen
            .iter()
            .zip(&view.henchmen)
            .chain(section_bars)
            .chain(minion_bars)
        {
            if let Some(b) = tree.control_mut::<MemberBar>(id) {
                b.show(bar);
            }
            tree.set_mouse_enabled(id, bar.agent.is_some());
        }
        // Each pet button's number and pet.
        let pets = Section::Pets.of(&self.sections);
        for (i, id) in pets.buttons.iter().enumerate() {
            let (Some(id), Some(Some(number))) = (id, view.pet_numbers.get(i)) else {
                continue;
            };
            if let Some(b) = tree.control_mut::<commander::CommanderButton>(*id) {
                b.set_slot(number.saturating_sub(1));
                b.agent = Section::Pets
                    .of(&view.sections)
                    .get(i)
                    .and_then(|v| v.agent);
            }
        }
        // "Add a Hero" (chosen), then the heroes.
        if self.picks.as_ref() != Some(&view.hero_picks) {
            for picker in self.rows.iter().filter_map(|r| r.picker) {
                if let Some(list) = tree.control_mut::<DropList>(picker) {
                    let items: Vec<LabelText> = std::iter::once(LabelText::client(text::ADD_HERO))
                        .chain(view.hero_picks.iter().map(|&(_, key)| {
                            LabelText::Client(crate::game::strings::TextSlot::new(key))
                        }))
                        .collect();
                    list.set_items(items, 0);
                }
            }
            self.picks = Some(view.hero_picks.clone());
        }
        for (row, p) in self.rows.iter().zip(&view.players) {
            if let Some(ready) = row.ready {
                if let Some(b) = tree.control_mut::<ReadyButton>(ready) {
                    b.set_ready(p.ready);
                }
                tree.set_enabled(ready, view.can_ready);
            }
            for (id, bar) in row.bars().zip(std::iter::once(&p.bar).chain(&p.heroes)) {
                if let Some(b) = tree.control_mut::<MemberBar>(id) {
                    b.show(bar);
                }
                tree.set_mouse_enabled(id, bar.takes_press(view.signals));
            }
            if let Some(b) = tree.control_mut::<MemberBar>(row.bar) {
                b.set_tick(view.has_tick(p).then(|| view.shows_tick(p)));
            }
            // Each commander button's number is its hero's slot + 1 (Assumed:
            // the row's heroes in party order).
            for (slot, (&id, hero)) in (0u32..).zip(row.commanders.iter().zip(&p.heroes)) {
                if let Some(b) = tree.control_mut::<commander::CommanderButton>(id) {
                    b.set_slot(slot);
                    b.agent = hero.agent;
                }
            }
        }
        self.update_members(view);
        self.update_invites(tree, view);
        let [kick, leave, search] = self.buttons;
        tree.set_visible(kick, self.shape.kick);
        tree.set_visible(leave, self.shape.leave);
        tree.set_visible(search, !self.shape.no_formation);
        for id in [self.invite_button, self.invite_edit] {
            tree.set_visible(id, !self.shape.no_invite);
        }
        tree.set_visible(self.mission, self.shape.mission);
        if let (Some(id), Some(b)) = (view.mission, tree.control_mut::<Button>(self.mission)) {
            b.set_label_id(id);
        }
        self.update_hard_mode(tree, view);
        for id in [self.gap, self.join] {
            tree.set_visible(id, self.shape.received > 0);
        }
        self.update_invite_button(tree);
    }

    /// A name is typed or a manual target set.
    pub(super) fn invite_ready(&self, tree: &mut Tree) -> bool {
        let typed = tree
            .control_mut::<EditBox>(self.invite_edit)
            .is_some_and(|e| !e.is_empty());
        typed || self.invite_target.is_some()
    }

    /// `+` is enabled with a typed name or a manual target. The client does not
    /// run it when it opens the window with nothing selected, so `+` is lit
    /// until the first selection or letter, and a press does nothing.
    pub(super) fn update_invite_button(&mut self, tree: &mut Tree) {
        let on = self.invite_ready(tree);
        self.invite_followed |= on;
        tree.set_enabled(self.invite_button, on || !self.invite_followed);
    }

    /// The hard mode row: shown with the view's mode, the buttons enabled
    /// for the leader. The shown mode follows the server's bit only: a refused
    /// change snaps back.
    pub(super) fn update_hard_mode(&self, tree: &mut Tree, view: &PartyView) {
        let [normal, hard, label] = self.hard_mode;
        for id in self.hard_mode {
            tree.set_visible(id, self.shape.hard_mode);
        }
        for id in [normal, hard] {
            tree.set_enabled(id, view.hard_mode_enabled());
        }
        let Some(on) = view.hard_mode else {
            return;
        };
        for id in [normal, hard] {
            if let Some(b) = tree.control_mut::<hard_mode::HardModeButton>(id) {
                b.set_party_mode(on);
            }
        }
        if let Some(l) = tree.control_mut::<Label>(label) {
            l.set_key(StringKey::Id(hard_mode::label(on)));
        }
    }

    /// The invitations' rows, the selections (the next incoming invite for the
    /// received list, a cleared selection for a sent one that went) and the
    /// buttons that act on them.
    pub(super) fn update_invites(&mut self, tree: &mut Tree, view: &PartyView) {
        self.leader = view.is_leader();
        sync_entries(tree, self.view, &mut self.sent, &view.invites.sent);
        sync_entries(
            tree,
            self.window,
            &mut self.received,
            &view.invites.received,
        );
        let sent: Vec<u32> = view.invites.sent.iter().map(|v| v.party).collect();
        let received: Vec<u32> = view.invites.received.iter().map(|v| v.party).collect();
        if self.sent_selected.is_some_and(|p| !sent.contains(&p)) {
            self.sent_selected = None;
        }
        let next = invite::next_received(self.received_selected, &self.received_parties, &received);
        if next != self.received_selected || received != self.received_parties {
            self.answered = false;
        }
        self.received_selected = next;
        // A new row of the target's party makes itself the selection.
        let new = self
            .target_party
            .filter(|p| !self.sent_parties.contains(p) && !self.received_parties.contains(p));
        self.sent_parties = sent;
        self.received_parties = received;
        if let Some(p) = new {
            self.select_party(p);
        }
        for &id in &self.answer {
            tree.set_visible(id, self.shape.answer);
        }
        self.apply_selection(tree);
    }

    /// The roster's members as selections (each player's bar, their heroes
    /// owned by them, the henchmen); a selected member no longer listed is
    /// dropped (Assumed: its list item goes with it).
    pub(super) fn update_members(&mut self, view: &PartyView) {
        self.me = view.players.iter().find(|p| p.me).map(|p| p.player);
        self.locked = view.locked;
        self.outpost = view.signals;
        // A bar that gets the target's agent selects itself, as a player who was
        // the target before joining.
        let new = self
            .target
            .filter(|t| view.signals && !self.members.iter().any(|(a, _)| a == t));
        self.members.clear();
        for p in &view.players {
            if let Some(a) = p.bar.agent {
                self.members.push((a, MemberSelection::Player(p.player)));
            }
            for h in p.heroes.iter().filter_map(|h| h.agent) {
                let hero = MemberSelection::Hero {
                    agent: h,
                    owner: p.player,
                };
                self.members.push((h, hero));
            }
        }
        for h in view.henchmen.iter().filter_map(|h| h.agent) {
            self.members.push((h, MemberSelection::Henchman(h)));
        }
        if self
            .member_selected
            .is_some_and(|m| !self.members.contains(&m))
        {
            self.member_selected = None;
        }
        if let Some(&m) = self.members.iter().find(|(a, _)| Some(*a) == new) {
            self.member_selected = Some(m);
            self.sent_selected = None;
        }
    }
}

/// One row per invitation under `parent`: rebuilt when the parties or their
/// order changed, else each row re-set.
fn sync_entries(tree: &mut Tree, parent: FrameId, ids: &mut Vec<FrameId>, views: &[InviteView]) {
    let same = ids.len() == views.len()
        && ids.iter().zip(views).all(|(&id, v)| {
            tree.control_mut::<InviteEntry>(id)
                .is_some_and(|e| e.party() == v.party)
        });
    if !same {
        for id in ids.drain(..) {
            tree.remove(id);
        }
        for v in views {
            let id = add(tree, parent, Box::new(InviteEntry::new(v)));
            ids.push(id);
        }
    }
    for (&id, v) in ids.iter().zip(views) {
        if let Some(e) = tree.control_mut::<InviteEntry>(id) {
            e.set(v);
        }
    }
}

//! The window's clicks.

use super::selection::{PartyAction, PartyNotify};
use super::{InviteEntry, MENU_WIDTH, PartyWindow, ReadyButton, Section, commander, ready};
use crate::game::party_minions::Section as MinionSection;
use crate::game::text::LabelText;
use crate::game::widgets::drop_list::{self, DropList, DropListPopup};
use crate::game::{FrameId, Notify, Rect, TextSource, Tree};

impl PartyWindow {
    /// A notify from the tree, before [`drop_list::route`]: the window's
    /// buttons and its ready menu are handled here; anything else (the hero
    /// picker's drop list included) passes on.
    #[allow(
        clippy::too_many_lines,
        reason = "one dispatch over the window's controls"
    )]
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> PartyNotify {
        let Notify::Activated(id) = n else {
            return PartyNotify::Pass(n);
        };
        // The hero picker (its list opens and picks through
        // `drop_list::route`); a hero's row activates it and the bar shows
        // "Add a Hero" again (the add re-lists it).
        if let Some(picker) = self.picker()
            && (id == picker
                || tree
                    .control_mut::<drop_list::DropListPopup>(id)
                    .is_some_and(|p| p.owner() == picker))
        {
            let Some(Notify::Activated(owner)) = drop_list::route(tree, n) else {
                return PartyNotify::Consumed;
            };
            if owner != picker {
                return PartyNotify::Consumed;
            }
            let Some(list) = tree.control_mut::<DropList>(picker) else {
                return PartyNotify::Consumed;
            };
            let row = list.selected();
            list.set_selected(0);
            let hero = row
                .checked_sub(1)
                .and_then(|i| self.picks.as_ref()?.get(i))
                .map(|&(hero, _)| hero);
            return hero.map_or(PartyNotify::Consumed, |h| {
                PartyNotify::Action(PartyAction::AddHero(h))
            });
        }
        // A hard mode button: the hard mode set `(its mode)`, the current
        // mode's too.
        let [normal, hard, _] = self.hard_mode;
        if id == normal || id == hard {
            return PartyNotify::Action(PartyAction::HardMode(id == hard));
        }
        let [kick, leave, search] = self.buttons;
        // Enter in the invite edit clicks the invite button (assumed: so only while
        // enabled) and drops the key focus. The dropped focus is what lets the game's
        // keys (F11) through afterwards.
        if id == self.invite_edit {
            tree.set_key_focus(None);
            // Every edit change (notify
            // 7) enables the button while a name is typed or a target is set.
            return if self.invite_ready(tree) {
                PartyNotify::Action(PartyAction::Invite)
            } else {
                PartyNotify::Consumed
            };
        }
        if let Some(action) = self.invite_click(tree, id) {
            return action;
        }
        if let Some(s) = Section::ALL
            .into_iter()
            .find(|s| s.of(&self.sections).header == id)
        {
            self.toggle_section(tree, s);
            return PartyNotify::Consumed;
        }
        if let Some(s) = self.minions.as_ref().and_then(|m| {
            MinionSection::ALL
                .into_iter()
                .find(|s| s.of(m).header == id)
        }) {
            self.toggle_minions(tree, s);
            return PartyNotify::Consumed;
        }
        let action = match id {
            // Kick on the roster's selection: a sent invitation is cancelled, a
            // member kicked; nothing while Kick is disabled.
            _ if id == kick => {
                if !self.kick_enabled() {
                    return PartyNotify::Consumed;
                }
                self.sent_selected
                    .map(PartyAction::CancelInvite)
                    .or_else(|| self.member_selected().map(PartyAction::Kick))
            }
            _ if id == leave => Some(PartyAction::Leave),
            _ if id == self.mission => Some(PartyAction::EnterMission),
            _ if id == search => Some(PartyAction::Search),
            _ if id == self.invite_button => Some(PartyAction::Invite),
            _ => None,
        };
        if let Some(action) = action {
            return PartyNotify::Action(action);
        }
        // A hero's commander button.
        if self.rows.iter().any(|r| r.commanders.contains(&id)) {
            return commander_action(tree, id, PartyAction::HeroCommander);
        }
        // A pet's button (assumed: its click opens or closes the pet's panel).
        if Section::Pets.of(&self.sections).buttons.contains(&Some(id)) {
            return commander_action(tree, id, PartyAction::PetCommander);
        }
        if self.rows.iter().any(|r| r.ready == Some(id)) {
            // The button shows the local member's flag.
            if self.tick_toggle
                && let Some(ticked) = tree.control_mut::<ReadyButton>(id).map(|b| b.ready())
            {
                return PartyNotify::Action(PartyAction::Ready(!ticked));
            }
            Self::toggle_menu(tree, id);
            return PartyNotify::Consumed;
        }
        let menu = tree
            .control_mut::<DropListPopup>(id)
            .map(|p| p.owner())
            .is_some_and(|owner| self.rows.iter().any(|r| r.ready == Some(owner)));
        if !menu {
            return PartyNotify::Pass(n);
        }
        let picked = tree
            .control_mut::<DropListPopup>(id)
            .and_then(DropListPopup::take_picked);
        tree.close_popup(id);
        // Item 1 is `SignalSet(1)`, item 2 `SignalSet(0)`.
        picked.map_or(PartyNotify::Consumed, |row| {
            PartyNotify::Action(PartyAction::Ready(row == 0))
        })
    }

    /// A press on an invitation row selects it (the roster's selection);
    /// Accept / Decline act on the selected received invitation and disable
    /// both until the next change. `None`: not the invitations'.
    fn invite_click(&mut self, tree: &mut Tree, id: FrameId) -> Option<PartyNotify> {
        let party = |ids: &[FrameId], tree: &mut Tree| {
            ids.contains(&id)
                .then(|| tree.control_mut::<InviteEntry>(id).map(|e| e.party()))
                .flatten()
        };
        if let Some(p) = party(&self.sent, tree) {
            self.sent_selected = Some(p);
            // One roster selection.
            self.member_selected = None;
        } else if let Some(p) = party(&self.received, tree) {
            if self.received_selected != Some(p) {
                self.answered = false;
            }
            self.received_selected = Some(p);
        } else {
            let i = self.answer.iter().position(|&a| a == id)?;
            let p = self
                .received_selected
                .filter(|_| self.leader && !self.answered)?;
            self.answered = true;
            self.apply_selection(tree);
            return Some(PartyNotify::Action(if i == 0 {
                PartyAction::AcceptInvite(p)
            } else {
                PartyAction::DeclineInvite(p)
            }));
        }
        self.apply_selection(tree);
        Some(PartyNotify::Consumed)
    }

    /// Opens the ready menu under `button`, or closes it.
    fn toggle_menu(tree: &mut Tree, button: FrameId) {
        if let Some(open) = tree.popup_of(button) {
            tree.close_popup(open);
            return;
        }
        let Some(at) = tree.abs_rect(button) else {
            return;
        };
        let menu = DropList::new(
            ready::MENU
                .iter()
                .map(|&id| LabelText::client(id))
                .collect(),
            TextSource::Authored(ready::MENU[0]),
            0,
        );
        let bar = Rect::new(at.x, at.y, MENU_WIDTH, at.h);
        let size = drop_list::list_size(bar, ready::MENU.len());
        if let Some(open) = tree.open_popup(button, size, Box::new(menu.popup(button))) {
            let above = tree.abs_rect(open).is_some_and(|r| r.y < at.y);
            tree.set_rect(open, drop_list::list_rect(bar, size, above));
        }
    }
}

/// The action of the commander button `id`, on its agent.
fn commander_action(tree: &mut Tree, id: FrameId, action: fn(u32) -> PartyAction) -> PartyNotify {
    let agent = tree
        .control_mut::<commander::CommanderButton>(id)
        .and_then(|b| b.agent);
    agent.map_or(PartyNotify::Consumed, |a| PartyNotify::Action(action(a)))
}

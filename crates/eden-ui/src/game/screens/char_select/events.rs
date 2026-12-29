//! The tree's notifies as [`PregameEvent`]s.

use super::children::{CHILDREN, code};
use super::sort::SortOrder;
use super::territory::{territory_items, territory_language};
use super::{CLICK_SOUND, CharSelectScreen, SelectFrame};
use crate::game::card_ring::{CardRing, RingEvent};
use crate::game::screens::PregameEvent;
use crate::game::widgets::drop_list::{self, DropList};
use crate::game::{Notify, Resources, Tree};

impl CharSelectScreen {
    /// Turns one notify into a [`PregameEvent`]. Call it for EVERY notify
    /// of `Tree::input`, `Tree::key` and `Tree::text`: `EditChanged` drives
    /// the delete guard, `EscapeClosed` closes the dialog, drop-list notifies
    /// open and pick. Then call [`Self::poll`] once. The info block is
    /// re-measured for the card it now shows.
    pub fn event(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        n: &Notify,
    ) -> Option<PregameEvent> {
        let shown = self.selected;
        let out = self.route_notify(tree, res, n);
        if self.selected != shown {
            self.size_info_measured(tree, res);
        }
        out
    }

    pub(super) fn route_notify(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        n: &Notify,
    ) -> Option<PregameEvent> {
        if let Some(d) = self.delete {
            match *n {
                Notify::EditChanged(id) if id == d.edit => {
                    self.check_guard(tree);
                    return None;
                }
                Notify::Activated(id) if id == d.delete => {
                    // Re-checked at the click: the enable state is not the guard.
                    let pass = self.guard_passes(tree, &d);
                    self.close_delete(tree);
                    return pass.then_some(PregameEvent::DeleteConfirmed { slot: d.slot });
                }
                Notify::Activated(id) if id == d.cancel => {
                    self.close_delete(tree);
                    return None;
                }
                Notify::EscapeClosed(id) if id == d.window => {
                    self.close_delete(tree);
                    return None;
                }
                _ => {}
            }
        }
        // Any child's notify 7 clicks, before dispatch (a disabled child
        // raises none; the ring's select and hover are its own sounds).
        if let Notify::Activated(id) = *n
            && self.ids.children.contains(&id)
            && let Some(select) = tree.control_mut::<SelectFrame>(self.frame)
        {
            select.sounds.push(CLICK_SOUND);
        }
        if let Notify::Selected { id, index } = *n {
            if id != self.ring {
                return None;
            }
            return self.follow_ring(tree, usize::try_from(index).ok()?);
        }
        let notify = drop_list::route(tree, *n)?;
        let Notify::Activated(id) = notify else {
            return None;
        };
        if id == self.ring {
            // A double click on a card, which its press already selected
            // (the select frame's notify):
            // A character clicks `Play`; an empty slot
            // (null name, so nothing selected) clicks `CharCreate`, the
            // hidden one, which is enabled while a slot is free. A disabled
            // button takes no click.
            let (button, event) = match self.selected {
                Some(slot) => ("Play", PregameEvent::PlayClicked { slot }),
                None => ("CharCreate", PregameEvent::CreateClicked),
            };
            let open = tree.is_enabled(self.ids.child(button)?);
            return open.then_some(event);
        }
        let (d, _) = CHILDREN
            .iter()
            .zip(self.ids.children)
            .find(|&(_, c)| c == id)?;
        let slot = self.selected;
        match d.code {
            code::PLAY => slot.map(|slot| PregameEvent::PlayClicked { slot }),
            code::CHAR_CREATE | code::CHAR_CREATE_NO_CHAR => Some(PregameEvent::CreateClicked),
            code::CHAR_DELETE => {
                self.open_delete_measured(tree, res, slot?);
                None
            }
            code::CHAR_RENAME => slot.map(|_| PregameEvent::RenameClicked),
            code::EDIT_ACCT => Some(PregameEvent::EditAccountClicked),
            code::LOGOUT => Some(PregameEvent::LogoutClicked),
            // `drop_list::route` raises it only for a changed pick.
            // A re-sort after an empty pick selects a character again.
            code::SORT => {
                let picked = tree.control_mut::<DropList>(id)?.selected();
                self.set_sort(tree, SortOrder::from_index(picked));
                let slot = self.selected.filter(|_| slot.is_none())?;
                Some(PregameEvent::SelectionChanged { slot })
            }
            // Preferences 4/3.
            code::CURR_TERRITORY => {
                let picked = tree.control_mut::<DropList>(id)?.selected();
                let (_, territory) = *territory_items(self.roster.territory()).get(picked)?;
                let ui_language = u32::from(res.strings().language().0);
                Some(PregameEvent::TerritoryPicked {
                    territory,
                    language: territory_language(territory, ui_language),
                })
            }
            // `Purchase`'s click: without the in-game shop the client opens the store
            // page. Eden has no in-game store, so always the link.
            code::PURCHASE => Some(PregameEvent::UrlLaunch(
                crate::game::screens::login::link_urls::STORE,
            )),
            // Status stays internal: the droplist keeps its
            // choice, nothing is sent.
            _ => None,
        }
    }

    /// The ring selected `card`: follow it, and report it only if the
    /// selection moved (a double click's second press re-selects the same
    /// card). An empty slot clears the selection
    /// ([`PregameEvent::SelectionCleared`], once per change).
    pub(super) fn follow_ring(&mut self, tree: &mut Tree, card: usize) -> Option<PregameEvent> {
        if card >= self.roster.characters().len() {
            let had = self.selected.is_some();
            self.select_empty(tree);
            return had.then_some(PregameEvent::SelectionCleared);
        }
        if self.selected == Some(card) {
            return None;
        }
        self.select(tree, Some(card));
        (self.selected == Some(card)).then_some(PregameEvent::SelectionChanged { slot: card })
    }

    /// Drains the ring's event queue. Most of it duplicates the notifies
    /// [`Self::event`] already handled (so it is skipped: the selection is
    /// already there); what remains is a selection moved without a notify
    /// (`CardRing::step` from forwarded keys). A double click is handled from
    /// its `Notify::Activated` only. Call once after each batch of notifies.
    pub fn poll(&mut self, tree: &mut Tree) -> Vec<PregameEvent> {
        let events = self.ring_mut(tree).map(CardRing::take_events);
        events
            .unwrap_or_default()
            .into_iter()
            .filter_map(|ev| match ev {
                RingEvent::Selected(card) => self.follow_ring(tree, card),
                RingEvent::Activated(_) => None,
            })
            .collect()
    }
}

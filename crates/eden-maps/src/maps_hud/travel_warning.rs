//! The travel confirm: `StoC 486 Warning` answers a travel with a Yes/No
//! box, and Yes sends the same travel again with its last `int` 0.
//!
//! The box's text is the warning's entry in a table of eight ids
//! (`eden_client::party::PARTY_WARNINGS`), its buttons text `0x19` "Yes" and
//! `0x1a` "No". Yes sends the last travel again, of any kind (`CtoS 177`, `176`
//! or `178`); No ends the district list's travel wait. So the world map's and
//! the district list's travels go out with flag 1; the server either travels
//! (`473` → `421`) or asks (`486`); the box's Yes sends flag 0.
//!
//! Eden's own: the box is the item drop's confirm
//! (`eden_ui::game::item_drop::DropConfirm`: the same box and buttons), modal
//! and centred; a second `486` replaces an open box.
//!
//! Eden-original wiring on the rules above.

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_ui::game::item_drop::{DropChoice, DropConfirm};
use eden_ui::game::{Notify, Tree};

/// The travel's last `int` from the box's Yes.
pub const CONFIRMED_FLAG: u8 = 0;

/// What the box's answer asks of the maps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Yes: send this travel.
    Travel(Box<GameOrder>),
    /// No: the redirection is reset.
    Reset,
}

/// The stored travel, the box and its answer.
#[derive(Debug, Default)]
pub struct TravelWarning {
    /// The last travel sent.
    stored: Option<GameOrder>,
    /// A `486` not shown yet (the message pump has no tree).
    pending: Option<u8>,
    /// The open box.
    dialog: Option<DropConfirm>,
    /// The box's answer since the last frame: Yes is `true`.
    answer: Option<bool>,
}

impl TravelWarning {
    /// The orders going out: the last travel among them is stored.
    pub fn sent(&mut self, orders: &[ItemOrder]) {
        let last = orders.iter().rev().find_map(|o| match *o {
            ItemOrder::Game(c) => c.with_travel_flag(CONFIRMED_FLAG).map(|_| c),
            _ => None,
        });
        if last.is_some() {
            self.stored = last;
        }
    }

    /// `486`: the box opens on the next frame.
    pub fn warn(&mut self, warning: u8) {
        self.pending = Some(warning);
    }

    /// A notify: `true` when it was the box's.
    pub fn notify(&mut self, n: Notify) -> bool {
        let Some(choice) = self.dialog.as_ref().and_then(|d| d.notify(n)) else {
            return false;
        };
        self.answer = Some(choice == DropChoice::Drop(1));
        true
    }

    /// One frame: the box opens with `texts[warning]` (`None`: the table was
    /// not read, no box) and closes on its answer, which is returned.
    pub fn frame(
        &mut self,
        tree: &mut Tree,
        texts: Option<[u32; eden_client::party::WARNING_COUNT]>,
    ) -> Option<Answer> {
        if let Some(warning) = self.pending.take() {
            if let Some(old) = self.dialog.take() {
                old.close(tree);
            }
            if let Some(text) = texts.and_then(|t| t.get(usize::from(warning)).copied()) {
                tracing::info!(warning, "travel warning (StoC 486): confirm box");
                self.dialog = Some(DropConfirm::open(tree, 0, text));
            } else {
                tracing::warn!(warning, "travel warning (StoC 486): no text, no box");
            }
        }
        let yes = self.answer.take()?;
        if let Some(d) = self.dialog.take() {
            d.close(tree);
        }
        if !yes {
            tracing::info!("travel warning: No (redirection reset)");
            return Some(Answer::Reset);
        }
        let Some(travel) = self.stored.and_then(|c| c.with_travel_flag(CONFIRMED_FLAG)) else {
            tracing::info!("travel warning: Yes with no stored travel; nothing sent");
            return None;
        };
        tracing::info!(
            flag = CONFIRMED_FLAG,
            "travel warning: Yes, the travel again"
        );
        Some(Answer::Travel(Box::new(travel)))
    }
}

#[cfg(test)]
mod tests {
    use eden_client::game_order::GameOrder;
    use eden_client::inventory::ItemOrder;
    use eden_ui::game::Notify;

    use super::{Answer, TravelWarning};

    fn tree() -> eden_ui::game::Tree {
        eden_ui::game::test_support::tree([1024, 768])
    }

    const SENT: GameOrder = GameOrder::TravelMission {
        mission: 0x51,
        territory: 0xfe,
        district: 0,
        language: 0,
        flag: 1,
    };

    /// `486` after a `177 {.., 1}` opens the box; Yes is the same travel
    /// with flag 0, No the reset. Fails when flag 1 is resent, or the `486` is
    /// dropped.
    #[test]
    fn the_warning_asks_and_yes_travels_with_flag_zero() {
        let texts = Some([0x100; eden_client::party::WARNING_COUNT]);
        let mut tree = tree();
        let mut w = TravelWarning::default();
        w.sent(&[ItemOrder::Game(GameOrder::MoveAll { bag: 1 })]);
        w.sent(&[ItemOrder::Game(SENT)]);
        w.warn(2);
        assert_eq!(w.frame(&mut tree, texts), None);
        let (yes, _) = w.dialog.as_ref().expect("the box is open").buttons();
        assert!(w.notify(Notify::Activated(yes)));
        assert_eq!(
            w.frame(&mut tree, texts),
            Some(Answer::Travel(Box::new(GameOrder::TravelMission {
                mission: 0x51,
                territory: 0xfe,
                district: 0,
                language: 0,
                flag: 0,
            })))
        );
        assert!(w.dialog.is_none(), "Yes closes the box");
        w.warn(2);
        assert_eq!(w.frame(&mut tree, texts), None);
        let (_, no) = w.dialog.as_ref().expect("open again").buttons();
        assert!(w.notify(Notify::Activated(no)));
        assert_eq!(w.frame(&mut tree, texts), Some(Answer::Reset));
        assert!(!w.notify(Notify::Activated(no)), "no box, not claimed");
    }

    /// A guild hall's visit asked for in the guild window after a map travel
    /// is the travel Yes repeats. Catches Yes going to the older map.
    #[test]
    fn yes_repeats_a_guild_hall_visit_not_the_map_travel_before_it() {
        use eden_client::game_order::GuidBytes;
        let texts = Some([0x100; eden_client::party::WARNING_COUNT]);
        let visit = |flag| GameOrder::TravelGuildHall {
            guild: GuidBytes([7; 16]),
            flag,
        };
        let mut tree = tree();
        let mut hud = crate::maps_hud::MapsHud::default();
        hud.travels_sent(&[ItemOrder::Game(SENT)]);
        hud.travels_sent(&[ItemOrder::Game(visit(1))]);
        let w = &mut hud.travel_warning;
        w.warn(1);
        assert_eq!(w.frame(&mut tree, texts), None);
        let (yes, _) = w.dialog.as_ref().expect("the box is open").buttons();
        assert!(w.notify(Notify::Activated(yes)));
        assert_eq!(
            w.frame(&mut tree, texts),
            Some(Answer::Travel(Box::new(visit(0))))
        );
    }

    /// Without the exe's table no box opens (the client posts no text).
    #[test]
    fn no_table_no_box() {
        let mut tree = tree();
        let mut w = TravelWarning::default();
        w.sent(&[ItemOrder::Game(SENT)]);
        w.warn(0);
        assert_eq!(w.frame(&mut tree, None), None);
        assert!(w.dialog.is_none());
    }
}

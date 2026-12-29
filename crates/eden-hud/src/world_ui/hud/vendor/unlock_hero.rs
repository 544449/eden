//! The Priest of Balthazar's hero unlock page
//! (`eden_client::vendor::unlock_hero`, `eden_ui::game::vendor::unlock_hero`),
//! a page of the unlock window. `195 ServiceBasic {14}` makes it; `120
//! HeroList` fills it; Unlock sends `CtoS 59 InteractResponse` (**a real
//! send**, one tracing line); `204` / `198` for service 14 answer it.
//!
//! Eden-original glue; the rules are `eden_client::vendor::unlock_hero`'s.

use eden_client::ui_strings::StringKey;
use eden_client::vendor::unlock_hero::{self as rules, Footer, HeroEntry, UnlockHeroPage};
use eden_client::vendor::unlock_skill as us;
use eden_link::game::HeroListEntry;
use eden_ui::game::vendor::unlock_hero::{
    HeroCardView, HeroRowView, UnlockHeroNotify, UnlockHeroView,
};

/// The page and its feedback.
#[derive(Debug, Default)]
pub(super) struct UnlockHeroHost {
    page: Option<UnlockHeroPage>,
    pending_error: Option<u32>,
}

/// A profession's name id (the profession table), blank for none.
fn profession_name(profession: u8) -> u32 {
    eden_client::profession_string_id(profession).unwrap_or(us::text::BLANK)
}

impl UnlockHeroHost {
    /// `195 ServiceBasic {14}`: the page, once per dialog.
    pub(super) fn offer(&mut self) {
        if self.page.is_none() {
            tracing::info!("hero unlock page (StoC 195, service 14)");
            self.page = Some(UnlockHeroPage::default());
        }
    }

    /// Whether the page exists.
    pub(super) const fn has_page(&self) -> bool {
        self.page.is_some()
    }

    /// The page goes.
    pub(super) fn reset(&mut self) {
        self.page = None;
        self.pending_error = None;
    }

    /// `120 HeroList`; `true` when the page took it.
    pub(super) fn on_list(&mut self, heroes: &[HeroListEntry]) -> bool {
        let Some(page) = self.page.as_mut() else {
            return false;
        };
        tracing::info!(heroes = heroes.len(), "StoC 120 HeroList");
        page.on_list(heroes.iter().map(|h| {
            (
                HeroEntry {
                    hero: h.hero,
                    profession: h.a,
                    model: [h.b, h.c],
                },
                h.flag != 0,
            )
        }));
        true
    }

    /// `204` for service 14.
    pub(super) fn on_success(&mut self) -> bool {
        let done = self
            .page
            .as_mut()
            .is_some_and(|p| p.on_success(rules::SERVICE));
        if done {
            tracing::info!("hero unlock: StoC 204 ServiceSuccess");
        }
        done
    }

    /// `198` for service 14: the box.
    pub(super) fn on_error(&mut self, error: u32) -> bool {
        let Some(text) = self
            .page
            .as_mut()
            .and_then(|p| p.on_error(rules::SERVICE, error))
        else {
            return false;
        };
        tracing::warn!(error, "hero unlock: StoC 198 ServiceError");
        self.pending_error = Some(text);
        true
    }

    /// The error box's text for the window.
    pub(super) const fn take_error(&mut self) -> Option<u32> {
        self.pending_error.take()
    }

    /// A notify of the page: Unlock's `InteractResponse` option to send.
    pub(super) fn notify(&mut self, n: UnlockHeroNotify, balance: u32) -> Option<u32> {
        let page = self.page.as_mut()?;
        match n {
            UnlockHeroNotify::Row(hero) => {
                page.select(hero);
                None
            }
            UnlockHeroNotify::Unlock => page.unlock(balance),
            UnlockHeroNotify::Consumed => None,
        }
    }

    /// The selected hero.
    pub(super) fn selected(&self) -> Option<u16> {
        self.page.as_ref().and_then(UnlockHeroPage::selected)
    }

    /// The shot: `hero` selected.
    pub(super) fn select_for_shot(&mut self, hero: u16) {
        if let Some(p) = self.page.as_mut() {
            p.select(hero);
        }
    }

    /// The selected hero's model files, when it has a model.
    fn selected_model(&self) -> Option<[u32; 2]> {
        let page = self.page.as_ref()?;
        let hero = page.selected()?;
        let entry = page.heroes().iter().find(|h| h.hero == hero)?;
        (entry.model[0] != 0).then_some(entry.model)
    }

    /// The card's doll this frame: its scene while a hero with a model is
    /// selected, on the posse doll path (agent 0: the subject is
    /// [`Self::doll_kind`]'s).
    pub(super) fn dolls(&self) -> Vec<(eden_ui::game::ViewportId, u32)> {
        self.selected_model()
            .map_or_default(|_| vec![(eden_ui::game::vendor::unlock_hero::CARD_DOLL, 0)])
    }

    /// The card doll's subject: the selected hero's composite
    /// (`eden_client::party::hero_doll_kind`, the unlock blurb's rule).
    pub(super) fn doll_kind(
        &self,
        viewport: eden_ui::game::ViewportId,
    ) -> Option<eden_client::agent_model::AgentKind> {
        if viewport != eden_ui::game::vendor::unlock_hero::CARD_DOLL {
            return None;
        }
        let [model, piece] = self.selected_model()?;
        eden_client::party::hero_doll_kind(model, piece)
    }

    /// The page's view at `balance`.
    pub(super) fn view(&self, balance: u32) -> Option<UnlockHeroView> {
        let page = self.page.as_ref()?;
        let selected = page.selected();
        let rows = page
            .heroes()
            .iter()
            .map(|h| {
                let (cost, name, _) = rules::hero_data(h.hero).unwrap_or((0, us::text::BLANK, 0));
                let (text, number, status_colour) =
                    rules::row_status(page.is_unlocked(h.hero), cost, balance);
                let status = number
                    .and_then(|n| StringKey::numbered(text, &[n]))
                    .unwrap_or(StringKey::Id(text));
                HeroRowView {
                    hero: h.hero,
                    label: StringKey::nested(
                        rules::text::ENTRY,
                        &[name, profession_name(h.profession)],
                    )
                    .unwrap_or(StringKey::Id(name)),
                    status,
                    status_colour,
                    selected: selected == Some(h.hero),
                }
            })
            .collect();
        let chosen = selected.and_then(|s| page.heroes().iter().find(|h| h.hero == s));
        let card = chosen.and_then(|h| {
            let (_, name, desc) = rules::hero_data(h.hero)?;
            Some(HeroCardView {
                name: StringKey::Id(name),
                profession: StringKey::Id(profession_name(h.profession)),
                description: StringKey::Id(desc),
            })
        });
        let footer = chosen
            .and_then(|h| rules::footer(h.hero, page.is_unlocked(h.hero), balance))
            .map(|f| match f {
                Footer::Already { name } => (
                    StringKey::nested(rules::text::ALREADY, &[name]).unwrap_or(StringKey::Id(name)),
                    rules::colour::UNLOCKED,
                ),
                Footer::Cost { cost, colour } => (
                    StringKey::numbered(rules::text::COST, &[cost])
                        .unwrap_or(StringKey::Id(rules::text::COST)),
                    colour,
                ),
            });
        Some(UnlockHeroView {
            balance: StringKey::numbered(us::text::BALANCE, &[balance])
                .unwrap_or(StringKey::Id(us::text::BLANK)),
            rows,
            card,
            footer,
            unlock_enabled: page.unlock_enabled(balance),
        })
    }
}

/// The shot's hero list (**invented** records: heroes 1 … 10 with their
/// professions, 3 unlocked, the rest locked; no model files).
pub(crate) fn shot_hero_list() -> eden_link::game::ItemMessage {
    use eden_link::game::{CharacterMisc, ItemMessage};
    const HEROES: [(u16, u8, bool); 10] = [
        (1, 5, false),
        (2, 1, false),
        (3, 3, true),
        (4, 4, false),
        (5, 2, true),
        (6, 1, false),
        (7, 3, true),
        (8, 6, false),
        (9, 10, false),
        (10, 6, false),
    ];
    ItemMessage::Service(CharacterMisc::HeroList {
        transaction: rules::SERVICE,
        heroes: HEROES
            .iter()
            .map(|&(hero, a, unlocked)| {
                // The shot's selected hero (3, `vendor`'s
                // `SHOT_HERO`) carries `115` model words (`0x3f4b`, `0x3bd21`:
                // `party::hero_doll_kind`'s test; an **invented** pairing), so
                // the card has a model.
                let [b, c] = if hero == 3 {
                    [0x3f4b, 0x3_bd21]
                } else {
                    [0, 0]
                };
                HeroListEntry {
                    hero,
                    a,
                    b,
                    c,
                    flag: u8::from(unlocked),
                }
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use eden_client::inventory::naming::NoTables;
    use eden_client::ui_strings::StringService;
    use eden_link::game::{CharacterMisc, ItemMessage, TransactionEvent};
    use eden_ui::game::widgets::label::Label;
    use eden_ui::game::{Notify, Tree};

    use super::super::VendorHost;
    use super::super::unlock_item::{priest_item_details, priest_service_messages};
    use super::*;
    use crate::world_ui::test_support::stepped_1280x800 as tree;
    use eden_feeds::inventory_feed::InventoryHost;

    /// The card requests the selected hero's model files (the monster
    /// composite): no selection, no doll; a selected hero with model words asks
    /// [`CARD_DOLL`] for its composite (skeleton and piece); a hero without
    /// them none; another scene nothing. Fails on the wrong record words, or a
    /// doll for an unselected or model-less hero.
    #[test]
    fn the_card_requests_the_selected_heros_model() {
        use eden_client::agent_model::AgentKind;
        use eden_ui::game::vendor::unlock_hero::CARD_DOLL;
        let mut host = UnlockHeroHost::default();
        host.offer();
        let entry = |hero, b, c| HeroListEntry {
            hero,
            a: 1,
            b,
            c,
            flag: 0,
        };
        assert!(host.on_list(&[entry(4, 0x3f4b, 0x3_bd21), entry(5, 0, 0)]));
        assert!(host.dolls().is_empty(), "no selection");
        host.select_for_shot(4);
        assert_eq!(host.dolls(), [(CARD_DOLL, 0)]);
        assert_eq!(
            host.doll_kind(CARD_DOLL),
            Some(AgentKind::CompositeNpc {
                skeleton_file_id: 0x3f4b,
                parts: vec![0x3_bd21],
            })
        );
        assert_eq!(
            host.doll_kind(eden_ui::game::ViewportId(1)),
            None,
            "another scene"
        );
        host.select_for_shot(5);
        assert!(
            host.dolls().is_empty() && host.doll_kind(CARD_DOLL).is_none(),
            "no model"
        );
    }

    /// `120 HeroList` after `195 {14}` makes the hero page; the Unlock Hero tab
    /// shows it with one row per hero, a flagged hero "(Unlocked)" (`0x434`)
    /// grey, a locked one its cost; Unlock off for an unlocked selection and
    /// over the balance, on for a locked affordable one; it sends
    /// `InteractResponse 0x0e000001`, and `204 {14}` marks the hero unlocked.
    /// Fails when `120` is not routed as a service message (no rows).
    #[test]
    fn the_hero_tab_lists_heroes_and_unlocks_one() {
        let mut t = tree();
        let mut inv = InventoryHost::default();
        inv.pump(&mut t, None, priest_item_details());
        let mut host = VendorHost::default();
        let mut messages = priest_service_messages();
        messages.insert(2, shot_hero_list());
        for m in messages {
            assert!(
                !matches!(&m, ItemMessage::Service(c) if !c.is_service()),
                "{m:?} reaches the item feed"
            );
            host.pump(&m);
        }
        let mut service = StringService::unavailable();
        let mut frame = |t: &mut Tree, host: &mut VendorHost| {
            host.frame(t, None, &mut service, &inv, |_| None, &NoTables);
        };
        frame(&mut t, &mut host);
        let tabs = host.unlock.window().expect("window").tab_frames().to_vec();
        assert!(host.on_notify(&mut t, Notify::CheckedOn(tabs[0])));
        frame(&mut t, &mut host);
        let w = host.unlock.window().expect("window");
        let page = w.hero_page();
        assert!(page.shown(&t), "the Hero tab shows the hero page");
        assert!(!w.item_page().shown(&t));
        let rows = page.row_frames();
        assert_eq!(rows.len(), 10);
        let key_of = |t: &mut Tree, id| t.control_mut::<Label>(id).and_then(|l| l.text_key());
        let tahlkora = page.row_status(2).expect("row 3");
        assert_eq!(
            key_of(&mut t, tahlkora),
            Some(StringKey::Id(rules::text::UNLOCKED))
        );
        let norgu = page.row_status(0).expect("row 1");
        assert_eq!(
            key_of(&mut t, norgu),
            StringKey::numbered(rules::text::NUMBER, &[3000])
        );
        let (unlock, first, third) = (page.unlock_button(), rows[0], rows[2]);
        assert!(host.on_notify(&mut t, Notify::Activated(third)));
        frame(&mut t, &mut host);
        assert!(!t.is_enabled(unlock), "Tahlkora is unlocked");
        assert!(
            host.unlock
                .window()
                .expect("window")
                .hero_page()
                .card_shown(&t)
        );
        assert!(host.on_notify(&mut t, Notify::Activated(first)));
        frame(&mut t, &mut host);
        assert!(!t.is_enabled(unlock), "3000 over a balance of 0");
        host.unlock.set_inputs(None, 5_000, None);
        frame(&mut t, &mut host);
        assert!(t.is_enabled(unlock));
        assert!(host.on_notify(&mut t, Notify::Activated(unlock)));
        let orders = host.take_orders();
        assert!(
            orders.iter().any(|o| matches!(
                o,
                eden_client::inventory::ItemOrder::Game(
                    eden_client::game_order::GameOrder::InteractResponse {
                        option: 0x0e00_0001
                    }
                )
            )),
            "{orders:?}"
        );
        host.pump(&ItemMessage::Service(CharacterMisc::Transaction {
            event: TransactionEvent::ServiceSuccess,
            transaction: rules::SERVICE,
        }));
        frame(&mut t, &mut host);
        let w = host.unlock.window().expect("window");
        let norgu = w.hero_page().row_status(0).expect("row 1");
        assert_eq!(
            key_of(&mut t, norgu),
            Some(StringKey::Id(rules::text::UNLOCKED))
        );
        assert!(!t.is_enabled(unlock));
    }
}

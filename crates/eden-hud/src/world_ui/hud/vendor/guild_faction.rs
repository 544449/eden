//! The faction donation page
//! (`eden_client::vendor::guild_faction`, `eden_ui::game::vendor::guild_faction`):
//! `201 ServiceGuildAdjustFaction {6, faction}` opens it; Sign **sends**
//! `CtoS 53 {0, faction, 5000}` (the player's click or Enter only, one
//! tracing line); `204 {6}` / `198 {6, e}` answer it (the error box);
//! Goodbye and the close box close it, sending nothing. GWToolbox's
//! `skip_entering_name_for_faction_donate` (`EdenPref::SkipFactionDonateName`,
//! off) signs the letter with the player's name and hides the edit.
//!
//! Inputs: the player's stats 1 / 3 (`StatusBar` values) and plain name (the
//! session's coded name), the guild table's own guild, alliance and leader
//! (`WorldUi::pump_guild`).
//!
//! Eden-original glue; the rules are `eden_client::vendor::guild_faction`'s.

use eden_client::game_order::GameOrder;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_client::vendor::guild_faction::{self as gf, GuildSide, Letter, Standing};
use eden_ui::game::vendor::guild_faction::{
    GuildFactionNotify, GuildFactionView, GuildFactionWindow, LetterView,
};
use eden_ui::game::{Notify, Resources, Tree};

/// The page's per-frame inputs besides the guild's. `Debug` redacts the
/// name.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PlayerSide {
    /// Stat 1 (Kurzick).
    pub kurzick: u32,
    /// Stat 3 (Luxon).
    pub luxon: u32,
    /// The plain name.
    pub name: Vec<u16>,
    /// GWToolbox's switch.
    pub skip_name: bool,
}

impl std::fmt::Debug for PlayerSide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerSide")
            .field("kurzick", &self.kurzick)
            .field("luxon", &self.luxon)
            .field("skip_name", &self.skip_name)
            .finish_non_exhaustive()
    }
}

/// The page and its window. `Debug` leaves the texts' names out.
#[derive(Default)]
pub(super) struct GuildFactionHost {
    letter: Option<Letter>,
    window: Option<GuildFactionWindow>,
    pending_error: Option<u32>,
    orders: Vec<GameOrder>,
    guild: GuildSide,
    player: PlayerSide,
    /// The greeting's and the letter body's handles, and what they encode.
    texts: Option<(WireHandle, Option<WireHandle>, TextKey)>,
}

/// What the composed texts were made from.
type TextKey = (u8, Standing, Vec<u16>, Vec<u16>);

impl std::fmt::Debug for GuildFactionHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GuildFactionHost")
            .field("letter", &self.letter)
            .field("open", &self.window.is_some())
            .field("player", &self.player)
            .finish_non_exhaustive()
    }
}

impl GuildFactionHost {
    /// `201 {6, faction}`: the page (a new session's replaces the old).
    pub(super) fn open(&mut self, faction: u8) {
        if gf::texts(faction).is_none() {
            tracing::warn!(faction, "faction donation: no such faction");
            return;
        }
        tracing::info!(faction, "faction donation page (StoC 201 {{6}})");
        self.letter = Some(Letter::new(faction));
        self.pending_error = None;
    }

    /// Whether the page is up (tests).
    #[cfg(test)]
    pub(super) const fn is_open(&self) -> bool {
        self.letter.is_some()
    }

    /// The page goes; the window with the next frame.
    pub(super) fn drop_page(&mut self) {
        self.letter = None;
    }

    /// A shot page's end: the page dropped and its window closed.
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        self.letter = None;
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// The guild table's half.
    pub(super) fn set_guild(&mut self, guild: GuildSide) {
        self.guild = guild;
    }

    /// The player's half.
    pub(super) fn set_player(&mut self, player: PlayerSide) {
        self.player = player;
    }

    fn standing(&self, faction: u8) -> Standing {
        self.guild
            .standing(faction, self.player.kurzick, self.player.luxon)
    }

    /// `204 {6}` / `198 {6, error}`: the pledge answered.
    pub(super) fn on_answer(&mut self, error: Option<u32>) {
        let Some(l) = self.letter.as_mut() else {
            return;
        };
        if l.on_answer(gf::SERVICE) {
            if let Some(e) = error {
                tracing::warn!(e, "faction donation: StoC 198 ServiceError");
                self.pending_error = Some(eden_client::vendor::error_text(gf::SERVICE, e));
            } else {
                tracing::info!("faction donation: StoC 204 ServiceSuccess");
            }
        }
    }

    /// The window follows the page; `title` is the NPC's name.
    pub(super) fn frame(&mut self, tree: &mut Tree, service: &mut StringService, title: StringKey) {
        let Some(mut letter) = self.letter else {
            if let Some(w) = self.window.take() {
                w.close(tree);
            }
            if let Some((g, b, _)) = self.texts.take() {
                service.release(g);
                if let Some(h) = b {
                    service.release(h);
                }
            }
            return;
        };
        let faction = letter.faction;
        let st = self.standing(faction);
        if let Some(w) = self.window.as_ref() {
            let typed = w.typed(tree);
            if !letter.skipped {
                letter.typed(&typed, &self.player.name);
            }
        }
        if self.player.skip_name && letter.skip_name(&st) {
            tracing::info!("faction donation: the name filled (GWToolbox's switch)");
            if let Some(w) = self.window.as_ref() {
                w.fill_name(tree, &self.player.name);
            }
        }
        self.letter = Some(letter);
        let key: TextKey = (
            faction,
            st,
            self.player.name.clone(),
            self.guild.leader_name.clone(),
        );
        if self.texts.as_ref().is_none_or(|(_, _, k)| *k != key) {
            if let Some((g, b, _)) = self.texts.take() {
                service.release(g);
                if let Some(h) = b {
                    service.release(h);
                }
            }
            if let Some(g) = st.greeting_text(faction, &key.2, &key.3) {
                let body = gf::letter_body(faction, &key.2, &key.3).map(|b| service.submit_wire(b));
                self.texts = Some((service.submit_wire(g), body, key));
            }
        }
        let Some((greeting, body, _)) = self.texts.as_ref() else {
            return;
        };
        let t = gf::texts(faction);
        let view = GuildFactionView {
            title,
            greeting: StringKey::Wire(*greeting),
            cost: st
                .can_transfer(faction, true)
                .then(|| gf::cost(faction))
                .flatten(),
            letter: letter.shown(&st).then(|| LetterView {
                title: StringKey::Id(t.map_or(0, |t| t.letter_title)),
                body: body.map_or(StringKey::Id(0), StringKey::Wire),
                enabled: letter.enabled(&st),
                edit_hidden: letter.skipped,
            }),
            sign_enabled: letter.pledge_enabled(&st),
        };
        match self.window.as_mut() {
            Some(w) => w.update(tree, &view),
            None => self.window = Some(GuildFactionWindow::open(tree, &view)),
        }
        if let (Some(w), Some(text)) = (self.window.as_mut(), self.pending_error.take()) {
            w.show_error(tree, text);
        }
    }

    /// The texts' wrapped heights (each frame, after [`Self::frame`]).
    pub(super) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// A notify for the window; `true` when taken.
    pub(super) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            GuildFactionNotify::Pass(_) => return false,
            GuildFactionNotify::Consumed | GuildFactionNotify::Typed => {}
            GuildFactionNotify::Sign => {
                let typed = w.typed(tree);
                let name = self.player.name.clone();
                if let Some(l) = self.letter.as_mut() {
                    if !l.skipped {
                        l.typed(&typed, &name);
                    }
                    let st = self
                        .guild
                        .standing(l.faction, self.player.kurzick, self.player.luxon);
                    if let Some(o) = l.pledge(&st) {
                        tracing::info!(
                            faction = o.faction,
                            amount = o.amount,
                            "faction donation: CtoS 53 OrderGuildAdjustFaction sent"
                        );
                        self.orders.push(GameOrder::GuildAdjustFaction {
                            value: o.value,
                            faction: o.faction,
                            amount: o.amount,
                        });
                    }
                }
            }
            // Goodbye closes the page; nothing is sent.
            GuildFactionNotify::Close => {
                self.letter = None;
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
            }
        }
        true
    }

    /// The orders since the last call.
    pub(super) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }

    /// The shot page (**invented** inputs): a Kurzick page for a player of
    /// 6000 points in an alliance of the faction, the letter up.
    pub(super) fn shot(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        if self.letter.is_none() {
            let units = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
            self.set_guild(GuildSide {
                in_guild: true,
                alliance: Some((0, 123_456)),
                leader_name: units("Eden Guild"),
            });
            self.set_player(PlayerSide {
                kurzick: 6000,
                luxon: 10,
                name: units("Eden Example"),
                skip_name: false,
            });
            self.open(0);
        }
        self.frame(
            tree,
            service,
            StringKey::Id(eden_client::vendor::unlock_skill::text::BLANK),
        );
        self.measure(tree, res);
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::world_ui::test_support::on_1280x800 as tree;
    use eden_ui::game::test_support::stepped_resources as res;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn ready(host: &mut GuildFactionHost, skip_name: bool) {
        host.set_guild(GuildSide {
            in_guild: true,
            alliance: Some((0, 100)),
            leader_name: units("Eden Guild"),
        });
        host.set_player(PlayerSide {
            kurzick: 6000,
            luxon: 10,
            name: units("Eden Example"),
            skip_name,
        });
    }

    /// `201 {6, 0}` opens the page; Sign is off until the name is typed,
    /// then sends `53 {0, 0, 5000}` once and stays off until `204 {6}`;
    /// Goodbye closes, sending nothing. Fails when the order is not pushed.
    #[test]
    fn sign_sends_53_once_the_name_is_typed() {
        let res = res();
        let mut tree = tree(&res);
        let mut strings = StringService::unavailable();
        let mut host = GuildFactionHost::default();
        ready(&mut host, false);
        host.open(0);
        host.frame(&mut tree, &mut strings, StringKey::Id(3));
        let (sign, edit) = {
            let w = host.window.as_ref().expect("the window");
            (w.sign_button(), w.name_edit())
        };
        assert!(!tree.is_enabled(sign));
        assert!(host.on_notify(&mut tree, Notify::Activated(sign)));
        assert!(host.take_orders().is_empty(), "off: nothing sent");
        tree.set_key_focus(Some(edit));
        for c in "Eden Example".chars() {
            let _ = tree.text(c);
        }
        host.frame(&mut tree, &mut strings, StringKey::Id(3));
        assert!(tree.is_enabled(sign));
        assert!(host.on_notify(&mut tree, Notify::Activated(sign)));
        assert_eq!(
            host.take_orders(),
            [GameOrder::GuildAdjustFaction {
                value: 0,
                faction: 0,
                amount: 5000
            }]
        );
        host.frame(&mut tree, &mut strings, StringKey::Id(3));
        assert!(!tree.is_enabled(sign), "pending");
        host.on_answer(None);
        host.frame(&mut tree, &mut strings, StringKey::Id(3));
        assert!(tree.is_enabled(sign), "answered");
        let window = host.window.as_ref().map(|w| w.window).expect("open");
        assert!(host.on_notify(&mut tree, Notify::CloseClicked(window)));
        assert!(!host.is_open() && host.take_orders().is_empty());
    }

    /// GWToolbox's switch: off, the edit stays empty and Sign off; on, the
    /// name is filled, the edit hidden and Sign on — and nothing is sent
    /// until the player clicks it. Fails when the switch is not read.
    #[test]
    fn the_switch_signs_the_letter_but_sends_nothing() {
        for skip in [false, true] {
            let res = res();
            let mut tree = tree(&res);
            let mut strings = StringService::unavailable();
            let mut host = GuildFactionHost::default();
            ready(&mut host, skip);
            host.open(0);
            host.frame(&mut tree, &mut strings, StringKey::Id(3));
            host.frame(&mut tree, &mut strings, StringKey::Id(3));
            let w = host.window.as_ref().expect("the window");
            let (sign, edit) = (w.sign_button(), w.name_edit());
            assert_eq!(tree.is_enabled(sign), skip);
            assert_eq!(tree.visible(edit), !skip);
            assert!(host.take_orders().is_empty(), "nothing sent by itself");
        }
    }

    /// The vendor dispatch: `201 {6, 1}` opens the page (not the "service
    /// with no page" arm); another service's page drops it.
    #[test]
    fn service_six_reaches_the_page() {
        use eden_link::game::{CharacterMisc, ItemMessage};
        let mut host = super::super::VendorHost::default();
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceGuildFaction {
            transaction: 6,
            faction: 1,
        }));
        assert!(host.faction.is_open());
        host.pump(&ItemMessage::Service(CharacterMisc::ServiceBasic {
            transaction: 8,
            value: 100,
        }));
        assert!(!host.faction.is_open(), "the registrar's page replaces it");
    }
}

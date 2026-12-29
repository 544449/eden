//! GWToolbox's Trade window in the world. It is shown by `EdenTradeWindow`
//! (off). While it is shown the trade feed stays connected (GWToolbox's
//! `maintain_socket`: `visible && !collapsed`, wired in `trade_feed`). The rows
//! are the feed's messages, newest first. Its search box asks the feed
//! (`search(query, false)`: the answer fills the rows, nothing prints). A click
//! on a sender opens the chat's whisper to them (GWToolbox's `kOpenWhisper`,
//! nothing sent); with Ctrl (the alert key) it searches `user:<sender>` (the
//! feed's site); each post's age under its sender is refreshed every frame. A
//! post that stays shown keeps its texts, so new posts do not lay out the old
//! ones again.
//!
//! Seek Party (`TradeWindow.cpp` 494–528): in Kamadan (any of its four
//! maps) or pre-Searing Ascalon, any district, the row shows. The player's
//! own advert in the outpost's search table (`FindPlayerPartySearch`: the
//! listing whose leader is the player) checks the box, sets the type and,
//! when its text changed, the box's text. Enter in the box, a type picked or
//! the box clicked sends `170 SearchBeginRequest` with the type and the
//! box's text (`SearchParty`), or, when that leaves it unchecked and an
//! advert is up, `171 SearchEndRequest` (`SearchPartyCancel`).
//!
//! Its strip (the favor, the prices) is `super::material_prices`'s: one set
//! of quotes for both windows.
//!
//! The senders and messages are personal data: never logged.

use eden_client::eden_text::{EdenText, template};
use eden_client::game_order::GameOrder;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::material_prices::Tab;
use eden_client::qol::party_search::literal_text;
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_client::web_feeds::FeedMessage;
use eden_client::web_feeds::trade::{
    ASCALON_PRE_MAP, KAMADAN_MAPS, KAMADAN_SITE, USER_PREFIX, age,
};
use eden_feeds::wire_release::release_all;
use eden_ui::game::trade_window::{
    SeekTexts, TRADE_TYPE, TradeRowView, TradeWindow, TradeWindowAction,
};
use eden_ui::game::{Notify, Tree};

use super::super::WorldUi;

/// The shot pages: the window, as narrow as it goes, the pointer on a
/// row, the pointer on a sender, the strip's price list open,
/// and open on the runes.
pub const SHOT_PAGES: [&str; 6] = [
    "hud_trade_window",
    "hud_trade_window_narrow",
    "hud_trade_window_row",
    "hud_trade_window_name",
    "hud_trade_window_prices",
    "hud_trade_window_prices_runes",
];
/// The row under the pointer on two of them.
const SHOT_ROW: usize = 2;

/// The window, its texts and the searches typed since the last frame.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "what was clicked, the key held and the shot switch"
)]
pub struct TradeWindowHost {
    /// The window and the language it was built in.
    window: Option<(TradeWindow, Language)>,
    /// The website its footer names (the feed's).
    site: &'static str,
    /// The footer was clicked since the last frame.
    open_site: bool,
    /// Each shown message's texts (sender, message), released when it goes.
    handles: Vec<Texts>,
    /// The messages the rows show.
    shown: Vec<FeedMessage>,
    /// Searches asked since the last frame.
    searches: Vec<Vec<u16>>,
    /// Senders clicked since the last frame (shown row, Ctrl).
    authors: Vec<(usize, bool)>,
    /// Ctrl (the alert key) held, as of the notifies now being
    /// dispatched (`HudHost::set_alert`).
    pub ctrl: bool,
    /// The shot page shows the window, with invented rows, its switch off.
    pub shot: bool,
    /// Which of [`SHOT_PAGES`].
    shot_page: &'static str,
    /// The map the player is on (`trade_feed_frame`'s).
    pub mission: Option<u32>,
    /// Seek Party's type (`search_type`, first Trade).
    seek_kind: Option<usize>,
    /// The player's own advert as last seen: its type and text.
    own: Option<(u8, Vec<u16>)>,
    /// Seek Party's clicks since the last frame.
    seek_actions: Vec<TradeWindowAction>,
    /// The strip's prices were pressed since the last frame.
    prices_pressed: bool,
}

/// A shown message's sender and message in the string service (`None`: a
/// text it does not take).
type Texts = [Option<WireHandle>; 2];

/// Seek Party's row shows (`GetInKamadanAE1(false) || GetInAscalonAE1(false)`):
/// a Kamadan map or pre-Searing Ascalon, any district.
fn seek_shown(mission: Option<u32>) -> bool {
    mission.is_some_and(|m| KAMADAN_MAPS.contains(&m) || m == ASCALON_PRE_MAP)
}

/// The Seek Party clicks against the player's own advert (`own`: its
/// type and text) and the box's `text`: the type to show, the box checked
/// or not, and the order to send (`SearchParty` / `SearchPartyCancel`).
fn seek_step(
    own: Option<&(u8, Vec<u16>)>,
    kind: usize,
    actions: &[TradeWindowAction],
    text: &[u16],
) -> (usize, bool, Option<GameOrder>) {
    let advertising = own.is_some_and(|(_, m)| !m.is_empty());
    let mut seeking = advertising;
    let mut kind = match own {
        Some(&(t, _)) if advertising => usize::from(t),
        _ => kind,
    };
    let mut dirty = false;
    for action in actions {
        match action {
            TradeWindowAction::SeekText(t) => seeking = !t.is_empty(),
            &TradeWindowAction::SeekType(i) => kind = i,
            &TradeWindowAction::Seek(on) => seeking = on,
            _ => continue,
        }
        dirty = true;
    }
    let order = if !dirty {
        None
    } else if seeking {
        let mode = u8::try_from(kind).unwrap_or(u8::MAX);
        Some(eden_client::game_order::search_begin(mode, text))
    } else {
        advertising.then_some(GameOrder::SearchEnd)
    };
    (kind, seeking, order)
}

impl TradeWindowHost {
    /// A shot page asks for the window.
    pub fn open_shot(&mut self, page: &'static str) {
        self.shot = true;
        self.shot_page = page;
        // Kamadan: the Seek Party row shows.
        self.mission = KAMADAN_MAPS.first().copied();
        self.prices_pressed = page == SHOT_PAGES[4] || page == SHOT_PAGES[5];
    }

    /// Whether the window is open (a shot page's end still runs the frame
    /// that closes it).
    pub const fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// The open window for its strip (`super::material_prices`, after this
    /// window's frame) and its language.
    pub(super) fn strip_window(&mut self) -> Option<(&mut TradeWindow, Language)> {
        self.window.as_mut().map(|(w, l)| (w, *l))
    }

    /// The strip's prices were pressed since the last call.
    pub(super) fn take_prices_pressed(&mut self) -> bool {
        std::mem::take(&mut self.prices_pressed)
    }

    /// The tab the strip's prices open on: the materials.
    pub(super) fn prices_tab(&self) -> Tab {
        if self.shot && self.shot_page == SHOT_PAGES[5] {
            Tab::Runes
        } else {
            Tab::Common
        }
    }

    /// A notify on the window: the search button; `true` when taken.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let Some((window, _)) = self.window.as_ref() else {
            return false;
        };
        match window.on_notify(tree, notify) {
            Some(TradeWindowAction::Search(query)) => {
                self.searches.push(query);
                true
            }
            Some(TradeWindowAction::Author(row)) => {
                self.authors.push((row, self.ctrl));
                true
            }
            Some(TradeWindowAction::Site) => {
                self.open_site = true;
                true
            }
            Some(TradeWindowAction::Prices) => {
                self.prices_pressed = true;
                true
            }
            Some(a) => {
                self.seek_actions.push(a);
                true
            }
            None => false,
        }
    }

    fn close(&mut self, tree: &mut Tree, service: &mut StringService) {
        if let Some((w, _)) = self.window.take() {
            w.close(tree);
        }
        release_all(service, self.handles.drain(..).flatten().flatten());
        self.shown.clear();
        self.searches.clear();
        self.authors.clear();
        self.seek_actions.clear();
        self.prices_pressed = false;
        self.own = None;
    }

    /// The senders clicked: a whisper to open, or (Ctrl) a
    /// `user:` search put in the box and asked. Returns the whispers' names.
    fn take_authors(&mut self, tree: &mut Tree) -> Vec<Vec<u16>> {
        let mut whispers = Vec::new();
        for (row, ctrl) in std::mem::take(&mut self.authors) {
            let Some(sender) = self.shown.get(row).map(|m| m.sender.clone()) else {
                continue;
            };
            if ctrl {
                let query: Vec<u16> = format!("{USER_PREFIX}{sender}").encode_utf16().collect();
                if let Some((w, _)) = self.window.as_ref() {
                    w.set_query(tree, &query);
                }
                self.searches.push(query);
            } else {
                whispers.push(sender.encode_utf16().collect());
            }
        }
        whispers
    }

    /// Each shown post's age at `now` (Unix seconds).
    fn refresh_ages(&mut self, tree: &mut Tree, now: u64) {
        let Some((window, _)) = self.window.as_mut() else {
            return;
        };
        let ages: Vec<StringKey> = self
            .shown
            .iter()
            .map(|m| {
                let (text, num) = age(now, m.timestamp);
                StringKey::Eden { text, num }
            })
            .collect();
        window.set_ages(tree, &ages);
    }

    /// The rows again from `messages`.
    fn project(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        messages: Vec<FeedMessage>,
    ) {
        let Some((window, _)) = self.window.as_mut() else {
            return;
        };
        let mut old: Vec<Option<(FeedMessage, Texts)>> = std::mem::take(&mut self.shown)
            .into_iter()
            .zip(std::mem::take(&mut self.handles))
            .map(Some)
            .collect();
        for m in &messages {
            // The texts of the same post shown before, else new ones.
            let texts = old
                .iter_mut()
                .find(|o| o.as_ref().is_some_and(|(shown, _)| shown == m))
                .and_then(Option::take)
                .map(|(_, texts)| texts);
            self.handles.push(texts.unwrap_or_else(|| {
                [&m.sender, &m.message].map(|t| literal_text(t).map(|w| service.submit_wire(w)))
            }));
        }
        let gone = old.into_iter().flatten().flat_map(|(_, texts)| texts);
        release_all(service, gone.flatten());
        let key = |h: Option<WireHandle>| h.map_or(StringKey::Id(0), StringKey::Wire);
        let rows: Vec<TradeRowView> = self
            .handles
            .iter()
            .map(|&[sender, message]| TradeRowView {
                sender: key(sender),
                message: key(message),
            })
            .collect();
        window.set_rows(tree, &rows);
        self.shown = messages;
    }
}

/// The shot page's rows: invented senders and offers, no player's; more
/// than the view shows, so it scrolls.
fn shot_messages() -> Vec<FeedMessage> {
    let offers = [
        ("Seller One", "WTS Glob of Ectoplasm 8e each, bulk 250"),
        ("Buyer Two", "WTB Superior Vigor rune, paying 1.5k"),
        (
            "Händler Drei",
            "Verkaufe 250 Kugeln aus Ektoplasma zu je 8 Platin, Armreifen der Wahrheit \
             nach Angebot und Zaishen-Schlüssel im Zehnerpack, Lieferung nach Kamadan oder \
             in die Gildenhalle, bitte nur ernsthafte Angebote flüstern",
        ),
        ("Buyer Four", "WTB Armbrace of Truth"),
        (
            "Seller Five",
            "エクトプラズムの玉を250個売ります。1個8プラチナ、まとめて買う方には値引きします。\
             ご希望の方はささやいてください。",
        ),
    ];
    offers
        .iter()
        .cycle()
        .zip(0..14u32)
        .map(|(&(sender, message), i)| FeedMessage {
            sender: sender.to_owned(),
            message: message.to_owned(),
            timestamp: SHOT_NEWEST.saturating_sub(47_u32.saturating_mul(i)),
            stamp_ms: u64::from(SHOT_NEWEST.saturating_sub(47_u32.saturating_mul(i)))
                .saturating_mul(1000),
        })
        .collect()
}

/// The shot page's newest post, Unix seconds; each next one 47 s older.
const SHOT_NEWEST: u32 = 1_700_000_000;

/// The shot page's clock: its newest post 30 s old.
fn shot_now() -> u64 {
    u64::from(SHOT_NEWEST) + 30
}

/// The window in `language`, its footer naming `site`, with its Seek Party
/// row and strip.
fn build(tree: &mut Tree, language: Language, site: &str) -> TradeWindow {
    let mut window = TradeWindow::open(
        tree,
        template(EdenText::TradeWindowTitle, language),
        template(EdenText::TradeWindowSearch, language),
        &template(EdenText::WebsiteFooter, language).replace("%str1%", site),
    );
    let word = |t: EdenText| template(t, language);
    window.add_seek_row(
        tree,
        &SeekTexts {
            prompt: StringKey::Eden {
                text: EdenText::TradeSeekParty,
                num: None,
            },
            types: [
                word(EdenText::PartySearchHunting),
                word(EdenText::PartySearchMission),
                word(EdenText::PartySearchQuest),
                word(EdenText::PartySearchTrade),
                word(EdenText::PartySearchGuild),
            ],
            seek: word(EdenText::TradeSeekParty),
        },
    );
    let host_name = KAMADAN_SITE.trim_start_matches("https://");
    window.add_strip(
        tree,
        &word(EdenText::TradeFavorTip).replace("%str1%", host_name),
        StringKey::Eden {
            text: EdenText::MatPricesTitle,
            num: None,
        },
    );
    window
}

impl WorldUi {
    /// The open window's messages wrapped in their column (each frame with
    /// the resources, after [`Self::trade_window_frame`]).
    pub fn trade_window_measure(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        let host = &mut self.hud.trade_window;
        let Some((window, _)) = host.window.as_mut() else {
            return;
        };
        if host.shot && host.shot_page == SHOT_PAGES[1] {
            window.narrow(tree);
        }
        window.measure(tree, res);
        if host.shot && (host.shot_page == SHOT_PAGES[2] || host.shot_page == SHOT_PAGES[3]) {
            window.hover_row(tree, SHOT_ROW, host.shot_page == SHOT_PAGES[3]);
        }
    }

    /// One frame of the Trade window: opened or closed by its switch, the
    /// close box clearing it, searches handed to the feed, the rows kept in
    /// step with the feed's messages.
    pub fn trade_window_frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::TradeWindow))
            != 0
            || self.hud.trade_window.shot;
        let prefs = self.options.prefs();
        let site = super::trade_feed::trade_prefs(|p| prefs.get(PrefId::Eden(p)) != 0).site();
        let host_state = &mut self.hud.trade_window;
        if !shown {
            if host_state.window.is_some() {
                host_state.close(tree, service);
            }
            return;
        }
        if std::mem::take(&mut host_state.open_site) {
            self.web.open_link(host_state.site.to_owned());
        }
        let language = service.language();
        // The other feed's website is another footer.
        if host_state
            .window
            .as_ref()
            .is_some_and(|&(_, l)| l != language || host_state.site != site)
        {
            host_state.close(tree, service);
        }
        if host_state.window.is_none() {
            host_state.window = Some((build(tree, language, site), language));
            host_state.site = site;
        }
        if host_state
            .window
            .as_ref()
            .is_some_and(|(w, _)| w.take_closed(tree))
        {
            host_state.close(tree, service);
            self.options
                .set_pref(PrefId::Eden(EdenPref::TradeWindow), 0);
            return;
        }
        for name in host_state.take_authors(tree) {
            tracing::info!("trade window: whisper opened (nothing sent)");
            self.chat.start_whisper(tree, &name);
        }
        if let Some(order) = self.seek_party_frame(tree) {
            tracing::info!("trade window: seek party order sent");
            self.requests.push(super::super::WorldRequest::game(order));
        }
        let host_state = &mut self.hud.trade_window;
        for query in std::mem::take(&mut host_state.searches) {
            let started = self
                .web_feeds
                .window_search(&String::from_utf16_lossy(&query));
            tracing::info!(started, "trade window: search queued");
        }
        let changed = if host_state.shot {
            Some(shot_messages()).filter(|m| *m != host_state.shown)
        } else {
            self.web_feeds.trade_messages_changed(&host_state.shown)
        };
        if let Some(messages) = changed {
            host_state.project(tree, service, messages);
        }
        let now = if host_state.shot {
            shot_now()
        } else {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
        };
        host_state.refresh_ages(tree, now);
    }

    /// Seek Party's frame (`FindPlayerPartySearch` and `Draw` 494–528): the
    /// player's own advert read, the clicks applied, the row kept in step.
    /// Returns the order to send.
    fn seek_party_frame(&mut self, tree: &mut Tree) -> Option<GameOrder> {
        let me: Option<Vec<u16>> = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.player_of(a))
            .and_then(|n| u16::try_from(n).ok())
            .and_then(|n| self.hud.obfuscator.player_name(n))
            .map(<[u16]>::to_vec);
        let own = me
            .filter(|_| self.qol_outpost() == Some(true))
            .and_then(|me| {
                let (mut listings, _) = self.hud.party_search.broadcast_parts();
                listings
                    .find(|l| l.leader == me)
                    .map(|l| (l.search_type, l.message.clone()))
            });
        let host = &mut self.hud.trade_window;
        let (window, _) = host.window.as_mut()?;
        if own
            .as_ref()
            .is_some_and(|o| host.own.as_ref().map(|h| &h.1) != Some(&o.1))
        {
            window.set_seek_text(tree, own.as_ref().map_or(&[][..], |o| &o.1));
        }
        host.own = own;
        let shown = seek_shown(host.mission);
        let actions = std::mem::take(&mut host.seek_actions);
        let text = window.seek_query(tree);
        let kind = host.seek_kind.unwrap_or(TRADE_TYPE);
        let (kind, seeking, order) = seek_step(host.own.as_ref(), kind, &actions, &text);
        host.seek_kind = Some(kind);
        window.set_seek(tree, shown, kind, seeking);
        order.filter(|_| shown)
    }
}

#[cfg(test)]
mod tests {

    use eden_client::inventory::ItemOrder;

    use super::*;
    use crate::world_ui::test_support::plain_1280x800 as tree;

    /// The window follows its switch: off (the default) nothing opens; on it
    /// opens; its close box clears the switch.
    ///
    /// Fails when it opens whatever the switch says.
    #[test]
    fn the_trade_window_follows_its_switch() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.trade_window_frame(&mut tree, &mut service);
        assert!(ui.hud.trade_window.window.is_none(), "off by default");
        ui.options.set_pref(PrefId::Eden(EdenPref::TradeWindow), 1);
        ui.trade_window_frame(&mut tree, &mut service);
        assert!(ui.hud.trade_window.window.is_some());
        ui.options.set_pref(PrefId::Eden(EdenPref::TradeWindow), 0);
        ui.trade_window_frame(&mut tree, &mut service);
        assert!(
            ui.hud.trade_window.window.is_none(),
            "closed with its switch"
        );
    }

    /// The shot page's window with its rows, the host's clock its own.
    fn shot_window(tree: &mut Tree, service: &mut StringService) -> WorldUi {
        let mut ui = WorldUi::default();
        ui.hud.trade_window.open_shot(SHOT_PAGES[0]);
        ui.trade_window_frame(tree, service);
        ui
    }

    /// A sender clicked is a whisper to them (nothing
    /// typed in the box); with Ctrl it is `user:<sender>` in the box and a
    /// search. Fails when Ctrl is ignored (a whisper, the box empty).
    #[test]
    fn a_sender_click_whispers_and_ctrl_searches_by_user() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = shot_window(&mut tree, &mut service);
        let host = &mut ui.hud.trade_window;
        host.authors.push((1, false));
        let whispers = host.take_authors(&mut tree);
        assert_eq!(whispers, ["Buyer Two".encode_utf16().collect::<Vec<u16>>()]);
        assert_eq!(host.searches, Vec::<Vec<u16>>::new());
        host.authors.push((2, true));
        assert!(host.take_authors(&mut tree).is_empty(), "no whisper");
        let want: Vec<u16> = "user:Händler Drei".encode_utf16().collect();
        assert_eq!(host.searches, std::slice::from_ref(&want));
        let (window, _) = host.window.as_ref().expect("open");
        assert_eq!(window.query(&mut tree), want, "in the box");
        let sender = window.row(0).expect("row 0")[0];
        // A notify with Ctrl held reaches the same path.
        host.ctrl = true;
        assert!(host.on_notify(&mut tree, Notify::Activated(sender)));
        assert_eq!(host.authors, [(0, true)]);
    }

    /// A post that stays shown keeps its texts when another arrives (its
    /// layout is kept, too); one that goes gives them back.
    #[test]
    fn a_post_that_stays_keeps_its_texts() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = shot_window(&mut tree, &mut service);
        let host = &mut ui.hud.trade_window;
        let before = host.handles.clone();
        assert_eq!(service.wires(), 2 * before.len());
        let mut messages = host.shown.clone();
        messages.pop();
        messages.insert(
            0,
            FeedMessage {
                sender: "Seller Six".to_owned(),
                message: "WTS runes".to_owned(),
                timestamp: SHOT_NEWEST + 5,
                stamp_ms: u64::from(SHOT_NEWEST + 5) * 1000,
            },
        );
        host.project(&mut tree, &mut service, messages.clone());
        assert_eq!(host.shown, messages);
        assert_eq!(host.handles.get(1..), before.get(..before.len() - 1));
        assert!(!before.contains(&host.handles[0]), "a new post's own");
        assert_eq!(service.wires(), 2 * before.len(), "the one gone released");
        host.close(&mut tree, &mut service);
        assert_eq!(service.wires(), 0);
    }

    /// The shot pages with the pointer: on a row's message, on its sender.
    #[test]
    fn the_shot_pages_open_narrow_and_hovered() {
        let mut res = eden_ui::game::test_support::resources();
        for (page, hovered) in SHOT_PAGES
            .into_iter()
            .zip([None, None, Some(1), Some(0), None])
        {
            let mut tree = tree();
            let mut service = StringService::unavailable();
            let mut ui = WorldUi::default();
            ui.hud.trade_window.open_shot(page);
            ui.trade_window_frame(&mut tree, &mut service);
            let (w, _) = ui.hud.trade_window.window.as_ref().expect("open");
            let (id, row) = (w.window, w.row(SHOT_ROW).expect("a row"));
            let width = tree.rect(id).expect("placed").w;
            ui.trade_window_measure(&mut tree, &mut res);
            let after = tree.rect(id).expect("placed").w;
            assert_eq!(after < width, page == SHOT_PAGES[1], "{page}");
            match hovered {
                Some(0) => assert_eq!(tree.hovered(), Some(row[0]), "{page}"),
                Some(_) => {
                    let on = tree.hovered().expect("the row");
                    assert!(!row.contains(&on), "its ground, {page}");
                }
                None => assert_eq!(tree.hovered(), None, "{page}"),
            }
        }
    }

    /// Each shown post's age under its sender, refreshed
    /// every frame (the shot's clock: the newest 30 s old, the next 47 s
    /// older). Fails without the refresh (the labels keep their empty key).
    #[test]
    fn each_post_shows_its_age() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = shot_window(&mut tree, &mut service);
        let host = &ui.hud.trade_window;
        let (window, _) = host.window.as_ref().expect("open");
        let key = |tree: &mut Tree, i: usize| {
            tree.control_mut::<eden_ui::game::widgets::label::Label>(window.age(i).expect("an age"))
                .and_then(|l| l.text_key())
        };
        assert_eq!(
            key(&mut tree, 0),
            Some(StringKey::Eden {
                text: EdenText::TradeAgeSeconds,
                num: Some(30)
            })
        );
        assert_eq!(
            key(&mut tree, 1),
            Some(StringKey::Eden {
                text: EdenText::TradeAgeMinute,
                num: Some(1)
            })
        );
        ui.trade_window_frame(&mut tree, &mut service);
    }

    /// The footer opens the website of the feed the window shows: Kamadan's,
    /// or Ascalon's once that feed alone is picked. Catches the wrong site, and
    /// a footer kept from the other feed.
    #[test]
    fn the_footer_opens_the_feed_s_website() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = shot_window(&mut tree, &mut service);
        let mut click = |ui: &mut WorldUi| {
            let host = &mut ui.hud.trade_window;
            let footer = host.window.as_ref().expect("open").0.footer;
            assert!(host.on_notify(&mut tree, Notify::Activated(footer)));
            ui.trade_window_frame(&mut tree, &mut service);
            ui.web.take_link_urls()
        };
        assert_eq!(click(&mut ui), ["https://kamadan.gwtoolbox.com"]);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::TradeFeedAscalon), 1);
        // The frame of this click still opens the window's own site, then
        // builds the other one.
        assert_eq!(click(&mut ui), ["https://kamadan.gwtoolbox.com"]);
        assert_eq!(click(&mut ui), ["https://ascalon.gwtoolbox.com/"]);
    }

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// GWToolbox's `advertise_dirty` branch: Enter with text, a type picked
    /// or the box checked seeks with the type and the box's text; unchecked
    /// (or Enter on an empty box) cancels only an advert that is up; the
    /// player's own advert sets the type. Fails when it cancels whatever the
    /// advert, or ignores the advert's type.
    #[test]
    fn seek_party_seeks_and_cancels_as_gwtoolbox() {
        use TradeWindowAction::{Seek, SeekText, SeekType};
        let text = units("LF tank");
        let begin = |mode| Some(eden_client::game_order::search_begin(mode, &text));
        assert_eq!(seek_step(None, 3, &[], &text), (3, false, None), "no click");
        assert_eq!(
            seek_step(None, 3, &[SeekText(text.clone())], &text),
            (3, true, begin(3))
        );
        assert_eq!(seek_step(None, 3, &[SeekType(1)], &text), (1, false, None));
        assert_eq!(
            seek_step(None, 1, &[Seek(true)], &text),
            (1, true, begin(1))
        );
        assert_eq!(seek_step(None, 3, &[Seek(false)], &text), (3, false, None));
        assert_eq!(
            seek_step(None, 3, &[SeekText(Vec::new())], &[]),
            (3, false, None)
        );
        let own = (4, units("WTS runes"));
        assert_eq!(
            seek_step(Some(&own), 3, &[], &text),
            (4, true, None),
            "its type"
        );
        assert_eq!(
            seek_step(Some(&own), 3, &[Seek(false)], &text),
            (4, false, Some(GameOrder::SearchEnd))
        );
        assert_eq!(
            seek_step(Some(&own), 3, &[SeekType(0)], &text),
            (0, true, begin(0))
        );
        let silent = (2, Vec::new());
        assert_eq!(
            seek_step(Some(&silent), 3, &[Seek(false)], &text),
            (3, false, None),
            "an advert without text is not up"
        );
    }

    /// The seek order's bytes (`170`, the search-begin request: the
    /// mode byte, the text's units counted, the last argument 0 as a word);
    /// a text past 31 units is cut to 31.
    #[test]
    fn the_seek_order_is_the_clients_search_begin_bytes() {
        use eden_network::game::ctos::encode_game_order;
        let wire = encode_game_order(
            eden_client::game_order::search_begin(3, &units("LF")),
            false,
        )
        .expect("encodes");
        assert_eq!(
            wire,
            [0xAA, 0x00, 0x03, 0x02, 0x00, b'L', 0, b'F', 0, 0x00, 0x00]
        );
        let long = units(&"x".repeat(40));
        let GameOrder::SearchBegin { text, value, .. } =
            eden_client::game_order::search_begin(0, &long)
        else {
            panic!("a search begin");
        };
        assert_eq!((text.len, value), (31, 0));
    }

    /// In Kamadan the row shows, the type on Trade; checking the box sends
    /// the seek with the box's text; away from Kamadan the row hides and
    /// the box and rows move back. Fails without `set_seek` (the row hidden).
    #[test]
    fn the_seek_row_shows_in_kamadan_and_sends() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = shot_window(&mut tree, &mut service);
        let (window, _) = ui.hud.trade_window.window.as_ref().expect("open");
        let row = window.seek.expect("the seek row");
        let search_y = tree.rect(window.edit).expect("the box").y;
        assert!(tree.visible(row.check), "shown in Kamadan");
        window.set_seek_text(&mut tree, &units("LF tank"));
        assert!(
            ui.hud
                .trade_window
                .on_notify(&mut tree, Notify::CheckedOn(row.check))
        );
        ui.trade_window_frame(&mut tree, &mut service);
        let sent: Vec<&GameOrder> = ui
            .requests
            .iter()
            .filter_map(|r| match r {
                super::super::super::WorldRequest::Item(ItemOrder::Game(o)) => Some(o),
                _ => None,
            })
            .collect();
        assert_eq!(
            sent,
            [&eden_client::game_order::search_begin(3, &units("LF tank"))]
        );
        ui.hud.trade_window.mission = Some(1);
        ui.trade_window_frame(&mut tree, &mut service);
        let (window, _) = ui.hud.trade_window.window.as_ref().expect("open");
        assert!(!tree.visible(row.check), "hidden elsewhere");
        assert!(
            tree.rect(window.edit).expect("the box").y < search_y,
            "moved back up"
        );
    }
}

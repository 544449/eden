//! **OURS**: the material price viewer in the world
//! (`eden_ui::game::material_prices`), shown by `EdenMaterialPricesWindow` (off;
//! the Options box and `/show material prices`). While it is shown it asks for
//! the trader's quotes (again every [`REFRESH`]) and, for the item clicked, its
//! price history (`eden_session::material_prices`); its close box clears the
//! switch. Its icons come from the checked-in map
//! (`material_prices::known_icon`); with the dev switch (`LEARN_ENV`) it also
//! learns the icons of the items the client holds and writes them, as map rows
//! to paste, to the profile's [`ICONS_FILE`] (release runs never read or write
//! it).
//!
//! The Trade window's strip (`eden_ui::game::trade_window`), with either feed,
//! is fed from the same data ([`PriceData`]): the favor, asked every
//! [`FAVOR_REFRESH`], three prices, and the viewer's list dropped from them.
//! The items are named by the game (`game_name`), or as the website names them
//! until the game's item tables are there. With both windows closed (or the Trade window folded up) nothing is asked.

use eden_feeds::wire_release::release_all;
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eden_client::eden_text::EdenText;
use eden_client::favor::{FAVOR_SKILL, MAX_ACHIEVEMENTS};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::material_prices::{
    Entry, FavorNow, HistoryRange, IconBook, LEARN_ENV, Quotes, SUMMARY, SiteFavor, Tab,
    abbreviated, favor_time, game_name, known_icon, name_order, parse_favor, parse_history,
    parse_quotes, per_100k, rows,
};
use eden_client::skill::SkillId;
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_client::web_feeds::trade::age;
use eden_ui::game::material_prices::{
    MaterialPricesWindow, PriceName, PriceRowView, PricesAction, PricesPane,
};
use eden_ui::game::strings::{StringState, Strings, plain_text};
use eden_ui::game::trade_window::{PricesPopup, StripFavor, StripView, TradeWindow};
use eden_ui::game::{Notify, Tree};

use super::super::WorldUi;
use eden_session::material_prices::Request;

use eden_session::material_prices::fetcher;

/// The shot page.
pub const SHOT_PAGE: &str = "hud_material_prices";
/// The shot page on the dyes tab (the tinted vials).
pub const SHOT_DYES_PAGE: &str = "hud_material_prices_dyes";
/// The shot page on the runes tab (the longest names).
pub const SHOT_RUNES_PAGE: &str = "hud_material_prices_runes";
/// The shot page on an item's history.
pub const SHOT_HISTORY_PAGE: &str = "hud_material_prices_history";
/// The quotes asked again while shown (the price checker's
/// `request_interval`, 5 min).
const REFRESH: Duration = Duration::from_mins(5);
/// The favor asked again while the Trade window shows (the site's
/// `setInterval(fetchFavor, 60000)`).
const FAVOR_REFRESH: Duration = Duration::from_mins(1);
/// The dev switch's file in the profile: learned icons as map rows.
const ICONS_FILE: &str = "material_icons.txt";

/// The viewer and the Trade window's strip.
#[derive(Debug, Default)]
pub struct MaterialPricesHost {
    window: Option<MaterialPricesWindow>,
    view: ListView,
    /// The list dropped from the strip.
    dropped: Option<(PricesPopup, ListView)>,
    data: PriceData,
    /// The shot page: the window with recorded bodies, its switch off.
    pub shot: bool,
}

/// What the site answered, one set for both windows.
#[derive(Debug, Default)]
struct PriceData {
    quotes: Option<Quotes>,
    asked: Option<Instant>,
    favor: Option<SiteFavor>,
    favor_asked: Option<Instant>,
    /// Dev only ([`LEARN_ENV`]): the icons learned this run.
    icons: IconBook,
    /// The quotes' and icons' changes so far.
    revision: u64,
    /// The game's names asked for the open lists, by price id and count.
    names: BTreeMap<(&'static str, u32), WireHandle>,
}

/// One list's state: the viewer's or the dropped one's.
#[derive(Debug, Default)]
struct ListView {
    tab: Option<Tab>,
    /// The item whose history shows, and the range.
    history: Option<(Entry, HistoryRange)>,
    actions: Vec<PricesAction>,
    /// The rows last shown (rebuilt only on a change).
    shown: Vec<PriceRowView>,
    /// The shown rows' items (a press names a row by its place).
    order: Vec<Entry>,
    /// The tab, the data's revision and the strings' landings the shown rows
    /// were built from (no rebuild a frame).
    built: Option<(Tab, u64, u64)>,
}

/// A request is due: never made, or `every` ago.
fn due(asked: Option<Instant>, every: Duration) -> bool {
    asked.is_none_or(|t| t.elapsed() >= every)
}

impl PriceData {
    /// Asks what is due with `ask` (whether it went out): the quotes while
    /// the viewer or the Trade window's strip shows, the favor for the strip.
    fn ask_due(&mut self, viewer: bool, strip: bool, ask: impl Fn(Request) -> bool) {
        if (viewer || strip) && due(self.asked, REFRESH) && ask(Request::Quotes) {
            self.asked = Some(Instant::now());
        }
        if strip && due(self.favor_asked, FAVOR_REFRESH) && ask(Request::Favor) {
            self.favor_asked = Some(Instant::now());
        }
    }

    /// The quotes' or the favor's body.
    fn received(&mut self, request: &Request, body: &[u8]) {
        match request {
            Request::Quotes => match parse_quotes(body) {
                Ok(q) => {
                    self.quotes = Some(q);
                    self.revision = self.revision.wrapping_add(1);
                }
                Err(error) => tracing::debug!(%error, "material prices: quotes refused"),
            },
            Request::Favor => match parse_favor(body) {
                Ok(next) => self.favor = Some(self.favor.map_or(next, |f| f.newer(next))),
                Err(error) => tracing::debug!(%error, "material prices: favor refused"),
            },
            Request::History(..) => {}
        }
    }

    /// `count` of `entry` by name: the game's, kept until
    /// [`Self::release_names`], or the website's for an item without one.
    fn name(&mut self, service: &mut StringService, entry: Entry, count: u32) -> PriceName {
        let id = entry.info.id;
        if let Some(&handle) = self.names.get(&(id, count)) {
            return PriceName::Game(StringKey::Wire(handle));
        }
        let Some(text) = game_name(id, count) else {
            return PriceName::Site(entry.info.name.to_owned());
        };
        let handle = service.submit_wire(text);
        self.names.insert((id, count), handle);
        PriceName::Game(StringKey::Wire(handle))
    }

    /// Gives the names back once no list shows.
    fn release_names(&mut self, service: &mut StringService) {
        release_all(service, std::mem::take(&mut self.names).into_values());
    }

    /// The tab's rows as a list shows them, by the names shown once all of
    /// them are there; the runes stay in their own order.
    fn row_views(
        &mut self,
        service: &mut StringService,
        strings: &mut Strings,
        tab: Tab,
    ) -> Vec<(Entry, PriceRowView)> {
        let Some(quotes) = self.quotes.as_ref() else {
            return Vec::new();
        };
        let mut views: Vec<_> = rows(tab, quotes)
            .into_iter()
            .map(|r| {
                let view = PriceRowView {
                    icon: self
                        .icons
                        .icon(&r.entry)
                        .or_else(|| known_icon(r.entry.info.id)),
                    name: self.name(service, r.entry, r.entry.per),
                    buy: r.buy.map_or_else(String::new, abbreviated),
                    sell: r.sell.map_or_else(String::new, abbreviated),
                    per_100k: tab
                        .shows_100k()
                        .then(|| r.buy.and_then(|b| per_100k(b, r.entry.per)))
                        .flatten(),
                };
                (r.entry, view)
            })
            .collect();
        if tab != Tab::Runes {
            // Every name is asked for, not only up to the first missing.
            let shown: Vec<_> = views
                .iter()
                .map(|(entry, view)| shown_name(strings, *entry, &view.name))
                .collect();
            if let Some(names) = shown.into_iter().collect::<Option<Vec<_>>>() {
                let mut named: Vec<_> = names.into_iter().zip(views).collect();
                named.sort_by(|a, b| a.0.cmp(&b.0));
                views = named.into_iter().map(|(_, row)| row).collect();
            }
        }
        views
    }

    /// The strip at `now` (Unix seconds); `name` is the favor's.
    fn strip(&self, name: Option<StringKey>, language: Language, now: u64) -> StripView {
        let none = StringKey::Eden {
            text: EdenText::TradeFavorNone,
            num: None,
        };
        let favor = self.favor.and_then(|f| f.at(now)).map(|f| match f {
            FavorNow::Held(left) => StripFavor {
                label: name,
                value: favor_time(left, language),
                held: true,
            },
            FavorNow::Lost(done) => StripFavor {
                label: Some(none),
                value: done.map_or_else(String::new, |n| format!("{n}/{MAX_ACHIEVEMENTS}")),
                held: false,
            },
        });
        let price = |id: &&str| {
            let quote = self.quotes.as_ref()?.buy.get(*id)?;
            Some((known_icon(id), abbreviated(quote.price)))
        };
        StripView {
            favor,
            prices: SUMMARY.iter().filter_map(price).collect(),
        }
    }
}

/// What `entry`'s row sorts by; `None` until its name is there.
fn shown_name(strings: &mut Strings, entry: Entry, name: &PriceName) -> Option<(String, String)> {
    match name {
        PriceName::Site(name) => Some(name_order(name)),
        PriceName::Game(key) => match strings.get(*key) {
            StringState::Ready(text) => Some(name_order(&plain_text(&text))),
            StringState::Failed(_) => Some(name_order(entry.info.name)),
            StringState::Pending => None,
        },
    }
}

impl ListView {
    /// One action pressed; requests go out behind `open`.
    fn act(
        &mut self,
        tree: &mut Tree,
        pane: &mut PricesPane,
        action: PricesAction,
        now_ms: u64,
        open: bool,
    ) {
        match action {
            PricesAction::Tab(tab) => {
                self.tab = Some(tab);
                pane.select_tab(tree, tab);
            }
            PricesAction::Row(i) => {
                let Some(&entry) = self.order.get(i) else {
                    return;
                };
                self.history = Some((entry, HistoryRange::last(now_ms)));
                pane.show_history(tree, true);
            }
            PricesAction::Back => {
                self.history = None;
                pane.show_history(tree, false);
                return;
            }
            PricesAction::Earlier => {
                if let Some((_, range)) = self.history.as_mut() {
                    *range = range.earlier();
                }
            }
            PricesAction::Later => {
                if let Some((_, range)) = self.history.as_mut()
                    && let Some(later) = range.later(now_ms)
                {
                    *range = later;
                }
            }
        }
        if let Some((entry, range)) = self.history {
            let _ = fetcher().request(Request::History(entry.info.id.to_owned(), range), open);
        }
    }

    /// A history's body, if this list shows that item and range.
    fn received(
        &self,
        tree: &mut Tree,
        pane: &mut PricesPane,
        name: &PriceName,
        (request, body): (&Request, &[u8]),
        shot: bool,
    ) {
        let (Request::History(id, range), Some((entry, shown))) = (request, self.history) else {
            return;
        };
        if entry.info.id != id || shown != *range {
            return; // Another item or range since.
        }
        match parse_history(body, *range) {
            Ok(h) => {
                // The OS's zone (UTC for a
                // still, so a shot is the same everywhere).
                let zone = if shot {
                    0
                } else {
                    let now = eden_client::player_stats::filetime_now();
                    eden_platform::utc_offset_seconds(now).unwrap_or(0)
                };
                pane.set_history(tree, name, h, zone);
            }
            Err(error) => tracing::debug!(%error, "material prices: history refused"),
        }
    }

    /// The rows, if what they were built from changed.
    fn rebuild(
        &mut self,
        tree: &mut Tree,
        pane: &mut PricesPane,
        (service, strings): (&mut StringService, &mut Strings),
        data: &mut PriceData,
    ) {
        let tab = self.tab.unwrap_or(Tab::Common);
        let key = (tab, data.revision, strings.landings());
        if self.built == Some(key) {
            return;
        }
        self.built = Some(key);
        let (order, views): (Vec<_>, Vec<_>) =
            data.row_views(service, strings, tab).into_iter().unzip();
        self.order = order;
        if views != self.shown {
            pane.set_rows(tree, &views);
            self.shown = views;
        }
    }

    /// One frame of the list in `pane`: what was pressed, the bodies that
    /// arrived, the rows and the quotes' age at `now` (Unix ms).
    fn frame(
        &mut self,
        tree: &mut Tree,
        pane: &mut PricesPane,
        (service, strings): (&mut StringService, &mut Strings),
        data: &mut PriceData,
        done: &[(Request, Vec<u8>)],
        (now, shot): (u64, bool),
    ) {
        for action in std::mem::take(&mut self.actions) {
            self.act(tree, pane, action, now, !shot);
            // A row pressed after a tab is one of that tab's.
            if matches!(action, PricesAction::Tab(_)) {
                self.rebuild(tree, pane, (&mut *service, &mut *strings), data);
            }
        }
        let heading = self.history.map(|(entry, _)| data.name(service, entry, 1));
        if let Some(name) = &heading {
            for (request, body) in done {
                self.received(tree, pane, name, (request, body), shot);
            }
        }
        if shot
            && let (Some((entry, range)), Some(name)) = (self.history, &heading)
            && pane.history(tree).is_none_or(|h| h.range != Some(range))
        {
            let request = Request::History(entry.info.id.to_owned(), range);
            let body = shot_history(range);
            self.received(tree, pane, name, (&request, body.as_bytes()), shot);
        }
        self.rebuild(tree, pane, (service, strings), data);
        let updated = data.quotes.as_ref().and_then(Quotes::latest).map(|t| {
            let (text, num) = age(now.div_euclid(1000), u32::try_from(t).unwrap_or(u32::MAX));
            StringKey::Eden { text, num }
        });
        pane.set_updated(tree, updated);
    }
}

impl MaterialPricesHost {
    /// The shot page `name` asks for the window (on its tab or history).
    pub fn open_shot(&mut self, name: &str) {
        self.shot = true;
        let actions = &mut self.view.actions;
        if name == SHOT_DYES_PAGE {
            actions.push(PricesAction::Tab(Tab::Dyes));
        } else if name == SHOT_RUNES_PAGE {
            actions.push(PricesAction::Tab(Tab::Runes));
        } else if name == SHOT_HISTORY_PAGE {
            actions.push(PricesAction::Tab(Tab::Rare));
            actions.push(PricesAction::Row(0));
        } else {
            // Not the tab of the page before.
            actions.push(PricesAction::Tab(Tab::Common));
        }
    }

    /// A notify on the window or the dropped list; `true` when taken.
    pub fn on_notify(&mut self, notify: Notify) -> bool {
        let window = self.window.as_ref().and_then(|w| w.pane.on_notify(notify));
        if let Some(action) = window {
            self.view.actions.push(action);
            return true;
        }
        if let Some((popup, view)) = self.dropped.as_mut()
            && let Some(action) = popup.pane.on_notify(notify)
        {
            view.actions.push(action);
            return true;
        }
        false
    }

    /// A shot page's end: the window closed, the switch off.
    pub fn close_shot(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.shot) {
            self.close(tree);
        }
    }

    /// Closes the viewer; it opens again on the tab it was on.
    fn close(&mut self, tree: &mut Tree) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        self.view = ListView {
            tab: self.view.tab,
            ..ListView::default()
        };
    }

    /// The strip's prices pressed (`pressed`): their list dropped, or
    /// closed. One the tree closed (Escape, a press outside, the window
    /// moved) is let go; the next opens on `tab`.
    fn drop_frame(&mut self, tree: &mut Tree, trade: &TradeWindow, pressed: bool, tab: Tab) {
        let open = self.dropped.take().filter(|(p, _)| p.is_open(tree));
        self.dropped = match open {
            Some((popup, _)) if pressed => {
                popup.close(tree);
                None
            }
            None if pressed => trade.drop_prices(tree, tab).map(|p| {
                let view = ListView {
                    tab: Some(tab),
                    ..ListView::default()
                };
                (p, view)
            }),
            open => open,
        };
    }
}

/// The dev switch ([`LEARN_ENV`] set, not empty); never in a test.
fn learning() -> bool {
    !cfg!(any(test, feature = "test-support"))
        && std::env::var_os(LEARN_ENV).is_some_and(|v| !v.is_empty())
}

/// Dev only: the learned rows into the profile's [`ICONS_FILE`].
fn save_icons(book: &IconBook) {
    if let Some(path) = eden_base::profile::data_file(ICONS_FILE)
        && let Err(error) = std::fs::write(&path, book.write())
    {
        tracing::debug!(%error, "material prices: icons not saved");
    }
}

/// Unix ms now.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The shot page's recorded quotes (GWToolbox's ids; invented prices).
pub const SHOT_QUOTES: &str = r#"{"buy":{"0b0399":{"p":120,"t":1700000000},"0b03b4":{"p":340,"t":1700000000},"0b03b2":{"p":95,"t":1700000000},"0b03a2":{"p":4500,"t":1700000000},"0b03a5":{"p":170,"t":1700000000},"0b03a6":{"p":1700,"t":1700000000},"0b03a7":{"p":1870,"t":1700000000},"0b03a9":{"p":1250,"t":1700000000},"0a009224d00a01":{"p":1500,"t":1700000000},"0a009224d00c01":{"p":5300,"t":1700000000},"0815af27ea02c2":{"p":9500,"t":1700000000},"0815b921e81603":{"p":150,"t":1700000000},"0815b921e81803":{"p":100,"t":1700000000},"0818b921e82103":{"p":250,"t":1700000000},"083cbb21e82a03":{"p":300,"t":1700000000},"084ac227e802a9":{"p":400,"t":1700000000}},"sell":{"0b0399":{"p":160,"t":1700000000},"0b03b4":{"p":420,"t":1700000000},"0b03b2":{"p":130,"t":1700000000},"0b03a2":{"p":5200,"t":1700000000},"0b03a5":{"p":240,"t":1700000000},"0b03a6":{"p":2100,"t":1700000000},"0b03a7":{"p":2400,"t":1700000000},"0b03a9":{"p":1700,"t":1700000000},"0a009224d00a01":{"p":1900,"t":1700000000},"0a009224d00c01":{"p":6100,"t":1700000000},"0815af27ea02c2":{"p":11400,"t":1700000000},"0815b921e81603":{"p":180,"t":1700000000},"0815b921e81803":{"p":120,"t":1700000000},"0818b921e82103":{"p":300,"t":1700000000},"083cbb21e82a03":{"p":360,"t":1700000000},"084ac227e802a9":{"p":480,"t":1700000000}}}"#;
/// The shot page's favor: 56m 30s left at [`SHOT_NOW_MS`].
const SHOT_FAVOR: &str =
    r#"{"minutes_remaining":57,"achievements_needed":0,"updated_at":1700000210}"#;
/// The shot page's recorded history: a buy and a sell line stepping through
/// `range` (invented prices).
fn shot_history(range: HistoryRange) -> String {
    let (from, to) = (range.from_ms.div_euclid(1000), range.to_ms.div_euclid(1000));
    let step = to.saturating_sub(from).div_euclid(12);
    let buy: [u32; 12] = [
        4100, 4300, 4250, 4500, 4700, 4600, 4400, 4500, 4800, 4900, 4650, 4500,
    ];
    let mut parts = Vec::new();
    for (i, &p) in (0_u64..).zip(&buy) {
        let t = from
            .saturating_add(i.saturating_mul(step))
            .saturating_add(step.div_euclid(3));
        let sell = p.saturating_add(700_u32);
        parts.push(format!(r#"{{"t":{t},"p":{p},"m":"0b03a2"}}"#));
        parts.push(format!(r#"{{"t":{t},"p":{sell},"m":"0b03a2","s":1}}"#));
    }
    format!("[{}]", parts.join(","))
}

/// The shot page's clock (the quotes 4 minutes old).
const SHOT_NOW_MS: u64 = 1_700_000_240_000;

impl WorldUi {
    /// The open lists' tabs as wide as their labels, the strip's parts
    /// placed (each frame with the resources, after
    /// [`Self::material_prices_frame`]).
    pub fn material_prices_measure(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some((trade, _)) = self.hud.trade_window.strip_window() {
            trade.measure_strip(tree, res);
        }
        let host = &mut self.hud.material_prices;
        if let Some(w) = host.window.as_mut() {
            w.measure(tree, res);
        }
        if let Some((popup, _)) = host.dropped.as_mut() {
            popup.measure(tree, res);
        }
    }

    /// Whether the viewer shows after its switch and close box, which clears
    /// the switch.
    fn material_prices_window(&mut self, tree: &mut Tree) -> bool {
        let id = PrefId::Eden(EdenPref::MaterialPricesWindow);
        let host = &mut self.hud.material_prices;
        if self.options.prefs().get(id) == 0 && !host.shot {
            host.close(tree);
            return false;
        }
        if host.window.as_ref().is_some_and(|w| w.take_closed(tree)) {
            host.close(tree);
            self.options.set_pref(id, 0);
            return false;
        }
        if host.window.is_none() {
            let tab = *host.view.tab.get_or_insert(Tab::Common);
            host.window = Some(MaterialPricesWindow::open(tree, tab));
        }
        true
    }

    /// One frame of the viewer and of the Trade window's strip (after
    /// [`Self::trade_window_frame`]): the requests, the bodies, the lists.
    pub fn material_prices_frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        strings: &mut Strings,
    ) {
        let viewer = self.material_prices_window(tree);
        let shot = self.hud.material_prices.shot || self.hud.trade_window.shot;
        // A press waits for the button's first placing: the list hangs on it.
        let placed = self
            .hud
            .trade_window
            .strip_window()
            .and_then(|(w, _)| w.prices_button())
            .is_some_and(|b| tree.visible(b));
        let pressed = placed && self.hud.trade_window.take_prices_pressed();
        let drop_tab = self.hud.trade_window.prices_tab();
        let host = &mut self.hud.material_prices;
        let mut trade = self.hud.trade_window.strip_window();
        // Nothing of the strip is seen in a folded window.
        let strip = trade
            .as_ref()
            .is_some_and(|(w, _)| !tree.is_collapsed(w.window));
        if !strip {
            trade = None;
            if let Some((popup, _)) = host.dropped.take() {
                popup.close(tree);
            }
        }
        if !viewer && host.dropped.is_none() {
            host.data.release_names(service);
        }
        if !viewer && !strip {
            return;
        }
        // Dev only: learn the icons of the items the client holds.
        if learning() && !shot {
            let mut learned = false;
            for item in self.inventory_host.items() {
                learned |= host.data.icons.learn(item);
            }
            if learned {
                save_icons(&host.data.icons);
                host.data.revision = host.data.revision.wrapping_add(1);
            }
        }
        let mut done = Vec::new();
        let now = if shot {
            if host.data.quotes.is_none() {
                host.data.received(&Request::Quotes, SHOT_QUOTES.as_bytes());
                host.data.received(&Request::Favor, SHOT_FAVOR.as_bytes());
            }
            SHOT_NOW_MS
        } else {
            host.data
                .ask_due(viewer, strip, |request| fetcher().request(request, true));
            for (request, body) in fetcher().take_done() {
                if let Some(body) = body {
                    host.data.received(&request, &body);
                    done.push((request, body));
                }
            }
            now_ms()
        };
        if let Some((w, language)) = trade {
            let name = self
                .skill_host
                .data()
                .and_then(|d| d.get(SkillId(FAVOR_SKILL)).map(|r| r.name_id))
                .map(StringKey::Id);
            let view = host.data.strip(name, language, now.div_euclid(1000));
            // Nothing known yet, or offline: no empty strip.
            let known = view.favor.is_some() || !view.prices.is_empty();
            w.set_strip(tree, known.then_some(view));
            host.drop_frame(tree, w, pressed, drop_tab);
        }
        if let Some(w) = host.window.as_mut() {
            host.view.frame(
                tree,
                &mut w.pane,
                (service, &mut *strings),
                &mut host.data,
                &done,
                (now, shot),
            );
        }
        if let Some((popup, view)) = host.dropped.as_mut() {
            view.frame(
                tree,
                &mut popup.pane,
                (service, strings),
                &mut host.data,
                &done,
                (now, shot),
            );
        }
    }
}

/// Every tab has entries (the shot's sanity).
#[cfg(test)]
fn every_tab_has_entries() -> bool {
    eden_client::qol::material_prices::TABS
        .iter()
        .all(|&t| !eden_client::qol::material_prices::entries(t).is_empty())
}

#[cfg(test)]
mod tests {

    use eden_client::ui_strings::StringService;

    use super::*;
    use crate::world_ui::test_support::plain_1280x800 as tree;

    /// Off by default; on, it opens with the recorded rows (the shot's
    /// data); its close box clears the switch. Fails when it opens whatever the
    /// switch.
    #[test]
    fn the_viewer_follows_its_switch_and_shows_its_rows() {
        assert!(every_tab_has_entries());
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.material_prices_frame(&mut tree, &mut service, &mut Strings::default());
        assert!(ui.hud.material_prices.window.is_none(), "off by default");
        ui.hud.material_prices.open_shot(SHOT_PAGE);
        ui.material_prices_frame(&mut tree, &mut service, &mut Strings::default());
        let host = &ui.hud.material_prices;
        let w = host.window.as_ref().expect("open");
        assert_eq!(w.pane.shown(), 5, "the shot's common materials");
        assert!(matches!(host.view.shown[0].name, PriceName::Game(_)));
        assert_eq!(
            host.view.shown[0].icon.map(|i| i.file),
            Some(19_658),
            "Bone's icon from the checked-in map"
        );
        assert!(
            host.data.icons.is_empty(),
            "nothing learned without the dev switch"
        );
        assert_eq!(host.view.shown[0].per_100k, Some(8333));
        ui.hud.material_prices.shot = false;
        ui.options
            .set_pref(PrefId::Eden(EdenPref::MaterialPricesWindow), 1);
        ui.material_prices_frame(&mut tree, &mut service, &mut Strings::default());
        assert!(ui.hud.material_prices.window.is_some());
        ui.options
            .set_pref(PrefId::Eden(EdenPref::MaterialPricesWindow), 0);
        ui.material_prices_frame(&mut tree, &mut service, &mut Strings::default());
        assert!(ui.hud.material_prices.window.is_none());
    }

    /// A tab press shows that tab's rows; the dye tab's rows take the
    /// learned vial's file with their own colours.
    #[test]
    fn a_tab_shows_its_rows_and_dyes_take_the_vial() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.hud.material_prices.open_shot(SHOT_PAGE);
        ui.material_prices_frame(&mut tree, &mut service, &mut Strings::default());
        ui.hud
            .material_prices
            .view
            .actions
            .push(PricesAction::Tab(Tab::Dyes));
        ui.material_prices_frame(&mut tree, &mut service, &mut Strings::default());
        let shown = &ui.hud.material_prices.view.shown;
        assert_eq!(shown.len(), 2);
        let first = ui.hud.material_prices.view.order[0];
        assert_eq!(first.info.name, "Vial of Dye [Black]");
        assert_eq!(shown[0].icon.map(|i| i.color), Some(0xa));
        assert_eq!(shown[1].icon.map(|i| i.color), Some(0xc));
        assert_eq!(shown[0].per_100k, None, "no 100k column on dyes");
    }

    /// A row click opens its history: the recorded body (as a fetched one)
    /// fills the chart over the last 30 days; Back returns to the table.
    #[test]
    fn a_row_opens_its_history() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.hud.material_prices.open_shot(SHOT_HISTORY_PAGE);
        ui.material_prices_frame(&mut tree, &mut service, &mut Strings::default());
        let host = &mut ui.hud.material_prices;
        let (entry, range) = host.view.history.expect("a history");
        assert_eq!(entry.info.name, "Diamond", "the rare tab's first row");
        assert_eq!(range, HistoryRange::last(SHOT_NOW_MS));
        let h = host
            .window
            .as_ref()
            .and_then(|w| w.pane.history(&mut tree))
            .expect("drawn");
        assert_eq!(
            (h.buy.len(), h.sell.len()),
            (14, 14),
            "12 steps held to both ends"
        );
        host.view.actions.push(PricesAction::Back);
        ui.material_prices_frame(&mut tree, &mut service, &mut Strings::default());
        assert!(ui.hud.material_prices.view.history.is_none());
    }

    /// The Trade window open, the quotes there.
    fn trade(tree: &mut Tree, service: &mut StringService) -> WorldUi {
        let mut ui = WorldUi::default();
        ui.options.set_pref(PrefId::Eden(EdenPref::TradeWindow), 1);
        let data = &mut ui.hud.material_prices.data;
        data.received(&Request::Quotes, SHOT_QUOTES.as_bytes());
        frame(&mut ui, tree, service);
        ui
    }

    fn frame(ui: &mut WorldUi, tree: &mut Tree, service: &mut StringService) {
        let mut res = eden_ui::game::test_support::resources();
        eden_ui::game::test_support::insert_ascii_faces(&mut res);
        ui.trade_window_frame(tree, service);
        ui.material_prices_frame(tree, service, res.strings());
        ui.material_prices_measure(tree, &mut res);
    }

    fn press_prices(ui: &mut WorldUi, tree: &mut Tree) {
        let (w, _) = ui.hud.trade_window.strip_window().expect("open");
        let button = w.prices_button().expect("a strip");
        assert!(
            ui.hud
                .trade_window
                .on_notify(tree, Notify::Activated(button))
        );
    }

    /// The strip shows with either feed: the Ascalon site's favor and prices
    /// are the same. Catches a strip lost with the other feed.
    #[test]
    fn both_feeds_have_the_strip() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = trade(&mut tree, &mut service);
        for ascalon in [0, 1] {
            ui.options
                .set_pref(PrefId::Eden(EdenPref::TradeFeedAscalon), ascalon);
            frame(&mut ui, &mut tree, &mut service);
            let (w, _) = ui.hud.trade_window.strip_window().expect("open");
            assert!(w.strip(&tree).is_some(), "{ascalon}");
        }
    }

    /// The strip's favor and three prices, in the site's order; the favor
    /// goes once its answer is stale, the prices stay.
    /// Catches a countdown past its answer.
    #[test]
    fn the_strip_shows_the_favor_and_three_prices() {
        let mut data = PriceData::default();
        assert_eq!(data.strip(None, Language(0), 0), StripView::default());
        data.received(&Request::Quotes, SHOT_QUOTES.as_bytes());
        data.received(&Request::Favor, SHOT_FAVOR.as_bytes());
        let view = data.strip(Some(StringKey::Id(7)), Language(0), 1_700_000_240);
        let favor = view.favor.expect("held");
        assert_eq!((favor.label, favor.held), (Some(StringKey::Id(7)), true));
        assert_eq!(favor.value, "56m 30s");
        let prices: Vec<&str> = view.prices.iter().map(|(_, p)| p.as_str()).collect();
        assert_eq!(prices, ["4.50k", "170g", "1.70k"]);
        assert!(view.prices.iter().all(|(icon, _)| icon.is_some()));
        let late = data.strip(None, Language(0), 1_700_002_000);
        assert_eq!((late.favor, late.prices.len()), (None, 3));
        let lost = r#"{"minutes_remaining":0,"achievements_needed":8,"updated_at":1700000300}"#;
        data.received(&Request::Favor, lost.as_bytes());
        let favor = data.strip(None, Language(0), 1_700_000_300).favor;
        assert_eq!(
            favor.map(|f| (f.value, f.held)),
            Some(("12/20".to_owned(), false))
        );
    }

    /// The quotes are asked once for both windows, the favor only for the
    /// strip, neither again before its time; one that could not go out is
    /// asked again; nothing with both closed. Catches a second request for the same quotes, or a
    /// favor asked for the viewer.
    #[test]
    fn what_is_due_is_asked_once() {
        use std::cell::RefCell;
        let sent = RefCell::new(Vec::new());
        let ask = |r: Request| {
            sent.borrow_mut().push(r);
            true
        };
        let mut data = PriceData::default();
        data.ask_due(false, false, ask);
        assert_eq!(sent.take(), [], "both closed");
        data.ask_due(true, false, |_| false);
        data.ask_due(true, false, ask);
        assert_eq!(sent.take(), [Request::Quotes]);
        data.ask_due(false, true, ask);
        data.ask_due(true, true, ask);
        assert_eq!(sent.take(), [Request::Favor]);
        data.favor_asked = Instant::now().checked_sub(FAVOR_REFRESH);
        data.ask_due(false, true, ask);
        assert_eq!(sent.take(), [Request::Favor]);
    }

    /// A press on the prices drops the list with the same quotes, a second
    /// closes it; so do Escape and the window's end. Its history is its own.
    /// Catches a list that stays, or one with quotes of its own.
    #[test]
    fn a_press_drops_the_list_and_another_closes_it() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = trade(&mut tree, &mut service);
        let press = |ui: &mut WorldUi, tree: &mut Tree, service: &mut StringService| {
            press_prices(ui, tree);
            frame(ui, tree, service);
            ui.hud.material_prices.dropped.is_some()
        };
        assert!(press(&mut ui, &mut tree, &mut service));
        let host = &mut ui.hud.material_prices;
        let (popup, _) = host.dropped.as_ref().expect("dropped");
        assert_eq!(popup.pane.shown(), 5);
        let row = popup.pane.row(0).expect("a row")[0];
        assert!(host.on_notify(Notify::Activated(row)));
        frame(&mut ui, &mut tree, &mut service);
        let host = &ui.hud.material_prices;
        assert!(host.dropped.as_ref().is_some_and(|d| d.1.history.is_some()));
        assert!(host.view.history.is_none() && host.window.is_none());
        assert!(!press(&mut ui, &mut tree, &mut service), "a second press");
        assert!(press(&mut ui, &mut tree, &mut service));
        assert!(tree.escape(), "a popup");
        frame(&mut ui, &mut tree, &mut service);
        assert!(ui.hud.material_prices.dropped.is_none(), "Escape");
        assert!(press(&mut ui, &mut tree, &mut service));
        ui.options.set_pref(PrefId::Eden(EdenPref::TradeWindow), 0);
        frame(&mut ui, &mut tree, &mut service);
        assert!(ui.hud.material_prices.dropped.is_none(), "the window's end");
    }

    /// Both lists show one set of the game's names, given back when neither
    /// is open. Catches names kept for good, or asked for each list, or taken
    /// from a list still open.
    #[test]
    fn both_lists_share_the_names_and_give_them_back() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let viewer = PrefId::Eden(EdenPref::MaterialPricesWindow);
        let mut ui = trade(&mut tree, &mut service);
        let before = service.wires();
        press_prices(&mut ui, &mut tree);
        frame(&mut ui, &mut tree, &mut service);
        assert_eq!(service.wires(), before + 5, "the five materials");
        ui.options.set_pref(viewer, 1);
        frame(&mut ui, &mut tree, &mut service);
        assert_eq!(service.wires(), before + 5, "the same for both");
        ui.options.set_pref(viewer, 0);
        frame(&mut ui, &mut tree, &mut service);
        assert_eq!(service.wires(), before + 5, "one still open");
        press_prices(&mut ui, &mut tree);
        frame(&mut ui, &mut tree, &mut service);
        frame(&mut ui, &mut tree, &mut service);
        assert_eq!(service.wires(), before, "both closed");
    }

    /// Once every name is there the rows stand by it, and a press opens the
    /// item it is on; until then the English order.
    /// Catches rows left in the English order, or a press that opens the item
    /// once at that place.
    #[test]
    fn the_rows_stand_by_the_names_shown() {
        use eden_client::ui_art::RichText;
        use eden_client::ui_strings::{Landed, UiText};
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut strings = Strings::default();
        let mut ui = WorldUi::default();
        ui.hud.material_prices.open_shot(SHOT_PAGE);
        ui.material_prices_frame(&mut tree, &mut service, &mut strings);
        let view = &ui.hud.material_prices.view;
        let english = view.order.clone();
        let keys: Vec<StringKey> = view
            .shown
            .iter()
            .map(|row| match row.name {
                PriceName::Game(key) => key,
                PriceName::Site(_) => panic!("a material without the game's name"),
            })
            .collect();
        let places = |ui: &WorldUi| -> Vec<usize> {
            let order = &ui.hud.material_prices.view.order;
            let place = |e: &Entry| english.iter().position(|x| x.info.id == e.info.id);
            order.iter().filter_map(place).collect()
        };
        for (i, (&key, name)) in keys
            .iter()
            .zip(["Rosa", "Łuk", "Kula", "Mak", "Agat"])
            .enumerate()
        {
            assert_eq!(places(&ui), [0, 1, 2, 3, 4], "{i} names there");
            strings.land(Landed {
                key,
                epoch: 0,
                result: Ok(std::sync::Arc::new(UiText::from_rich(RichText::from_text(
                    name,
                )))),
            });
            ui.material_prices_frame(&mut tree, &mut service, &mut strings);
        }
        assert_eq!(places(&ui), [4, 2, 1, 3, 0]);
        let shown = &ui.hud.material_prices.view.shown;
        assert_eq!(shown[0].name, PriceName::Game(keys[4]));
        ui.hud
            .material_prices
            .view
            .actions
            .push(PricesAction::Row(0));
        ui.material_prices_frame(&mut tree, &mut service, &mut strings);
        let (entry, _) = ui.hud.material_prices.view.history.expect("a history");
        assert_eq!(entry.info.id, english[4].info.id);
    }
}

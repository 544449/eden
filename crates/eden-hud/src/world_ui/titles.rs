//! The Hero window's Titles page (`eden_client::titles`, `eden_ui::game::
//! hero_window::titles`): the link's `243`–`246` into the title book, the
//! rows projected into `HeroWindow::titles_body`, and a row's check out as
//! `CtoS 88 SetTitle {title}` (sent; the
//! server answers `244`, which re-checks the row). Clearing the check goes out
//! as `CtoS 89 SetTitleNone`. The row shows the server's state until it
//! answers.
//!
//! Eden's: the rows are rebuilt when a message lands, the window opens, my
//! player number or the sex changes. My player number is the party feed's (the
//! mission's player id → the player id of the controlled agent); the sex is
//! the offline set's player kind, else the controlled player's `89`
//! appearance. One build per frame (`WorldUi::name_tags`): a rebuild releases
//! the rows' wires.
//!
//! Eden-original glue; the rules are `eden_client::titles`'.

use eden_feeds::wire_release::release_all;
use std::collections::BTreeSet;

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::skill::SkillData;
use eden_client::titles::{RowName, TitleBook, TitleInv, TitleUpdate, text};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::TitleMessage;
use eden_ui::game::hero_window::titles::{TitleRowView, TitlesPage};
use eden_ui::game::strings::{StringState, Strings};
use eden_ui::game::{FrameId, Notify, Tree};

/// The shot pages' player number (`TitlesHost::open_shot`).
pub(crate) const SHOT_PLAYER: u16 = 1;

/// What the page was last built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Built {
    body: FrameId,
    me: Option<u16>,
    sex: u32,
}

/// The book, the page and the orders.
#[derive(Debug, Default)]
pub(crate) struct TitlesHost {
    book: TitleBook,
    page: Option<TitlesPage>,
    /// The rows' titles, row order (a title with no row is not listed).
    shown: Vec<u32>,
    /// The rows' wire texts, released on the next build.
    handles: Vec<WireHandle>,
    built: Option<Built>,
    dirty: bool,
    orders: Vec<ItemOrder>,
    /// GWToolbox's sort override, `Some(current_tier)`
    /// while on (`eden_client::title_track::hero_order`).
    sort: Option<bool>,
    /// Each row's server-coded tier name (title, tier, its key),
    /// watched by [`Self::report`].
    wire_names: Vec<(u32, u32, StringKey)>,
    /// The titles whose name failure was logged.
    reported: BTreeSet<u32>,
    /// A title reached its top tier since the last [`Self::take_maxed`]
    /// (GWToolbox's test: at the top, with a tier other than the recorded one).
    maxed: bool,
    /// Each row's rank tip, row order.
    tips: Vec<Option<StringKey>>,
}

impl TitlesHost {
    /// One link message.
    pub(crate) fn pump(&mut self, m: &TitleMessage) {
        let update = match m {
            TitleMessage::Tier {
                tier,
                flags,
                rank,
                name,
            } => TitleUpdate::Tier {
                tier: *tier,
                flags: *flags,
                rank: *rank,
                name: name.0.clone(),
            },
            TitleMessage::TierSelected { player, tier } => TitleUpdate::TierSelected {
                player: *player,
                tier: *tier,
            },
            TitleMessage::UpdateFast { title, points } => TitleUpdate::Fast {
                title: *title,
                points: *points,
            },
            TitleMessage::UpdateFull {
                title,
                inv,
                progress,
                name,
            } => TitleUpdate::Full {
                title: *title,
                inv: TitleInv {
                    flags: inv.flags,
                    points: inv.points,
                    tier: inv.tier,
                    tier_points: inv.tier_points,
                    list_flags: inv.list_flags,
                    next_tier: inv.field_14,
                    next_points: inv.next_points,
                    rank_divisor: inv.field_1c,
                    display_tier: inv.display_tier,
                },
                progress: progress.0.clone(),
                name: name.0.clone(),
            },
            // A message a later link build adds.
            _ => return,
        };
        // GWToolbox's "Title maxed" screenshot: a full update at
        // the top tier whose tier differs from the book's (Assumed: the book's
        // tier stands for `last_recorded_tiers`, recorded at map load).
        if let TitleUpdate::Full { title, inv, .. } = &update
            && inv.next_points == eden_client::titles::TOP
            && self
                .book
                .track(*title)
                .is_some_and(|(before, _)| before.tier != inv.tier)
        {
            self.maxed = true;
        }
        self.dirty |= self.book.apply(update);
    }

    /// `90`: the player's row is emptied.
    pub(crate) fn blank_player(&mut self, player: u32) {
        if let Ok(player) = u16::try_from(player) {
            self.book.blank_player(player);
            self.dirty = true;
        }
    }

    /// `409`: a new instance's players.
    pub(crate) fn new_instance(&mut self) {
        self.book.new_instance();
        self.dirty = true;
    }

    /// Whether a title was maxed since the last call.
    pub(crate) fn take_maxed(&mut self) -> bool {
        std::mem::take(&mut self.maxed)
    }

    /// The `hero_window_titles` shot page's book (**invented**): three
    /// unranked titles (their names the exe's), one per-mille, one an "x of
    /// y" count, one at its top; the second displayed by [`SHOT_PLAYER`].
    pub(crate) fn open_shot(&mut self) {
        /// `(title, flags, points, tier, tier points, next points)`.
        const ROWS: [(u32, u32, u32, u32, u32, u32); 3] = [
            (1, 1, 640, 11, 0, 1_000),
            (2, 2, 3, 12, 0, 10),
            (3, 0, 50_000, 13, 50_000, u32::MAX),
        ];
        /// `243` rows for tiers 11 and 13, so two rows show a
        /// server-coded tier name with its rank (the `RowName::Wire` path;
        /// the names are client ids, **invented** as tier names: "Faction",
        /// "Titles"); tier 12 has none and stays unranked. Tier 13 is the
        /// third row's top tier, its bar full as the client draws a top
        /// tier (`(1, 1)`): its rank a whole number, not a tenths "2.5%"
        /// that read as the bar's progress.
        const TIERS: [(u32, u32, u32, u32); 2] = [(11, 0, 3, 0x6b93), (13, 0, 5, 0x6b94)];
        self.book = TitleBook::default();
        for (tier, flags, rank, name) in TIERS {
            self.book.apply(TitleUpdate::Tier {
                tier,
                flags,
                rank,
                name: eden_client::guild_window::coded(name, &[]).unwrap_or_default(),
            });
        }
        for (title, flags, points, tier, tier_points, next_points) in ROWS {
            self.book.apply(TitleUpdate::Full {
                title,
                inv: TitleInv {
                    flags,
                    points,
                    tier,
                    tier_points,
                    list_flags: 0,
                    next_tier: 0,
                    next_points,
                    rank_divisor: 0,
                    display_tier: 0,
                },
                progress: Vec::new(),
                name: Vec::new(),
            });
        }
        self.book.apply(TitleUpdate::TierSelected {
            player: SHOT_PLAYER,
            tier: 12,
        });
        self.dirty = true;
    }

    /// One frame: the page follows the book while the window is open
    /// (`body`, the Titles page's body).
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        body: Option<FrameId>,
        me: Option<u16>,
        sex: u32,
        data: impl FnOnce() -> Option<SkillData>,
    ) {
        let Some(body) = body else {
            self.page = None;
            self.built = None;
            return;
        };
        let now = Built { body, me, sex };
        if !self.dirty && self.built == Some(now) {
            // Nothing new to show, but the page follows the window's size
            // (a resize re-lays its view and rows).
            if let Some(page) = &self.page {
                page.layout(tree);
            }
            return;
        }
        let data = data();
        let mut shown = Vec::new();
        let mut handles = Vec::new();
        let mut views = Vec::new();
        let mut wire_names = Vec::new();
        let mut tips = Vec::new();
        let mut titles = self.book.titles();
        if let Some(tier) = self.sort {
            eden_client::title_track::hero_order(&self.book, &mut titles, tier);
        }
        for title in titles {
            let name_id = u8::try_from(title)
                .ok()
                .and_then(|t| data.as_ref()?.title_name_id(t));
            let Some(row) = self.book.row(title, me, sex, name_id) else {
                continue;
            };
            // The row's tip.
            tips.push(self.book.tip(title, name_id).map(|w| {
                let h = service.submit_wire(w);
                handles.push(h);
                StringKey::Wire(h)
            }));
            let progress = row.progress.map(|w| {
                let h = service.submit_wire(w);
                handles.push(h);
                StringKey::Wire(h)
            });
            let tier = self.book.track(title).map_or(0, |(inv, _)| inv.tier);
            let name = match row.name {
                Some(RowName::Wire(w)) => {
                    let h = service.submit_wire(w);
                    handles.push(h);
                    wire_names.push((title, tier, StringKey::Wire(h)));
                    Some(StringKey::Wire(h))
                }
                Some(RowName::Unranked { name_id }) => {
                    StringKey::nested(text::UNRANKED, &[name_id])
                }
                None => {
                    // A ranked tier whose name `tier_name` refused.
                    if self.book.tier(tier).is_some_and(|(rank, _)| rank != 0) {
                        self.report_once(title, tier, "did not validate");
                    }
                    None
                }
            };
            shown.push(title);
            let (curr, max) = self
                .sort
                .and_then(|tier| eden_client::title_track::hero_bar(&self.book, title, tier))
                .unwrap_or((row.curr, row.max));
            views.push(TitleRowView {
                checked: row.checked,
                display: row.display,
                max,
                curr,
                progress,
                name,
            });
        }
        let page = match self.page.as_mut() {
            Some(p) if self.built.is_some_and(|b| b.body == body) => p,
            _ => self.page.insert(TitlesPage::new(body)),
        };
        page.sync(tree, &views);
        release_all(service, std::mem::replace(&mut self.handles, handles));
        self.shown = shown;
        self.wire_names = wire_names;
        self.tips = tips;
        self.built = Some(now);
        self.dirty = false;
    }

    /// The hovered row's rank tip, over everything: the tip's bottom-left on
    /// the row's top-left, the tip text as one wrapped line tip.
    pub(crate) fn paint_tip(
        &self,
        tree: &Tree,
        out: &mut eden_ui::game::DrawList,
        res: &mut eden_ui::game::Resources,
    ) {
        use eden_ui::game::widgets::tooltip::{TipPlacement, draw_line_tip_placed, side};
        let Some((i, frame)) = self.page.as_ref().and_then(|p| p.hovered_row(tree)) else {
            return;
        };
        let (Some(Some(key)), Some(owner)) = (self.tips.get(i), tree.abs_rect(frame)) else {
            return;
        };
        let placement = TipPlacement {
            anchor: side::TOP | side::LEFT,
            pivot: side::BOTTOM | side::LEFT,
            offset: [0.0, 0.0],
        };
        draw_line_tip_placed(out, res, tree.scale(), owner, &placement, &[*key]);
    }

    /// A row whose server-coded tier name failed to resolve is logged once,
    /// with the error kind and the tier's coded units (game string ids and
    /// their key, never a player's text).
    pub(crate) fn report(&mut self, strings: &mut Strings) {
        let failed: Vec<(u32, u32, String)> = self
            .wire_names
            .iter()
            .filter(|(title, ..)| !self.reported.contains(title))
            .filter_map(|&(title, tier, key)| match strings.get(key) {
                StringState::Failed(e) => Some((title, tier, e.to_string())),
                _ => None,
            })
            .collect();
        for (title, tier, why) in failed {
            self.report_once(title, tier, &why);
        }
    }

    /// One title's name failure, logged once.
    fn report_once(&mut self, title: u32, tier: u32, why: &str) {
        if !self.reported.insert(title) {
            return;
        }
        let (rank, units) = self.book.tier(tier).unwrap_or((0, &[]));
        tracing::warn!(
            title,
            tier,
            rank,
            units = ?units,
            "title row: the tier name {why}"
        );
    }

    /// A row's check: checking it orders the title (`CtoS 88`), clearing it
    /// no title (`CtoS 89`). `true` when taken.
    pub(crate) fn on_notify(&mut self, notify: Notify) -> bool {
        let Some((i, on)) = self.page.as_ref().and_then(|p| p.clicked(notify)) else {
            return false;
        };
        let Some(&title) = self.shown.get(i) else {
            return true;
        };
        if on {
            tracing::info!(title, "title select (CtoS 88) sent");
            self.orders
                .push(ItemOrder::Game(GameOrder::SetTitle { title }));
        } else {
            tracing::info!(title, "title clear (CtoS 89) sent");
            self.orders.push(ItemOrder::Game(GameOrder::SetTitleNone));
        }
        // The row shows the server's state again.
        self.dirty = true;
        true
    }

    /// `player`'s displayed title as the name tag's title line names it (the
    /// tier's coded name for the sex); `None` without a tier or its `243` row.
    pub(crate) fn player_title(
        &self,
        player: u16,
        sex: u32,
    ) -> Option<(u32, eden_client::ui_strings::WireText)> {
        let tier = self.book.selected(player);
        Some((tier, self.book.tier_title(tier, sex)?)).filter(|(t, _)| *t != 0)
    }

    /// GWCA's `GetActiveTitleId` for `player`: the title whose
    /// tier is the player's displayed tier (`244`), `None` without one.
    pub(crate) fn active_title(&self, player: Option<u16>) -> Option<u32> {
        let tier = self.book.selected(player?);
        if tier == 0 {
            return None;
        }
        self.book
            .titles()
            .into_iter()
            .find(|&t| self.book.track(t).is_some_and(|(inv, _)| inv.tier == tier))
    }

    /// The book, for the title tracker.
    pub(crate) const fn book(&self) -> &TitleBook {
        &self.book
    }

    /// The order in force (tests).
    #[cfg(test)]
    pub(crate) const fn sort(&self) -> Option<bool> {
        self.sort
    }

    /// GWToolbox's Hero window order (`Some(current
    /// tier)`) or the client's (`None`); a change rebuilds the page.
    pub(crate) fn set_sort(&mut self, sort: Option<bool>) {
        self.dirty |= self.sort != sort;
        self.sort = sort;
    }

    /// The rows' live wire texts (tests).
    #[cfg(test)]
    pub(crate) fn wires(&self) -> &[WireHandle] {
        &self.handles
    }

    /// The orders since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<ItemOrder> {
        std::mem::take(&mut self.orders)
    }
}

#[cfg(test)]
mod tests {
    use eden_client::title_track::{identity_text, title};
    use eden_client::ui_strings::StringService;
    use eden_link::game::{TitleInv, TitleMessage};
    use eden_link::guild::EncodedText;
    use eden_ui::game::widgets::panel::Panel;
    use eden_ui::game::{FrameSpec, Rect, ScaleInputs, Tree, UiScale, UiScaleLevel};

    use super::{GameOrder, ItemOrder, Notify, TitlesHost};

    /// GWToolbox's sort override reorders the page
    /// (the larger overall share first) and its bars; off, the client's
    /// order (the smaller share of the tier first). Catches the override not
    /// reaching the rows, or a cleared check sending nothing.
    #[test]
    fn the_sort_override_reorders_the_titles_page() {
        let res = eden_ui::game::test_support::resources();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let root = tree.root();
        let body = tree.add(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 300.0, 300.0),
                Box::new(Panel::new(0, None)),
            ),
        );
        let mut service = StringService::unavailable();
        let mut host = TitlesHost::default();
        // Norn half its tier (a quarter overall), Asura three quarters (3/8).
        for (t, points) in [(title::NORN, 40_000), (title::ASURAN, 60_000)] {
            host.pump(&TitleMessage::UpdateFull {
                title: t,
                inv: TitleInv {
                    points,
                    next_points: 80_000,
                    ..TitleInv::default()
                },
                progress: EncodedText(identity_text()),
                name: EncodedText(Vec::new()),
            });
        }
        host.frame(&mut tree, &mut service, Some(body), None, 0, || None);
        assert_eq!(host.shown, [title::NORN, title::ASURAN]);
        // Clearing a row's check orders no title at all.
        let page = host.page.as_ref().expect("the page");
        let cleared = eden_ui::game::inspect::snapshot(&tree)
            .rows
            .iter()
            .map(|row| Notify::CheckedOff(row.id))
            .find(|&n| page.clicked(n).is_some())
            .expect("a row's check");
        assert!(host.on_notify(cleared));
        assert_eq!(
            host.take_orders(),
            [ItemOrder::Game(GameOrder::SetTitleNone)]
        );
        host.set_sort(Some(false));
        host.frame(&mut tree, &mut service, Some(body), None, 0, || None);
        assert_eq!(host.shown, [title::ASURAN, title::NORN]);
    }
}

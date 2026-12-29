//! The Feat board (`eden_ui::game::feat_board`) on the world UI, fed by
//! `402 FeatEntry` / `403 FeatFinalize` into `eden_client::feat_board`.
//!
//! **Opened** by `131 InteractUi` kind 2 `{agent, flags = feat}`, unless it is
//! up: titled with the NPC's coded name once the world has it, the feat's
//! description on top. It asks for the active tab's cycle
//! ([`FeatTable::request`]: `CtoS 141`, or the cached batch shown again), again
//! every 30 s and on a tab change. A finalize of the board's feat refreshes
//! that cycle's page. A map load clears the table.

use eden_feeds::wire_release::release_all;
use std::time::{Duration, Instant};

use eden_client::agent_text::names::{player_name, wire_name};
use eden_client::feat_board::{CYCLE_TEXTS, FeatRow, FeatTable, REFRESH_SECS, Request, feat_data};
use eden_client::game_order::GameOrder;
use eden_client::ui_strings::{StringKey, StringService, WireHandle, WireText};
use eden_link::game::{ItemMessage, MissionMessage};
use eden_ui::game::feat_board::{FeatBoardNotify, FeatBoardWindow, FeatRowView, FeatTipView};
use eden_ui::game::{Notify, Tree};

/// The shot page: the board over invented rows.
pub(crate) const SHOT_PAGE: &str = "hud_feat_board";
/// `131 InteractUi`'s kind that opens the board.
pub(crate) const INTERACT_FEAT: u8 = 2;
/// The cycles (the board's tabs).
const CYCLES: usize = 3;
/// The shot's feat and its rows: more than the default window shows, so
/// the list scrolls.
const SHOT_FEAT: u16 = 5;
const SHOT_ROWS: u8 = 24;
/// The detail frame's summary, rank and literal templates.
const SUMMARY_TEXT: u32 = 0x84f2;
const RANK_TEXT: u32 = 0x6b71;
const LITERAL_TEXT: u32 = 8;
/// A row's member names, at most.
const MAX_MEMBERS: usize = 8;
/// The shot's hovered row (rank 2: its tip clears the window's top).
const SHOT_HOVER_ROW: usize = 1;

/// The table, the board and its sends.
#[derive(Debug)]
pub(crate) struct FeatBoardHost {
    table: FeatTable,
    window: Option<FeatBoardWindow>,
    /// The board's feat.
    feat: u16,
    /// `131` kind 2 arrived for this feat: shown at the next frame.
    open: Option<u16>,
    /// The NPC that opened it, and its coded name once the world has it.
    npc: Option<u32>,
    npc_name: Option<WireText>,
    /// The title's handle while the window shows the NPC's name.
    title: Option<WireHandle>,
    /// The last request.
    asked: Option<Instant>,
    /// The cycles whose page is projected again at the next frame.
    dirty: [bool; CYCLES],
    orders: Vec<GameOrder>,
    /// Each page's coded names with their handles (an unchanged name keeps
    /// its handle, so an equal list is not built again).
    handles: [Vec<(WireText, WireHandle)>; CYCLES],
    /// Handles to release at the next frame (the window went).
    released: Vec<WireHandle>,
    /// The table's clock.
    epoch: Instant,
    /// The current map's name string id.
    mission_name: Option<u32>,
    /// The shot page's row shown hovered (its tip) once listed.
    shot_hover: Option<usize>,
    /// A map load came: the board goes at the next frame (the game view's
    /// children are destroyed).
    map_closed: bool,
}

impl Default for FeatBoardHost {
    fn default() -> Self {
        Self {
            table: FeatTable::default(),
            window: None,
            feat: 0,
            open: None,
            npc: None,
            npc_name: None,
            title: None,
            asked: None,
            dirty: [false; CYCLES],
            orders: Vec::new(),
            handles: Default::default(),
            released: Vec::new(),
            epoch: Instant::now(),
            mission_name: None,
            shot_hover: None,
            map_closed: false,
        }
    }
}

/// A `402`'s row.
fn row(bytes: [u8; 3], value: u32, name: &[u16], members: &[Vec<u16>]) -> FeatRow {
    FeatRow {
        kind: bytes[0],
        score: value,
        name: name.to_vec(),
        members: members.to_vec(),
    }
}

/// The detail frame's coded texts for row `index` of `cycle`: the summary
/// `0x84f2 {str1 = the cycle's name, str2 = 0x6b71 {num1 = rank}, num1 =
/// score}` and each member name as a literal (`8, 7`). `None` when the
/// summary does not encode; a member that does not is left out.
fn tip_texts(cycle: u8, index: u8, r: &FeatRow) -> Option<(WireText, Vec<WireText>)> {
    use eden_client::guild_window::{Arg, coded, coded_wire, strip_final};
    let cycle_name = CYCLE_TEXTS.get(usize::from(cycle)).copied()?;
    let rank = coded(
        RANK_TEXT,
        &[(1, Arg::Num(u32::from(index).saturating_add(1)))],
    )?;
    let summary = coded_wire(
        SUMMARY_TEXT,
        &[
            (10, Arg::Table(cycle_name)),
            (11, Arg::Coded(strip_final(&rank))),
            (1, Arg::Num(r.score)),
        ],
    )?;
    let members = r
        .members
        .iter()
        .take(MAX_MEMBERS)
        .filter_map(|m| {
            let end = m.iter().position(|&u| u == 0).unwrap_or(m.len());
            coded_wire(LITERAL_TEXT, &[(7, Arg::Literal(m.get(..end)?))])
        })
        .collect();
    Some((summary, members))
}

impl FeatBoardHost {
    /// The current map's name (the detail frame's mission line).
    pub(crate) fn set_mission_name(&mut self, name: Option<u32>) {
        self.mission_name = name;
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// One item-feed message.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        match m {
            &ItemMessage::InteractUi { agent, kind, flags } if kind == INTERACT_FEAT => {
                // A feat past the client's list is ignored.
                let Some(feat) = u16::try_from(flags)
                    .ok()
                    .filter(|&f| feat_data(f).is_some())
                else {
                    return;
                };
                if self.npc != Some(agent) {
                    self.npc_name = None;
                    self.released.extend(self.title.take());
                }
                self.npc = Some(agent);
                self.open = Some(feat);
            }
            ItemMessage::Mission(MissionMessage::FeatEntry {
                feat,
                bytes,
                value,
                name,
                entries,
            }) => {
                let members: Vec<Vec<u16>> = entries.iter().map(|e| e.0.clone()).collect();
                self.table.add(
                    *feat,
                    bytes[1],
                    bytes[2],
                    row(*bytes, *value, &name.0, &members),
                );
            }
            &ItemMessage::Mission(MissionMessage::FeatFinalize { feat, flag }) => {
                let now = self.now_ms();
                if self.table.finalize(feat, flag, now) {
                    self.refreshed(feat, flag);
                }
            }
            _ => {}
        }
    }

    /// The board's feat's page again.
    fn refreshed(&mut self, feat: u16, cycle: u8) {
        if self.window.is_some()
            && feat == self.feat
            && let Some(d) = self.dirty.get_mut(usize::from(cycle))
        {
            *d = true;
        }
    }

    /// The mission reset; the map change destroys the game view's children,
    /// so the board closes too (at the next frame).
    pub(crate) fn map_loaded(&mut self) {
        self.table.clear();
        self.open = None;
        self.map_closed = true;
    }

    /// The NPC's coded name from the world, asked while it is not known.
    pub(crate) fn name_npc(&mut self, coded_name: impl FnOnce(u32) -> Option<WireText>) {
        if self.npc_name.is_none()
            && let Some(agent) = self.npc
        {
            self.npc_name = coded_name(agent);
        }
    }

    /// The `CtoS 141`s since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }

    /// Asks for the board's feat's cycle, the refresh timer restarted.
    fn request(&mut self, cycle: u8) {
        let now = self.now_ms();
        match self.table.request(self.feat, cycle, now) {
            Request::Send => self.orders.push(GameOrder::FeatRequest {
                feat: self.feat,
                cycle,
            }),
            Request::Cached => self.refreshed(self.feat, cycle),
        }
        self.asked = Some(Instant::now());
    }

    /// A notify on the board; `true` when it took it.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(window) = self.window.as_mut() else {
            return false;
        };
        match window.notify(tree, n) {
            FeatBoardNotify::Pass(_) => false,
            FeatBoardNotify::Consumed => true,
            FeatBoardNotify::Cycle(cycle) => {
                self.request(cycle);
                true
            }
            FeatBoardNotify::Closed => {
                self.close(tree);
                true
            }
        }
    }

    fn close(&mut self, tree: &mut Tree) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
        for page in &mut self.handles {
            self.released.extend(page.drain(..).map(|(_, h)| h));
        }
        self.released.extend(self.title.take());
        self.npc = None;
        self.npc_name = None;
        self.dirty = [false; CYCLES];
    }

    /// Each frame: shows the board when asked, keeps the active cycle asked
    /// for, and projects the refreshed pages.
    pub(crate) fn frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        if std::mem::take(&mut self.map_closed) {
            self.close(tree);
        }
        release_all(service, self.released.drain(..));
        if let Some(feat) = self.open.take()
            && let Some(data) = feat_data(feat)
        {
            match self.window.as_ref() {
                Some(w) => w.set_description(tree, data.text),
                None => self.window = Some(FeatBoardWindow::open(tree, None, data.text)),
            }
            if feat != self.feat {
                self.dirty = [true; CYCLES];
            }
            self.feat = feat;
            let cycle = self.window.as_ref().map_or(0, FeatBoardWindow::cycle);
            self.request(cycle);
        } else if let Some(w) = self.window.as_ref()
            && self
                .asked
                .is_none_or(|t| t.elapsed() >= Duration::from_secs_f32(REFRESH_SECS))
        {
            let cycle = w.cycle();
            self.request(cycle);
        }
        let Some(w) = self.window.as_ref() else {
            return;
        };
        w.measure(tree);
        if self.title.is_none()
            && let Some(name) = self.npc_name.clone()
        {
            let h = service.submit_wire(name);
            w.set_title(tree, StringKey::Wire(h));
            self.title = Some(h);
        }
        let dirty = std::mem::take(&mut self.dirty);
        for (cycle, _) in dirty.iter().enumerate().filter(|(_, d)| **d) {
            self.project(tree, service, cycle);
        }
        if let (Some(row), Some(w)) = (self.shot_hover.take(), self.window.as_ref()) {
            w.hover_row(tree, 0, row);
        }
    }

    /// The page's list cleared and filled from the table.
    fn project(&mut self, tree: &mut Tree, service: &mut StringService, cycle: usize) {
        let (Some(w), Ok(c), Some(page)) = (
            self.window.as_mut(),
            u8::try_from(cycle),
            self.handles.get_mut(cycle),
        ) else {
            return;
        };
        let mut stale = std::mem::take(page);
        // `text`'s key: the last projection's handle for an equal text, else
        // a new one.
        let mut submit = |text: WireText| {
            let h = match stale.iter().position(|(t, _)| *t == text) {
                Some(at) => stale.remove(at).1,
                None => service.submit_wire(text.clone()),
            };
            page.push((text, h));
            StringKey::Wire(h)
        };
        let mission = self.mission_name.map(StringKey::Id);
        let mut rows = Vec::new();
        for (i, r) in self.table.rows(self.feat, c).enumerate() {
            let (Ok(index), Some(text)) = (
                u8::try_from(i),
                wire_name(&r.name).or_else(|| player_name(&r.name)),
            ) else {
                continue;
            };
            let name = submit(text);
            let tip = (r.kind != 0).then(|| tip_texts(c, index, r)).flatten().map(
                |(summary, members)| FeatTipView {
                    mission,
                    summary: submit(summary),
                    members: members.into_iter().map(&mut submit).collect(),
                },
            );
            rows.push(FeatRowView {
                index,
                score: r.score,
                name,
                tip,
            });
        }
        w.set_rows(tree, c, &rows);
        for (_, h) in stale {
            service.release(h);
        }
    }

    /// The shot page: [`SHOT_ROWS`] invented teams on feat [`SHOT_FEAT`]'s
    /// first cycle, the batch fresh (shown from the cache, nothing sent).
    pub(crate) fn open_shot(&mut self) {
        for i in 0..SHOT_ROWS {
            let place = u32::from(i).saturating_add(1);
            let name: Vec<u16> = format!("Team {place:02}").encode_utf16().collect();
            let score = 9_000_u32.saturating_sub(u32::from(i).saturating_mul(250));
            // Every row a party (type 1) of 8, so each has its tip.
            let members: Vec<Vec<u16>> = (1..=MAX_MEMBERS)
                .map(|m| format!("Member {place}-{m}").encode_utf16().collect())
                .collect();
            self.table
                .add(SHOT_FEAT, 0, i, row([1, 0, i], score, &name, &members));
        }
        let now = self.now_ms();
        self.table.finalize(SHOT_FEAT, 0, now);
        self.open = Some(SHOT_FEAT);
        self.shot_hover = Some(SHOT_HOVER_ROW);
        // The tip's mission line: the feat's own map.
        self.mission_name = feat_data(SHOT_FEAT)
            .and_then(|f| u16::try_from(f.map).ok())
            .and_then(|m| eden_base::game_tables::exe_tables().0.name_id(m));
    }

    /// Any shot page: the shot board goes.
    pub(crate) fn close_shot(&mut self, tree: &mut Tree) {
        self.close(tree);
        self.table.clear();
        self.open = None;
        self.mission_name = None;
    }

    /// The measured pass: the description's wrapped height, the tabs.
    pub(crate) fn measure(&self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = self.window.as_ref() {
            w.measure_text(tree, res);
        }
    }

    /// Whether the board is up (tests).
    #[cfg(test)]
    pub(crate) fn is_open(&self) -> bool {
        self.window.is_some()
    }
}

#[cfg(test)]
mod tests;

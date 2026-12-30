//! The in-game chat window (the chat frame).
//!
//! The window is placed by `[GmView]` `Chat` (`0,490 550x200`, locks `lb`, min `520x89`); an inner
//! frame holds `EditMessage`, `Filters`, `Log` and `Tabs`, placed by `[GmChat]` and
//! `[GmChat-MessageOnly]` (the name edit exists only on the whisper tab's layout and is not built
//! here).
//!
//! - **`Filters`**: six check boxes, the i-th filtering [`FILTER_ROWS`]`[i]`'s channel, each a
//!   sixth of the row; checked = shown.
//! - **`Log`**: [`ChatLogView`], the model's shown rows.
//! - **`Tabs`**: six page tabs in [`TAB_ROWS`] order; a click selects the send channel. Observing
//!   and having no guild shut some ([`ChatWindow::set_gate`]): greyed, and no key starts a
//!   message there.
//! - **`EditMessage`**: an edit box capped at `0x79` units. Enter hands
//!   its line to the caller ([`ChatWindow::take_sent`]), who composes and
//!   sends it (`CtoS 100`).
//!
//! - **The state** ([`ChatState`]): `BtnStateSwitch` (placed by `[GmChat]` on the window) toggles
//!   closed ↔ open; open draws a translucent box over the window, closed shows the log alone
//!   ([`shown`]); the `{6,4,6,4}` client border holds in every state, so the log stays put.
//!
//! On the desktop layout a click opens to state 1; state 3 belongs to the mobile
//! layout. The filters are unskinned check boxes ([`CheckBox`]). The tabs are stock
//! page buttons (art 134721/134722); the page body is the chat's own ([`PAGE_BODY_ART`]).
//!
//! The window's place is saved ([`PREF_WINDOW`]). Not built: the layer change of states 3/4.

use eden_client::chat::channel::{FILTER_ROWS, TAB_ROWS, TabGate, available_tab};
use eden_client::chat::sent::{RecentWhispers, SentLog};
use eden_client::chat::{ChatModel, ChatTab, CommType};
use eden_client::ui_forms::{UiForm, UiForms};
use eden_client::ui_strings::StringKey;

use super::forms::{self, NoSuchForm, SafeZone};
use super::layout::{FramePosition, frame_flags};
use super::skin;
use super::text::LabelText;
use super::widgets::check_box::CheckBox;
use super::widgets::edit_box::{self, EditBox, EditStyle};
use super::widgets::tab::Tab;
use super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource,
    Tree, UiSound, Unit,
};

pub mod keys;
mod links;
mod log;
mod state;
mod suggest;

pub use links::{TemplateLink, WebLink};
pub use log::{ChatLogView, PlayerName};
pub use state::{BORDER_ART, BUTTON_ART, CLIENT_BORDER, ChatState, Shown, shown};
use state::{ChatFrame, StateSwitch};

#[cfg(test)]
mod tests;

/// The forms the window is placed by.
pub mod form {
    /// The HUD section; the window is its `Chat` control.
    pub const VIEW: &str = "GmView";
    /// The window's control in [`VIEW`].
    pub const WINDOW: &str = "Chat";
    /// The inner frame's children.
    pub const CHAT: &str = "GmChat";
    /// The message edit on every tab but the whisper tab.
    pub const MESSAGE_ONLY: &str = "GmChat-MessageOnly";
    /// The whisper tab's name and message edits (the inner frame is re-placed from the tab's form).
    pub const NAME_AND_MESSAGE: &str = "GmChat-NameAndMessage";
}

/// The frames' codes and names.
pub mod code {
    /// `BtnStateSwitch`, on the window itself.
    pub const STATE_SWITCH: u32 = 0;
    /// The inner frame.
    pub const INNER: u32 = 1;
    /// `EditMessage`.
    pub const EDIT_MESSAGE: u32 = 2;
    /// `EditName`: the whisper target.
    pub const EDIT_NAME: u32 = 3;
    /// `Filters`.
    pub const FILTERS: u32 = 4;
    /// `Log`.
    pub const LOG: u32 = 5;
    /// `Tabs`.
    pub const TABS: u32 = 6;
}

/// The chat's saved window row in normal play (observer mode's is not built).
pub const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x04);

/// `EditMessage`'s cap off the whisper tab: `0x79` units.
pub const MESSAGE_MAX_UNITS: u32 = 0x79;
/// `EditName`'s cap: `0x14` units.
pub const NAME_MAX_UNITS: u32 = 0x14;
/// `EditName`'s style: it capitalises each word.
pub const NAME_EDIT_STYLE: u32 = 0x892_e000;

/// The tab strip's metrics: the first tab [`TAB_STRIP_X`] in, each [`TAB_HEIGHT`] tall, from the
/// control's top.
pub const TAB_STRIP_X: Unit = 8.0;
/// See [`TAB_STRIP_X`].
pub const TAB_HEIGHT: Unit = 26.0;

/// The chat page's body art: image 134756 (`{32, 32}`) with a zero client border, in place of the
/// stock page's 134720 with border `{8, 8, 8, 12}`.
pub const PAGE_BODY_ART: u32 = 134_756;
/// The page body's top inside `Tabs`: a page is sized `W × (H − 26 + 2)` from the bottom (y-up):
/// the tab height less the 2 of overlap.
pub const PAGE_BODY_TOP: Unit = TAB_HEIGHT - 2.0;

/// `Tabs`: the selected page's body ([`PAGE_BODY_ART`]) under the tab buttons. Assumed: drawn under
/// `EditMessage`, the body always.
#[derive(Debug, Default)]
struct ChatTabs;

impl Control for ChatTabs {
    fn kind(&self) -> &'static str {
        "chat_tabs"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let body = Rect::new(
            r.x,
            r.y + PAGE_BODY_TOP,
            r.w,
            (r.h - PAGE_BODY_TOP).max(0.0),
        );
        if body.h > 0.0 {
            skin::nine_slice(
                out,
                res,
                PAGE_BODY_ART,
                body,
                view.scale,
                [255; 4],
                Blend::Alpha,
            );
        }
    }
}

/// The chat's frame: a container that draws nothing (module docs); the
/// inner one also carries the log's sounds ([`ChatWindow::play`]).
#[derive(Debug, Default)]
struct ChatContainer {
    sounds: Vec<UiSound>,
}

impl Control for ChatContainer {
    fn kind(&self) -> &'static str {
        "chat"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }
}

/// What a click in the window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatEvent {
    /// A `Filters` box: `comm`'s rows hidden (`true`) or shown.
    Filter {
        /// The channel.
        comm: CommType,
        /// Hidden.
        filtered: bool,
    },
    /// A tab: the send channel.
    Tab(ChatTab),
    /// `BtnStateSwitch`: the window went to this state (save it as the
    /// `ChatState` pref).
    State(ChatState),
}

/// The open window's frames.
#[derive(Debug, PartialEq)]
pub struct ChatWindow {
    /// The window.
    pub window: FrameId,
    /// The inner frame (code 1).
    pub inner: FrameId,
    /// The log.
    pub log: FrameId,
    /// The filter row and its six boxes, in [`FILTER_ROWS`] order.
    pub filters: (FrameId, [FrameId; 6]),
    /// The tab strip and its six tabs, in [`TAB_ROWS`] order.
    pub tabs: (FrameId, [FrameId; 6]),
    /// `EditMessage`.
    pub edit: FrameId,
    /// `EditName` (whisper tab only).
    pub name: FrameId,
    /// `BtnStateSwitch` (code 0).
    pub button: FrameId,
    /// The message-only placement, and the whisper tab's (when the forms
    /// file has `[GmChat-NameAndMessage]`).
    placements: (UiForm, Option<UiForm>),
    /// The tabs' native widths once their labels landed ([`Self::layout_tabs`]).
    tab_widths: Option<[Unit; 6]>,
    /// The selected tab.
    tab: ChatTab,
    /// What shuts tabs now.
    gate: TabGate,
    /// The window's state.
    state: ChatState,
    /// The line Enter sent, until [`Self::take_sent`].
    sent: Option<SentLine>,
    /// The chat edit's sent log, the arrow keys' recall
    /// (`eden_client::chat::sent`).
    sent_log: SentLog,
    /// The chat edit's whisper senders, the reply key's name.
    whispers: RecentWhispers,
    /// The command suggestions under the message edit.
    suggest: suggest::Suggest,
}

/// A line the message edit sent: its tab and the typed units. The units are
/// the player's: `Debug` prints the tab only.
#[derive(Clone, PartialEq, Eq)]
pub struct SentLine {
    /// The send tab.
    pub tab: ChatTab,
    /// The typed units, as the edit held them.
    pub typed: Vec<u16>,
    /// `EditName`'s units on the whisper tab (empty elsewhere).
    pub name: Vec<u16>,
}

impl std::fmt::Debug for SentLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SentLine")
            .field("tab", &self.tab)
            .finish_non_exhaustive()
    }
}

/// Every edge: a child that keeps its distances as the window resizes.
const ALL_EDGES: u32 =
    frame_flags::LEFT | frame_flags::TOP | frame_flags::RIGHT | frame_flags::BOTTOM;

fn add(
    tree: &mut Tree,
    parent: FrameId,
    control: Box<dyn Control>,
    code: u32,
    name: &'static str,
) -> FrameId {
    let id = tree.add_anchored(parent, FrameSpec::new(Rect::default(), control), ALL_EDGES);
    tree.set_identity(id, Some(code), Some(name));
    id
}

/// The tabs over one strip: each tab its native width from the strip's left, no gap; when they
/// overflow, each is capped at an equal share of the strip (so one row always fits).
fn tab_cells(strip: Rect, widths: &[Unit]) -> Vec<Rect> {
    let total: Unit = widths.iter().sum();
    let count = u16::try_from(widths.len()).map_or(1.0, f32::from).max(1.0);
    let cap = if total > strip.w {
        strip.w / count
    } else {
        Unit::INFINITY
    };
    let mut x = strip.x;
    widths
        .iter()
        .map(|&w| {
            let w = w.min(cap);
            let cell = Rect::new(x, strip.y, w, strip.h);
            x += w;
            cell
        })
        .collect()
}

/// `n` equal cells across `rect` (the `Filters` row; the tabs until their labels landed).
fn cells(rect: Rect, n: usize) -> impl Iterator<Item = Rect> {
    let count = u16::try_from(n).map_or(1.0, f32::from).max(1.0);
    let w = rect.w / count;
    (0..n).map(move |i| {
        let at = u16::try_from(i).map_or(0.0, f32::from);
        Rect::new(rect.x + at * w, rect.y, w, rect.h)
    })
}

impl ChatWindow {
    /// Opens the window on `tree`'s root, placed by the forms file.
    ///
    /// # Errors
    ///
    /// [`NoSuchForm`] when the forms file lacks `[GmView]`'s `Chat`,
    /// `[GmChat]` or `[GmChat-MessageOnly]`.
    #[allow(clippy::too_many_lines, reason = "one frame build, child by child")]
    pub fn open(tree: &mut Tree, forms: &UiForms) -> Result<Self, NoSuchForm> {
        let view = forms.form(form::VIEW).ok_or(NoSuchForm)?;
        for name in [form::CHAT, form::MESSAGE_ONLY] {
            forms.form(name).ok_or(NoSuchForm)?;
        }
        let root = tree.root();
        let spec = FrameSpec::new(Rect::default(), Box::new(ChatFrame::default()));
        let window = forms::add_form_window(tree, root, spec, view, form::WINDOW, SafeZone::NONE)
            .map_err(|_| NoSuchForm)?;
        tree.set_identity(window, None, Some(form::WINDOW));
        // Placed from its saved row, else the form's `lb` default (no clamp).
        tree.set_window_key(window, PREF_WINDOW);
        let button = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(StateSwitch::default())),
        );
        tree.set_identity(button, Some(code::STATE_SWITCH), Some("BtnStateSwitch"));
        let size = tree.content_size(window);
        let inner = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, size[0], size[1]),
                Box::new(ChatContainer::default()),
            ),
            ALL_EDGES,
        );
        tree.set_identity(inner, Some(code::INNER), None);
        // The inner
        tree.set_mouse_enabled(inner, false);
        let log = add(tree, inner, Box::new(ChatLogView::new()), code::LOG, "Log");
        let filters = add(
            tree,
            inner,
            Box::new(ChatContainer::default()),
            code::FILTERS,
            "Filters",
        );
        let tabs = add(tree, inner, Box::new(ChatTabs), code::TABS, "Tabs");
        let mut message = EditBox::new();
        message.set_max_char_count(MESSAGE_MAX_UNITS);
        let edit = add(
            tree,
            inner,
            Box::new(message),
            code::EDIT_MESSAGE,
            "EditMessage",
        );
        let mut name_edit = EditBox::new();
        name_edit.set_style(EditStyle::from_bits(NAME_EDIT_STYLE));
        name_edit.set_max_char_count(NAME_MAX_UNITS);
        let name = add(
            tree,
            inner,
            Box::new(name_edit),
            code::EDIT_NAME,
            "EditName",
        );
        // Their form heights are 0: the frames' native sizes stand
        // (`edit_box::native_height`).
        let native = Rect::new(0.0, 0.0, 0.0, edit_box::native_height(tree.scale()));
        let inner_size = tree.content_size(inner);
        for id in [edit, name] {
            tree.set_position(
                id,
                FramePosition::from_rect(native, inner_size, frame_flags::LEFT | frame_flags::TOP),
            );
        }
        // Both levels take `[GmChat]`: the button on the window, the
        // rest on the inner frame.
        forms::place_form(tree, window, forms, form::CHAT, SafeZone::NONE)?;
        forms::place_form(tree, inner, forms, form::CHAT, SafeZone::NONE)?;
        let message_only = forms.form(form::MESSAGE_ONLY).ok_or(NoSuchForm)?.clone();
        let name_and_message = forms.form(form::NAME_AND_MESSAGE).cloned();
        forms::bind_children(tree, inner, &message_only, SafeZone::NONE);
        let boxes = FILTER_ROWS.map(|row| {
            let cb = CheckBox::new(
                LabelText::client(row.label),
                TextSource::Authored(row.label),
                true,
            );
            tree.add_anchored(
                filters,
                FrameSpec::new(Rect::default(), Box::new(cb)),
                frame_flags::LEFT | frame_flags::TOP,
            )
        });
        let first = ChatTab::All;
        let pages = TAB_ROWS.map(|row| {
            let tab = Tab::new(
                LabelText::client(row.label),
                TextSource::Authored(row.label),
                row.tab == first,
            );
            tree.add_anchored(
                tabs,
                FrameSpec::new(Rect::default(), Box::new(tab)),
                frame_flags::LEFT | frame_flags::TOP,
            )
        });
        let mut this = Self {
            window,
            inner,
            log,
            filters: (filters, boxes),
            tabs: (tabs, pages),
            edit,
            name,
            button,
            placements: (message_only, name_and_message),
            tab_widths: None,
            tab: first,
            gate: TabGate::default(),
            state: ChatState::default(),
            sent: None,
            sent_log: SentLog::default(),
            whispers: RecentWhispers::default(),
            suggest: suggest::Suggest::default(),
        };
        this.apply_state(tree);
        this.relayout(tree);
        Ok(this)
    }

    /// The window's state.
    pub fn state(&self) -> ChatState {
        self.state
    }

    /// A state change's visible half: which children show, the background and
    /// client border, the button's cell. The caller saves the pref.
    pub fn set_state(&mut self, tree: &mut Tree, state: ChatState) {
        self.state = state;
        self.apply_state(tree);
        self.relayout(tree);
    }

    fn apply_state(&self, tree: &mut Tree) {
        let state = self.state;
        let show = shown(state, self.tab == ChatTab::Whisper);
        for (id, visible) in [
            (self.filters.0, show.filters),
            (self.edit, show.edit_message),
            (self.name, show.edit_name),
            (self.tabs.0, show.tabs),
            (self.log, show.log),
        ] {
            tree.set_visible(id, visible);
        }
        if let Some(frame) = tree.control_mut::<ChatFrame>(self.window) {
            frame.full = state.is_full();
        }
        // The history shows in states 1, 3, 4, not in 0, 2.
        if let Some(log) = tree.control_mut::<ChatLogView>(self.log) {
            log.show_history(state.is_full());
        }
        if let Some(button) = tree.control_mut::<StateSwitch>(self.button) {
            button.state = Some(state);
        }
        tree.set_content_inset(self.window, CLIENT_BORDER);
    }

    /// Lays the filter boxes and tabs across their rows again (after a
    /// resize or a scale change): the boxes over the whole row, the tabs one
    /// [`TAB_HEIGHT`] strip at the control's top from [`TAB_STRIP_X`] (the
    /// rest of `Tabs` is the page area `EditMessage` sits in).
    pub fn relayout(&mut self, tree: &mut Tree) {
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let (row, ids) = self.filters;
        let size = tree.content_size(row);
        let rect = Rect::new(0.0, 0.0, size[0], size[1]);
        for (cell, &id) in cells(rect, ids.len()).zip(ids.iter()) {
            tree.set_position(id, FramePosition::from_rect(cell, size, flags));
        }
        let (row, ids) = self.tabs;
        let size = tree.content_size(row);
        let strip = Rect::new(
            TAB_STRIP_X,
            0.0,
            (size[0] - TAB_STRIP_X).max(0.0),
            TAB_HEIGHT.min(size[1]),
        );
        let laid: Vec<Rect> = match self.tab_widths {
            Some(widths) => tab_cells(strip, &widths),
            None => cells(strip, ids.len()).collect(),
        };
        for (cell, &id) in laid.into_iter().zip(ids.iter()) {
            tree.set_position(id, FramePosition::from_rect(cell, size, flags));
        }
    }

    /// The tabs at their native widths, once every label landed. Call each frame; it re-lays only
    /// on a change.
    pub fn layout_tabs(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let mut widths = [0.0; 6];
        for (w, &id) in widths.iter_mut().zip(self.tabs.1.iter()) {
            let Some(native) = tree
                .control_mut::<Tab>(id)
                .and_then(|t| t.native_width(res, &scale, id))
            else {
                return;
            };
            *w = native;
        }
        if self.tab_widths != Some(widths) {
            self.tab_widths = Some(widths);
            self.relayout(tree);
        }
    }

    /// Queues the model's sounds ([`ChatModel::take_sounds`], the whisper's
    /// The log sound) on the inner frame, for the tree's sound drain.
    pub fn play(&self, tree: &mut Tree, sounds: impl IntoIterator<Item = u32>) {
        if let Some(inner) = tree.control_mut::<ChatContainer>(self.inner) {
            inner
                .sounds
                .extend(sounds.into_iter().map(|file_id| UiSound { file_id }));
        }
    }

    /// Shows the model's rows (call after the model took new lines).
    pub fn sync(&self, tree: &mut Tree, model: &ChatModel) {
        if let Some(log) = tree.control_mut::<ChatLogView>(self.log) {
            log.set_lines(model.shown());
        }
        for (row, &id) in FILTER_ROWS.iter().zip(self.filters.1.iter()) {
            if let Some(cb) = tree.control_mut::<CheckBox>(id) {
                cb.set_checked(!model.is_filtered(row.comm));
            }
        }
    }

    /// The time now (`FILETIME`), for the rows' 18.5 s timers: call each
    /// frame ([`ChatLogView::set_now`]).
    pub fn set_now(&self, tree: &mut Tree, now: u64, zone: i64) {
        if let Some(log) = tree.control_mut::<ChatLogView>(self.log) {
            log.set_now(now);
            log.set_zone(zone);
        }
    }

    /// Pref `0x56` (`CheckChatTimestamps`): the log's rows start with their
    /// arrival time, formatted with `flags`, or not ([`ChatLogView::set_timestamps`]).
    pub fn set_timestamps(
        &self,
        tree: &mut Tree,
        flags: Option<eden_client::player_stats::TimeFlags>,
    ) {
        if let Some(log) = tree.control_mut::<ChatLogView>(self.log) {
            log.set_timestamps(flags);
        }
    }

    /// The exe's skill tables for the log's template links, asked for until
    /// the log has them ([`ChatLogView::set_template_tables`]).
    pub fn set_template_tables(
        &self,
        tree: &mut Tree,
        tables: impl FnOnce() -> Option<eden_client::skill::SkillData>,
    ) {
        if let Some(log) = tree.control_mut::<ChatLogView>(self.log)
            && !log.has_template_tables()
            && let Some(tables) = tables()
        {
            log.set_template_tables(tables);
        }
    }

    /// GWToolbox's channel colours on the log.
    pub fn set_colours(
        &self,
        tree: &mut Tree,
        colours: eden_client::qol::chat_colours::ChatColours,
    ) {
        if let Some(log) = tree.control_mut::<ChatLogView>(self.log) {
            log.set_colours(colours);
        }
    }

    /// GWToolbox's "Open web links from templates" on the log
    /// ([`ChatLogView::set_open_links`]).
    pub fn set_open_links(&self, tree: &mut Tree, open: bool) {
        if let Some(log) = tree.control_mut::<ChatLogView>(self.log) {
            log.set_open_links(open);
        }
    }

    /// GWToolbox's chat window font size on the
    /// log ([`ChatLogView::set_font_size`]).
    pub fn set_font_size(&self, tree: &mut Tree, index: usize) {
        if let Some(log) = tree.control_mut::<ChatLogView>(self.log) {
            log.set_font_size(index);
        }
    }

    /// The selected send tab.
    pub fn tab(&self) -> ChatTab {
        self.tab
    }

    /// The tabs `gate` shuts grey out, the labels that differ while observing
    /// follow it, and a selected tab now shut gives way to an open one.
    pub fn set_gate(&mut self, tree: &mut Tree, gate: TabGate) {
        if self.gate == gate {
            return;
        }
        self.gate = gate;
        for (row, &page) in TAB_ROWS.iter().zip(self.tabs.1.iter()) {
            tree.set_enabled(page, row.enabled(gate));
            if let Some(t) = tree.control_mut::<Tab>(page) {
                t.set_label_key(StringKey::Id(row.caption(gate.observing)));
            }
        }
        for (row, &id) in FILTER_ROWS.iter().zip(self.filters.1.iter()) {
            if let Some(cb) = tree.control_mut::<CheckBox>(id) {
                cb.set_client_label(StringKey::Id(row.caption(gate.observing)));
            }
        }
        let tab = available_tab(self.tab, gate);
        if tab != self.tab {
            self.select_tab(tree, tab);
        }
    }

    /// Selects the kept `tab`: All in place of a whisper to nobody, and an
    /// open tab in place of a shut one.
    pub fn restore_tab(&mut self, tree: &mut Tree, tab: ChatTab) {
        let nobody = tab == ChatTab::Whisper && self.name_units(tree).is_empty();
        let wanted = if nobody { ChatTab::All } else { tab };
        let tab = available_tab(wanted, self.gate);
        if tab != self.tab {
            self.select_tab(tree, tab);
        }
    }

    /// The whisper target typed in `EditName` (a keep across worlds).
    pub fn whisper_name(&self, tree: &mut Tree) -> Vec<u16> {
        self.name_units(tree)
    }

    /// A kept whisper target.
    pub fn set_whisper_name(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = tree.control_mut::<EditBox>(self.name) {
            e.set_text(units);
        }
    }

    /// The line Enter sent since the last call, for the caller to compose
    /// and send (the message send, [`Self::edit_key`]).
    pub fn take_sent(&mut self) -> Option<SentLine> {
        self.sent.take()
    }

    /// The sent log (a keep across worlds).
    pub const fn sent_log(&self) -> &SentLog {
        &self.sent_log
    }

    /// A kept sent log, none recalled.
    pub fn set_sent_log(&mut self, log: SentLog) {
        self.sent_log = log;
        self.sent_log.reset();
    }

    /// An incoming whisper's (`AtoC 12`) sender becomes the reply name.
    pub fn add_whisper(&mut self, sender: &[u16]) {
        self.whispers.add(sender);
    }

    /// The whisper senders (a keep across worlds).
    pub const fn whispers(&self) -> &RecentWhispers {
        &self.whispers
    }

    /// Kept whisper senders.
    pub fn set_whispers(&mut self, whispers: RecentWhispers) {
        self.whispers = whispers;
    }

    /// The message edit's typed, unsent units (saved when the chat goes, put back when it returns).
    pub fn draft(&self, tree: &mut Tree) -> Vec<u16> {
        tree.control_mut::<EditBox>(self.edit)
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// Puts a kept fragment back in the message edit, the caret at its end.
    pub fn set_draft(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = tree.control_mut::<EditBox>(self.edit) {
            e.set_text(units);
        }
    }

    /// What `notify` asks for, if it is the window's: a filter box toggled,
    /// or a tab chosen (the other tabs are unchecked here, the parent's job
    /// for page tabs).
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> Option<ChatEvent> {
        if notify == Notify::Activated(self.button) {
            // The desktop layout opens to state 1 (module docs).
            let next = self.state.toggled(false);
            self.set_state(tree, next);
            return Some(ChatEvent::State(next));
        }
        if notify == Notify::Activated(self.log) {
            // A row's name anchor: a whisper starts; a double click's second press targets the
            // player instead, which the host takes ([`Self::take_target_name`]).
            let log = tree.control_mut::<ChatLogView>(self.log)?;
            let name = log.take_clicked_name()?;
            let before = self.state;
            self.start_whisper(tree, name.units());
            return Some(if self.state == before {
                ChatEvent::Tab(ChatTab::Whisper)
            } else {
                ChatEvent::State(self.state)
            });
        }
        if self.suggest_picked(tree, notify) {
            return None;
        }
        let (Notify::CheckedOn(id) | Notify::CheckedOff(id)) = notify else {
            return None;
        };
        if let Some(i) = self.filters.1.iter().position(|&f| f == id) {
            let comm = FILTER_ROWS.get(i)?.comm;
            return Some(ChatEvent::Filter {
                comm,
                filtered: matches!(notify, Notify::CheckedOff(_)),
            });
        }
        let i = self.tabs.1.iter().position(|&t| t == id)?;
        let tab = TAB_ROWS.get(i)?.tab;
        self.select_tab(tree, tab);
        Some(ChatEvent::Tab(tab))
    }

    /// The web link a click on the log took (after [`Self::on_notify`]
    /// saw the log's `Activated`), for the browser; taken once.
    pub fn take_clicked_link(&self, tree: &mut Tree) -> Option<WebLink> {
        tree.control_mut::<ChatLogView>(self.log)?
            .take_clicked_link()
    }

    /// The sender's name a double click on the log targeted (after
    /// [`Self::on_notify`]), for the player lookup; taken once.
    pub fn take_target_name(&self, tree: &mut Tree) -> Option<PlayerName> {
        tree.control_mut::<ChatLogView>(self.log)?
            .take_target_name()
    }

    /// The template link a click on the log took (after
    /// [`Self::on_notify`]), for the templates Code dialog; taken once.
    pub fn take_clicked_template(&self, tree: &mut Tree) -> Option<TemplateLink> {
        tree.control_mut::<ChatLogView>(self.log)?
            .take_clicked_template()
    }

    /// `tab` becomes the send tab: its page checked, the others not.
    fn select_tab(&mut self, tree: &mut Tree, tab: ChatTab) {
        for (row, &page) in TAB_ROWS.iter().zip(self.tabs.1.iter()) {
            if let Some(t) = tree.control_mut::<Tab>(page) {
                t.set_checked(row.tab == tab);
            }
        }
        let whisper = |t: ChatTab| t == ChatTab::Whisper;
        let relayout = whisper(self.tab) != whisper(tab);
        self.tab = tab;
        if relayout {
            // The inner frame is re-placed from the tab's form; without `[GmChat-NameAndMessage]`
            // the message-only one.
            let (message_only, name_and_message) = &self.placements;
            let placement = name_and_message
                .as_ref()
                .filter(|_| whisper(tab))
                .unwrap_or(message_only);
            forms::bind_children(tree, self.inner, placement, SafeZone::NONE);
            self.apply_state(tree);
        }
    }

    /// The log's frame size, frame units.
    pub fn log_size(&self, tree: &Tree) -> [Unit; 2] {
        tree.content_size(self.log)
    }

    /// Closes the window: its frames drop now, the edit buffer with them.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

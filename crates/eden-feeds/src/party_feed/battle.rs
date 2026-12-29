//! The battle guide's host (`eden_ui::game::battle_guide`): keeps the battle
//! list and the registration (`eden_client::party::battle`) from the link's
//! messages, shows the guide to the leader of a registered party and sends
//! its answers: a battle picked (`CtoS 164`) or the withdrawal (`CtoS 153`).
//!
//! The guide shows while the party is registered, does not wait to go
//! somewhere, the player leads it and no answer is out. So it opens on `441`,
//! goes with a pick or a withdrawal, and comes back when the server refuses
//! one or the wait ends (`473`) with the party still registered.
//!
//! A refused pick, of a battle or of a mission, is a message box for the
//! leader (`483`, `484`); a refused registration or withdrawal is a chat line
//! (`440`).
//!
//! The party window's mission button in a guild hall registers (`CtoS 152`)
//! and withdraws; so does the entry warning's Yes (`485`).
//!
//! A tournament's row registers the guild for it, or withdraws it. Both are
//! `CtoS 164` too, and go out only with the Yes of a box that asks first. The
//! box goes with its row; nothing is remembered or sent again.
//!
//! The client asks before a withdrawal only; a registration, which costs the
//! guild tokens, goes out with one press there. Here the box shows the row's
//! own text with the cost. In both boxes Yes can be pressed only
//! [`READING_TIME`] after the text is there, Enter is not Yes, and nothing
//! under the box takes a press.
//!
//! The client leaves a refused pick without the guide, and hides the button of
//! a registered party. Here the guide comes back and the button stays as
//! "Cancel", also while an answer is out, so a registered party can always
//! withdraw. The guide goes when the player no longer leads.

use crate::wire_release::release_all;
use std::time::{Duration, Instant};

use eden_client::agent_text::names::naming;
use eden_client::auto_tourn::{TournBook, tickets};
use eden_client::game_order::{SELECT_BATTLE_UNITS, WireText as OrderText};
use eden_client::guild_window::{Arg, coded, seal};
use eden_client::party::battle::{
    Battle, BattleChange, BattleUpdate, Battles, ERROR_STATE, KIND_SCRIMMAGE, KIND_TOURNAMENT,
    KIND_TOURNAMENT_WITHDRAW, NO_WITHDRAWAL_TICKET, party_error_text,
};
use eden_client::session::flow::PartyCommand;
use eden_client::ui_strings::{StringKey, StringService, WireHandle, WireText};
use eden_link::game::MiscMessage;
use eden_ui::game::battle_guide::{BattleGuide, GuideNotify, GuideRow, row_texts, text};
use eden_ui::game::dlg_msg::{ERROR_BUTTON, MsgBox, SLOT_NO, SLOT_YES};
use eden_ui::game::party::mission::is_guild_battle;
use eden_ui::game::{Notify, Resources, Tree};

use super::{InviteDebounce, PartyHost};

/// The chat lines kept until taken, at most.
const MAX_LINES: usize = 8;
/// The errors whose text has numbers Eden does not fill.
const NUMBERED_ERRORS: [u8; 2] = [0x30, 0x45];
/// "%str1% is selecting a battle": the leader's name.
const SELECTING_TEXT: u32 = 0xe9ba;
/// How long a question's text is there before its Yes can be pressed: the
/// rest of a double or triple click on the row must not answer it.
const READING_TIME: Duration = Duration::from_millis(500);
/// A question's buttons: "Yes", "No".
const QUESTION_BUTTONS: [(u32, u32); 2] = [(SLOT_YES, 0x19), (SLOT_NO, 0x1a)];

/// A refused pick's text.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Refusal {
    /// A party error's.
    Text(u32),
    /// The server's own.
    Coded(Vec<u16>),
}

/// What a tournament's row and its question say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Terms {
    /// The tournament's name.
    name: u32,
    /// What it costs, of which ticket type.
    cost: u32,
    ticket: u32,
    /// The qualifier points the guild needs.
    points: u32,
}

/// A battle with a row, and its tournament's terms.
#[derive(Clone, PartialEq, Eq)]
struct Listed {
    battle: Battle,
    terms: Option<Terms>,
}

/// The box that asks before a tournament's pick.
struct Question {
    shown: MsgBox,
    handle: WireHandle,
    /// What it asks about, as it was then.
    about: Listed,
    /// Since when its text is there.
    readable: Option<Instant>,
    /// Yes can be pressed.
    ready: bool,
}

/// The registration and the guide.
#[derive(Default)]
pub(super) struct BattleHost {
    battles: Battles,
    window: Option<BattleGuide>,
    /// The rows' coded strings.
    handles: Vec<WireHandle>,
    /// The battles the rows were made from.
    listed: Vec<Listed>,
    /// The list changed since the window's rows were made.
    stale: bool,
    /// The tournaments' revision the rows were made at.
    book: u32,
    /// The tournament's row that was accepted, to be asked about.
    ask: Option<u8>,
    question: Option<Question>,
    /// The tournament to show in its own window.
    tournament: Option<u32>,
    /// The tournament to enter once the party is registered.
    entering: Option<u32>,
    /// The party window's Cancel during a wait to go somewhere.
    cancel_wait: bool,
    /// The kind last picked and the recipient last typed.
    kind: Option<u8>,
    name: Vec<u16>,
    /// Coded lines for the chat.
    lines: Vec<Vec<u16>>,
    /// A refused pick to show, and the box that shows the last one with its
    /// text's handle.
    refusal: Option<Refusal>,
    refused: Option<(MsgBox, Option<WireHandle>)>,
    /// Handles of boxes that went.
    old: Vec<WireHandle>,
    /// The last withdrawal by the button.
    pressed: InviteDebounce,
    /// The others' status line, with the leader's name it is for.
    status: Option<(WireText, WireHandle)>,
}

impl std::fmt::Debug for BattleHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The names stay out.
        f.debug_struct("BattleHost")
            .field("registered", &self.battles.registered())
            .field("open", &self.window.is_some())
            .finish_non_exhaustive()
    }
}

/// The text of party error `code`.
fn error(code: u8) -> u32 {
    party_error_text(if NUMBERED_ERRORS.contains(&code) {
        ERROR_STATE
    } else {
        code
    })
}

/// `m` as the battle state's input.
fn update(m: &MiscMessage) -> Option<BattleUpdate> {
    Some(match m {
        MiscMessage::BattleListEntry { entry, add } => BattleUpdate::Entry {
            battle: Battle {
                id: entry.id,
                kind: entry.kind,
                name: entry
                    .name
                    .0
                    .iter()
                    .copied()
                    .take_while(|&u| u != 0)
                    .collect(),
                party_size: entry.values.1,
                tournament: entry.values.2,
            },
            shown: *add,
        },
        MiscMessage::BattleListClear => BattleUpdate::Clear,
        MiscMessage::BattleListFinalize => BattleUpdate::Finalize,
        MiscMessage::BattleListRemove { id } => BattleUpdate::Remove(*id),
        MiscMessage::BattleRegisterError { code } => BattleUpdate::RegisterError(*code),
        MiscMessage::BattleRegistered => BattleUpdate::Registered,
        MiscMessage::BattleUnregistered => BattleUpdate::Unregistered,
        MiscMessage::SelectError { .. } | MiscMessage::SelectMessage { .. } => {
            BattleUpdate::SelectAnswered
        }
        _ => return None,
    })
}

/// The battles with a row, in the guide's order.
fn listing(battles: &Battles, book: &TournBook) -> Vec<Listed> {
    let terms = |id| {
        let e = book.tournament(id)?;
        Some(Terms {
            name: e.name_id(),
            cost: e.cost(),
            ticket: e.ticket(),
            points: e.qualifier(),
        })
    };
    let rows = battles.sorted(book).into_iter();
    rows.map(|b| Listed {
        battle: b.clone(),
        terms: terms(b.tournament),
    })
    .collect()
}

/// What registering costs, as the row and the question tell it.
fn cost_text(terms: &Terms) -> Option<WireText> {
    let [_, desc] = row_texts(KIND_TOURNAMENT)?;
    let ticket = usize::try_from(terms.ticket).ok()?;
    let args = [
        (1, Arg::Num(terms.cost)),
        (10, Arg::Table(*tickets().get(ticket)?)),
        (2, Arg::Num(terms.points)),
    ];
    seal(coded(desc, &args)?)
}

/// The question before `about` is picked; `None` for a battle that is no
/// tournament or has no terms.
fn question_text(about: &Listed) -> Option<WireText> {
    let terms = about.terms.as_ref()?;
    match about.battle.kind {
        KIND_TOURNAMENT => cost_text(terms),
        KIND_TOURNAMENT_WITHDRAW => {
            seal(coded(text::ASK_WITHDRAW, &[(10, Arg::Table(terms.name))])?)
        }
        _ => None,
    }
}

/// A battle's title and description; the units of the ones that name the
/// other side or a tournament are kept by `service` under `handles`. `None`
/// for a kind a guild hall has no text for, a name that is no text, or a
/// tournament without its terms.
fn row(
    listed: &Listed,
    service: &mut StringService,
    handles: &mut Vec<WireHandle>,
) -> Option<GuideRow> {
    let Listed { battle, terms } = listed;
    let [title, desc] = row_texts(battle.kind)?;
    let mut key = |text| {
        let handle = service.submit_wire(text);
        handles.push(handle);
        StringKey::Wire(handle)
    };
    let mut locked = false;
    let (title, desc) = if [KIND_TOURNAMENT, KIND_TOURNAMENT_WITHDRAW].contains(&battle.kind) {
        let terms = terms.as_ref()?;
        let title = seal(coded(title, &[(10, Arg::Table(terms.name))])?)?;
        if battle.kind == KIND_TOURNAMENT {
            let desc = cost_text(terms)?;
            (key(title), key(desc))
        } else {
            locked = terms.ticket == NO_WITHDRAWAL_TICKET;
            (key(title), StringKey::Id(desc))
        }
    } else if battle.name.is_empty() {
        (StringKey::Id(title), StringKey::Id(desc))
    } else {
        let name = (7, Arg::Literal(battle.name.as_slice()));
        let size = (1, Arg::Num(u32::from(battle.party_size)));
        let title = seal(coded(title, &[name])?)?;
        let desc = if battle.kind == KIND_SCRIMMAGE {
            coded(desc, &[name, size])
        } else {
            coded(desc, &[name])
        };
        let desc = seal(desc?)?;
        (key(title), key(desc))
    };
    Some(GuideRow {
        id: battle.id,
        kind: battle.kind,
        title,
        desc,
        locked,
    })
}

impl PartyHost {
    /// The party is registered for a battle.
    pub(super) const fn battle_registered(&self) -> bool {
        self.battle.battles.registered()
    }

    /// The party can't change: it is registered, or waits to go somewhere.
    pub(super) const fn party_locked(&self) -> bool {
        self.battle.battles.locked()
    }

    /// The mission button while the party waits to go somewhere: the wait is
    /// cancelled. `false` when it doesn't wait.
    pub(super) const fn wait_click(&mut self) -> bool {
        self.battle.cancel_wait |= self.battle.battles.redirecting();
        self.battle.cancel_wait
    }

    /// The mission button is a guild hall's "Guild Battle".
    pub(super) fn guild_battle(&self) -> bool {
        self.mission
            .is_some_and(|(kind, flags)| is_guild_battle(kind, flags))
    }

    /// The "Guild Battle" button is enabled: always to withdraw, else not
    /// greyed by the profile and no registration out.
    pub(super) const fn battle_enabled(&self) -> bool {
        self.battle.battles.registered()
            || !(self.mission_blocked || self.battle.battles.registering())
    }

    /// The "Guild Battle" button: registers, or withdraws a registered party
    /// (at most once a second: it does not wait for the answer).
    pub(super) fn battle_click(&mut self) {
        eden_base::report(&format_args!(
            "guild battle: pressed, enabled {}, leader {:?}",
            self.battle_enabled(),
            self.table.leader()
        ));
        if !self.battle_enabled() {
            return;
        }
        let leader = self.table.leader() == Some(true);
        let battles = &mut self.battle.battles;
        let sent = if battles.registered() {
            if !self.battle.pressed.admit(std::time::Instant::now()) {
                return;
            }
            battles
                .withdraw(leader)
                .map(|()| PartyCommand::BattleUnregister)
        } else {
            battles
                .register(leader)
                .map(|()| PartyCommand::BattleRegister)
        };
        self.reproject = true;
        match sent {
            Ok(command) => {
                let what = match command {
                    PartyCommand::BattleUnregister => "withdraw",
                    _ => "register",
                };
                eden_base::report(&format_args!("guild battle: {what} asked"));
                self.commands.push(command);
            }
            Err(code) => {
                eden_base::report(&format_args!("guild battle: not asked, error {code}"));
                self.battle_refused(code);
            }
        }
    }

    /// The others' status line while the leader picks a battle, once the
    /// leader's name is known.
    pub fn battle_status(&mut self, service: &mut StringService) -> Option<StringKey> {
        let state = &self.battle.battles;
        let shown = state.registered() && !state.redirecting() && self.table.leader() != Some(true);
        let name = shown
            .then(|| self.client_party()?.players.first())
            .flatten()
            .and_then(|p| self.coded_name(self.agent_of(p.player)?))
            .cloned();
        if self.battle.status.as_ref().map(|(n, _)| n) != name.as_ref() {
            if let Some((_, old)) = self.battle.status.take() {
                service.release(old);
            }
            self.battle.status = name.and_then(|n| {
                let line = naming(SELECTING_TEXT, &n, None)?;
                Some((n, service.submit_wire(line)))
            });
        }
        self.battle
            .status
            .as_ref()
            .map(|&(_, h)| StringKey::Wire(h))
    }

    /// One message of the battle list, the registration or a pick's answer.
    pub(super) fn battle_message(&mut self, m: &MiscMessage) {
        match m {
            MiscMessage::SelectError { code } => self.pick_refused(Refusal::Text(error(*code))),
            // Any other refused party request: its text to the chat.
            MiscMessage::PartyError { code } | MiscMessage::RedirectCancelError { code } => {
                self.battle_refused(*code);
            }
            MiscMessage::SelectMessage { text } => {
                self.pick_refused(Refusal::Coded(text.0.clone()));
            }
            _ => {}
        }
        if let Some(u) = update(m) {
            if u == BattleUpdate::SelectAnswered {
                self.select_answered();
            }
            self.battle_apply(u);
        }
    }

    pub(super) fn battle_apply(&mut self, u: BattleUpdate) {
        // The rest can change the party window.
        let list = matches!(
            u,
            BattleUpdate::Entry { .. }
                | BattleUpdate::Clear
                | BattleUpdate::Finalize
                | BattleUpdate::Remove(_)
        );
        match u {
            BattleUpdate::Registered => {
                eden_base::report(&format_args!("guild battle: registered"));
            }
            BattleUpdate::Unregistered => {
                eden_base::report(&format_args!("guild battle: not registered any more"));
                self.battle.entering = None;
            }
            BattleUpdate::RegisterError(_) => self.battle.entering = None,
            _ => {}
        }
        self.battle.stale |= list;
        self.reproject |= !list;
        if let BattleChange::Refused(code) = self.battle.battles.apply(u) {
            self.battle_refused(code);
        }
    }

    /// A refused registration or withdrawal: its text to the chat.
    fn battle_refused(&mut self, code: u8) {
        if self.battle.lines.len() < MAX_LINES {
            let line = eden_client::quest_log::plain(error(code));
            self.battle.lines.push(line);
        }
    }

    /// A refused pick: the leader's message box.
    fn pick_refused(&mut self, refusal: Refusal) {
        if self.is_leader() {
            self.battle.refusal = Some(refusal);
        }
    }

    /// The box of a refused pick opens, in place of the last one's.
    fn refusal_frame(&mut self, tree: &mut Tree, res: &mut Resources, service: &mut StringService) {
        if let Some(refusal) = self.battle.refusal.take() {
            self.refusal_close(tree);
            let (key, handle) = match refusal {
                Refusal::Text(id) => (Some(StringKey::Id(id)), None),
                Refusal::Coded(units) => {
                    let handle = seal(units).map(|t| service.submit_wire(t));
                    (handle.map(StringKey::Wire), handle)
                }
            };
            if let Some(key) = key {
                let shown = MsgBox::open(tree, "PartySelectError", key, &[ERROR_BUTTON]);
                self.battle.refused = Some((shown, handle));
            }
        }
        if let Some((shown, _)) = self.battle.refused.as_mut() {
            shown.layout(tree, res);
        }
        release_all(service, self.battle.old.drain(..));
    }

    fn refusal_close(&mut self, tree: &mut Tree) {
        if let Some((shown, handle)) = self.battle.refused.take() {
            shown.close(tree);
            self.battle.old.extend(handle);
        }
    }

    /// The question about an accepted tournament opens; it goes when its row
    /// went or says something else. Its Yes waits for the text and
    /// [`READING_TIME`].
    fn question_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let battle = &mut self.battle;
        let open = battle.window.is_some();
        if let Some(id) = battle.ask.take().filter(|_| open)
            && let Some(about) = battle.listed.iter().find(|l| l.battle.id == id).cloned()
            && let Some(text) = question_text(&about)
        {
            self.question_close(tree);
            let handle = service.submit_wire(text);
            let key = StringKey::Wire(handle);
            self.battle.question = Some(Question {
                shown: MsgBox::open_modal(tree, "TournamentQuestion", key, &QUESTION_BUTTONS),
                handle,
                about,
                readable: None,
                ready: false,
            });
        }
        let battle = &mut self.battle;
        let Some(q) = battle.question.as_mut() else {
            return;
        };
        if !open || !battle.listed.contains(&q.about) {
            self.question_close(tree);
            return;
        }
        if q.shown.layout(tree, res) {
            q.readable.get_or_insert_with(Instant::now);
        } else {
            q.readable = None;
        }
        q.ready = q.readable.is_some_and(|t| t.elapsed() >= READING_TIME);
        if let Some(yes) = q.shown.button(SLOT_YES)
            && tree.is_enabled(yes) != q.ready
        {
            tree.set_enabled(yes, q.ready);
        }
    }

    fn question_close(&mut self, tree: &mut Tree) {
        if let Some(q) = self.battle.question.take() {
            q.shown.close(tree);
            self.battle.old.push(q.handle);
        }
    }

    /// A press on the question. Yes, once it can be pressed, picks the battle
    /// it asked about, if that is still in the list; the guide goes with it.
    /// Any other way out sends nothing and leaves the guide.
    fn question_notify(&mut self, tree: &mut Tree, n: Notify) {
        let Some(q) = self.battle.question.as_ref() else {
            return;
        };
        let yes = q.shown.pressed(n) == Some(SLOT_YES);
        if yes && !q.ready {
            return;
        }
        let about = q.about.battle.clone();
        self.question_close(tree);
        if yes && self.battle.battles.get(about.id) == Some(&about) {
            let sent = self.battle_select(about.id, &[]);
            self.battle_close(tree);
            self.reproject = true;
            self.commands.extend(sent);
        }
    }

    /// The pick of battle `id`, with a new challenge's `name`; a refusal is
    /// the leader's box.
    fn battle_select(&mut self, id: u8, name: &[u16]) -> Option<PartyCommand> {
        let leader = self.table.leader() == Some(true);
        let sent = match OrderText::<SELECT_BATTLE_UNITS>::new(name) {
            Some(name) => self
                .battle
                .battles
                .select(leader, id)
                .map(|()| PartyCommand::SelectBattle { id, name }),
            None => Err(ERROR_STATE),
        };
        sent.map_err(|code| self.pick_refused(Refusal::Text(error(code))))
            .ok()
    }

    /// The waiting clock's "Enter" on tournament `id`: its battle is picked
    /// once the party is registered, which is asked for first.
    pub fn enter_tournament(&mut self, id: u32) {
        self.battle.entering = Some(id);
        if !self.battle.battles.registered() {
            self.battle_click();
            if !self.battle.battles.registering() {
                self.battle.entering = None;
            }
        }
    }

    /// The battle of the tournament to enter picked, the party registered.
    fn enter_frame(&mut self, book: &TournBook) {
        if !self.battle.battles.registered() {
            return;
        }
        if let Some(id) = self.battle.entering.take() {
            let battle = self.battle.battles.of_tournament(id, book);
            let sent = self.battle_select(battle.map_or(0, |b| b.id), &[]);
            self.reproject = true;
            self.commands.extend(sent);
        }
    }

    /// The party window's Cancel was pressed during a wait to go somewhere
    /// since the last call.
    pub const fn take_redirect_cancel(&mut self) -> bool {
        std::mem::replace(&mut self.battle.cancel_wait, false)
    }

    /// The tournament whose information was asked for since the last call.
    pub const fn take_shown_tournament(&mut self) -> Option<u32> {
        self.battle.tournament.take()
    }

    /// A map load: nothing is registered any more. The last kind and
    /// recipient stay.
    pub(super) fn battle_reset(&mut self, tree: &mut Tree) {
        self.battle.battles.reset();
        self.battle.ask = None;
        self.battle.tournament = None;
        self.battle.entering = None;
        self.battle.cancel_wait = false;
        self.question_close(tree);
        self.battle.refusal = None;
        self.refusal_close(tree);
        self.battle.stale = true;
    }

    /// Each frame: the guide opens, follows its list, sizes to its texts, or
    /// goes; `book` has the tournaments. Returns the coded lines for the chat.
    pub fn battle_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        book: &TournBook,
    ) -> Vec<Vec<u16>> {
        self.enter_frame(book);
        let state = &self.battle.battles;
        let shown = state.registered()
            && !state.redirecting()
            && !state.waiting()
            // An entry warning asks first.
            && self.warning.is_none()
            && self.table.leader() == Some(true);
        if !shown {
            self.battle_close(tree);
            release_all(service, self.battle.handles.drain(..));
        } else if self.battle.window.is_none()
            || self.battle.stale
            || self.battle.book != book.revision()
        {
            self.battle.stale = false;
            self.battle.book = book.revision();
            let listed = listing(&self.battle.battles, book);
            // The same rows stay: made again they would lose a press.
            if self.battle.window.is_none() || self.battle.listed != listed {
                self.battle.listed = listed;
                self.battle_rows(tree, service);
            }
        }
        if let Some(w) = self.battle.window.as_mut() {
            w.measure(tree, res);
        }
        // Last: over the guide.
        self.question_frame(tree, res, service);
        self.refusal_frame(tree, res, service);
        std::mem::take(&mut self.battle.lines)
    }

    /// The guide's rows made from the list; the guide opens if it is not.
    fn battle_rows(&mut self, tree: &mut Tree, service: &mut StringService) {
        let battle = &mut self.battle;
        let old = std::mem::take(&mut battle.handles);
        let handles = &mut battle.handles;
        let rows: Vec<GuideRow> = battle
            .listed
            .iter()
            .filter_map(|l| row(l, service, handles))
            .collect();
        match battle.window.as_mut() {
            Some(w) => w.set_rows(tree, &rows),
            None => {
                battle.window = Some(BattleGuide::open(tree, &rows, battle.kind, &battle.name));
            }
        }
        // After the rows that used them went.
        release_all(service, old);
    }

    /// Closes the guide; its picked kind and typed name are kept.
    fn battle_close(&mut self, tree: &mut Tree) {
        if let Some(w) = self.battle.window.take() {
            self.battle.name = w.name(tree);
            self.battle.kind = w.kind().or(self.battle.kind);
            w.close(tree);
        }
    }

    /// The guide's notify; `true` when it was its.
    pub(super) fn battle_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        if self.battle.refused.as_ref().is_some_and(|(b, _)| b.owns(n)) {
            self.refusal_close(tree);
            return true;
        }
        if self
            .battle
            .question
            .as_ref()
            .is_some_and(|q| q.shown.owns(n))
        {
            self.question_notify(tree, n);
            return true;
        }
        let Some(w) = self.battle.window.as_mut() else {
            return false;
        };
        let leader = self.table.leader() == Some(true);
        let sent = match w.notify(tree, n) {
            None => return false,
            Some(GuideNotify::Consumed) => return true,
            Some(GuideNotify::Information { id }) => {
                self.battle.tournament = self.battle.battles.get(id).map(|b| b.tournament);
                return true;
            }
            Some(GuideNotify::Cancel) => self
                .battle
                .battles
                .unregister(leader)
                .map(|()| PartyCommand::BattleUnregister)
                .map_err(|code| self.battle_refused(code))
                .ok(),
            Some(GuideNotify::Accept { id, name }) => {
                let kind = self.battle.battles.get(id).map(|b| b.kind);
                if matches!(kind, Some(KIND_TOURNAMENT | KIND_TOURNAMENT_WITHDRAW)) {
                    self.battle.ask = Some(id);
                    return true;
                }
                self.battle_select(id, &name)
            }
        };
        // Refused here, the next frame opens it again (Escape hid it).
        self.battle_close(tree);
        self.reproject = true;
        self.commands.extend(sent);
        true
    }

    /// The guide is open.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn battle_open(&self) -> bool {
        self.battle.window.is_some()
    }

    /// The shot page: a registered party's list, the row of kind `pick`
    /// picked, `name` typed as its recipient. One battle of each kind a guild
    /// hall can have without tournaments; for a tournament's `pick` those of
    /// [`SHOT_TOURNAMENTS`].
    pub fn open_battle_shot(&mut self, tree: &mut Tree, pick: u8, name: &str) {
        self.battle_close(tree);
        self.battle_reset(tree);
        self.battle.kind = Some(pick);
        self.battle.name = name.encode_utf16().collect();
        let tournaments = SHOT_TOURNAMENTS.iter().any(|&(_, kind, ..)| kind == pick);
        let shown: &[(u8, u8, &str, u32)] = if tournaments {
            &SHOT_TOURNAMENTS
        } else {
            &SHOT_BATTLES
        };
        for &(id, kind, side, tournament) in shown {
            self.battle_apply(BattleUpdate::Entry {
                battle: Battle {
                    id,
                    kind,
                    name: side.encode_utf16().collect(),
                    party_size: 8,
                    tournament,
                },
                shown: false,
            });
        }
        self.battle_apply(BattleUpdate::Registered);
    }

    /// The shot page's question about its picked tournament, with the guide's
    /// opening.
    pub fn ask_battle_shot(&mut self) {
        let pick = self.battle.kind;
        let shown = SHOT_TOURNAMENTS
            .iter()
            .find(|&&(_, kind, ..)| Some(kind) == pick);
        self.battle.ask = shown.map(|&(id, ..)| id);
    }

    /// The shot page's texts have landed: the guide and the question size to
    /// them, as the next frame does in the game, Yes already to be pressed.
    /// `true` while the guide is open.
    pub fn battle_shot_landed(&mut self, tree: &mut Tree, res: &mut Resources) -> bool {
        let Some(w) = self.battle.window.as_mut() else {
            return false;
        };
        w.measure(tree, res);
        if let Some(q) = self.battle.question.as_mut() {
            q.shown.layout(tree, res);
            if let Some(yes) = q.shown.button(SLOT_YES) {
                tree.set_enabled(yes, true);
            }
        }
        true
    }

    /// The shot page's guide closed.
    pub fn close_battle_shot(&mut self, tree: &mut Tree) {
        self.battle_close(tree);
        self.battle_reset(tree);
        self.mission = None;
        self.battle.kind = None;
        self.battle.name.clear();
    }
}

/// The shot page's list: the index, the kind, the other side's name and the
/// tournament, all invented.
const SHOT_BATTLES: [(u8, u8, &str, u32); 5] = [
    (1, 0, "", 0),
    (2, 5, "", 0),
    (3, 3, "", 0),
    (4, 2, "Example Guild", 0),
    (5, 4, "Example Player", 0),
];

/// The same with tournament 1, which the shot's host has: registered for it
/// the withdrawal shows, else the registration.
const SHOT_TOURNAMENTS: [(u8, u8, &str, u32); 5] = [
    (1, 5, "", 0),
    (2, 3, "", 0),
    (3, 0, "", 0),
    (4, KIND_TOURNAMENT, "", 1),
    (5, KIND_TOURNAMENT_WITHDRAW, "", 1),
];

#[cfg(test)]
mod tests;

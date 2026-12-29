#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use eden_client::auto_tourn::{ENTRY_VALUES, TournEntry, TournUpdate, use_test_tickets};
use eden_client::party::battle::{KIND_AUTOMATIC, KIND_NEW_CHALLENGE, KIND_NEW_SCRIMMAGE};
use eden_link::game::{ItemMessage, MissionMessage};
use eden_network::game::typed::{BattleEntry, EncodedText};
use eden_ui::game::party::text;
use eden_ui::game::{FaceHeights, FrameId, ScaleInputs, UiScale, UiScaleLevel};

use super::super::{PartyFeedItem, mock_party};
use super::*;

/// The host, its tree and what its frame needs.
struct Rig {
    host: PartyHost,
    tree: Tree,
    res: Resources,
    service: StringService,
    book: TournBook,
}

impl Rig {
    /// A party of the player's, led by it.
    fn new() -> Self {
        let heights = FaceHeights {
            per_step: vec![12],
            base: 12,
        };
        let mut rig = Self {
            host: PartyHost::default(),
            tree: Tree::new(UiScale::new(
                ScaleInputs::desktop(UiScaleLevel::Normal),
                &heights,
                [1280, 800],
            )),
            res: Resources::synthetic(heights),
            service: StringService::unavailable(),
            book: TournBook::default(),
        };
        rig.host.pump(&mut rig.tree, mock_party(7));
        rig
    }

    fn frame(&mut self) -> Vec<Vec<u16>> {
        self.host
            .battle_frame(&mut self.tree, &mut self.res, &mut self.service, &self.book)
    }

    fn pump(&mut self, messages: impl IntoIterator<Item = MiscMessage>) {
        let items: Vec<ItemMessage> = messages.into_iter().map(ItemMessage::PartyBattle).collect();
        self.host.pump_stats(&mut self.tree, &items);
    }

    fn redirect(&mut self, state: u8) {
        self.host.pump_stats(
            &mut self.tree,
            &[ItemMessage::Mission(MissionMessage::RedirectState {
                state,
                b: 0,
                text: EncodedText(Vec::new()),
            })],
        );
    }

    /// Registered: three entries, the end, the registration.
    fn registered() -> Self {
        Self::registered_with("")
    }

    /// The same, with `name` typed in a guide before.
    fn registered_with(name: &str) -> Self {
        let mut rig = Self::new();
        rig.host.battle.name = name.encode_utf16().collect();
        rig.pump([
            entry(1, KIND_AUTOMATIC, ""),
            entry(2, KIND_NEW_SCRIMMAGE, ""),
            entry(3, KIND_NEW_CHALLENGE, ""),
            MiscMessage::BattleListFinalize,
            MiscMessage::BattleRegistered,
        ]);
        assert_eq!(rig.frame(), Vec::<Vec<u16>>::new());
        rig
    }

    fn open(&self) -> bool {
        self.host.battle.window.is_some()
    }

    fn guide(&self) -> &BattleGuide {
        self.host.battle.window.as_ref().expect("the guide is open")
    }

    /// The button of a refused pick's box.
    fn refused(&self) -> Option<FrameId> {
        let (b, _) = self.host.battle.refused.as_ref()?;
        b.button(ERROR_BUTTON.0)
    }

    /// In a guild hall, the mission button in the party window.
    fn guild_hall(mut self) -> Self {
        self.host.legacy_mission = true;
        self.map(4, 0);
        self
    }

    fn map(&mut self, kind: u32, flags: u32) {
        self.host
            .pump(&mut self.tree, vec![PartyFeedItem::Mission { kind, flags }]);
    }

    /// The mission button's label and whether it takes a click.
    fn button(&self) -> (Option<u32>, bool) {
        let view = self.host.view().expect("a party");
        let label = view.mission.filter(|_| view.shows_mission());
        (label, self.host.mission_enabled())
    }

    fn press(&mut self) -> Vec<PartyCommand> {
        self.host.mission_click(&mut self.tree);
        self.host.take_commands()
    }

    fn lead(&mut self, leader: u8) {
        let m = eden_link::game::PartyMessage::Leadership { leader };
        self.host.pump(
            &mut self.tree,
            vec![PartyFeedItem::Event(eden_link::game::PartyEvent::Message(
                m,
            ))],
        );
    }

    /// Registered with tournament 3's pair in the list, its record there,
    /// taking part or not; its row picked.
    fn tournament(takes_part: bool) -> Self {
        use_test_tickets();
        let mut rig = Self::new();
        eden_ui::game::test_support::insert_ascii_faces(&mut rig.res);
        rig.record(5, 2);
        if takes_part {
            rig.takes_part();
        }
        rig.pump([
            entry(3, KIND_AUTOMATIC, ""),
            of_tournament(4, KIND_TOURNAMENT),
            of_tournament(5, KIND_TOURNAMENT_WITHDRAW),
            MiscMessage::BattleListFinalize,
            MiscMessage::BattleRegistered,
        ]);
        rig.frame();
        rig.click(|w| w.row(0).expect("the tournament"));
        rig
    }

    /// Tournament 3's record: its cost, of ticket type `ticket`.
    fn record(&mut self, cost: u32, ticket: u32) {
        let mut values = [0; ENTRY_VALUES];
        (values[1], values[18], values[19]) = (0x7100, ticket, cost);
        self.book
            .apply(TournUpdate::Entry(TournEntry { id: 3, values }));
    }

    fn takes_part(&mut self) {
        self.book.apply(TournUpdate::TakesPart {
            id: 3,
            group: 1,
            update: false,
            state: 1,
            name: Vec::new(),
        });
    }

    /// The question's Yes and No.
    fn question(&self) -> Option<[FrameId; 2]> {
        let q = self.host.battle.question.as_ref()?;
        Some([q.shown.button(SLOT_YES)?, q.shown.button(SLOT_NO)?])
    }

    /// The question's text is there and was for [`READING_TIME`].
    fn read(&mut self) {
        use eden_client::ui_strings::{Landed, UiText};
        self.frame();
        let q = self.host.battle.question.as_ref().expect("the question");
        let key = StringKey::Wire(q.handle);
        let _ = self.res.strings().get(key);
        let epoch = self.res.strings().epoch();
        let text = eden_ui::game::ui_art::RichText::from_text("A question");
        self.res.strings().land(Landed {
            key,
            epoch,
            result: Ok(std::sync::Arc::new(UiText::from_rich(text))),
        });
        self.frame();
        let q = self.host.battle.question.as_mut().expect("the question");
        let since = q.readable.as_mut().expect("its text is there");
        *since = since.checked_sub(READING_TIME).expect("a time before");
        self.frame();
    }

    fn notify(&mut self, n: Notify) -> Vec<PartyCommand> {
        assert_eq!(self.host.on_notify(&mut self.tree, n), None, "its own");
        self.host.take_commands()
    }

    fn click(&mut self, frame: impl FnOnce(&BattleGuide) -> FrameId) {
        let id = frame(self.guide());
        let left = self.host.on_notify(&mut self.tree, Notify::Activated(id));
        assert_eq!(left, None, "the guide's own");
    }
}

fn entry(id: u8, kind: u8, name: &str) -> MiscMessage {
    MiscMessage::BattleListEntry {
        entry: BattleEntry {
            id,
            kind,
            name: EncodedText(name.encode_utf16().chain([0]).collect()),
            values: (0, 8, 0),
        },
        add: false,
    }
}

fn of_tournament(id: u8, kind: u8) -> MiscMessage {
    MiscMessage::BattleListEntry {
        entry: BattleEntry {
            id,
            kind,
            name: EncodedText(vec![0]),
            values: (0, 0, 3),
        },
        add: false,
    }
}

fn line_none() -> Vec<Vec<u16>> {
    Vec::new()
}

fn line(id: u32) -> Vec<Vec<u16>> {
    vec![eden_client::quest_log::plain(id)]
}

/// Registered, the leader's guide opens with its rows in the guide's order;
/// Cancel sends `153` once and `442` ends it.
///
/// Fails if the guide opens before `441` or Cancel sends nothing.
#[test]
fn a_registered_leader_can_withdraw() {
    let mut rig = Rig::new();
    rig.pump([
        entry(1, KIND_AUTOMATIC, ""),
        MiscMessage::BattleListFinalize,
    ]);
    rig.frame();
    assert!(!rig.open(), "a list alone opens nothing");

    let mut rig = Rig::registered();
    assert!(rig.guide().row(2).is_some() && rig.guide().row(3).is_none());
    rig.click(|w| w.cancel);
    assert_eq!(rig.host.take_commands(), [PartyCommand::BattleUnregister]);
    rig.frame();
    assert!(!rig.open(), "its answer is out");
    rig.pump([MiscMessage::BattleUnregistered]);
    rig.frame();
    assert!(!rig.open());
    assert_eq!(rig.host.take_commands(), []);
}

/// A refused withdrawal brings the guide back and says why, so the party is
/// never registered without a way out.
///
/// Fails if a refusal leaves the request out.
#[test]
fn a_refused_withdrawal_can_be_tried_again() {
    let mut rig = Rig::registered();
    rig.click(|w| w.cancel);
    let _ = rig.host.take_commands();
    rig.pump([MiscMessage::BattleRegisterError { code: 0x2b }]);
    assert_eq!(rig.frame(), line(0xa27));
    assert!(rig.open());
    rig.click(|w| w.cancel);
    assert_eq!(rig.host.take_commands(), [PartyCommand::BattleUnregister]);
}

/// A new challenge sends its index and the typed name. The wait keeps the
/// guide away; its end, or the server's refusal, brings it back with the
/// kind and the name still there.
///
/// Fails if the guide shows while waiting or the name is forgotten.
#[test]
fn a_pick_is_sent_and_a_refusal_reopens() {
    let mut rig = Rig::registered_with("Example Guild");
    // Only the closing guide can keep it from here.
    rig.host.battle.name.clear();
    let name: Vec<u16> = "Example Guild".encode_utf16().collect();
    // The second row: the new challenge.
    rig.click(|w| w.row(1).expect("a row"));
    rig.click(|w| w.accept);
    let sent = [PartyCommand::SelectBattle {
        id: 3,
        name: OrderText::new(&name).expect("fits"),
    }];
    assert_eq!(rig.host.take_commands(), sent);
    rig.redirect(1);
    rig.frame();
    assert!(!rig.open(), "the party waits");
    rig.redirect(0);
    rig.frame();
    assert_eq!(rig.guide().kind(), Some(KIND_NEW_CHALLENGE));
    rig.click(|w| w.accept);
    assert_eq!(rig.host.take_commands(), sent);
    rig.pump([MiscMessage::SelectError { code: 4 }]);
    assert_eq!(rig.frame(), line_none(), "a box, no chat line");
    assert!(rig.open());
    let ok = rig.refused().expect("the box");
    let left = rig.host.on_notify(&mut rig.tree, Notify::Activated(ok));
    assert_eq!(left, None);
    assert_eq!(rig.refused(), None);
    assert!(rig.open(), "the guide stays");
}

/// Only the leader sees the guide; a map load ends the registration.
///
/// Fails if it opens for a member or is kept over a map load.
#[test]
fn a_member_has_no_guide_and_a_map_load_ends_it() {
    let mut rig = Rig::registered();
    rig.lead(0);
    rig.frame();
    assert!(!rig.open(), "a member");
    rig.lead(1);
    rig.frame();
    assert!(rig.open());
    rig.host.pump(
        &mut rig.tree,
        vec![PartyFeedItem::ServerTime { filetime: 1 }],
    );
    rig.host.pump(&mut rig.tree, mock_party(7));
    rig.frame();
    assert!(!rig.open(), "the new map");
    assert_eq!(rig.host.take_commands(), []);
}

/// A battle to join names the other side; the strings of a list that went
/// are released. The names are in no debug output.
///
/// Fails if the old rows' strings are kept.
#[test]
fn a_named_battle_has_its_own_texts() {
    let mut rig = Rig::registered();
    assert_eq!(rig.host.battle.handles.len(), 0, "table strings");
    rig.pump([entry(4, KIND_SCRIMMAGE, "Example Player")]);
    rig.frame();
    let first = rig.host.battle.handles.clone();
    assert_eq!(first.len(), 2, "the title and the description");
    let kept = rig.service.wires();
    rig.pump([
        entry(5, 2, "Example Guild"),
        MiscMessage::BattleListRemove { id: 4 },
    ]);
    rig.frame();
    assert_eq!(rig.host.battle.handles.len(), 2);
    assert!(!rig.host.battle.handles.contains(&first[0]));
    assert_eq!(rig.service.wires(), kept, "the old ones went");
    let printed = format!("{:?}", rig.host.battle);
    assert!(!printed.contains("name"), "{printed}");
}

/// In a guild hall the leader's button is "Guild Battle": it registers once
/// and is grey until the answer; a refusal gives it back with a chat line.
/// Registered, it is "Cancel" and withdraws.
///
/// Fails if the click still sends `165`, the button is not grey while the
/// answer is out, or it is hidden once registered.
#[test]
fn the_button_registers_and_withdraws() {
    let mut rig = Rig::new().guild_hall();
    assert_eq!(rig.button(), (Some(text::GUILD_BATTLE), true));
    assert_eq!(rig.press(), [PartyCommand::BattleRegister]);
    assert_eq!(rig.button(), (Some(text::GUILD_BATTLE), false));
    assert_eq!(rig.press(), [], "one request");
    rig.pump([MiscMessage::BattleRegisterError { code: 0x2b }]);
    assert_eq!(rig.frame(), line(0xa27));
    assert_eq!(rig.press(), [PartyCommand::BattleRegister]);
    rig.pump([MiscMessage::BattleRegistered]);
    assert_eq!(rig.button(), (Some(text::CANCEL), true));
    assert_eq!(rig.press(), [PartyCommand::BattleUnregister]);
    rig.pump([MiscMessage::BattleUnregistered]);
    assert_eq!(rig.button(), (Some(text::GUILD_BATTLE), true));
    rig.lead(0);
    assert_eq!(rig.button().0, None, "the leader's");
}

/// A refused party request says why in the chat: a visit to the guild hall
/// the party is in. Catches an error that only reaches the log.
#[test]
fn a_party_error_is_a_chat_line() {
    let mut rig = Rig::new();
    rig.pump([MiscMessage::PartyError { code: 59 }]);
    assert_eq!(rig.frame(), line(0xa35));
}

/// A pick without an answer leaves no guide, but the button still withdraws,
/// greyed by no profile; two presses in a second are one request.
///
/// Fails if the withdrawal waits for the pick's answer, the profile greys it,
/// or there is no pause between presses.
#[test]
fn the_button_withdraws_without_an_answer() {
    let mut rig = Rig::registered().guild_hall();
    rig.click(|w| w.row(0).expect("a row"));
    rig.click(|w| w.accept);
    assert_eq!(rig.host.take_commands().len(), 1);
    rig.frame();
    assert!(!rig.open());
    rig.host.set_mission_blocked(true);
    assert_eq!(rig.button(), (Some(text::CANCEL), true));
    assert_eq!(rig.press(), [PartyCommand::BattleUnregister]);
    assert_eq!(rig.press(), []);
    // The pick's late answer does not bring the guide back.
    rig.pump([MiscMessage::SelectError { code: 4 }]);
    rig.frame();
    assert!(!rig.open());
}

/// The entry warning's Yes in a guild hall is the button's click: it
/// registers, or withdraws a registered party; elsewhere it commits the
/// mission. The guide waits for the answer.
///
/// Fails if Yes is always `165 {0}`.
#[test]
fn the_warning_s_yes_is_the_button() {
    for (kind, registered, sent) in [
        (4, false, PartyCommand::BattleRegister),
        (4, true, PartyCommand::BattleUnregister),
        (0, false, PartyCommand::CommitMission),
    ] {
        let mut rig = Rig::new();
        rig.map(kind, 0);
        if registered {
            rig.pump([MiscMessage::BattleRegistered]);
        }
        rig.host.pump_stats(
            &mut rig.tree,
            &[ItemMessage::Mission(MissionMessage::SelectWarning {
                warning: 0,
            })],
        );
        rig.frame();
        assert!(!rig.open(), "behind the question");
        let yes = rig.host.warning.as_ref().expect("the question").buttons().0;
        let _ = rig.host.on_notify(&mut rig.tree, Notify::Activated(yes));
        assert_eq!(rig.host.take_commands(), [sent], "{kind} {registered}");
    }
}

/// A refused mission pick is one box for the leader, no chat line, and gives
/// the button back; a member sees nothing.
///
/// Fails if the pick is kept pending or the box is shown to a member.
#[test]
fn a_refused_mission_pick_is_a_box_for_the_leader() {
    use eden_ui::game::party::mission::FLAG_SELECT;
    let mut rig = Rig::new();
    rig.map(0, FLAG_SELECT);
    rig.host.select_pending_for_test();
    assert!(!rig.host.mission_enabled());
    rig.pump([MiscMessage::SelectError { code: 4 }]);
    assert_eq!(rig.frame(), line_none());
    assert!(rig.refused().is_some());
    assert!(rig.host.mission_enabled());
    let mut rig = Rig::new();
    rig.lead(0);
    rig.pump([MiscMessage::SelectError { code: 4 }]);
    rig.frame();
    assert_eq!(rig.refused(), None);
}

/// The others read that their leader picks a battle, once the name is
/// known; the leader does not, and the line's string goes with it.
///
/// Fails if the line is shown to the leader or kept after `442`.
#[test]
fn the_others_read_who_selects() {
    let mut rig = Rig::registered();
    let line = |rig: &mut Rig| rig.host.battle_status(&mut rig.service);
    rig.lead(0);
    assert_eq!(line(&mut rig), None, "no name");
    let name = seal(coded(0x4be, &[]).expect("coded")).expect("a text");
    rig.host.name_agent(7, &name, &mut rig.service);
    let before = rig.service.wires();
    let first = line(&mut rig);
    assert!(first.is_some());
    assert_eq!(line(&mut rig), first, "kept");
    rig.lead(1);
    assert_eq!(line(&mut rig), None, "the leader");
    rig.lead(0);
    assert!(line(&mut rig).is_some());
    rig.pump([MiscMessage::BattleUnregistered]);
    assert_eq!(line(&mut rig), None);
    assert_eq!(rig.service.wires(), before);
}

/// The mission button in its own frame: there for the leader, also of a
/// registered party, and its press is the button's.
///
/// Fails if the frame is gone once registered.
#[test]
fn the_button_in_its_own_frame_withdraws_too() {
    let mut rig = Rig::new();
    rig.map(4, 0);
    rig.host.relayout(&mut rig.tree);
    let press = |rig: &mut Rig| {
        let button = rig.host.mission_frame.as_ref().expect("the frame").button;
        let left = rig.host.on_notify(&mut rig.tree, Notify::Activated(button));
        assert_eq!(left, None);
        rig.host.relayout(&mut rig.tree);
        rig.host.take_commands()
    };
    assert_eq!(press(&mut rig), [PartyCommand::BattleRegister]);
    rig.pump([MiscMessage::BattleRegistered]);
    rig.host.relayout(&mut rig.tree);
    assert_eq!(press(&mut rig), [PartyCommand::BattleUnregister]);
    rig.lead(0);
    rig.host.relayout(&mut rig.tree);
    assert!(rig.host.mission_frame.is_none(), "a member");
}

/// A registration spends the guild's tokens: the row's press, its button and
/// a triple click only ask; Yes takes nothing before the question could be
/// read, then sends the row's index once and closes both. The withdrawal
/// the same.
///
/// Fails if the accept is sent at once or Yes is ready with the box.
#[test]
fn a_tournament_is_sent_only_after_a_read_question() {
    for (takes_part, id) in [(false, 4), (true, 5)] {
        let mut rig = Rig::tournament(takes_part);
        let row = rig.guide().row(0).expect("the tournament");
        assert_eq!(rig.notify(Notify::DoubleClicked(row)), []);
        rig.frame();
        let accept = rig.guide().accept;
        assert_eq!(rig.notify(Notify::Activated(accept)), []);
        rig.frame();
        assert_eq!(rig.host.take_commands(), []);
        let [yes, _] = rig.question().expect("it asks");
        assert!(rig.open(), "the guide stays under it");
        assert!(!rig.tree.is_enabled(yes));
        assert_eq!(rig.notify(Notify::Activated(yes)), [], "not read yet");
        assert_eq!(rig.question().map(|b| b[0]), Some(yes), "still asks");
        rig.read();
        assert!(rig.tree.is_enabled(yes));
        let name = OrderText::new(&[]).expect("fits");
        let sent = [PartyCommand::SelectBattle { id, name }];
        assert_eq!(rig.notify(Notify::Activated(yes)), sent);
        rig.frame();
        assert!(!rig.open() && rig.question().is_none());
        let left = rig.host.on_notify(&mut rig.tree, Notify::Activated(yes));
        assert!(left.is_some(), "the box is gone");
        assert_eq!(rig.host.take_commands(), []);
    }
}

/// No, the close and Escape send nothing and leave the guide; asked again,
/// the question waits to be read again.
///
/// Fails if any press on the box picks.
#[test]
fn no_sends_nothing() {
    let mut rig = Rig::tournament(false);
    for way in 0..3 {
        rig.click(|w| w.accept);
        rig.frame();
        rig.read();
        let [yes, no] = rig.question().expect("it asks");
        let window = rig.tree.parent(yes).expect("the box");
        let n = match way {
            0 => Notify::Activated(no),
            1 => Notify::CloseClicked(window),
            _ => Notify::EscapeClosed(window),
        };
        assert_eq!(rig.notify(n), [], "{way}");
        rig.frame();
        assert!(rig.question().is_none() && rig.open(), "{way}");
        assert_eq!(rig.tree.rect(window), None);
    }
    rig.click(|w| w.accept);
    rig.frame();
    let [yes, _] = rig.question().expect("it asks");
    assert_eq!(rig.notify(Notify::Activated(yes)), []);
    let wires = rig.service.wires();
    rig.host.close_battle_shot(&mut rig.tree);
    rig.frame();
    assert!(rig.service.wires() < wires, "its text went");
}

/// The question goes when what it asked about does: another cost, the party
/// registered meanwhile, a member who does not lead, a map load. Its Yes then
/// sends nothing, and it does not come back by itself.
///
/// Fails if the box is kept after its row.
#[test]
fn a_question_goes_with_its_row() {
    let changes: [fn(&mut Rig); 4] = [
        |rig| rig.record(50, 2),
        Rig::takes_part,
        |rig| rig.lead(0),
        |rig| rig.host.battle_reset(&mut rig.tree),
    ];
    for (i, change) in changes.into_iter().enumerate() {
        let mut rig = Rig::tournament(false);
        rig.click(|w| w.accept);
        rig.read();
        let [yes, _] = rig.question().expect("it asks");
        change(&mut rig);
        rig.frame();
        assert!(rig.question().is_none(), "{i}");
        let _ = rig.host.on_notify(&mut rig.tree, Notify::Activated(yes));
        rig.frame();
        assert!(rig.question().is_none(), "{i}");
        assert_eq!(rig.host.take_commands(), [], "{i}");
    }
    // The row gone before the next frame.
    let mut rig = Rig::tournament(false);
    rig.click(|w| w.accept);
    rig.read();
    let [yes, _] = rig.question().expect("it asks");
    rig.pump([MiscMessage::BattleListRemove { id: 4 }]);
    assert_eq!(rig.notify(Notify::Activated(yes)), []);
}

/// A tournament's row comes with its record, in the open guide, and is the
/// withdrawal once the party takes part; the same list again keeps the rows'
/// frames. No withdrawal from a tournament of ticket type 1.
#[test]
fn a_late_record_adds_the_row() {
    use_test_tickets();
    let mut rig = Rig::registered();
    rig.pump([
        of_tournament(4, KIND_TOURNAMENT),
        of_tournament(5, KIND_TOURNAMENT_WITHDRAW),
    ]);
    rig.frame();
    assert!(rig.guide().row(3).is_none(), "no record");
    rig.record(5, 2);
    rig.frame();
    assert!(rig.guide().row(3).is_some() && rig.guide().row(4).is_none());
    rig.click(|w| w.row(0).expect("a row"));
    assert_eq!(rig.guide().kind(), Some(KIND_TOURNAMENT));
    let first = rig.guide().row(0);
    rig.record(5, 2);
    rig.frame();
    assert_eq!(rig.guide().row(0), first, "nothing changed");
    rig.takes_part();
    rig.frame();
    rig.click(|w| w.row(0).expect("a row"));
    assert_eq!(rig.guide().kind(), Some(KIND_TOURNAMENT_WITHDRAW));
    assert!(rig.tree.is_enabled(rig.guide().accept));
    rig.record(5, NO_WITHDRAWAL_TICKET);
    rig.frame();
    assert!(!rig.tree.is_enabled(rig.guide().accept));
}

/// The answer to a registration: its text in a box, the party's unregistration
/// right after. The box stays, the guide does not come back.
#[test]
fn the_answer_s_box_outlives_the_registration() {
    let mut rig = Rig::tournament(false);
    rig.click(|w| w.accept);
    rig.read();
    let [yes, _] = rig.question().expect("it asks");
    assert_eq!(rig.notify(Notify::Activated(yes)).len(), 1);
    rig.takes_part();
    let answer = coded(0x4be, &[]).expect("coded");
    rig.pump([
        MiscMessage::SelectMessage {
            text: EncodedText(answer),
        },
        MiscMessage::BattleUnregistered,
    ]);
    rig.frame();
    rig.frame();
    assert!(!rig.open() && rig.question().is_none());
    assert!(rig.refused().is_some());
    assert_eq!(rig.host.take_commands(), []);
}

/// "Tournament Information" hands on the row's tournament, once, sends
/// nothing and leaves the guide.
#[test]
fn information_names_the_tournament() {
    let mut rig = Rig::tournament(false);
    rig.click(|w| w.information);
    assert_eq!(rig.host.take_shown_tournament(), Some(3));
    assert_eq!(rig.host.take_shown_tournament(), None);
    rig.frame();
    assert!(rig.open() && rig.question().is_none());
    assert_eq!(rig.host.take_commands(), []);
}

/// The waiting clock's "Enter" registers the party, and its tournament's
/// battle is picked when the server says it is registered; no guide opens in
/// between. A refused registration forgets it. Fails if the pick is sent before
/// `441` or the refusal is not taken.
#[test]
fn entering_a_tournament_registers_then_picks() {
    let mut rig = Rig::new().guild_hall();
    rig.record(5, 2);
    rig.takes_part();
    rig.host.enter_tournament(3);
    assert_eq!(rig.host.take_commands(), [PartyCommand::BattleRegister]);
    rig.pump([
        entry(1, KIND_AUTOMATIC, ""),
        of_tournament(4, 8),
        MiscMessage::BattleListFinalize,
    ]);
    rig.frame();
    assert_eq!(rig.host.take_commands(), [], "not registered yet");
    rig.pump([MiscMessage::BattleRegistered]);
    rig.frame();
    let pick = [PartyCommand::SelectBattle {
        id: 4,
        name: OrderText::new(&[]).expect("fits"),
    }];
    assert_eq!(rig.host.take_commands(), pick);
    assert!(!rig.open(), "no guide");
    // Registered already: at once.
    rig.pump([MiscMessage::SelectError { code: 4 }]);
    rig.host.enter_tournament(3);
    rig.frame();
    assert_eq!(rig.host.take_commands(), pick);

    let mut rig = Rig::new().guild_hall();
    rig.record(5, 2);
    rig.host.enter_tournament(3);
    let _ = rig.host.take_commands();
    rig.pump([
        MiscMessage::BattleRegisterError { code: 0x2b },
        MiscMessage::BattleRegistered,
    ]);
    rig.frame();
    assert_eq!(rig.host.take_commands(), []);
    assert!(rig.open(), "the guide as always");
}

/// While the party waits to go somewhere it can't change: no Kick, and no
/// mission button but a registered party's Cancel, which ends the wait and
/// asks for no mission. Fails if the wait is left out of the lock or the press
/// is sent as a withdrawal.
#[test]
fn a_waiting_partys_button_cancels_the_wait() {
    let mut rig = Rig::new().guild_hall();
    rig.redirect(1);
    let view = rig.host.view().expect("a party");
    assert!(view.locked && !view.shows_kick() && !view.shows_mission());
    rig.redirect(0);
    assert!(rig.host.view().is_some_and(|v| v.shows_kick()));

    rig.pump([MiscMessage::BattleRegistered]);
    rig.redirect(1);
    assert_eq!(rig.button().0, Some(text::CANCEL));
    assert_eq!(rig.press(), []);
    assert!(rig.host.take_redirect_cancel());
    assert!(!rig.host.take_redirect_cancel(), "once a press");
    rig.redirect(0);
    assert_eq!(rig.press(), [PartyCommand::BattleUnregister]);
    assert!(!rig.host.take_redirect_cancel());
}

//! The real transports behind `eden_client::session::flow`'s seams: the auth
//! link's bytes over `eden_link::net::ByteStream`, and the game link over
//! `eden_link::game::GameLink`, its agent feed mapped onto the world model's
//! [`WorldEvent`].
//!
//! **Neither dials anything by itself.** Both take the transport the
//! composition root built (`eden_link::net::tcp_transport`), and that
//! transport's dial policy decides: loopback only, unless the
//! `LiveDial` was lent to it.
//!
//! **The game connect header's two unknown words come from the flow state:**
//! - `unknown0` is the guild sequence — the guild table's
//!   `GuildTable::sequence`, raised by `StoC 307`, zeroed at login and by
//!   `305`. A fresh login's first join sends `0`.
//! - `unknown1` is `0`: Play and every redirect send [`PLAY_UNKNOWN1`]. The creation
//!   instance's link is the exception: that header carries the type picker's choice
//!   ([`LinkGame::connect_creation`]).
//!
//! Eden-original; no reference-project provenance.

use std::collections::VecDeque;
use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use eden_client::agent_model::AgentKind as ModelKind;
use eden_client::agent_text::names;
use eden_client::armory::{EQUIP_SLOTS, EquipSlot};
use eden_client::inventory::ItemData;
use eden_client::qol::beta_modes::BetaModes;
use eden_client::session::flow::{
    AuthTransport, CreateRequest, CreatedOnServer, CreationPreview, GameIoError, GameRedirect,
    GameTransport, GameUpdate, LinkIoError, MapEntry, MoveCommand, PartyCommand, PrefsBlob,
    Received,
};
use eden_client::session::own_summary::OwnCharacter;
use eden_client::session::play::GameHandoff;
use eden_client::world::{AgentId, AgentKind, Spawn, StallNotice, WorldEvent};
use eden_link::agent::{self, AgentEvent};
use eden_link::game::{
    CLIENT_KEY_BLOB_LEN, CreateCharacter, CreateFlags, CreationName, GameConnectHeader, GameLink,
    LinkConfig, LinkError, Phase, PrivateExponent, ProfessionPreview, Redirect, SELECT_MISSION_ASK,
    SELECT_MISSION_COMMIT,
};
use eden_link::kinds::KindEvent;
use eden_link::net::{ByteStream, FileTransport, NetAddress, StreamRead};
use eden_link::own_state::OwnState;
use eden_pathing::MapPoint;

use super::session_world::{ClassWords, NameRecord, SessionWorld};
use crate::chat_feed::ChatInbox;
use crate::party_feed::henchmen::HenchmanFact;
use crate::party_feed::{PartyFeedItem, PartyInbox};
use crate::skill_feed::SkillInbox;
use eden_client::skillbar::SkillbarCommand;

// --- the auth link ------------------------------------------------------------

/// The auth link's socket: a [`ByteStream`] to one address.
#[derive(Debug)]
pub(crate) struct StreamAuth {
    stream: ByteStream,
    address: NetAddress,
}

impl StreamAuth {
    /// A link that will connect to `address` over `transport`.
    pub(crate) fn new(transport: Arc<dyn FileTransport>, address: NetAddress) -> Self {
        Self {
            stream: ByteStream::new(transport),
            address,
        }
    }
}

impl AuthTransport for StreamAuth {
    fn connect(&mut self) -> Result<(), LinkIoError> {
        self.stream.connect(self.address.clone()).map_err(|error| {
            // The kind only: the error's text may name the host.
            tracing::info!(kind = error_kind(&error), "auth link: the connect failed");
            LinkIoError::Connect
        })
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkIoError> {
        self.stream.send(bytes).map_err(|_| LinkIoError::Send)
    }

    fn disable_nagling(&mut self) {
        self.stream.set_nagling(false);
    }

    fn receive(&mut self, wait: Duration) -> Result<Received, LinkIoError> {
        Ok(match self.stream.receive(wait) {
            StreamRead::Bytes(bytes) => Received::Bytes(bytes),
            StreamRead::Nothing => Received::Nothing,
            StreamRead::Closed(error) => Received::Closed(error),
        })
    }

    fn disconnect(&mut self) {
        self.stream.disconnect();
    }
}

fn error_kind(error: &eden_link::net::NetworkError) -> &'static str {
    match error {
        eden_link::net::NetworkError::DialRefused { reason } => reason.as_str(),
        _ => "other",
    }
}

// --- the game link ------------------------------------------------------------

/// Makes the game link's DH exponent, once per connect; `None` when the OS
/// entropy source fails (the connect is then refused).
pub(crate) type ExponentSource = Box<dyn FnMut() -> Option<PrivateExponent> + Send>;

/// The header's `unknown1` on a Play or redirect join (module docs).
pub(crate) const PLAY_UNKNOWN1: u32 = 0;

/// What the game connect needs that `AtoC 9` and the account link do not
/// carry. No `Default`: each field is the caller's (module docs).
pub(crate) struct GameInputs {
    /// The client's build id — the same value the portal's `User-Agent` and the
    /// auth header send.
    pub(crate) build_id: u32,
    /// The client's 136-byte DH blob: the account link's.
    pub(crate) key_blob: [u8; CLIENT_KEY_BLOB_LEN],
    /// A fresh exponent per connect.
    pub(crate) exponent: ExponentSource,
}

impl std::fmt::Debug for GameInputs {
    /// The build id only: the blob is key material.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameInputs")
            .field("build_id", &self.build_id)
            .finish_non_exhaustive()
    }
}

/// Agent messages the world model has no row for (appearance, equipment,
/// names left out upstream): counted, not passed on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FeedCounters {
    /// Events mapped to a [`WorldEvent`].
    pub(crate) mapped: u64,
    /// Events with no [`WorldEvent`] row.
    pub(crate) unmapped: u64,
}

/// The game link over a [`GameLink`].
pub(crate) struct LinkGame {
    transport: Arc<dyn FileTransport>,
    runtime: tokio::runtime::Handle,
    inputs: GameInputs,
    link: Option<GameLink>,
    map_sent: bool,
    /// The joined character's prefs key: the SHA-256 of the connect
    /// handoff's `Guid`, cut to 16 hex (`options::save::character_key`).
    char_key: String,
    pending: VecDeque<WorldEvent>,
    counters: FeedCounters,
    /// Finalized chat for the window (`crate::chat_feed`), filled on poll.
    chat: ChatInbox,
    /// Party events and player agents for the window (`crate::party_feed`).
    party: PartyInbox,
    /// `262`'s ring indices, for the flow's re-send.
    undelivered: VecDeque<u32>,
    /// `401 ErrorRedirect`'s missions, for the flow's redirect.
    error_redirects: VecDeque<u32>,
    /// Skill messages for the bar (`crate::skill_feed`).
    skills: SkillInbox,
    /// Buff messages for the effect monitor (`crate::effect_feed`).
    buffs: crate::effect_feed::BuffInbox,
    /// Inventory messages for the bags window (`crate::inventory_feed`).
    items: crate::inventory_feed::ItemInbox,
    /// The item census log (`EDEN_ITEM_LOG`), when asked for.
    item_census: Option<crate::item_census::ItemCensus>,
    /// The drawn world's kinds, filled on poll from the class records.
    world: SessionWorld,
    /// The creation instance's edges already reported.
    creation: CreationWatch,
    /// The live journal, handed to each link opened ([`Self::with_journal`]).
    journal: Option<eden_core::journal::JournalSink>,
    /// The text language each link opened names, `0` for one never told
    /// ([`GameTransport::set_language`]).
    language: u8,
    /// The open link's connect, until it lands ([`Self::open`]).
    connecting: Option<Connecting>,
    /// The map id <-> map file join (`crate::map_files_live`): recorded on
    /// every link, and the sweep when the run asked for it.
    map_files: crate::map_files_live::MapFilesTap,
}

/// A connect running on the runtime: its outcome (the error's kind on a
/// failure) once it lands, and the task, aborted if the link closes first.
struct Connecting {
    outcome: std::sync::mpsc::Receiver<Result<(), &'static str>>,
    task: tokio::task::JoinHandle<()>,
}

/// What a creator link has told the flow: `394` once, and the answer to each
/// `CtoS 139` once (`392` or `395`).
#[derive(Clone, Copy, Debug, Default)]
struct CreationWatch {
    /// `394` was reported.
    ready: bool,
    /// A `CtoS 139` awaits its answer.
    pending: bool,
}

impl std::fmt::Debug for LinkGame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkGame")
            .field("inputs", &self.inputs)
            .field("connected", &self.link.is_some())
            .field("connecting", &self.connecting.is_some())
            .field("counters", &self.counters)
            .finish_non_exhaustive()
    }
}

impl LinkGame {
    /// A link that connects over `transport`, its connect a task on
    /// `runtime` (the root's) that the caller never waits on.
    pub(crate) fn new(
        transport: Arc<dyn FileTransport>,
        runtime: tokio::runtime::Handle,
        inputs: GameInputs,
    ) -> Self {
        Self {
            transport,
            runtime,
            inputs,
            link: None,
            map_sent: false,
            char_key: String::new(),
            pending: VecDeque::new(),
            counters: FeedCounters::default(),
            chat: ChatInbox::default(),
            party: PartyInbox::default(),
            undelivered: VecDeque::new(),
            error_redirects: VecDeque::new(),
            skills: SkillInbox::default(),
            buffs: crate::effect_feed::BuffInbox::default(),
            items: crate::inventory_feed::ItemInbox::default(),
            item_census: crate::item_census::ItemCensus::from_env(),
            world: SessionWorld::default(),
            creation: CreationWatch::default(),
            journal: None,
            language: 0,
            connecting: None,
            map_files: crate::map_files_live::MapFilesTap::from_profile(),
        }
    }

    /// Every game link this opens journals its messages to `sink`
    /// (`EDEN_LIVE_JOURNAL`, metadata only).
    pub(crate) fn with_journal(mut self, sink: Option<eden_core::journal::JournalSink>) -> Self {
        self.journal = sink;
        self
    }

    /// The UI thread's end of the link's chat feed.
    pub(crate) fn chat_inbox(&self) -> ChatInbox {
        self.chat.clone()
    }

    /// The UI thread's end of the link's party feed.
    pub(crate) fn party_inbox(&self) -> PartyInbox {
        self.party.clone()
    }

    /// The UI thread's end of the link's skill feed.
    pub(crate) fn skill_inbox(&self) -> SkillInbox {
        self.skills.clone()
    }

    /// The UI thread's end of the link's buff feed.
    pub(crate) fn buff_inbox(&self) -> crate::effect_feed::BuffInbox {
        self.buffs.clone()
    }

    /// The UI thread's end of the link's inventory feed.
    pub(crate) fn item_inbox(&self) -> crate::inventory_feed::ItemInbox {
        self.items.clone()
    }

    /// The drawn world this link's class records fill the kinds of; the
    /// host builds it ([`super::FlowHost::spawn`]).
    pub(crate) fn session_world(&self) -> SessionWorld {
        self.world.clone()
    }

    /// The 64-byte header from the handoff (`world_id` = `AtoC 9` map token,
    /// `player_hash` = player token, the two GUIDs from the account link),
    /// `unknown0` from the guild table and `unknown1` a Play's (module docs).
    pub(crate) fn header(&self, handoff: &GameHandoff) -> GameConnectHeader {
        GameConnectHeader {
            build_id: self.inputs.build_id,
            world_id: handoff.redirect.map_token,
            map_id: handoff.redirect.map_id,
            player_hash: handoff.redirect.player_token,
            account_uuid: *handoff.account_guid.as_bytes(),
            character_uuid: *handoff.character_guid.as_bytes(),
            unknown0: self
                .world
                .with_guild(eden_link::guild::GuildTable::sequence)
                .unwrap_or_default(),
            unknown1: PLAY_UNKNOWN1,
        }
    }

    /// Opens a link to the handoff's server with the header's last word
    /// `unknown1`. **Returns before the connect lands**: the dial is a task on
    /// the runtime and [`GameTransport::poll`] reports its failure, so the
    /// flow's worker never waits on a peer (a `block_on` here held
    /// the worker for the whole dial — a SYN the peer drops is ~21 s of
    /// retries on Windows). The link's sends before `Connected` are refused
    /// by the flow's stage (`Joining`).
    fn open(&mut self, handoff: &GameHandoff, unknown1: u32) -> Result<(), GameIoError> {
        self.disconnect();
        let Some(address) = handoff.redirect.address.socket_addr() else {
            return Err(GameIoError::Connect);
        };
        let exponent = (self.inputs.exponent)().ok_or(GameIoError::Connect)?;
        let config = LinkConfig {
            header: GameConnectHeader {
                unknown1,
                ..self.header(handoff)
            },
            key_blob: self.inputs.key_blob,
            exponent,
            language: self.language,
        };
        let build_id = config.header.build_id;
        crate::report(&format_args!(
            "guild: connecting with sequence {}",
            config.header.unknown0
        ));
        let link =
            GameLink::new(Arc::clone(&self.transport), config).map_err(|_| GameIoError::Connect)?;
        self.map_files.link_changed(build_id);
        if let Some(sink) = self.journal.as_ref() {
            link.set_journal(Arc::clone(sink));
            // The live run's block list (the Packet Logger's).
            link.set_block_list(crate::packet_tap::block_list());
        }
        let transport = Arc::clone(&self.transport);
        let (sink, to) = (link.sink(), net_address(address));
        let (done, outcome) = std::sync::mpsc::channel();
        let task = self.runtime.spawn(async move {
            let connected = transport.connect(to, sink).await;
            // The kind only: the error's text may name the host.
            let _ = done.send(connected.map(drop).map_err(|error| error_kind(&error)));
        });
        self.connecting = Some(Connecting { outcome, task });
        self.link = Some(link);
        // The prefs key: a one-way digest of the handoff's `Guid`
        //, for the creator link and Play alike.
        self.char_key = eden_client::options::save::character_key(&eden_link::game::sha256(
            handoff.character_guid.as_bytes(),
        ));
        Ok(())
    }

    /// `true` once the open link's connect has failed (the link is closed);
    /// `false` while it runs or once it landed.
    fn connect_failed(&mut self) -> bool {
        let Some(connecting) = self.connecting.as_ref() else {
            return false;
        };
        let failed = match connecting.outcome.try_recv() {
            Ok(Ok(())) => false,
            Ok(Err(kind)) => {
                tracing::info!(kind, "game link: the connect failed");
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            // The task ended with no answer: the runtime is going away.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => true,
        };
        self.connecting = None;
        if failed {
            self.disconnect();
        }
        failed
    }

    /// The creator link's next edge, each once: `394` (the screen opens),
    /// then the answer to the outstanding `CtoS 139` — `392` or `395`.
    fn creation_update(&mut self, link: &GameLink) -> Option<GameUpdate<WorldEvent>> {
        let phase = link.phase();
        if !self.creation.ready
            && matches!(
                phase,
                Phase::CreationReady | Phase::CreationSubmitted | Phase::CharacterCreated
            )
        {
            self.creation.ready = true;
            return Some(GameUpdate::CreationReady);
        }
        if !self.creation.pending {
            return None;
        }
        if phase == Phase::CharacterCreated
            && let Some(created) = link.created_character()
        {
            self.creation.pending = false;
            return Some(GameUpdate::Created(CreatedOnServer {
                name: created.name_units_on_wire().to_vec(),
                map_id: created.map_id(),
                summary: created.summary_on_wire().to_vec(),
            }));
        }
        if phase == Phase::CreationReady
            && let Some(rejected) = link.creation_rejection()
        {
            self.creation.pending = false;
            return Some(GameUpdate::CreationRejected {
                code: rejected.code,
            });
        }
        None
    }

    /// The class records that change how an agent draws past its kind:
    /// `87`'s pieces (the NPC draws on `86`'s skeleton) and `89`'s player,
    /// dressed in its agent's equipment.
    fn dress(&self, records: &[KindEvent]) {
        for record in records {
            match record {
                KindEvent::NpcPieces { model_id, file_ids } => {
                    self.world.insert_npc_pieces(*model_id, file_ids.clone());
                }
                KindEvent::Player {
                    model_id,
                    agent,
                    appearance,
                    flags,
                    ..
                } => {
                    self.world.set_player(*model_id, *agent, *appearance);
                    // The row's flag word (prebuilt `0x800`).
                    self.world.set_player_flags(*agent, *flags);
                }
                // `263`'s model and scale, `277`'s clip: the gadgets drawn
                // (`eden_client::agent_model::gadget`).
                KindEvent::GadgetClass {
                    class,
                    model_file_id,
                    class_word,
                    scale,
                    ..
                } => {
                    self.world
                        .insert_gadget_class(*class, *model_file_id, *scale);
                    // The class word, for the select guard.
                    self.world.set_gadget_class_word(*class, *class_word);
                }
                // `264`, the invisible class.
                KindEvent::GadgetClassInvisible { class } => self.world.set_gadget_class_word(
                    *class,
                    eden_client::qol::select_guard::GADGET_CLASS_INVISIBLE,
                ),
                KindEvent::GadgetState { agent, state } => {
                    self.world.set_gadget_state(*agent, *state);
                }
                // `274` / `276`, the gadget's colour.
                KindEvent::GadgetColor { agent, color } => self.world.set_gadget_paint(
                    *agent,
                    eden_client::agent_model::gadget::GadgetPaint::Colour(*color),
                ),
                KindEvent::GadgetTeam { agent, team } => self.world.set_gadget_paint(
                    *agent,
                    eden_client::agent_model::gadget::GadgetPaint::Team(*team),
                ),
                // `345`, the item agent the guard refuses.
                KindEvent::ItemPickup { item } => self.world.item_picked_up(*item),
                // `72`: a player's cape shown or hidden (`dress::shown_cape`).
                KindEvent::CapeVisible { agent, visible } => {
                    self.world.set_cape_visible(*agent, *visible);
                }
                // `69`–`71`, the screen shake, for the camera.
                KindEvent::CameraShake { bits, at } => {
                    self.world.push_camera_shake((*bits, *at));
                }
                // `174`, the class override (`BlockAvatarForm` inside).
                KindEvent::ClassOverride { agent, class } => {
                    self.world.override_class(*agent, *class);
                }
                _ => {}
            }
        }
    }

    fn take_agents(&mut self, events: Vec<AgentEvent>) {
        for event in events {
            // `166 NotifyProfessions`: the party bars' profession tags too.
            if let AgentEvent::Professions {
                agent,
                primary,
                secondary,
            } = &event
            {
                self.party.extend([PartyFeedItem::Professions {
                    agent: *agent,
                    primary: *primary,
                    secondary: *secondary,
                }]);
            }
            // `183 Professions`: the profession manager's row, the Skills window's.
            if let AgentEvent::CharProfessions {
                agent,
                primary,
                secondary,
                ..
            } = &event
            {
                self.party.extend([PartyFeedItem::CharProfessions {
                    agent: *agent,
                    primary: *primary,
                    secondary: *secondary,
                }]);
            }
            // An agent created or destroyed is a fresh one: a
            // ground item's pickup refusal goes (`Pickups::forget`).
            match &event {
                AgentEvent::Create(spawn) => self.world.agent_renewed(spawn.agent),
                AgentEvent::Destroy { agent } => self.world.agent_renewed(*agent),
                _ => {}
            }
            // The hands (equip slot 0), for the HUD's Bundle button.
            self.party.extend(held_item(&event));
            // `47` with the agent's model, the Objective
            // Timer's `AgentUpdateAllegiance`.
            if let AgentEvent::UpdateTeamToken { agent, token } = event {
                let id = eden_client::world::AgentId(agent);
                if let Some(Some((model, _, _))) = self.world.with_world(|w| w.identity(id)) {
                    self.party
                        .extend([PartyFeedItem::TeamToken { model, token }]);
                }
            }
            // A player's equipment dresses its composite (`agent_model::dress`).
            match &event {
                AgentEvent::EquipMonster { agent, words } => {
                    self.world.equip_monster(*agent, *words);
                }
                AgentEvent::EquipPlayer { agent, slots } => self.world.equip(*agent, slots),
                AgentEvent::EquipUpdate {
                    agent,
                    words: [slot, item],
                } => self.world.equip_slot(*agent, *slot, *item),
                // `154`, the agent's own adjustment.
                AgentEvent::MonsterScale { agent, scale } => {
                    self.world.insert_adjustments([], [(*agent, *scale)]);
                }
                _ => {}
            }
            if let Some(event) = world_event(event) {
                self.counters.mapped = self.counters.mapped.saturating_add(1);
                self.pending.push_back(event);
            } else {
                self.counters.unmapped = self.counters.unmapped.saturating_add(1);
            }
        }
    }
}

/// Why a send failed: the session's refusal (not in the world, past a bound)
/// sent nothing and leaves the link up; anything else is the stream.
const fn send_error(error: &LinkError) -> GameIoError {
    match error {
        LinkError::Session(_) => GameIoError::Refused,
        _ => GameIoError::Stream,
    }
}

/// The bit of the equipment visibility word that shows the headgear.
const HELM_SHOWN: u32 = 1 << 3;

/// `own` as the summary write takes it; `None` while a part is missing.
pub(super) fn own_character(own: &OwnState) -> Option<OwnCharacter> {
    let instance = own.instance()?;
    let (_, secondary) = own.professions()?;
    let mut slots = [None; EQUIP_SLOTS];
    for (place, item) in own.worn()?.into_iter().enumerate() {
        let slot = slots.get_mut(EquipSlot::from_char_slot(place)?.index())?;
        *slot = item.map(|item| ItemData {
            file_id: item.file_id,
            material: item.material,
            color: item.color,
            flags: item.flags,
            ..ItemData::default()
        });
    }
    Some(OwnCharacter {
        mission: u32::from(instance.mission),
        map: u32::from(instance.map),
        observer: instance.observer,
        start_token: own.start_token(),
        appearance: own.appearance()?,
        level: u8::try_from(own.level()?).ok()?,
        secondary,
        helm_shown: own.stat_vis()? & HELM_SHOWN != 0,
        modes: BetaModes(own.badges()),
        slots,
        own_hall: own.own_hall(),
    })
}

impl GameTransport for LinkGame {
    type World = WorldEvent;

    fn connect(&mut self, handoff: &GameHandoff) -> Result<(), GameIoError> {
        self.open(handoff, PLAY_UNKNOWN1)
    }

    /// The creator link: the header's last word is the
    /// picker's `PvP` choice. Everything else as a Play's.
    fn connect_creation(&mut self, handoff: &GameHandoff, pvp: bool) -> Result<(), GameIoError> {
        self.open(handoff, u32::from(pvp))?;
        tracing::info!(pvp, "game link: the creation instance is joined");
        Ok(())
    }

    /// `CtoS 96` + seven `CtoS 132` on the creator link.
    fn send_creation_preview(&mut self, preview: CreationPreview) -> Result<(), GameIoError> {
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        let preview = ProfessionPreview::new(preview.chapter, preview.profession, preview.colors)
            .ok_or(GameIoError::Refused)?;
        link.preview_profession(&preview)
            .map_err(|error| send_error(&error))
    }

    /// `CtoS 139` on the creator link: the wire's name bound
    /// (`CreationName`, `wchar_t[20]`) and the three flag bits are the
    /// link's refusals. The name is never logged.
    fn send_create(&mut self, request: &CreateRequest) -> Result<(), GameIoError> {
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        let name = CreationName::from_units(&request.name).map_err(|_| GameIoError::Refused)?;
        let flags = CreateFlags::from_bits(request.flags).ok_or(GameIoError::Refused)?;
        link.create_character(&CreateCharacter {
            name,
            appearance: request.appearance,
            flags,
        })
        .map_err(|error| send_error(&error))?;
        self.creation.pending = true;
        Ok(())
    }

    /// Never waits: `GameLink` pumps on the transport's reader, so what has
    /// arrived is already decoded. A connect that failed first
    /// ([`Self::open`]: `Connect`), then the map, then the agents in wire
    /// order.
    #[allow(clippy::too_many_lines, reason = "one poll over every message kind")]
    fn poll(&mut self, _wait: Duration) -> Result<Option<GameUpdate<WorldEvent>>, GameIoError> {
        if self.connect_failed() {
            return Err(GameIoError::Connect);
        }
        let Some(link) = self.link.clone() else {
            return Ok(None);
        };
        if link.take_error().is_some() {
            self.map_files.link_failed();
            return Err(GameIoError::Stream);
        }
        self.map_files.drain(
            &link,
            link.phase() == Phase::InWorld,
            std::time::Instant::now(),
        );
        if let Some(update) = self.creation_update(&link) {
            return Ok(Some(update));
        }
        // Taken before the map load is asked for. The link's reader runs
        // meanwhile: asked first, a load that came right after would find
        // its own agents' equipment already recorded, and forget it.
        let agents = link.take_agent_events();
        let records = link.take_kind_events();
        let items = link.take_item_events();
        let map_events = link.take_map_events();
        let mut loaded = None;
        if !self.map_sent
            && let Some(load) = link.map_load()
        {
            self.map_sent = true;
            // Before what the same pass brings of the new instance.
            self.world.begin_instance();
            self.party.extend([PartyFeedItem::ServerTime {
                filetime: load.server_time(),
            }]);
            loaded = Some(MapEntry {
                map_file_id: load.map_file_id,
                spawn: [
                    f32::from_bits(load.spawn_x_bits),
                    f32::from_bits(load.spawn_y_bits),
                ],
                plane: load.plane,
            });
        }
        self.take_agents(agents);
        // The player rows first: a `97`/`94` sender is named from the row
        // its `89` filled, which came before it.
        self.chat
            .extend_feed(crate::chat_feed::player_rows(&records));
        self.chat.extend(link.take_chat_messages());
        self.undelivered.extend(link.take_undelivered());
        self.skills.extend(link.take_skill_events());
        self.buffs.extend(link.take_buff_events());
        if let Some(census) = self.item_census.as_mut() {
            for m in &items {
                census.observe(m);
            }
        }
        // `401` goes to the flow (it travels), during the load too;
        // the item feed still sees it.
        self.error_redirects
            .extend(items.iter().filter_map(|m| match *m {
                eden_link::game::ItemMessage::Mission(
                    eden_link::game::MissionMessage::ErrorRedirect { mission },
                ) => Some(u32::from(mission)),
                _ => None,
            }));
        self.world.insert_items(items.iter().filter_map(item_data));
        // The drop filter's owners and model ids.
        self.world.note_drop_items(&items);
        self.world
            .insert_item_params(items.iter().filter_map(item_param));
        self.world
            .insert_item_damage(items.iter().filter_map(item_damage));
        self.world
            .insert_agent_guilds(items.iter().filter_map(agent_guild));
        // `429`'s parties, which a gadget's `276` and a prop's
        // `272` read their team's colour from.
        self.world
            .apply_team_parties(items.iter().filter_map(team_party_create));
        self.party.extend(
            items
                .iter()
                .filter_map(HenchmanFact::of)
                .map(PartyFeedItem::Henchman),
        );
        self.items.extend(items);
        self.world.push_map_messages(map_events);
        self.world.push_cinematic(link.take_cinematic_events());
        self.world.push_music_cues(link.take_music_cues());
        // The Latency widget's ping times, the Vanquish
        // widget's counts.
        self.world
            .set_ping(link.ping_times(), link.vanquish_status());
        self.world.apply_guild(&link.take_guild_events());
        let party = link.take_party_events();
        // `34 Reporter`'s agent is the drawn world's local player too
        // (`SessionWorld::set_controlled`).
        for event in &party {
            if let eden_link::game::PartyEvent::Controlled(agent) = *event {
                self.world.set_controlled(agent);
            }
        }
        self.party
            .extend(party.into_iter().map(PartyFeedItem::Event));
        self.party
            .extend(records.iter().filter_map(|record| match *record {
                KindEvent::Player { player, agent, .. } => {
                    Some(PartyFeedItem::PlayerAgent { player, agent })
                }
                _ => None,
            }));
        self.world.insert_kinds(records.iter().filter_map(kind_of));
        self.dress(&records);
        self.world.insert_names(records.iter().filter_map(name_of));
        // `86`'s class flags (the target bar's relation), and its skin,
        // adjustment and appearance words (the Info window).
        self.world
            .insert_class_flags(records.iter().filter_map(|record| match *record {
                KindEvent::Npc {
                    model_id,
                    class_flags,
                    skin_file_id,
                    adjustment,
                    appearance,
                    primary,
                    ..
                } => Some((
                    model_id,
                    ClassWords {
                        flags: class_flags,
                        skin_file_id,
                        adjustment,
                        appearance,
                        primary,
                    },
                )),
                _ => None,
            }));
        // `86`'s adjustment (the NPC's scale).
        self.world.insert_adjustments(
            records.iter().filter_map(|record| match *record {
                KindEvent::Npc {
                    model_id,
                    adjustment,
                    ..
                } => Some((model_id, adjustment)),
                _ => None,
            }),
            [],
        );
        if let Some(entry) = loaded {
            return Ok(Some(GameUpdate::MapLoad(entry)));
        }
        if let Some(ring_index) = self.undelivered.pop_front() {
            return Ok(Some(GameUpdate::Undelivered { ring_index }));
        }
        if let Some(mission) = self.error_redirects.pop_front() {
            return Ok(Some(GameUpdate::ErrorRedirect { mission }));
        }
        // `181 Prefs`: the character's blob (the Options model, `CtoS 0x45`).
        if let Some(blob) = link.take_char_prefs() {
            return Ok(Some(GameUpdate::CharPrefs {
                key: self.char_key.clone(),
                blob: PrefsBlob(blob),
            }));
        }
        if let Some(event) = self.pending.pop_front() {
            return Ok(Some(GameUpdate::World(event)));
        }
        // A `421` stops the session too: it is told from a close here, after
        // the world messages that came before it.
        if let Some(to) = link.take_redirect() {
            return Ok(Some(GameUpdate::Redirect(game_redirect(&to))));
        }
        let stopped = link.phase() == Phase::Stopped;
        if stopped {
            self.map_files.link_failed();
        }
        Ok(stopped.then_some(GameUpdate::Closed))
    }

    fn send_stall_notice(&mut self, notice: StallNotice) -> Result<(), GameIoError> {
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        link.send_fieldless(notice.opcode())
            .map_err(|_| GameIoError::Stream)
    }

    /// `CtoS 100` on the link.
    fn send_chat(&mut self, agent: u32, text: &[u16]) -> Result<(), GameIoError> {
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        link.send_chat(agent, text)
            .map_err(|error| send_error(&error))
    }

    /// A cast on the link (`CtoS 70`/`39`); the bar's other commands (its
    /// edits `92`–`95`, the hero commands `25`/`28`/`29`, the alert `35`) go
    /// as [`eden_link::game::GameOrder`]s on the item path.
    fn send_skill(&mut self, command: SkillbarCommand) -> Result<(), GameIoError> {
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        if let Some(order) = bar_order(command) {
            tracing::info!(?order, "skillbar: sent");
            return link
                .item_order(eden_link::game::ItemOrder::Game(order))
                .map_err(|error| send_error(&error));
        }
        let (skill, copy, target, alert, attack) = match command {
            SkillbarCommand::OrderSkill {
                skill,
                copy,
                target,
                alert,
            } => (skill, copy, target, alert, false),
            SkillbarCommand::OrderAttackSkill {
                skill,
                copy,
                target,
                alert,
            } => (skill, copy, target, alert, true),
            _ => return Err(GameIoError::Refused),
        };
        tracing::info!(?command, "skillbar: cast sent");
        link.order_skill(skill.0, copy, target.0, alert, attack)
            .map_err(|error| send_error(&error))
    }

    /// `CtoS 0x45` (a character-block order): the
    /// playing character's prefs blob, at most 256 bytes, as a game order.
    fn send_char_prefs(&mut self, blob: &[u8]) -> Result<(), GameIoError> {
        use eden_link::game::{GameOrder, ItemOrder};
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        // `GameOrder::StorePrefs`' buffer: `eden_network`'s `STORE_PREFS_BYTES`,
        // 256.
        let mut bytes = [0u8; 0x100];
        let len = u16::try_from(blob.len()).map_err(|_| GameIoError::Refused)?;
        bytes
            .get_mut(..blob.len())
            .ok_or(GameIoError::Refused)?
            .copy_from_slice(blob);
        link.item_order(ItemOrder::Game(GameOrder::StorePrefs { len, bytes }))
            .map_err(|error| send_error(&error))
    }

    /// An item order on the link (`CtoS 105`/`108`/`114`/`117`/`126`).
    fn send_item(&mut self, order: eden_client::inventory::ItemOrder) -> Result<(), GameIoError> {
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        link.item_order(order).map_err(|error| send_error(&error))
    }

    /// The party commands on the link (`CtoS 175`, `162`, `161`, ...).
    fn send_party(&mut self, command: PartyCommand) -> Result<(), GameIoError> {
        use eden_link::game::{GameOrder, ItemOrder};
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        let sent = match command {
            PartyCommand::Signal(ready) => link.party_signal(ready),
            PartyCommand::Leave => {
                crate::report(&format_args!("party: leave (CtoS 162)"));
                link.party_leave()
            }
            PartyCommand::InviteByName(name) => link.party_invite_name(name.units()),
            // `+` on the selected target (a click only).
            PartyCommand::InviteMember(player) => {
                tracing::info!("party invite of the target player (CtoS 160) sent");
                link.item_order(ItemOrder::Game(GameOrder::InviteMember { player }))
            }
            PartyCommand::InviteHenchman(agent) => {
                tracing::info!("party invite of the target henchman (CtoS 159) sent");
                link.item_order(ItemOrder::Game(GameOrder::InviteHenchman { agent }))
            }
            PartyCommand::Kick(player) => {
                tracing::info!("party kick of a member (CtoS 169) sent");
                link.party_remove(player)
            }
            // Kick on a henchman or one's own hero.
            PartyCommand::RemoveHenchman(agent) => {
                tracing::info!("party kick of a henchman (CtoS 168) sent");
                link.item_order(ItemOrder::Game(GameOrder::RemoveHenchman { agent }))
            }
            PartyCommand::HeroDeactivate(hero) => {
                crate::report(&format_args!(
                    "party: kick of hero {hero} (CtoS 31), 40 = all"
                ));
                link.item_order(ItemOrder::Game(GameOrder::HeroDeactivate { hero }))
            }
            // The button's ask; the warning dialog's Yes is the commit below.
            PartyCommand::EnterMission => {
                tracing::info!("enter mission ask (CtoS 165 {{1}}) sent");
                link.party_select_mission(SELECT_MISSION_ASK)
            }
            PartyCommand::CommitMission => {
                tracing::info!("enter mission commit (CtoS 165 {{0}}) sent");
                link.party_select_mission(SELECT_MISSION_COMMIT)
            }
            PartyCommand::HardMode(on) => link.party_hard_mode(on),
            PartyCommand::GetRedirectList => {
                tracing::info!("select mission list ask (CtoS 154) sent");
                link.item_order(ItemOrder::Game(GameOrder::GetRedirectList))
            }
            PartyCommand::SelectMission { mission, value } => {
                tracing::info!(mission, value, "select mission (CtoS 166) sent");
                link.item_order(ItemOrder::Game(GameOrder::SelectMissionRequestMission {
                    mission,
                    value,
                    flag: 0,
                }))
            }
            PartyCommand::BattleRegister => {
                tracing::info!("guild battle: register (CtoS 152) sent");
                link.item_order(ItemOrder::Game(GameOrder::BattleRegister))
            }
            PartyCommand::BattleUnregister => {
                tracing::info!("battle guide: withdraw (CtoS 153) sent");
                link.item_order(ItemOrder::Game(GameOrder::BattleUnregister))
            }
            PartyCommand::SelectBattle { id, name } => {
                tracing::info!(id, "battle guide: battle picked (CtoS 164) sent");
                link.item_order(ItemOrder::Game(GameOrder::SelectBattle { value: id, name }))
            }
            // The invitation answers ride the item path's game orders.
            PartyCommand::InviteAccept(party) => {
                tracing::info!(party, "party invitation accept (CtoS 156) sent");
                link.item_order(ItemOrder::Game(GameOrder::InviteAccept { party }))
            }
            PartyCommand::InviteDecline(party) => {
                tracing::info!(party, "party invitation decline (CtoS 158) sent");
                link.item_order(ItemOrder::Game(GameOrder::InviteDecline { party }))
            }
            PartyCommand::InviteCancel(party) => {
                tracing::info!(party, "party invitation cancel (CtoS 157) sent");
                link.item_order(ItemOrder::Game(GameOrder::InviteCancel { party }))
            }
        };
        sent.map_err(|error| send_error(&error))
    }

    /// `CtoS 99 AbortRequest` on the link: the player's skip press
    /// (a real send, logged).
    fn send_cinematic_abort(&mut self) -> Result<(), GameIoError> {
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        tracing::info!("cinematic: CtoS 99 AbortRequest sent (the skip button)");
        link.cinematic_abort().map_err(|error| send_error(&error))
    }

    /// The next links' language, and `CtoS 148` on this one. A failed send
    /// stays latched for the next poll.
    fn set_language(&mut self, language: Option<u8>) {
        self.language = language.unwrap_or(0);
        if let Some(link) = self.link.as_ref()
            && link.set_language(language).is_err()
        {
            tracing::info!("game link: the language change was not sent");
        }
    }

    /// The controlled agent's movement order on the link: `CtoS 62` / `61` /
    /// `71` / `64`, the world model's orders (the existing sends).
    fn send_move(&mut self, command: MoveCommand) -> Result<(), GameIoError> {
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        let at = |p: MapPoint| agent::MapPoint {
            x: p.x,
            y: p.y,
            plane: p.plane,
        };
        let sent = match command {
            MoveCommand::To(order) => link.move_to(at(order.point)),
            MoveCommand::Dir(order) => link.move_dir(at(order.point), order.delta, order.move_type),
            MoveCommand::Stop(stop) => link.stop_at(at(stop.point)),
            MoveCommand::Rotate(rotate) => link.order_rotate(rotate.angle, rotate.rate),
        };
        sent.map_err(|error| send_error(&error))
    }

    /// From the link's own record of what the server said, never from the
    /// drawn world: a try-on or a preview is not the character's.
    fn own_character(&self) -> Option<OwnCharacter> {
        own_character(&self.link.as_ref()?.own_state())
    }

    /// `CtoS 8` on the link; [`Self::poll`] reports the server's close as
    /// `Closed` once the link has stopped. No link: nothing to wait for.
    fn leave(&mut self) -> Result<(), GameIoError> {
        let link = self.link.as_ref().ok_or(GameIoError::Stream)?;
        link.leave().map_err(|_| GameIoError::Stream)
    }

    fn disconnect(&mut self) {
        // A connect still dialling is dropped; one that lands anyway finds
        // its link stopped and closes (`GameSession`: `Connected` out of
        // order).
        if let Some(connecting) = self.connecting.take() {
            connecting.task.abort();
        }
        if let Some(link) = self.link.take() {
            link.disconnect();
            // Numbers only: what the feed passed on and dropped.
            tracing::debug!(
                mapped = self.counters.mapped,
                unmapped = self.counters.unmapped,
                "game link: closed"
            );
        }
        self.map_sent = false;
        self.pending.clear();
        self.undelivered.clear();
        // An error redirect the old link raised is not the next link's.
        self.error_redirects.clear();
        self.creation = CreationWatch::default();
    }
}

/// An equipment message's slot 0 (`109` items 0–1,
/// `110` slots 0–8, `111` `{slot, item}`); `None` when it does not write
/// slot 0.
#[allow(
    clippy::match_same_arms,
    reason = "one arm per equipment message, as documented"
)]
fn held_item(event: &AgentEvent) -> Option<PartyFeedItem> {
    let (agent, item) = match *event {
        AgentEvent::EquipMonster {
            agent,
            words: [item, _],
        } => (agent, item),
        AgentEvent::EquipPlayer {
            agent,
            slots: [item, ..],
        } => (agent, item),
        AgentEvent::EquipUpdate {
            agent,
            words: [0, item],
        } => (agent, item),
        _ => return None,
    };
    Some(PartyFeedItem::HeldItem { agent, item })
}

/// character notify `0x1E`: `(agent, value)`, the agent's guild index.
const NOTIFY_GUILD: u32 = 0x1e;
/// character notify `0x1F`: `(agent, value)`, the same index written again.
const NOTIFY_GUILD_UPDATE: u32 = 0x1f;

/// `429 TeamPartyBase` as the team-party table's `Create`
/// (the party, its team token and its colour) and `430 TeamPartyGuild` as its
/// `Guild` (the cape).
fn team_party_create(
    message: &eden_link::game::ItemMessage,
) -> Option<eden_client::observed_parties::TeamPartyUpdate> {
    match message {
        eden_link::game::ItemMessage::TeamParty(eden_link::game::MiscMessage::TeamPartyBase {
            a,
            b,
            c,
            color,
            name,
            ..
        }) => Some(eden_client::observed_parties::TeamPartyUpdate::Create {
            party: u32::from(*a),
            token: *b,
            flags: u32::from(*c),
            colour: u32::from(*color),
            name: name.0.clone(),
        }),
        // `430`, the party's guild and its cape, which a guild
        // team's gadget and prop paint.
        eden_link::game::ItemMessage::TeamParty(eden_link::game::MiscMessage::TeamPartyGuild {
            a,
            tabard: (bytes, emblem, dye),
            values: [rank, _],
            name,
            tag,
        }) => {
            let [
                background_colour,
                pattern_colour,
                emblem_colour,
                background,
                pattern,
            ] = bytes.map(u32::from);
            Some(eden_client::observed_parties::TeamPartyUpdate::Guild {
                party: u32::from(*a),
                rank: *rank,
                name: name.0.clone(),
                tag: tag.0.clone(),
                tabard: eden_client::tabard::GuildTabard {
                    background_colour,
                    pattern_colour,
                    emblem_colour,
                    background,
                    pattern,
                    emblem: u32::from(*emblem),
                    dye: u32::from(*dye),
                },
            })
        }
        _ => None,
    }
}

/// `159 NotifyDword`'s guild index for an agent (the name tags' guild tag
/// and the cape, `SessionWorld::insert_agent_guilds`); `None` for every
/// other message.
fn agent_guild(message: &eden_link::game::ItemMessage) -> Option<(u32, u16)> {
    match *message {
        eden_link::game::ItemMessage::AgentNotify {
            id: NOTIFY_GUILD | NOTIFY_GUILD_UPDATE,
            agent,
            value,
            float: false,
            ..
        } => Some((agent, u16::try_from(value).unwrap_or(0))),
        _ => None,
    }
}

/// An item's data for dressing players (`352`/`353`'s low half, as the
/// inventory's `ItemData`); `None` for every other item message.
fn item_data(
    message: &eden_link::game::ItemMessage,
) -> Option<(u32, eden_client::inventory::ItemData)> {
    match message {
        eden_link::game::ItemMessage::DetailLow(lo)
        | eden_link::game::ItemMessage::DetailLowReset(lo)
        | eden_link::game::ItemMessage::DetailAll(lo, _)
        | eden_link::game::ItemMessage::DetailAllReset(lo, _) => Some((
            lo.item,
            eden_client::inventory::ItemData {
                // The client keeps `fileId & 0x7fffffff`; with the wire's high
                // bit a ground item's model file is unreadable.
                file_id: lo.file_id & eden_client::inventory::FILE_ID_MASK,
                item_type: lo.item_type,
                material: lo.material,
                color: lo.field_22,
                value: lo.value,
                flags: lo.flags,
            },
        )),
        _ => None,
    }
}

/// An item's item param (the item's value `0x256`, sub 0) from its high
/// detail's code stream: the input a wielded bundle's wield reads.
fn item_param(message: &eden_link::game::ItemMessage) -> Option<(u32, u32)> {
    use eden_client::agent_model::wield::{PARAM_OPCODE, find_rvals};
    let (item, high) = match message {
        eden_link::game::ItemMessage::DetailHigh { item, high } => (*item, high),
        eden_link::game::ItemMessage::DetailAll(lo, high)
        | eden_link::game::ItemMessage::DetailAllReset(lo, high) => (lo.item, high),
        _ => return None,
    };
    Some((item, find_rvals(&high.codes, PARAM_OPCODE, 0)))
}

/// An item's damage type (the item's value `0x24b`, sub `0xe`) from
/// its high detail's code stream: a wielded wand's or staff's weapon sound.
fn item_damage(message: &eden_link::game::ItemMessage) -> Option<(u32, u32)> {
    use eden_client::agent_model::wield::{DAMAGE_TYPE_DEFAULT, DAMAGE_TYPE_OPCODE, find_rval2};
    let (item, high) = match message {
        eden_link::game::ItemMessage::DetailHigh { item, high } => (*item, high),
        eden_link::game::ItemMessage::DetailAll(lo, high)
        | eden_link::game::ItemMessage::DetailAllReset(lo, high) => (lo.item, high),
        _ => return None,
    };
    Some((
        item,
        find_rval2(&high.codes, DAMAGE_TYPE_OPCODE, DAMAGE_TYPE_DEFAULT),
    ))
}

/// A class record as what its tag draws as: `86` an NPC's model file, `89`
/// a player's appearance (its worn items come from `110`/`111` and the item
/// stream: `SessionWorld::set_player` dresses it). `90` is `None`: `AgentKinds` keeps no removal, and the
/// slot's next `89` overwrites the row. The player's name stays behind.
fn kind_of(event: &KindEvent) -> Option<(u32, ModelKind)> {
    match *event {
        KindEvent::Npc {
            model_id,
            model_file_id,
            ..
        } => Some((model_id, ModelKind::Npc { model_file_id })),
        KindEvent::Player {
            model_id,
            appearance,
            ..
        } => Some((
            model_id,
            ModelKind::Player {
                appearance,
                worn: Vec::new(),
            },
        )),
        // `90`, `155`, and any record a later link build adds: nothing drawn.
        _ => None,
    }
}

/// A record's name as the agent's coded name reads it
/// (`eden_client::agent_text::names`): `86`'s encoded class name, `89`'s
/// text as a coded name, `90` forgetting the slot's, `155` (and a gadget's
/// `275`) an agent's own, `263` a gadget class's. A name that does not validate
/// is forgotten.
fn name_of(event: &KindEvent) -> Option<NameRecord> {
    Some(match event {
        KindEvent::Npc { model_id, name, .. } => NameRecord::Class {
            model_id: *model_id,
            name: names::wire_name(&name.0),
        },
        KindEvent::Player { model_id, name, .. } => NameRecord::Class {
            model_id: *model_id,
            name: names::player_name(&name.0),
        },
        KindEvent::PlayerBlank { model_id, .. } => NameRecord::Class {
            model_id: *model_id,
            name: None,
        },
        KindEvent::UniqueName { agent, name } => NameRecord::Own {
            agent: *agent,
            name: names::wire_name(&name.0),
        },
        KindEvent::GadgetClass { class, name, .. } => NameRecord::GadgetClass {
            class: *class,
            name: names::wire_name(&name.0),
        },
        // A record a later link build adds: no name.
        _ => return None,
    })
}

/// `421`'s `words` index of the destination mission.
const REDIRECT_MISSION_WORD: usize = 2;
/// `421`'s `words` index of the territory byte.
const REDIRECT_TERRITORY_WORD: usize = 1;

/// The skill bar's non-cast commands as game orders; `None` for a cast
/// (`70`/`39`, sent by `order_skill`) and for `93` (no order carries a whole
/// bar yet).
fn bar_order(command: SkillbarCommand) -> Option<eden_link::game::GameOrder> {
    use eden_link::game::GameOrder as O;
    Some(match command {
        // An alert past the wire's `u8` is refused, not sent as another.
        SkillbarCommand::AlertSimple { alert, agent } => O::AlertSimple {
            alert: u8::try_from(alert).ok()?,
            agent: agent.0,
        },
        SkillbarCommand::SetHotKey {
            agent,
            hot_key,
            skill,
            copy,
        } => O::SkillSetHotKey {
            agent: agent.0,
            hot_key,
            skill: skill.0,
            copy,
        },
        SkillbarCommand::SwapHotKeys {
            agent,
            skill_a,
            copy_a,
            skill_b,
            copy_b,
        } => O::SkillSwapHotKeys {
            agent: agent.0,
            skill_a: skill_a.0,
            copy_a,
            skill_b: skill_b.0,
            copy_b,
        },
        SkillbarCommand::SwapHotKeysBlank {
            agent,
            skill,
            copy,
            empty_hot_key,
        } => O::SkillSwapHotKeysBlank {
            agent: agent.0,
            skill: skill.0,
            copy,
            empty_hot_key,
        },
        SkillbarCommand::HeroDisableAi { agent, hot_key } => O::HeroDisableAi {
            agent: agent.0,
            slot: u32::from(hot_key),
        },
        SkillbarCommand::HeroPrioritize {
            agent,
            skill,
            copy,
            target,
        } => O::HeroPrioritize {
            agent: agent.0,
            skill: skill.0,
            copy,
            target: target.0,
        },
        SkillbarCommand::HeroUnprioritize { agent, skill, copy } => O::HeroUnprioritize {
            agent: agent.0,
            skill: skill.0,
            copy,
        },
        SkillbarCommand::OrderSkill { .. }
        | SkillbarCommand::OrderAttackSkill { .. }
        | SkillbarCommand::SetHotKeys { .. } => return None,
    })
}

/// The link's `421` as the flow's [`GameRedirect`]: the tokens, the mission
/// and the IPv4 address, field for field.
fn game_redirect(to: &Redirect) -> GameRedirect {
    GameRedirect {
        map_token: to.world_token(),
        map_id: to.words.get(REDIRECT_MISSION_WORD).copied().unwrap_or(0),
        mission_map: to
            .words
            .get(eden_client::instance::REDIRECT_MISSION_MAP_WORD)
            .copied()
            .unwrap_or(eden_client::instance::OUTPOST),
        territory: to.words.get(REDIRECT_TERRITORY_WORD).copied().unwrap_or(0),
        server: to.socket_v4(),
        player_token: to.player_token(),
    }
}

fn net_address(address: SocketAddrV4) -> NetAddress {
    NetAddress::new(address.ip().to_string(), address.port())
}

// --- the agent feed -----------------------------------------------------------

/// `AgentEvent` → `WorldEvent`: name for name, field for field
/// (`eden_link::agent`'s module docs); `None` for the rows the world model
/// does not take.
pub(crate) fn world_event(event: AgentEvent) -> Option<WorldEvent> {
    use AgentEvent as A;
    Some(match event {
        A::Connect { instance_ms } => WorldEvent::Connect { instance_ms },
        A::Advance { delta_ms } => WorldEvent::Advance { delta_ms },
        A::Create(spawn) => WorldEvent::Create(world_spawn(&spawn)),
        A::Destroy { agent } => WorldEvent::Destroy {
            agent: AgentId(agent),
        },
        A::UpdateDirection {
            agent,
            direction,
            facing,
        } => WorldEvent::UpdateDirection {
            agent: AgentId(agent),
            direction,
            facing,
        },
        A::UpdateFlags { agent, flags } => WorldEvent::UpdateFlags {
            agent: AgentId(agent),
            flags,
        },
        A::UpdateMaxSpeed { agent, max_speed } => WorldEvent::UpdateMaxSpeed {
            agent: AgentId(agent),
            max_speed,
        },
        A::UpdateMoveAbort { agent } => WorldEvent::UpdateMoveAbort {
            agent: AgentId(agent),
        },
        A::UpdateMovePath { agent, dest, plane } => WorldEvent::UpdateMovePath {
            agent: AgentId(agent),
            dest: point(dest),
            plane,
        },
        A::UpdateMoveTarget {
            agent,
            dest,
            plane,
            move_target,
        } => WorldEvent::UpdateMoveTarget {
            agent: AgentId(agent),
            dest: point(dest),
            plane,
            move_target,
        },
        A::UpdateMoveType {
            agent,
            move_speed,
            facing,
        } => WorldEvent::UpdateMoveType {
            agent: AgentId(agent),
            move_speed,
            facing,
        },
        A::UpdatePoint { agent, point: at } => WorldEvent::UpdatePoint {
            agent: AgentId(agent),
            point: point(at),
        },
        A::UpdateRotateAbort { agent } => WorldEvent::UpdateRotateAbort {
            agent: AgentId(agent),
        },
        A::UpdateRotation {
            agent,
            target_angle,
            rate,
        } => WorldEvent::UpdateRotation {
            agent: AgentId(agent),
            target_angle,
            rate,
        },
        A::UpdateTeamToken { agent, token } => WorldEvent::UpdateTeamToken {
            agent: AgentId(agent),
            token,
        },
        _ => return None,
    })
}

const fn point(p: agent::MapPoint) -> MapPoint {
    MapPoint::new(p.x, p.y, p.plane)
}

const fn world_spawn(s: &agent::Spawn) -> Spawn {
    Spawn {
        agent: AgentId(s.agent),
        model_id: s.model_id,
        kind: AgentKind::from_wire(s.kind),
        flags: s.flags,
        point: point(s.point),
        direction: s.direction,
        facing: s.facing,
        max_speed: s.max_speed,
        move_speed: s.move_speed,
        radius: s.radius,
        team_token: s.team_token,
        team_radius: s.team_radius,
        stop_movement: s.stop_movement,
        stop_rotation: s.stop_rotation,
        time: s.time,
        path_around_count: s.path_around_count,
        velocity: s.velocity,
        target: point(s.target),
        move_target: s.move_target,
        segment: point(s.segment),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod summary_log_tests;

//! Each decoded `StoC` message to its feed.

use super::{
    AgentEvent, GameMessage, ItemMessage, JournalHandling, KindEvent, MAX_QUEUED_AGENT_EVENTS,
    MAX_QUEUED_BUFF_EVENTS, MAX_QUEUED_CHAT_MESSAGES, MAX_QUEUED_CINEMATIC_EVENTS,
    MAX_QUEUED_ITEM_EVENTS, MAX_QUEUED_KIND_EVENTS, MAX_QUEUED_MAP_EVENTS, MAX_QUEUED_MUSIC_CUES,
    MAX_QUEUED_PARTY_EVENTS, MAX_QUEUED_SKILL_EVENTS, MAX_QUEUED_UNDELIVERED, MapMessage, Message,
    MiscMessage, PartyEvent, VecDeque,
};
use super::{
    BuffMessage, ChatAccumulator, ChatMessage, CinematicMessage, GuildMisc,
    MAX_QUEUED_GUILD_EVENTS, OwnState, Redirect, SkillMessage,
};
use eden_network::game::typed::NotifyMessage;

/// A feed's queue: at `MAX` it loses its oldest, and counts it.
#[derive(Debug)]
pub(super) struct Queue<T, const MAX: usize> {
    items: VecDeque<T>,
    pub(super) dropped: u64,
}

impl<T, const MAX: usize> Default for Queue<T, MAX> {
    fn default() -> Self {
        Self {
            items: VecDeque::new(),
            dropped: 0,
        }
    }
}

impl<T, const MAX: usize> Queue<T, MAX> {
    pub(super) fn push(&mut self, item: T) {
        if self.items.len() >= MAX {
            self.items.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.items.push_back(item);
    }

    /// All that is queued, oldest first.
    pub(super) fn take(&mut self) -> Vec<T> {
        self.items.drain(..).collect()
    }

    pub(super) fn len(&self) -> usize {
        self.items.len()
    }
}

/// What the decoded messages leave for the consumers: the queues and the
/// latest values.
#[derive(Default)]
pub(super) struct Feeds {
    /// Decoded messages the typed layer refused.
    pub(super) typed_errors: u64,
    /// Agent events not yet taken.
    pub(super) events: Queue<AgentEvent, MAX_QUEUED_AGENT_EVENTS>,
    /// `93` chunks awaiting their finalize.
    pub(super) chat: ChatAccumulator,
    /// Finalized chat not yet taken.
    pub(super) chat_messages: Queue<ChatMessage, MAX_QUEUED_CHAT_MESSAGES>,
    /// Skill events not yet taken.
    pub(super) skill_events: Queue<SkillMessage, MAX_QUEUED_SKILL_EVENTS>,
    /// Class records not yet taken.
    pub(super) kind_events: Queue<KindEvent, MAX_QUEUED_KIND_EVENTS>,
    /// Party events not yet taken.
    pub(super) party_events: Queue<PartyEvent, MAX_QUEUED_PARTY_EVENTS>,
    /// Buff messages not yet taken.
    pub(super) buff_events: Queue<BuffMessage, MAX_QUEUED_BUFF_EVENTS>,
    /// Inventory messages not yet taken.
    pub(super) item_events: Queue<ItemMessage, MAX_QUEUED_ITEM_EVENTS>,
    /// Map messages not yet taken.
    pub(super) map_events: Queue<MapMessage, MAX_QUEUED_MAP_EVENTS>,
    /// Cinematic messages not yet taken.
    pub(super) cinematic_events: Queue<CinematicMessage, MAX_QUEUED_CINEMATIC_EVENTS>,
    /// `262`'s ring indices not yet taken.
    pub(super) undelivered: Queue<u32, MAX_QUEUED_UNDELIVERED>,
    /// `411`'s music cues not yet taken.
    pub(super) music_cues: Queue<u32, MAX_QUEUED_MUSIC_CUES>,
    /// `13 PingResult`'s history (`crate::ping`).
    pub(super) ping: crate::ping::PingHistory,
    /// `252 VanquishStatus`'s `(killed, active)`.
    pub(super) vanquish: (u32, u32),
    /// Guild messages not yet taken.
    pub(super) guild_events: Queue<GuildMisc, MAX_QUEUED_GUILD_EVENTS>,
    /// `421`'s destination, until [`GameLink::take_redirect`]. One slot: the
    /// session stops on it, so a second cannot follow on this connection.
    pub(super) redirect: Option<Redirect>,
    /// `181 Prefs`' newest blob, until [`GameLink::take_char_prefs`].
    pub(super) char_prefs: Option<Vec<u8>>,
    /// The player's own character in this instance ([`GameLink::own_state`]).
    pub(super) own: OwnState,
}

impl Feeds {
    /// Routes one decoded message to its feed: the plain queues here, the
    /// `Notify` and remaining families in [`Self::notify`] / [`Self::typed`].
    pub(super) fn route(
        &mut self,
        message: &Message<'_>,
        value: &mut Option<u32>,
    ) -> JournalHandling {
        let typed = GameMessage::from_message(message);
        if let Ok(typed) = &typed {
            self.own.observe(typed);
        }
        match typed {
            // The session leaves and ends on it (`Redirected`); keep where it goes.
            Ok(GameMessage::Redirect(to)) => {
                self.redirect = Some(to);
                JournalHandling::Handled
            }
            Ok(GameMessage::Skill(skill)) => {
                self.skill_events.push(skill);
                JournalHandling::Handled
            }
            Ok(GameMessage::Party(party)) => {
                self.party_events.push(PartyEvent::Message(party));
                JournalHandling::Handled
            }
            Ok(GameMessage::Buff(buff)) => {
                self.buff_events.push(buff);
                JournalHandling::Handled
            }
            Ok(GameMessage::Map(map)) => {
                self.map_events.push(map);
                JournalHandling::Handled
            }
            Ok(GameMessage::Cinematic(cinematic)) => {
                self.cinematic_events.push(cinematic);
                JournalHandling::Handled
            }
            // At most the ring's 16 slots matter; a flood keeps the newest.
            Ok(GameMessage::Undelivered { ring_index }) => {
                self.undelivered.push(ring_index);
                JournalHandling::Handled
            }
            Ok(GameMessage::MusicCue { cue }) => {
                self.music_cues.push(cue);
                JournalHandling::Handled
            }
            // The ping result (`crate::ping`).
            Ok(GameMessage::PingResult { value: ms }) => {
                self.ping.record(ms);
                *value = Some(ms);
                JournalHandling::Handled
            }
            Ok(GameMessage::Notify(notify)) => self.notify(notify),
            Ok(typed) => self.typed(typed, value),
            Err(_) => {
                self.typed_errors = self.typed_errors.saturating_add(1);
                JournalHandling::Untyped
            }
        }
    }

    /// The `Notify` family: what [`item_of_notify`] takes goes to the item
    /// feed, the rest is traced.
    fn notify(&mut self, notify: NotifyMessage) -> JournalHandling {
        match item_of_notify(notify) {
            Ok(item) => {
                self.item_events.push(item);
                JournalHandling::Handled
            }
            // No consumer yet: typed, and traced.
            Err(notify) => {
                tracing::trace!(?notify, "StoC notify (no consumer)");
                JournalHandling::Typed
            }
        }
    }

    /// The typed families [`Self::route`] does not take itself.
    pub(super) fn typed(&mut self, typed: GameMessage, value: &mut Option<u32>) -> JournalHandling {
        match typed {
            GameMessage::Item(item) => {
                // `345` also reaches the kind feed, for the
                // select guard (`eden_client::qol::select_guard::Pickups`).
                if let ItemMessage::Pickup { item: picked, .. } = item {
                    self.kind_events
                        .push(KindEvent::ItemPickup { item: picked });
                }
                self.item_events.push(item);
                JournalHandling::Handled
            }
            // `14 SendText`, the game server's
            // system text (the chat, as `AtoC 13`; the item feed).
            GameMessage::SystemText(t) => {
                self.item_events.push(ItemMessage::SystemText(t));
                JournalHandling::Handled
            }
            // `380` and the account's item unlocks (`17`, `25`–`27`): the
            // `PvP` equipment window's filters (the inventory feed).
            m @ (GameMessage::ChapterMask(_)
            | GameMessage::Misc(
                MiscMessage::ItemUnlocked { .. }
                | MiscMessage::ItemLocked { .. }
                | MiscMessage::ItemUnlockInitFinalize,
            )) => {
                let event = match m {
                    GameMessage::ChapterMask(bytes) => ItemMessage::ChapterMask(bytes),
                    GameMessage::Misc(MiscMessage::ItemUnlocked { item, flag, words }) => {
                        ItemMessage::ItemUnlocked { item, flag, words }
                    }
                    GameMessage::Misc(MiscMessage::ItemLocked { item }) => {
                        ItemMessage::ItemLocked { item }
                    }
                    _ => ItemMessage::ItemUnlockInitFinalize,
                };
                self.item_events.push(event);
                JournalHandling::Handled
            }
            GameMessage::Misc(misc) => self.misc(misc, value),
            // `153`: the mission's unlocked bit, for the world map's
            // tags (the session's sequencing reads it on its own).
            GameMessage::MissionUnlock { map_id, flag } => {
                self.map_events.push(MapMessage::MissionUnlock {
                    mission: map_id,
                    flag,
                });
                JournalHandling::Handled
            }
            GameMessage::MissionFlags { flags } => {
                tracing::debug!(flags, "StoC 38967 wire 404 flag word (no consumer)");
                JournalHandling::Typed
            }
            // `242`, the player's own team token
            // message, for the relation's `own`.
            GameMessage::TeamToken { token } => {
                self.map_events.push(MapMessage::OwnTeamToken { token });
                JournalHandling::Handled
            }
            GameMessage::AgentClass { agent, class } => {
                tracing::debug!(agent = agent.0, class, "StoC 36 UpdateClass (model kept)");
                JournalHandling::Typed
            }
            typed => self.agent_and_chat(typed),
        }
    }

    /// Everything else: the controlled agent, the instance info, the class,
    /// agent and blank feeds, and the chat accumulator.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "the last arm of `typed`, which owns the message"
    )]
    pub(super) fn agent_and_chat(&mut self, typed: GameMessage) -> JournalHandling {
        let mut fed = false;
        // `34 Reporter`'s agent is the player's controlled
        // character: the
        // party window's local row, the skill bar, the effects.
        // Not `409 MapData +0x04`, which is not the player's agent.
        if let GameMessage::Reporter { agent, .. } = typed {
            self.party_events.push(PartyEvent::Controlled(agent.0));
            fed = true;
        }
        // `409` / `420`: the instance's mission, map, district and
        // language, for the district list (`MapMessage::InstanceInfo`).
        let tail = match &typed {
            GameMessage::MapData { tail, .. } => *tail,
            _ => None,
        };
        if let GameMessage::MapData {
            map_id,
            bytes,
            word_10,
            ..
        }
        | GameMessage::Reconnect {
            map_id,
            bytes,
            word_10,
            ..
        } = &typed
        {
            self.map_events.push(MapMessage::InstanceInfo {
                mission: *map_id,
                map: bytes[0],
                district: *word_10,
                language: bytes[1],
                observer: bytes[2],
                tail,
            });
            fed = true;
        }
        if let Some(kind) = KindEvent::from_message(&typed) {
            self.kind_events.push(kind);
            fed = true;
        }
        if let Some(agent_event) = AgentEvent::from_message(&typed) {
            self.events.push(agent_event);
            fed = true;
        }
        // `62` / `90` also ride the item feed, in
        // wire order with `170` (the party's team agents), and `33` with the
        // health notifies.
        let blank = match typed {
            GameMessage::AgentDestroy { agent } => {
                Some(ItemMessage::AgentDestroyed { agent: agent.0 })
            }
            GameMessage::AgentBlank { agent } => Some(ItemMessage::BlankAgent { agent: agent.0 }),
            GameMessage::PlayerBlank { player_number } => Some(ItemMessage::ClassPlayerBlank {
                player: player_number,
            }),
            _ => None,
        };
        if let Some(item) = blank {
            self.item_events.push(item);
            fed = true;
        }
        // A chunk joins the accumulator; its finalize is the line.
        if matches!(typed, GameMessage::ChatChunk(_)) {
            fed = true;
        }
        if let Some(chat_message) = self.chat.push(&typed) {
            self.chat_messages.push(chat_message);
            fed = true;
        }
        if fed {
            JournalHandling::Handled
        } else {
            JournalHandling::Typed
        }
    }
}

/// The `Notify` family's points and NPC texts, for the item feed; any other
/// message comes back.
fn item_of_notify(notify: NotifyMessage) -> Result<ItemMessage, NotifyMessage> {
    Ok(match notify {
        // `164`: the agent view's projectiles (`CastFeed`), carried
        // with the item stream as `53` is.
        NotifyMessage::LaunchPoint {
            agent,
            at,
            flight,
            effect,
            word,
            flag,
        } => ItemMessage::LaunchPoint {
            agent,
            bits: [at.point.x.to_bits(), at.point.y.to_bits(), flight.to_bits()],
            plane: at.plane,
            effect,
            word,
            flag,
        },

        // `161`: an effect at a world point (the agent view's
        // special-point effect ghost).
        NotifyMessage::EffectPoint {
            at,
            agent,
            effect,
            byte_18,
            byte_1c,
        } => ItemMessage::EffectPoint {
            bits: [at.point.x.to_bits(), at.point.y.to_bits()],
            plane: at.plane,
            agent,
            effect,
            byte_18,
            byte_1c,
        },

        // `167`: a missile's landing, the action a hit's contact
        // sound links through (`CastFeed::missile_land`).
        NotifyMessage::ProjectileLand {
            agent,
            word,
            damage,
        } => ItemMessage::ProjectileLand {
            agent,
            word,
            damage,
        },

        // `158`, the Objective Timer's
        // `DisplayDialogue` (the item feed).
        NotifyMessage::Dialogue {
            agent,
            name,
            flag,
            line,
        } => ItemMessage::Dialogue {
            agent,
            name,
            flag,
            line,
        },

        // `165`, GWToolbox's NPC bubbles as emote chat
        // (the item feed).
        NotifyMessage::Monolog { agent, text } => ItemMessage::Monolog { agent, text },
        notify => return Err(notify),
    })
}

//! [`GameLink`]'s reads: where the link is, what its feeds hold, and its end.

use super::{
    AgentEvent, Arc, BuffMessage, ChatMessage, CinematicMessage, CreatedCharacter,
    CreationRejected, Duration, GameLink, GuildMisc, ItemMessage, JournalSink, KindEvent,
    LinkCounters, LinkError, MapJoinEvent, MapLoad, MapMessage, OwnState, PartyEvent, Phase,
    Redirect, SkillMessage, SocketNotifySink,
};

impl GameLink {
    /// Hands every message in both directions to `sink` from now on, as
    /// metadata only (`eden_core::journal`: opcode, length, handling).
    pub fn set_journal(&self, sink: JournalSink) {
        self.shared.lock().journal = Some(sink);
    }

    /// Drops the messages `list` names from now on
    /// ([`crate::block_list`]: a `StoC` before Eden's feeds, a `CtoS` before
    /// the cipher).
    pub fn set_block_list(&self, list: Arc<crate::block_list::BlockList>) {
        self.shared.lock().blocks = Some(list);
    }

    /// The sink to hand to the transport's `connect`.
    ///
    /// The link adopts its `ConnectionId` from the
    /// `SocketNotify::Connected` event, so nothing has to be told the
    /// connection afterwards — see the module docs.
    #[must_use]
    pub fn sink(&self) -> Arc<dyn SocketNotifySink> {
        // Unsizing happens on the assignment; `Arc::clone` would infer the
        // annotated type and fail, and `as` is a `trivial_casts` violation.
        let shared = Arc::clone(&self.shared);
        let sink: Arc<dyn SocketNotifySink> = shared;
        sink
    }

    /// Where the session is.
    #[must_use]
    pub fn phase(&self) -> Phase {
        self.shared.lock().session.phase()
    }

    /// `405 LoadMap`'s payload, once it has arrived.
    #[must_use]
    pub fn map_load(&self) -> Option<MapLoad> {
        self.shared.lock().session.map_load()
    }

    /// The counters.
    #[must_use]
    pub fn counters(&self) -> LinkCounters {
        let state = self.shared.lock();
        let feeds = &state.feeds;
        LinkCounters {
            decoded: state.session.decoded(),
            unhandled: state.session.unhandled(),
            last_opcode: state.session.last_opcode(),
            chat_overflowed: feeds.chat.overflowed(),
            typed_errors: feeds.typed_errors,
            agent_events_dropped: feeds.events.dropped,
            chat_messages_dropped: feeds.chat_messages.dropped,
            skill_events_dropped: feeds.skill_events.dropped,
            kind_events_dropped: feeds.kind_events.dropped,
            party_events_dropped: feeds.party_events.dropped,
            buff_events_dropped: feeds.buff_events.dropped,
            item_events_dropped: feeds.item_events.dropped,
            map_events_dropped: feeds.map_events.dropped,
            cinematic_events_dropped: feeds.cinematic_events.dropped,
            undelivered_dropped: feeds.undelivered.dropped,
            music_cues_dropped: feeds.music_cues.dropped,
            guild_events_dropped: feeds.guild_events.dropped,
            ..state.counters
        }
    }

    /// Takes the chat messages finalized since the last call, in wire order —
    /// the chat window's feed (sending is [`Self::send_chat`]). Every text,
    /// sender name and guild tag in a [`ChatMessage`]
    /// redacts its `Debug`; validating and resolving the coded text is the
    /// client's.
    pub fn take_chat_messages(&self) -> Vec<ChatMessage> {
        self.shared.lock().feeds.chat_messages.take()
    }

    /// Takes the skill messages decoded since the last call, in wire order —
    /// the skill bar's and skills window's feed ([`SkillMessage`]: the two
    /// skill bitmaps, the bars and their per-slot events; numbers only).
    /// Applying them (carry-over, recharge deadlines, the pending refcount)
    /// is the consumer's.
    pub fn take_skill_events(&self) -> Vec<SkillMessage> {
        self.shared.lock().feeds.skill_events.take()
    }

    /// Takes the class records decoded since the last call, in wire order —
    /// what each tagged model id is ([`KindEvent`]: `86` NPCs, `89` players
    /// with their names, `90` cleared slots). The feed `eden-client`'s
    /// `AgentKinds` and chat's sender names are filled from.
    pub fn take_kind_events(&self) -> Vec<KindEvent> {
        self.shared.lock().feeds.kind_events.take()
    }

    /// Takes the party events decoded since the last call, in wire order —
    /// the party window's feed ([`PartyEvent`]; numbers only). Keeping the
    /// membership is the consumer's.
    pub fn take_party_events(&self) -> Vec<PartyEvent> {
        self.shared.lock().feeds.party_events.take()
    }

    /// Takes the buff messages decoded since the last call, in wire order —
    /// the effect monitors' feed ([`BuffMessage`]; numbers only). Keeping the
    /// buffs is the consumer's.
    pub fn take_buff_events(&self) -> Vec<BuffMessage> {
        self.shared.lock().feeds.buff_events.take()
    }

    /// Takes the inventory messages decoded since the last call, in wire
    /// order — the inventory windows' feed ([`ItemMessage`]). Keeping the
    /// items and bags is the consumer's.
    pub fn take_item_events(&self) -> Vec<ItemMessage> {
        self.shared.lock().feeds.item_events.take()
    }

    /// Takes the map messages decoded since the last call, in wire order —
    /// the exploration bits and others' compass strokes and pings
    /// ([`MapMessage`]). Keeping the grid and the strokes is the consumer's.
    pub fn take_map_events(&self) -> Vec<MapMessage> {
        self.shared.lock().feeds.map_events.take()
    }

    /// Takes the cinematic messages decoded since the last call, in wire
    /// order (`254`–`261`, [`CinematicMessage`]). Reassembling and playing
    /// the script is the consumer's.
    pub fn take_cinematic_events(&self) -> Vec<CinematicMessage> {
        self.shared.lock().feeds.cinematic_events.take()
    }

    /// Takes `262`'s ring indices since the last call: sent
    /// chat lines the game server could not deliver.
    pub fn take_undelivered(&self) -> Vec<u32> {
        self.shared.lock().feeds.undelivered.take()
    }

    /// Takes `411 MusicCue`'s cues since the last call, in wire order.
    /// Receive-only: the sound engine turns each into
    /// a music event.
    pub fn take_music_cues(&self) -> Vec<u32> {
        self.shared.lock().feeds.music_cues.take()
    }

    /// Takes the map id <-> map file messages since the last call, in wire
    /// order (`eden_network::game::map_join`).
    pub fn take_map_join_events(&self) -> Vec<MapJoinEvent> {
        self.shared.lock().map_join.take()
    }

    /// The client's ping times, `(current, average)`
    /// ms (`crate::ping`); `(0, 0)` before the first `13 PingResult`.
    pub fn ping_times(&self) -> (u32, u32) {
        self.shared.lock().feeds.ping.times()
    }

    /// `252 VanquishStatus`'s latest `(killed, active)`;
    /// `(0, 0)` before one.
    pub fn vanquish_status(&self) -> (u32, u32) {
        self.shared.lock().feeds.vanquish
    }

    /// Takes `181 Prefs`' newest blob since the last call: the playing
    /// character's preferences. Account data.
    pub fn take_char_prefs(&self) -> Option<Vec<u8>> {
        self.shared.lock().feeds.char_prefs.take()
    }

    /// What this link's instance has told of the player's own character.
    #[must_use]
    pub fn own_state(&self) -> OwnState {
        self.shared.lock().feeds.own.clone()
    }

    /// Takes the guild messages (`278`–`308`) since the last call,
    /// in wire order: [`crate::guild::GuildTable`]'s feed. Every key redacts
    /// its `Debug`.
    pub fn take_guild_events(&self) -> Vec<GuildMisc> {
        self.shared.lock().feeds.guild_events.take()
    }

    /// `392`'s character, once it has arrived (phase `CharacterCreated`).
    /// Cloned out of the lock; its `Debug` prints the map and two lengths.
    #[must_use]
    pub fn created_character(&self) -> Option<CreatedCharacter> {
        self.shared.lock().session.created_character().cloned()
    }

    /// The last `395` since the last [`Self::create_character`].
    #[must_use]
    pub fn creation_rejection(&self) -> Option<CreationRejected> {
        self.shared.lock().session.creation_rejection()
    }

    /// Takes `421 Redirect`'s destination, once it has arrived: the server
    /// handing this connection to another instance. The session says `CtoS 8`
    /// and stops on it (to the link it is a close), so this is how a consumer tells a
    /// redirect from a disconnect. [`Redirect::socket_v4`] is where to
    /// connect; the two tokens fill the next connect header. `Debug` redacts
    /// the address and both tokens.
    pub fn take_redirect(&self) -> Option<Redirect> {
        self.shared.lock().feeds.redirect.take()
    }

    /// Takes the agent events decoded since the last call, in wire order —
    /// the world model's feed ([`AgentEvent`]; plain `Copy` values, no text).
    pub fn take_agent_events(&self) -> Vec<AgentEvent> {
        self.shared.lock().feeds.events.take()
    }

    /// Takes the latched failure, if the link has one.
    ///
    /// **Latched rather than returned**, because the failure happens inside
    /// the transport's reader callback where there is no caller to return it
    /// to. Taking it leaves `None` behind; the link stays stopped either way.
    #[must_use]
    pub fn take_error(&self) -> Option<LinkError> {
        self.shared.lock().error.take()
    }

    /// Blocks until `405 LoadMap` has arrived, the link stops, or `timeout`
    /// elapses.
    ///
    /// This is what the whole crate exists to reach: a map id and a spawn
    /// point, from a live sequence rather than a fixture.
    ///
    /// # Errors
    ///
    /// [`LinkError::TimedOut`], [`LinkError::Stopped`] if the link failed or
    /// the peer went away, or the latched cause if there is one — the latched
    /// cause is preferred, because *"the session refused `StoC` 318"* is worth
    /// more than *"it stopped"*.
    pub fn wait_for_map(&self, timeout: Duration) -> Result<MapLoad, LinkError> {
        let deadline = std::time::Instant::now();
        let mut state = self.shared.lock();
        loop {
            if let Some(load) = state.session.map_load() {
                return Ok(load);
            }
            if let Some(error) = state.error.take() {
                return Err(error);
            }
            if state.session.phase() == Phase::Stopped {
                return Err(LinkError::Stopped {
                    phase: Phase::Stopped,
                });
            }
            let waited = deadline.elapsed();
            let Some(remaining) = timeout.checked_sub(waited) else {
                return Err(LinkError::TimedOut {
                    waited,
                    phase: state.session.phase(),
                });
            };
            let (next, timed_out) = self
                .shared
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next;
            if timed_out.timed_out() && state.session.map_load().is_none() {
                return Err(LinkError::TimedOut {
                    waited: deadline.elapsed(),
                    phase: state.session.phase(),
                });
            }
        }
    }

    /// Clears the instance-scoped state so a second instance can load on the
    /// **same connection**, with no reconnect and no re-key.
    ///
    /// The client changes map without changing connection: `CtoS 10`, the game
    /// handshake, is sent once per connection.
    ///
    /// It forwards to `GameSession::reset_instance`, which drops `map_load`
    /// and returns the phase to `InstanceHead` unless the link has stopped.
    /// **The ciphers, the connection and the key exchange are untouched**: RC4
    /// keystream position is message order, so re-keying here would
    /// desynchronise a stream the server never re-keyed.
    ///
    /// **The caller decides when.** Nothing on the game link announces a new
    /// instance — the request rides the *account* link as `CtoA 41` or
    /// `CtoA 37` — so this is deliberately a method
    /// and not a message handler. `crate::transcript` calls it on its `CtoA`
    /// records; a live client will call it from the client context.
    pub fn reset_instance(&self) {
        let mut state = self.shared.lock();
        state.session.reset_instance();
        state.feeds.own = OwnState::default();
        self.shared.changed.notify_all();
    }

    /// Closes the connection and stops the session.
    ///
    /// Idempotent. The transport's `disconnect` is itself idempotent and
    /// silent about an unknown id.
    pub fn disconnect(&self) {
        let mut state = self.shared.lock();
        self.shared.close(&mut state);
    }
}

//! The reconnect record: kept at a join, offered after a loss or a restart,
//! played by Play's reconnect arm.

use super::{
    AuthTransport, Clock, Duration, Flow, FlowError, FlowFailure, FlowStage, FlowUpdate,
    GameTransport, PortalSignIn, ReconnectRecord, RedirectClientResponse, Session,
};

/// The client accepts a record written less than 11 minutes ago (`minutes since
/// 2001 UTC − written < 0xb`) and rewrites it every 60 s while in a game, so
/// the window runs from the link's last minute. Assumed: the minute granularity
/// taken as elapsed time.
pub const RECONNECT_WINDOW: Duration = Duration::from_mins(11);

/// The reconnect refresh timer's period: the record on disk is rewritten
/// every 60 s while in a game.
pub const RECONNECT_REWRITE: Duration = Duration::from_mins(1);

/// Where the reconnect record outlives the
/// process ([`super::super::reconnect_data`]): The archive file 11 when Eden runs on
/// the client's archive, else Eden's own record file
/// (`eden_store::LocalRecord`). Without one the record lives in memory only.
pub struct ReconnectPersist {
    /// The store.
    pub store: Box<dyn eden_store::LocalRecord>,
    /// This executable's `BuildId`, written into and checked against the
    /// record.
    pub build_id: u32,
    /// Minutes since 2001 UTC
    /// ([`super::super::reconnect_data::minutes_since_2001_now`] in a live run).
    pub minutes: Box<dyn Fn() -> u32 + Send>,
}

impl std::fmt::Debug for ReconnectPersist {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReconnectPersist")
            .field("build_id", &self.build_id)
            .finish_non_exhaustive()
    }
}

impl<P, A, G, C> Flow<P, A, G, C>
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport,
    C: Clock,
{
    /// Keep the reconnect record in `persist`
    /// across runs (written at each join and every [`RECONNECT_REWRITE`],
    /// deleted at a leave or a No; read at the login).
    #[must_use]
    pub fn with_reconnect_persist(mut self, persist: ReconnectPersist) -> Self {
        self.persist = Some(persist);
        self
    }

    /// The reconnect prompt's answer: Yes plays the account's current
    /// character, which joins the kept instance ([`Self::play`]'s reconnect
    /// arm); No deletes the record and stays at character select.
    ///
    /// # Errors
    ///
    /// As [`Self::play`]; nothing off character select or without a
    /// current character.
    pub fn answer_reconnect(&mut self, yes: bool) -> Result<(), FlowError> {
        let lost = std::mem::take(&mut self.lost_link);
        if !yes {
            self.reconnect = None;
            self.delete_persisted();
            // The timed prompt's No goes to the login.
            if lost {
                self.teardown();
                self.set_stage(FlowStage::Login { failure: None });
            }
            return Ok(());
        }
        let slot = self.session.as_ref().and_then(Session::current_slot);
        let Some(slot) = slot.filter(|_| self.stage == FlowStage::CharSelect) else {
            return Ok(());
        };
        // After a loss the session only reconnects: a record past its window
        // (or for another character) is the lost link's failure, to the login
        // (Assumed: the client's Yes with an invalid record shows `0xb8fe`).
        if lost && self.reconnect_for(slot).is_none() {
            self.fail(FlowFailure::GameDisconnected);
            return Ok(());
        }
        self.play(slot)
    }

    /// The login's read: a valid record for the current
    /// character becomes the kept one and raises [`FlowUpdate::ReconnectOffer`].
    pub(super) fn offer_persisted(&mut self) {
        let Some(persist) = self.persist.as_ref() else {
            return;
        };
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let Some(guid) = session
            .current_slot()
            .and_then(|s| session.reconnect_target(s))
        else {
            return;
        };
        let Some(bytes) = persist.store.read() else {
            return;
        };
        let now_minutes = (persist.minutes)();
        let data = match super::super::reconnect_data::ReconnectData::decode_for(
            &bytes,
            persist.build_id,
            now_minutes,
            guid,
        ) {
            Ok(data) => data,
            Err(error) => {
                tracing::info!(%error, "session flow: the kept reconnect record is not used");
                return;
            }
        };
        let age = Duration::from_mins(u64::from(now_minutes.saturating_sub(data.written)));
        let now = self.clock.now();
        self.reconnect = Some(ReconnectRecord {
            redirect: data.redirect,
            mission_map: Some(data.mission_map),
            character_guid: data.character,
            refreshed: now.checked_sub(age).unwrap_or(now),
        });
        self.updates.push_back(FlowUpdate::ReconnectOffer);
    }

    /// The reconnect-data write: the kept record to the store, or the store's
    /// record deleted when the instance is an outpost (mission map id 0),
    /// the one in memory with it: an outpost is never reconnected to.
    pub(super) fn write_persisted(&mut self) {
        let Some(record) = self.reconnect else {
            return;
        };
        let kind = self
            .zone_kinds
            .as_ref()
            .and_then(|k| k.kind(record.redirect.map_id))
            .unwrap_or_default();
        let mission_map = crate::instance::join_map(record.mission_map, kind);
        if mission_map == crate::instance::OUTPOST {
            self.reconnect = None;
            self.delete_persisted();
            return;
        }
        let Some(persist) = self.persist.as_ref() else {
            return;
        };
        self.persist_written = Some(self.clock.now());
        let data = super::super::reconnect_data::ReconnectData {
            redirect: record.redirect,
            mission_map,
            // 0 for Play and every redirect (`ui_flow::adapters`'
            // `PLAY_UNKNOWN1`). Assumed here.
            unknown1: 0,
            character: record.character_guid,
            written: (persist.minutes)(),
        };
        if let Err(error) = persist.store.write(&data.encode(persist.build_id)) {
            tracing::debug!(%error, "session flow: the reconnect record was not written");
        }
    }

    /// Deletes the record; the rewrite timer stops.
    pub(super) fn delete_persisted(&mut self) {
        self.persist_written = None;
        if let Some(persist) = self.persist.as_ref()
            && let Err(error) = persist.store.delete()
        {
            tracing::debug!(%error, "session flow: the reconnect record was not deleted");
        }
    }

    /// The kept record, when it is for the character at `index` (the
    /// account's current one) and inside [`RECONNECT_WINDOW`]. An expired
    /// record is dropped.
    pub(super) fn reconnect_for(&mut self, index: usize) -> Option<ReconnectRecord> {
        let record = self.reconnect?;
        if self.clock.now().saturating_duration_since(record.refreshed) >= RECONNECT_WINDOW {
            self.reconnect = None;
            return None;
        }
        let guid = self.session.as_ref()?.reconnect_target(index)?;
        (guid == record.character_guid).then_some(record)
    }

    /// Play's reconnect arm (`Session::reconnect`): `CtoA 14 {1}`, then the
    /// kept instance joined at once; its stream opens with `StoC 420`.
    pub(super) fn reconnect(
        &mut self,
        index: usize,
        record: ReconnectRecord,
        status: u32,
    ) -> Result<(), FlowError> {
        const WHAT: &str = "a reconnect";
        let Some(session) = self.session.as_mut() else {
            return Err(FlowError::OutOfOrder { what: WHAT });
        };
        let directives = session
            .reconnect(index, record.redirect, record.character_guid, status)
            .map_err(|_| FlowError::OutOfOrder { what: WHAT })?;
        tracing::info!(
            status,
            "session flow: reconnecting to the kept instance (CtoA 14)"
        );
        self.reconnecting = true;
        self.join_unloaded = true;
        self.set_stage(FlowStage::Joining);
        self.run_or_fail(directives);
        Ok(())
    }

    /// The reconnect-data write at a join: the instance becomes the record.
    pub(super) fn keep_reconnect(
        &mut self,
        redirect: RedirectClientResponse,
        mission_map: Option<u32>,
        character_guid: eden_account::msg::Guid,
    ) {
        self.reconnect = Some(ReconnectRecord {
            redirect,
            mission_map,
            character_guid,
            refreshed: self.clock.now(),
        });
        self.join_unloaded = true;
        self.write_persisted();
    }
}

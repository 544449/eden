//! Edge 18: Play — the account link's half of entering the game.
//!
//! ```text
//!   Pregame ── play(i) ──▶ CtoA 10 {name} (skipped for the current character)
//!   CharacterSelectSent ◀── AtoC 17 (re-select) + AtoC 3 ok
//!                     ──▶ {CtoA 14 {1}, CtoA 41 {trans, gameType, lastOutpost, 0, t, l}}
//!                      or {CtoA 14 {1}, CtoA 37 {trans, 2, 0, 0, t, guild Guid}}
//!   PlayInstanceRequested ◀── AtoC 9 ──▶ Directive::ConnectGame
//!   PlayInstance (the game link runs; eden-network / eden-link)
//!   PlayInstance ── leave_game ──▶ CtoA 14 {0} ──▶ Pregame (the link stays up)
//! ```
//!
//! # Rules
//!
//! - **`CtoA 41`'s words** are `{trans, gameType, mapId, district, territory,
//!   language}`. `mapId` equals the character's `lastOutpost` and `AtoC 9`'s
//!   map id in the same transaction. **`gameType` is the zone's**, read here
//!   from the zone kinds the game executable carries
//!   ([`Session::with_zone_kinds`], `counts::play_game_type`): 0 only for kind
//!   13 (the Great Temple of Balthazar), 3 for an outpost of kind 10 (Gadd's
//!   Encampment, Ascalon City). A map past the zone table is refused with
//!   nothing sent ([`SessionError::MapPastZoneTable`]).
//! - **Where a Play goes** ([`Place`]): a character whose summary names a guild
//!   hall goes there with `CtoA 37`, and neither its `lastOutpost` nor the
//!   preferred district is read; a summary that did not import, or an outpost
//!   of zone kind [`NO_ENTRY_KIND`], goes to mission 0 in the current
//!   territory, language `-1`; every other one to its `lastOutpost`. The hall
//!   is its own guild's, named only while the character was last in it, so a
//!   guild's member in a town goes to the town.
//! - **Net error 20 asks again**: for a guild hall or a mission other than 0,
//!   the client shows no box but sends `CtoA 41 {trans, 1, 0, 0, current
//!   territory, -1}` once ([`Session::ask_again`]); any other error, or a
//!   second one, goes to the error box (the default text for 20). What the
//!   server does with mission 0 is not known.
//! - **The territory and language** are `district::play_district`'s: from
//!   character select, the preferred district (prefs 4/3 of the account blob)
//!   when the home territory may travel to it, else — and for a character
//!   created this session — the current territory and `-1`. Assumed: a pref
//!   with no record reads 0; the mission language at character select is 0.
//!   Retail rewrites prefs 3/4 on every outpost load, Eden keeps the login
//!   blob's (a re-Play after a leave may differ).
//! - **Select before request, and only for another character.**
//!   The account's current character is played at once; another one gets the
//!   character select alone, with the screen disabled behind a wait dialog.
//!   Assumed: the select's completion then plays. A refused select is terminal
//!   on this link ([`SessionError::SelectRefused`]).
//! - **`14` before `41`.** The client sets the player status `(1)` before the
//!   redirect. Assumed: the two go in one write.
//! - **The two GUIDs the game connect header carries** (`GameConnectHeader`,
//!   `eden-network`) come from this link: the account's from the login
//!   `AtoC 17`, the character's from its `AtoC 7` record — which `AtoC 17`'s
//!   current character equals, and which the re-select `AtoC 17` changes to the
//!   selected character's (`atoc::AccountInfo::character_guid`). The re-select
//!   value wins where it arrives; it is also the only source for a character
//!   created in this session, whose `StoC 392` carries no `Guid` here.

use eden_account::msg::atoc::RedirectClientResponse;
use eden_account::msg::ctoa::{RequestGameInstance, RequestGuildHall};
use eden_account::msg::{CtoA, Guid, NET_SUCCESS};

use super::retail::PLAYER_STATUS_ONLINE;
use super::{AccountFields, Directive, PLAYER_STATUS_OFFLINE, Session, SessionError, SessionState};
use crate::maps::world_map::district::counts::play_game_type;
use crate::maps::world_map::district::{
    District, PreferredInputs, TERRITORY_CURRENT, play_district,
};
use crate::options::value;
use crate::options::wire::account_value;

/// `CtoA 41`'s game type for Play **when no zone kinds were given**
/// ([`Session::with_zone_kinds`]): the word for kind 13 (the Great Temple of
/// Balthazar), wrong for every other zone (module docs).
pub const PLAY_MAP_TYPE: u32 = 0;

/// Prefs 3/4 with no record in the account blob. Assumed: zero.
const PREF_UNSET: u32 = 0;

/// The mission language at character select, the fallback when pref 3
/// is not an outpost language of the territory. Assumed `0`: what the client
/// holds before (or after) a join is not known.
const SELECT_MISSION_LANGUAGE: u32 = 0;

/// Everything the game link's connect needs from the account link.
///
/// `Debug` is derived and prints nothing sensitive: [`RedirectClientResponse`]
/// prints the transaction and the map only, and [`Guid`] prints a marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameHandoff {
    /// `AtoC 9`: the two tokens, the map id and the server address.
    pub redirect: RedirectClientResponse,
    /// The account `Guid`, from the login `AtoC 17`.
    pub account_guid: Guid,
    /// The played character's `Guid`.
    pub character_guid: Guid,
}

/// Where a character's summary sends its Play (module docs).
///
/// `Debug` prints nothing sensitive: [`Guid`] prints a marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// The card's `lastOutpost`.
    Outpost,
    /// The hall of the guild with this `Guid`.
    GuildHall(Guid),
    /// The summary did not import: mission 0.
    Unread,
}

impl Place {
    /// Where `summary` sends its character.
    pub(super) const fn of(summary: &eden_account::msg::CharacterSummary) -> Self {
        if summary.has_guild {
            Self::GuildHall(summary.guild_guid)
        } else {
            Self::Outpost
        }
    }
}

/// The zone kind a Play never enters: mission 0 instead.
const NO_ENTRY_KIND: u32 = 0x15;
/// The mission a Play with no place of its own goes to.
const NO_PLACE_MISSION: u32 = 0;

/// `CtoA 41 RequestGameInstance`.
pub(super) const REQUEST_GAME_INSTANCE: u16 = 41;
/// `CtoA 37 RequestGuildHall`.
const REQUEST_GUILD_HALL: u16 = 37;

/// What an instance request asked for, as its refusal tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceAsk {
    /// The request's `CtoA`: 41, or 37 for a guild hall.
    pub opcode: u16,
    /// The map it asked for; for a guild hall, which goes by its guild, the
    /// card's (in the world 0, or the hall's own when no guild was named).
    pub map_id: u32,
    /// The district the refused request asked for (the client's error box
    /// picks its text for error 19 by it).
    pub district: u32,
    /// Refused with [`NET_ERROR_ASK_AGAIN`] first; the error is the second
    /// request's, for mission 0. `opcode` and `map_id` stay the first's.
    pub asked_again: bool,
}

impl InstanceAsk {
    /// Whether it asked for a guild hall.
    #[must_use]
    pub const fn guild_hall(&self) -> bool {
        self.opcode == REQUEST_GUILD_HALL
    }
}

/// A Play in flight: which card, and the request once it is sent.
#[derive(Clone, Copy, Debug)]
pub(super) struct PendingPlay {
    index: usize,
    /// `0` until the request is sent.
    trans: u32,
    /// The re-select `AtoC 17`'s character `Guid`, where one arrived.
    reselected: Option<Guid>,
    /// The redirect, once `AtoC 9` arrived.
    redirect: Option<RedirectClientResponse>,
    /// A character created this session: `CtoA 41` takes `{current, -1}`.
    created: bool,
    /// `CtoA 14`'s status ([`login_status`]).
    status: u32,
    /// Net error [`NET_ERROR_ASK_AGAIN`] on this request asks once more
    /// ([`Session::ask_again`]): a guild hall, or a mission other than 0.
    ask_again: bool,
    /// What the pending request asked for.
    ask: InstanceAsk,
}

/// The district a Play from character select asks for.
const PLAY_DISTRICT: u32 = 0;

/// A Play's ask before its request is made.
const NOTHING_ASKED: InstanceAsk = InstanceAsk {
    opcode: REQUEST_GAME_INSTANCE,
    map_id: NO_PLACE_MISSION,
    district: PLAY_DISTRICT,
    asked_again: false,
};

/// The net error on a refused `CtoA 41` / `CtoA 37` after which the client
/// asks once more, for [`ASK_AGAIN_MISSION`], instead of showing a box.
pub const NET_ERROR_ASK_AGAIN: u32 = 20;
/// The second request's game type.
const ASK_AGAIN_GAME_TYPE: u32 = 1;
/// The second request's mission.
const ASK_AGAIN_MISSION: u32 = 0;
/// The second request's district.
const ASK_AGAIN_DISTRICT: u32 = 0;
/// The second request's language, `-1`.
const ASK_AGAIN_LANGUAGE: u32 = u32::MAX;

/// The status `CtoA 14` carries for a Play. A Play passes the character
/// select's status override pick; a created character's first Play passes 4,
/// sent as 1. Eden sends online for any value out of range.
#[must_use]
pub const fn login_status(status: u32) -> u32 {
    if status < crate::friends::FRIEND_STATUSES as u32 {
        status
    } else {
        PLAYER_STATUS_ONLINE
    }
}

/// The guild hall's game type, for which the client sends `CtoA 37`; the zone
/// table's kind-4 row (`counts::GAME_TYPES`).
const GUILD_HALL_GAME_TYPE: u32 = 2;

/// `CtoA 37 {trans, 2, mission, 0, territory, guild}`: mission 0 for a
/// guild's hall.
fn guild_hall_request(trans: u32, mission: u32, territory: i32, guild: Guid) -> CtoA<'static> {
    CtoA::RequestGuildHall(RequestGuildHall {
        trans,
        map_type: GUILD_HALL_GAME_TYPE,
        map_id: mission,
        region: 0,
        territory: territory.cast_unsigned(),
        guid: guild,
    })
}

impl Session {
    /// Plays the character at `index` in [`PregameCharacters::characters`](crate::PregameCharacters::characters):
    /// `CtoA 10` unless it is the account's current character, then
    /// `{CtoA 14 {1}, CtoA 41}` in one write for the character's
    /// `lastOutpost`, or `CtoA 37` for its guild's hall (module docs).
    /// [`Directive::ConnectGame`] follows on `AtoC 9`; then [`Self::game_handoff`] has the
    /// connect's inputs.
    ///
    /// # Errors
    ///
    /// As [`Self::select_character`]; [`SessionError::MapPastZoneTable`] for a
    /// card whose map is past the zone table, with nothing sent.
    pub fn play(&mut self, index: usize) -> Result<Vec<Directive>, SessionError> {
        self.play_with_status(index, PLAYER_STATUS_ONLINE)
    }

    /// Preferences 4 (`territory`) and 3 (`language`) as the
    /// screens hold them now, which the next Play's district reads in place
    /// of the login blob's (the client reads the prefs live); `None` reads the
    /// blob's.
    pub const fn set_district_prefs(&mut self, prefs: Option<(u32, u32)>) {
        self.district_prefs = prefs;
    }

    /// [`Self::play`] with the character select's status pick:
    /// `CtoA 14 {login_status(status)}` ([`login_status`]).
    ///
    /// # Errors
    ///
    /// As [`Self::play`].
    pub fn play_with_status(
        &mut self,
        index: usize,
        status: u32,
    ) -> Result<Vec<Directive>, SessionError> {
        self.play_as(index, false, login_status(status))
    }

    /// [`Self::play`]; `created`: [`PendingPlay::created`].
    ///
    /// # Errors
    ///
    /// As [`Self::play`].
    pub(super) fn play_as(
        &mut self,
        index: usize,
        created: bool,
        status: u32,
    ) -> Result<Vec<Directive>, SessionError> {
        // Eden's substitute for retail's string compare on the name: a `Guid`
        // compare.
        let current = self
            .guids
            .get(index)
            .copied()
            .flatten()
            .is_some_and(|guid| Some(guid) == self.current_character);
        // A map past the zone table is refused before the select: nothing is
        // sent. A guild hall's Play does not read it.
        if self.place(index) == Place::Outpost
            && let Some(map_id) = self.card_map(index)
        {
            self.play_game_type(map_id)?;
        }
        let pending = PendingPlay {
            index,
            trans: 0,
            reselected: None,
            redirect: None,
            created,
            status,
            ask_again: false,
            ask: NOTHING_ASKED,
        };
        if current && self.state == SessionState::Pregame {
            self.play = Some(pending);
            return self.request_instance();
        }
        let out = self.select_character(index)?;
        self.play = Some(pending);
        Ok(out)
    }

    /// What the game link's connect needs, once `AtoC 9` has answered a
    /// [`Self::play`]; `None` before that.
    #[must_use]
    pub fn game_handoff(&self) -> Option<GameHandoff> {
        let play = self.play?;
        let redirect = play.redirect?;
        let character_guid = play
            .reselected
            .or_else(|| self.guids.get(play.index).copied().flatten())?;
        Some(GameHandoff {
            redirect,
            account_guid: self.account_guid?,
            character_guid,
        })
    }

    /// Leaves the game for character select: `CtoA 14 {0}` alone, the Play
    /// forgotten, back to [`SessionState::Pregame`] with this link up.
    /// The client's switch to character select sends the player status `(0)`
    /// with no goodbye; only logging out sends `13`. The game link's own leave
    /// is the driver's.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] unless a Play's game link was handed out
    /// ([`SessionState::PlayInstance`], or an in-game redirect pending on it).
    pub fn leave_game(&mut self) -> Result<Vec<Directive>, SessionError> {
        let linked = self.play.is_some_and(|play| play.redirect.is_some());
        let in_game = self.state == SessionState::PlayInstance
            || (self.state == SessionState::PlayInstanceRequested && linked);
        Self::admit(in_game, "a game leave")?;
        let flush = self.flush(&[CtoA::SetPlayerStatus {
            status: PLAYER_STATUS_OFFLINE,
        }])?;
        self.play = None;
        self.state = SessionState::Pregame;
        Ok(vec![flush])
    }

    /// The select edge's success: back to [`SessionState::Pregame`], or, for a
    /// Play, on to its request.
    pub(super) fn after_select(&mut self) -> Result<Vec<Directive>, SessionError> {
        if self.play.is_none() {
            self.state = SessionState::Pregame;
            return Ok(Vec::new());
        }
        self.request_instance()
    }

    /// `{CtoA 14 {1}, CtoA 41 or 37}` for the pending Play, in one write
    /// ([`Place`]).
    fn request_instance(&mut self) -> Result<Vec<Directive>, SessionError> {
        let Some(mut play) = self.play else {
            return Err(SessionError::OutOfOrder {
                what: "an instance request with no play",
            });
        };
        let card_map = self
            .card_map(play.index)
            .ok_or(SessionError::NoSuchCharacter {
                index: play.index,
                count: self.names.len(),
            })?;
        let trans = self.next_trans;
        let place = self.place(play.index);
        let (request, territory) = if let Place::GuildHall(guild) = place {
            let territory = self.current_territory();
            tracing::info!(
                territory,
                "play: CtoA 37 requests the character's guild hall"
            );
            play.ask_again = true;
            play.ask = InstanceAsk {
                opcode: REQUEST_GUILD_HALL,
                map_id: card_map,
                ..NOTHING_ASKED
            };
            (guild_hall_request(trans, 0, territory, guild), territory)
        } else {
            let entered =
                place == Place::Outpost && self.zone_kind(card_map) != Some(NO_ENTRY_KIND);
            let map_id = if entered { card_map } else { NO_PLACE_MISSION };
            let map_type = self.play_game_type(map_id)?;
            let (territory, language) = self.play_district(map_id, play.created || !entered);
            tracing::info!(
                map_id,
                game_type = map_type,
                territory,
                language,
                "play: CtoA 41 requests the instance"
            );
            play.ask_again = map_id != ASK_AGAIN_MISSION;
            play.ask = InstanceAsk {
                map_id,
                ..NOTHING_ASKED
            };
            let request = CtoA::RequestGameInstance(RequestGameInstance {
                trans,
                map_type,
                map_id,
                region: PLAY_DISTRICT,
                territory: territory.cast_unsigned(),
                language: language.cast_unsigned(),
            });
            (request, territory)
        };
        let flush = self.flush(&[
            CtoA::SetPlayerStatus {
                status: play.status,
            },
            request,
        ])?;
        // The request's territory becomes the current one.
        self.current_territory = Some(territory);
        self.next_trans = Self::after(self.next_trans);
        play.trans = trans;
        self.play = Some(play);
        self.state = SessionState::PlayInstanceRequested;
        Ok(vec![flush])
    }

    /// The play an in-game redirect leaves from.
    fn play_to_redirect(&self) -> Result<PendingPlay, SessionError> {
        self.play
            .filter(|_| self.state == SessionState::PlayInstance)
            .ok_or(SessionError::OutOfOrder {
                what: "an in-game redirect",
            })
    }

    /// An in-game mission redirect (the observer's leave): `CtoA 41` alone,
    /// with no player status, for `to`, its game type the zone's (as a Play's),
    /// a territory of [`TERRITORY_CURRENT`] the current one. The game link
    /// stays up until `AtoC 9` hands the next one out
    /// ([`Directive::ConnectGame`]); a refused request goes back to
    /// [`SessionState::PlayInstance`].
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] unless a Play's game link was handed out
    /// ([`SessionState::PlayInstance`]); [`SessionError::MapPastZoneTable`]
    /// with nothing sent.
    pub fn redirect_mission(&mut self, to: District) -> Result<Vec<Directive>, SessionError> {
        let play = self.play_to_redirect()?;
        let map_type = self.play_game_type(to.mission)?;
        let territory = if to.territory == TERRITORY_CURRENT {
            self.current_territory()
        } else {
            to.territory
        };
        // A hall by its mission alone goes as `CtoA 37` with no guild, as the
        // client sends it; [`Self::redirect_guild_hall`] names the guild.
        if map_type == GUILD_HALL_GAME_TYPE {
            return self.request_hall(play, to.mission, territory, Guid::new([0; 16]));
        }
        tracing::info!(
            map_id = to.mission,
            game_type = map_type,
            territory,
            district = to.district,
            language = to.language,
            "redirect: CtoA 41 requests the instance"
        );
        let trans = self.next_trans;
        let flush = self.flush(&[CtoA::RequestGameInstance(RequestGameInstance {
            trans,
            map_type,
            map_id: to.mission,
            region: to.district,
            territory: territory.cast_unsigned(),
            language: to.language,
        })])?;
        // As a Play's.
        self.current_territory = Some(territory);
        self.next_trans = Self::after(self.next_trans);
        self.play = Some(PendingPlay {
            trans,
            ask_again: to.mission != ASK_AGAIN_MISSION,
            ask: InstanceAsk {
                map_id: to.mission,
                district: to.district,
                ..NOTHING_ASKED
            },
            ..play
        });
        self.state = SessionState::PlayInstanceRequested;
        Ok(vec![flush])
    }

    /// An in-game guild hall redirect (while observing): `CtoA 37 {trans, 2, 0,
    /// 0, territory, guild}` alone, the territory [`TERRITORY_CURRENT`]'s. The
    /// rest is [`Self::redirect_mission`]'s.
    ///
    /// # Errors
    ///
    /// As [`Self::redirect_mission`].
    pub fn redirect_guild_hall(&mut self, guild: Guid) -> Result<Vec<Directive>, SessionError> {
        let play = self.play_to_redirect()?;
        self.request_hall(play, 0, self.current_territory(), guild)
    }

    /// The in-game `CtoA 37`.
    fn request_hall(
        &mut self,
        play: PendingPlay,
        mission: u32,
        territory: i32,
        guild: Guid,
    ) -> Result<Vec<Directive>, SessionError> {
        tracing::info!(
            mission,
            territory,
            "redirect: CtoA 37 requests the guild hall"
        );
        let trans = self.next_trans;
        let flush = self.flush(&[guild_hall_request(trans, mission, territory, guild)])?;
        // As a Play's.
        self.current_territory = Some(territory);
        self.next_trans = Self::after(self.next_trans);
        self.play = Some(PendingPlay {
            trans,
            ask_again: true,
            ask: InstanceAsk {
                opcode: REQUEST_GUILD_HALL,
                map_id: mission,
                ..NOTHING_ASKED
            },
            ..play
        });
        self.state = SessionState::PlayInstanceRequested;
        Ok(vec![flush])
    }

    /// `AtoC 3` with [`NET_ERROR_ASK_AGAIN`] on a Play's or redirect's
    /// request that may ask again ([`PendingPlay::ask_again`]): the client
    /// shows no box but sends `CtoA 41 {trans, 1, 0, 0, current territory, -1}`
    /// alone, once (the new request is mission 0, so a second refusal is
    /// final). `None`: not that refusal.
    pub(super) fn ask_again(
        &mut self,
        trans: u32,
        error: u32,
    ) -> Option<Result<Vec<Directive>, SessionError>> {
        let play = self
            .play
            .filter(|play| play.trans == trans && play.ask_again)?;
        if self.state != SessionState::PlayInstanceRequested || error != NET_ERROR_ASK_AGAIN {
            return None;
        }
        let territory = self.current_territory();
        tracing::warn!(
            error,
            territory,
            opcode = play.ask.opcode,
            "play: the instance request was refused; asking once more for mission 0"
        );
        let trans = self.next_trans;
        let flush = self.flush(&[CtoA::RequestGameInstance(RequestGameInstance {
            trans,
            map_type: ASK_AGAIN_GAME_TYPE,
            map_id: ASK_AGAIN_MISSION,
            region: ASK_AGAIN_DISTRICT,
            territory: territory.cast_unsigned(),
            language: ASK_AGAIN_LANGUAGE,
        })]);
        let flush = match flush {
            Ok(flush) => flush,
            Err(error) => return Some(Err(error)),
        };
        self.current_territory = Some(territory);
        self.next_trans = Self::after(self.next_trans);
        self.play = Some(PendingPlay {
            trans,
            ask_again: false,
            ask: InstanceAsk {
                district: ASK_AGAIN_DISTRICT,
                asked_again: true,
                ..play.ask
            },
            ..play
        });
        Some(Ok(vec![flush]))
    }

    /// A Play's request refused before any `AtoC 9` (one `AtoC 3` and nothing else). Dropped, it
    /// would hold the loading screen forever; `Some` (what it asked for) ends the Play, back to
    /// [`SessionState::Pregame`], for the caller to raise as [`SessionError::InstanceRefused`];
    /// `None`: not that transaction.
    pub(super) fn on_play_refused(&mut self, trans: u32, error: u32) -> Option<InstanceAsk> {
        let play = self
            .play
            .filter(|play| play.redirect.is_none() && play.trans == trans)?;
        if self.state != SessionState::PlayInstanceRequested || error == NET_SUCCESS {
            return None;
        }
        tracing::warn!(error, ask = ?play.ask, "play: the instance request was refused");
        self.play = None;
        self.state = SessionState::Pregame;
        Some(play.ask)
    }

    /// `AtoC 3` refusing an in-game redirect ([`Self::redirect_mission`]):
    /// the game link it would have replaced is still the session's.
    /// `false`: not that transaction.
    pub(super) fn on_redirect_refused(&mut self, trans: u32, error: u32) -> bool {
        let Some(play) = self
            .play
            .filter(|play| play.redirect.is_some() && play.trans == trans)
        else {
            return false;
        };
        if self.state != SessionState::PlayInstanceRequested || error == NET_SUCCESS {
            return false;
        }
        self.redirect_refusal = Some((error, play.ask));
        tracing::warn!(
            error,
            "redirect: the request was refused; the instance stays"
        );
        self.state = SessionState::PlayInstance;
        true
    }

    /// The in-game redirect refused since the last call: its net error and
    /// what it asked for.
    pub fn take_redirect_refusal(&mut self) -> Option<(u32, InstanceAsk)> {
        self.redirect_refusal.take()
    }

    /// `CtoA 41`'s game type for a Play into `map_id`: the zone's
    /// (`counts::play_game_type`), or [`PLAY_MAP_TYPE`] with no zone kinds
    /// (logged).
    ///
    /// # Errors
    ///
    /// [`SessionError::MapPastZoneTable`] for a map past the zone kinds: the
    /// client never sends a `CtoA 41` for one.
    fn play_game_type(&self, map_id: u32) -> Result<u32, SessionError> {
        match self.zone_kinds.as_ref().map(|kinds| kinds.kind(map_id)) {
            Some(Some(kind)) => Ok(play_game_type(kind)),
            Some(None) => {
                tracing::warn!(map_id, "play: the map is past the zone table; nothing sent");
                Err(SessionError::MapPastZoneTable { map_id })
            }
            None => {
                tracing::warn!("play: no zone kinds (Gw.exe); game type 0");
                Ok(PLAY_MAP_TYPE)
            }
        }
    }

    /// The zone kind of `map_id`, `None` past the zone table or with none.
    fn zone_kind(&self, map_id: u32) -> Option<u32> {
        self.zone_kinds
            .as_ref()
            .and_then(|kinds| kinds.kind(map_id))
    }

    /// The card of the character in the running Play.
    pub(super) fn played(&self) -> Option<usize> {
        self.play.map(|play| play.index)
    }

    /// Where the Play of the character at `index` goes.
    fn place(&self, index: usize) -> Place {
        self.places.get(index).copied().unwrap_or(Place::Outpost)
    }

    /// The `lastOutpost` of the card at `index`, `None` past the cards.
    fn card_map(&self, index: usize) -> Option<u32> {
        self.pregame
            .as_ref()
            .and_then(|view| view.characters().get(index))
            .map(|card| u32::from(card.last_outpost))
    }

    /// `CtoA 41`'s `{territory, language}` for a Play into `map_id`
    /// (`district::play_district`): prefs 4 and 3 (the screens' current ones,
    /// [`Self::set_district_prefs`], else the account blob's), home and
    /// current territory from the login (module docs); `current_only`: the
    /// current territory and `-1`.
    fn play_district(&self, map_id: u32, current_only: bool) -> (i32, i32) {
        let home = self.home_territory();
        let current = self.current_territory();
        let preferred = (!current_only).then(|| {
            let blob = self.account_prefs.as_deref().unwrap_or_default();
            let pref = |index| account_value(blob, index).unwrap_or(PREF_UNSET);
            let (pref_territory, pref_language) = self.district_prefs.unwrap_or_else(|| {
                (
                    pref(value::DISTRICT_LAST_TERRITORY),
                    pref(value::DISTRICT_LAST_LANGUAGE),
                )
            });
            PreferredInputs {
                pref_territory,
                pref_language,
                current,
                home,
                mission_language: SELECT_MISSION_LANGUAGE,
                kind: self.zone_kind(map_id),
            }
        });
        play_district(preferred, current)
    }

    /// The home territory: the login `AtoC 17`'s territory; 0 before it.
    #[must_use]
    pub fn home_territory(&self) -> i32 {
        self.pregame
            .as_ref()
            .map_or(0, |view| view.territory().cast_signed())
    }

    /// The current territory: the home territory from the login,
    /// then the last Play request's, then a game redirect's
    /// ([`Self::set_current_territory`]).
    #[must_use]
    pub fn current_territory(&self) -> i32 {
        self.current_territory
            .unwrap_or_else(|| self.home_territory())
    }

    /// The current territory set (a game redirect's territory).
    pub fn set_current_territory(&mut self, territory: i32) {
        self.current_territory = Some(territory);
    }

    /// The `Guid` of the character at `index` when it is the account's
    /// current one — the character a reconnect record is checked against.
    #[must_use]
    pub fn reconnect_target(&self, index: usize) -> Option<Guid> {
        let guid = self.guids.get(index).copied().flatten()?;
        (Some(guid) == self.current_character && self.state == SessionState::Pregame)
            .then_some(guid)
    }

    /// Play's reconnect arm: `CtoA 14 {1}`, then, the kept record valid for the
    /// character, the kept instance is joined directly — **no `CtoA 41`, no
    /// `AtoC 9`**; the game connection opens with `StoC 420`.
    /// [`Directive::ConnectGame`] follows at once with `redirect`;
    /// [`Self::game_handoff`] then has the connect's inputs. The `14` carries
    /// the Play's status pick ([`login_status`]).
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] off character select.
    pub fn reconnect(
        &mut self,
        index: usize,
        redirect: RedirectClientResponse,
        character_guid: Guid,
        status: u32,
    ) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.state == SessionState::Pregame, "a reconnect")?;
        let status = login_status(status);
        let flush = self.flush(&[CtoA::SetPlayerStatus { status }])?;
        self.play = Some(PendingPlay {
            index,
            trans: redirect.trans,
            reselected: Some(character_guid),
            redirect: Some(redirect),
            created: false,
            status,
            ask_again: false,
            ask: NOTHING_ASKED,
        });
        self.state = SessionState::PlayInstance;
        Ok(vec![flush, Directive::ConnectGame(redirect)])
    }

    /// The player's prebuilt flag: the account's current character is a `PvP`
    /// one, by its card's `is_pvp`. `false` unknown.
    #[must_use]
    pub fn current_is_pvp(&self) -> bool {
        let Some(current) = self.current_character else {
            return false;
        };
        // The cards move into the pregame view at the login's
        // `AtoC 2` (`self.cards` is empty after it), so the view's are read;
        // they stay parallel to `guids` (creation and deletion edit both).
        let Some(view) = self.pregame.as_ref() else {
            return false;
        };
        self.guids
            .iter()
            .position(|g| *g == Some(current))
            .and_then(|i| view.characters().get(i))
            .is_some_and(|card| card.is_pvp)
    }

    /// An `AtoC 17` that is not the login's: the re-select instance of a
    /// `CtoA 10` names the account's new current character, and a Play keeps
    /// it for the game connect. `false`: not wanted.
    pub(super) fn on_reselect_info(&mut self, trans: u32, fields: &AccountFields) -> bool {
        if self.state != SessionState::CharacterSelectSent || trans != self.select_trans {
            return false;
        }
        self.current_character = Some(fields.character_guid);
        if let Some(play) = self.play.as_mut() {
            play.reselected = Some(fields.character_guid);
        }
        true
    }

    /// `AtoC 9` on the Play's request: hand the game server to the driver.
    /// `None`: not this transaction.
    pub(super) fn on_play_redirect(
        &mut self,
        response: RedirectClientResponse,
    ) -> Option<Vec<Directive>> {
        let play = self.play.as_mut()?;
        if self.state != SessionState::PlayInstanceRequested || response.trans != play.trans {
            return None;
        }
        play.redirect = Some(response);
        self.state = SessionState::PlayInstance;
        Some(vec![Directive::ConnectGame(response)])
    }
}

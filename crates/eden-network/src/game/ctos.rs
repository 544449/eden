//! Client-to-game-server (`CtoS`) messages Eden sends outside the load
//! sequence, and the client's **send formats** for every
//! `CtoS` Eden sends.
//!
//! # The send formats
//!
//! The ones Eden uses:
//!
//! | `CtoS` | descriptors | used for |
//! |---|---|---|
//! | 8 | — | [`encode_disconnect`] |
//! | 9 | `0x404, 0x404` | [`encode_ping_reply`], the answer to `StoC 12` |
//! | 10 | `0x1005, 0x404 ×3, 0xc05, 0x404 ×7, 0x4017, 0x1417` | [`HardwareReport`] |
//! | 11 | `0x1005, 0x404 ×4, 0x1017, 0x8017` | [`PlatformReport`] |
//! | 61 | `0x012, 0x404, 0x012, 0x404` | [`encode_order_move_dir`] |
//! | 62 | `0x012, 0x404` | [`encode_order_move_pos`] |
//! | 71 | `0x012, 0x404` | [`encode_order_stop`] |
//! | 100 | `0x010, 0x8a17` | format only — no sender |
//! | 145/136/144 | `0x104 ×2`, —, `0x1005 0x104` | the load sends `RequestLanguage`, `AckAggregate`, `ReadyToPlay` (`session.rs`) |
//! | 146 | `0x700b 0x006`, `0x740b 0x006` (38888+) | per build ([`crate::game::build::SendBuild`]); sent only by the map-files sweep ([`encode_request_prefetch_batch`]) |
//!
//! **The lists are not written here**: [`send_format`] looks
//! them up in [`crate::game::send_table::SEND_TABLE`], the client's send table.
//! This table is the record of which ones Eden uses.
//!
//! `CtoS 144` is `{blob(16), u8}` (`0x1005, 0x104`); `139` is `{0x1417, 0x805,
//! 0x404}`.
//!
//! **`CtoS 12` and `13` have no fields** — not the ping Headquarter's names
//! (`HEARTBEAT`, `PING_REQUEST`) suggest. They are the view tracker's stall and
//! recovery notices. Assumed: the client sends `12` when the frame time since
//! the last `StoC 30 Advance` crosses 1250 ms upward and `13` when it falls
//! back. [`encode_view_stall`]; the composition root sends it on
//! `eden-client`'s `StallNotice`.
//!
//! # The game ping
//!
//! Server-driven. The client answers `StoC 12` with `{9, rate, gamepad}`:
//! `rate` is 1000 over its frame counter, **or 40 when that counter reads 0**,
//! and `gamepad` is whether a gamepad is active. The session answers every
//! `StoC 12` with [`encode_ping_reply`] from [`PingReply`]; the default is the
//! client's own fallback (`40`, no pad), not an invented number.
//!
//! # The hardware and platform reports
//!
//! Retail sends `CtoS 10` then `11` once per process, right after keying the first
//! game connection (`10` from the Windows client only). **The values are the
//! caller's**: [`HardwareReport`] and [`PlatformReport`] have no `Default` and no
//! constructor that fills a value, a session sends them only when its configuration
//! carries them, and their `Debug` prints nothing but lengths — every field identifies
//! a machine.

use crate::game::decode::{Field, walk};
use crate::game::descriptor::{Descriptor, FieldKind};
use crate::game::encode::{encode, write_opcode};
use crate::game::error::{GameDecodeError, GameEncodeError};
use crate::game::opcode::CtosOpcode;
use crate::game::send_table::find_send;
use crate::game::typed::{AgentId, Coord, SkillId, SkillKey};
use eden_core::Cursor;
pub use eden_orders::{
    ATTRIB_SET_ALL, DYE_ITEMS, GUID_LEN, GUILD_MEMBER_UNITS, GUILD_MOTD_UNITS, GUILD_NAME_UNITS,
    GUILD_SERVICE_WORDS, GUILD_TAG_UNITS, GameOrder, GuidBytes, ItemOrder, PVP_ITEM_PARTS,
    SEARCH_TEXT_UNITS, SELECT_BATTLE_UNITS, STORE_PREFS_BYTES, TRANSACT_ITEMS, TradeOrder,
    TransactOrder, TransactSide, WireText,
};

/// `CtoS 8` `GameLeave`: leave the game server.
pub const CTOS_DISCONNECT: u16 = CtosOpcode::GameLeave.code();

/// `CtoS 9`: the answer to `StoC 12 PingRequest`.
pub const CTOS_PING_REPLY: u16 = CtosOpcode::PingReply.code();

/// `CtoS 10`: the hardware report.
pub const CTOS_HARDWARE_REPORT: u16 = CtosOpcode::HardwareReport.code();

/// `CtoS 11`: the platform report.
pub const CTOS_PLATFORM_REPORT: u16 = CtosOpcode::PlatformReport.code();

/// `CtoS 12`: the view tracker has stalled (module docs).
pub const CTOS_VIEW_STALLED: u16 = CtosOpcode::ViewStalled.code();

/// `CtoS 13`: the view tracker has recovered.
pub const CTOS_VIEW_RESUMED: u16 = CtosOpcode::ViewResumed.code();

/// `CtoS 61`: move the player in a direction (`CtosOpcode::OrderMoveDir`).
pub const CTOS_ORDER_MOVE_DIR: u16 = CtosOpcode::OrderMoveDir.code();

/// `CtoS 62`: move the player to a point (`GAME_CMSG_MOVE_TO_COORD`).
pub const CTOS_ORDER_MOVE_POS: u16 = CtosOpcode::OrderMovePos.code();

/// `CtoS 71`: the player stopped here (`GAME_CMSG_LAST_POS_BEFORE_MOVE_CANCELED`).
pub const CTOS_ORDER_STOP: u16 = CtosOpcode::OrderStop.code();

/// `CtoS 64`: turn in place (`GAME_CMSG_ROTATE_PLAYER`).
pub const CTOS_ORDER_ROTATE: u16 = CtosOpcode::OrderRotate.code();

/// `CtoS 70`: cast a skill (`GAME_CMSG_USE_SKILL`).
pub const CTOS_ORDER_SKILL: u16 = CtosOpcode::OrderSkill.code();

/// `CtoS 39`: cast an attack skill (`CtosOpcode::OrderAttackSkill`).
pub const CTOS_ORDER_ATTACK_SKILL: u16 = CtosOpcode::OrderAttackSkill.code();

/// `CtoS 93`: set the whole bar (`GAME_CMSG_SKILLBAR_LOAD`).
pub const CTOS_SKILL_SET_HOT_KEYS: u16 = CtosOpcode::SkillSetHotKeys.code();

/// `CtoS 162`: leave the party.
pub const CTOS_PARTY_LEAVE: u16 = CtosOpcode::Leave.code();

/// `CtoS 48`: equip an item.
pub const CTOS_ITEM_EQUIP: u16 = CtosOpcode::OrderEquip.code();
/// `CtoS 107`: equip a bag.
pub const CTOS_ITEM_EQUIP_BAG: u16 = CtosOpcode::OrderEquipBag.code();
/// `CtoS 105`: destroy an item.
pub const CTOS_ITEM_DESTROY: u16 = CtosOpcode::OrderDestroy.code();
/// `CtoS 108`: a tool on an item.
pub const CTOS_ITEM_INTERACT: u16 = CtosOpcode::ItemOrderInteract.code();
/// `CtoS 114`: move an item.
pub const CTOS_ITEM_MOVE: u16 = CtosOpcode::OrderMove.code();
/// `CtoS 117`: move part of a stack.
pub const CTOS_ITEM_MOVE_QUANTITY: u16 = CtosOpcode::OrderMoveQuantity.code();
/// `CtoS 126`: use an item.
pub const CTOS_ITEM_USE: u16 = CtosOpcode::ItemOrderUse.code();
/// `CtoS 124`: set the character and storage gold.
pub const CTOS_TRANSFER_GOLD: u16 = CtosOpcode::OrderTransferGold.code();
/// `CtoS 119`: open a salvage session.
pub const CTOS_SALVAGE_BEGIN: u16 = CtosOpcode::OrderSalvageBegin.code();
/// `CtoS 120`: cancel the salvage session.
pub const CTOS_SALVAGE_CANCEL: u16 = CtosOpcode::OrderSalvageCancel.code();
/// `CtoS 121`: end the salvage session.
pub const CTOS_SALVAGE_END: u16 = CtosOpcode::OrderSalvageEnd.code();
/// `CtoS 122`: salvage for materials.
pub const CTOS_SALVAGE_MATERIAL: u16 = CtosOpcode::OrderSalvageMaterial.code();

/// `CtoS 175`: the party signal (ready / not ready).
pub const CTOS_PARTY_SIGNAL: u16 = CtosOpcode::Signal.code();

/// The send descriptor list of a `CtoS` Eden sends or a mock must measure,
/// excluding `fmt[0]`; `None` for any opcode [`CtosOpcode`] does not name.
///
/// **A lookup into [`SEND_TABLE`]**, so it is **the client's** list. The one row a later build changed, `146`,
/// differs per build: [`SendBuild::format`].
///
/// [`SEND_TABLE`]: crate::game::send_table::SEND_TABLE
/// [`SendBuild::format`]: crate::game::build::SendBuild::format
#[must_use]
pub const fn send_format(opcode: u16) -> Option<&'static [u32]> {
    if CtosOpcode::from_code(opcode).is_none() {
        return None;
    }
    match find_send(opcode) {
        Some(row) => Some(row.fields()),
        None => None,
    }
}

/// Measures the first `CtoS` message in `buf`: its opcode (provenance bit
/// removed) and its wire length, or `None` if `buf` holds only a prefix.
///
/// For a server-side double: `CtoS` messages carry no length either, so the
/// peer needs the send format to find the next one.
///
/// # Errors
///
/// [`GameDecodeError::UnregisteredOpcode`] for an opcode [`send_format`]
/// does not know; the walker's own errors for a malformed body.
pub fn split_ctos(buf: &[u8]) -> Result<Option<(u16, usize)>, GameDecodeError> {
    let mut cursor = Cursor::new(buf);
    let Ok(word) = cursor.u16_le() else {
        return Ok(None);
    };
    let opcode = word & !crate::game::encode::PROVENANCE_MASK;
    let format = send_format(opcode).ok_or(GameDecodeError::UnregisteredOpcode { opcode })?;
    match walk(&mut cursor, format) {
        Ok(_) => Ok(Some((opcode, cursor.position()))),
        Err(GameDecodeError::Cursor(_)) => Ok(None),
        Err(other) => Err(other),
    }
}

/// `CtoS 8`, the opcode word alone.
#[must_use]
pub fn encode_disconnect(provenance: bool) -> Vec<u8> {
    let mut out = Vec::new();
    write_opcode(&mut out, CTOS_DISCONNECT, provenance);
    out
}

/// `CtoS 12` (`stalled`) or `CtoS 13`, the opcode word alone.
#[must_use]
pub fn encode_view_stall(stalled: bool, provenance: bool) -> Vec<u8> {
    let opcode = if stalled {
        CTOS_VIEW_STALLED
    } else {
        CTOS_VIEW_RESUMED
    };
    let mut out = Vec::new();
    write_opcode(&mut out, opcode, provenance);
    out
}

/// `CtoS 99 AbortRequest`: the opcode alone, the skip button's request. The
/// server decides.
#[must_use]
pub fn encode_cinematic_abort(provenance: bool) -> Vec<u8> {
    let mut out = Vec::new();
    write_opcode(&mut out, CtosOpcode::AbortRequest.code(), provenance);
    out
}

/// What the client answers `StoC 12` with. See the module docs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PingReply {
    /// `1000 /` the renderer's frame counter in the client, `40` when the counter
    /// reads 0. A renderer-driven caller passes its own rate.
    pub rate: u32,
    /// Whether a gamepad is active.
    pub gamepad_active: bool,
}

/// The rate the client sends when its frame counter reads 0.
pub const PING_RATE_FALLBACK: u32 = 40;

impl Default for PingReply {
    /// The client's own fallback when its frame counter reads 0:
    /// [`PING_RATE_FALLBACK`], no gamepad.
    fn default() -> Self {
        Self {
            rate: PING_RATE_FALLBACK,
            gamepad_active: false,
        }
    }
}

/// `CtoS 9 {u32 rate, u32 gamepad}`: 10 wire bytes.
///
/// # Errors
///
/// None in practice; the field list is [`send_format`]'s.
pub fn encode_ping_reply(reply: PingReply, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
    let mut out = Vec::new();
    encode(
        &mut out,
        CTOS_PING_REPLY,
        send_format(CTOS_PING_REPLY).unwrap_or(&[]),
        &[
            Field::Int(reply.rate),
            Field::Int(u32::from(reply.gamepad_active)),
        ],
        provenance,
    )?;
    Ok(out)
}

/// `CtoS 62 {vec2 point, u32 plane}`: 14 wire bytes.
///
/// # Errors
///
/// None in practice: the field list and the values are fixed here, and a test
/// pins the length.
pub fn encode_order_move_pos(
    point: Coord,
    plane: u32,
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    encode_point(CTOS_ORDER_MOVE_POS, point, plane, provenance)
}

/// `CtoS 71 {vec2 point, u32 plane}`: 14 wire bytes, the player's stop point.
///
/// # Errors
///
/// None in practice, as [`encode_order_move_pos`].
pub fn encode_order_stop(
    point: Coord,
    plane: u32,
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    encode_point(CTOS_ORDER_STOP, point, plane, provenance)
}

/// `CtoS 61 {vec2 point, u32 plane, vec2 delta, u32 move type}`: 26 wire
/// bytes — where the player is, the walk it asked for, and the move type
/// (`1`–`8`, forward/back × strafe).
///
/// # Errors
///
/// None in practice, as [`encode_order_move_pos`].
pub fn encode_order_move_dir(
    point: Coord,
    plane: u32,
    delta: Coord,
    move_type: u32,
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    let (xy, dxy) = (vector_bytes(point), vector_bytes(delta));
    let mut out = Vec::new();
    encode(
        &mut out,
        CTOS_ORDER_MOVE_DIR,
        send_format(CTOS_ORDER_MOVE_DIR).unwrap_or(&[]),
        &[
            Field::Vector(&xy),
            Field::Int(plane),
            Field::Vector(&dxy),
            Field::Int(move_type),
        ],
        provenance,
    )?;
    Ok(out)
}

/// `CtoS 64 {u32 angle, u32 rate}`: 10 wire bytes — the two `0x404` integers
/// carry the floats' bit patterns. Turning, `angle = ±inf` (the turn's sign)
/// and `rate = |turn|`; stopping, the facing's `atan2` and `1.0`.
///
/// # Errors
///
/// None in practice; the field list is [`send_format`]'s.
pub fn encode_order_rotate(
    angle: f32,
    rate: f32,
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    encode_words(
        CTOS_ORDER_ROTATE,
        &[angle.to_bits(), rate.to_bits()],
        provenance,
    )
}

/// A `{vec2, u32}` message: `62` and `71`.
fn encode_point(
    opcode: u16,
    point: Coord,
    plane: u32,
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    let xy = vector_bytes(point);
    let mut out = Vec::new();
    encode(
        &mut out,
        opcode,
        send_format(opcode).unwrap_or(&[]),
        &[Field::Vector(&xy), Field::Int(plane)],
        provenance,
    )?;
    Ok(out)
}

// --- Skills -------------------------------------------------------------------
//
// Every list is `send_format`'s. `GameSession::order_skill` sends the cast;
// the bar edits, the alert and the hero commands are `GameOrder`s
// (`encode_game_order`).

/// A cast: `CtoS 70 OrderSkill` or `39 OrderAttackSkill`, the same
/// `{skill, copy, target, alert}` four fields. The wire
/// carries no hotkey index.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SkillOrder {
    /// The skill and its copy.
    pub key: SkillKey,
    /// The target agent; `AgentId(0)` for none.
    pub target: AgentId,
    /// The `alert` flag (one wire byte).
    pub alert: bool,
}

/// `CtoS 70 {skill, copy, target, alert}` — or `39`, same fields, when
/// `attack` (the skill's type is `0x0E`): 15 wire bytes.
///
/// # Errors
///
/// None in practice; the field list is [`send_format`]'s.
pub fn encode_order_skill(
    order: SkillOrder,
    attack: bool,
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    let opcode = if attack {
        CTOS_ORDER_ATTACK_SKILL
    } else {
        CTOS_ORDER_SKILL
    };
    encode_words(
        opcode,
        &[
            order.key.skill.0,
            order.key.copy,
            order.target.0,
            u32::from(order.alert),
        ],
        provenance,
    )
}

/// `CtoS 93 {agent, u32 skills[≤8]}`: a whole bar (the client sends
/// `min(n, 8)`; copies are implied by order).
///
/// # Errors
///
/// [`GameEncodeError::ArrayOverReserve`] past
/// [`crate::game::typed::HOT_KEYS`] skills.
pub fn encode_skill_set_hot_keys(
    agent: AgentId,
    skills: &[SkillId],
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    let fields = send_format(CTOS_SKILL_SET_HOT_KEYS).unwrap_or(&[]);
    let header = Descriptor::new(fields.get(1).copied().unwrap_or(0));
    let bytes: Vec<u8> = skills.iter().flat_map(|s| s.0.to_le_bytes()).collect();
    let mut out = Vec::new();
    encode(
        &mut out,
        CTOS_SKILL_SET_HOT_KEYS,
        fields,
        &[
            Field::Dword(agent.0),
            Field::Array {
                elements: &bytes,
                element_bytes: header.element_bytes(),
                reserve: header.param(),
            },
        ],
        provenance,
    )?;
    Ok(out)
}

/// `CtoS 175`, the party signal (from the ready menu).
///
/// # Errors
///
/// [`GameEncodeError`] from the encoder; unreachable for one `u8`.
pub fn encode_party_signal(ready: bool, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
    encode_words(CTOS_PARTY_SIGNAL, &[u32::from(ready)], provenance)
}

/// `CtoS 155`, the party's hard mode (`GAME_CMSG_PARTY_SET_DIFFICULTY`,
/// the party window's toggle).
///
/// # Errors
///
/// [`GameEncodeError`] from the encoder; unreachable for one `u8`.
pub fn encode_hard_mode(on: bool, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
    encode_words(CtosOpcode::HardModeSet.code(), &[u32::from(on)], provenance)
}

/// `CtoS 161 InviteMemberByName`'s name bound: `wstr[20]`, at most 19
/// units and the NUL (the client's bounded copy).
pub const INVITE_NAME_UNITS: usize = 0x14;

/// `CtoS 161`, inviting a player by name. The name is
/// content: it goes nowhere but the returned buffer.
///
/// # Errors
///
/// [`GameEncodeError::StringOverBound`] for a name of 20 units or more.
pub fn encode_party_invite_name(
    name: &[u16],
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    let op = CtosOpcode::InviteMemberByName.code();
    let bytes: Vec<u8> = name.iter().flat_map(|u| u.to_le_bytes()).collect();
    let mut out = Vec::new();
    encode(
        &mut out,
        op,
        send_format(op).unwrap_or(&[]),
        &[Field::Text(&bytes)],
        provenance,
    )?;
    Ok(out)
}

/// `CtoS 165`'s value from the Enter Mission button: ask. The server may answer
/// `485 SelectWarning`.
pub const SELECT_MISSION_ASK: u32 = 1;

/// `CtoS 165`'s value from the warning dialog's Yes: commit (Eden's `485`
/// dialog, `eden-cli` `party_feed`).
pub const SELECT_MISSION_COMMIT: u32 = 0;

/// `CtoS 165`, entering the outpost's mission: `selection` is
/// [`SELECT_MISSION_ASK`] from the start button, [`SELECT_MISSION_COMMIT`]
/// from the warning dialog. `{1}` is answered with `485 {0}`; Yes sends `{0}`,
/// answered with `473` + `443`.
///
/// # Errors
///
/// None in practice; the field list is [`send_format`]'s.
pub fn encode_select_mission(selection: u32, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
    encode_words(
        CtosOpcode::SelectMissionRequest.code(),
        &[selection],
        provenance,
    )
}

/// `CtoS 146`, asking for the next prefetch batch: `mask` is
/// the client's prefetch cache bit set (one bit per mission the cache has
/// marked), under `build`'s bound (112 bytes in 38833, 116 from 38888).
///
/// # Errors
///
/// [`GameEncodeError::ArrayOverReserve`] for a mask past the bound.
pub fn encode_request_prefetch_batch(
    mask: &[u8],
    build: crate::game::build::SendBuild,
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    let code = CtosOpcode::RequestPrefetchBatch.code();
    let fields = build.format(code).unwrap_or(&[]);
    let reserve = fields.first().map_or(0, |&d| Descriptor::new(d).param());
    if !u32::try_from(mask.len()).is_ok_and(|n| n <= reserve) {
        return Err(GameEncodeError::ArrayOverReserve {
            count: u32::try_from(mask.len()).unwrap_or(u32::MAX),
            reserve,
        });
    }
    let values = [Field::Array {
        elements: mask,
        element_bytes: 1,
        reserve,
    }];
    let mut out = Vec::new();
    encode(&mut out, code, fields, &values, provenance)?;
    Ok(out)
}

/// `CtoS 147`, asking for one mission's manifest:
/// the `u16` mission. The answer is a type-3 `408`/`406`/`407` manifest.
///
/// # Errors
///
/// None in practice; the field list is [`send_format`]'s.
pub fn encode_request_prefetch_manifest(
    mission: u16,
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    encode_words(
        CtosOpcode::RequestPrefetchManifest.code(),
        &[u32::from(mission)],
        provenance,
    )
}

/// `CtoS 169`, removing a member: the player id.
///
/// # Errors
///
/// None in practice; the field list is [`send_format`]'s.
pub fn encode_party_remove(player: u32, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
    encode_words(CtosOpcode::RemoveMember.code(), &[player], provenance)
}

/// `CtoS 162`, leaving the party: the opcode alone.
#[must_use]
pub fn encode_party_leave(provenance: bool) -> Vec<u8> {
    let mut out = Vec::new();
    write_opcode(&mut out, CTOS_PARTY_LEAVE, provenance);
    out
}

/// A [`TradeOrder`]'s message.
///
/// # Errors
///
/// None in practice; the field list is [`send_format`]'s.
pub fn encode_trade_order(order: TradeOrder, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
    use CtosOpcode as C;
    let (op, values): (CtosOpcode, Vec<u32>) = match order {
        TradeOrder::Request { agent } => (C::OrderTrade, vec![agent]),
        TradeOrder::Accept { player } => (C::Accept, vec![player]),
        TradeOrder::Abort => (C::Abort, vec![]),
        TradeOrder::OfferItem { item, quantity } => (C::OfferItem, vec![item, u32::from(quantity)]),
        TradeOrder::Submit { gold } => (C::Submit, vec![gold]),
        TradeOrder::RevokeConfirm => (C::RevokeConfirm, vec![]),
        TradeOrder::RevokeItem { item, quantity } => {
            (C::RevokeItem, vec![item, u32::from(quantity)])
        }
        TradeOrder::RevokeSubmit => (C::RevokeSubmit, vec![]),
        TradeOrder::Confirm => (C::Confirm, vec![]),
    };
    encode_words(op.code(), &values, provenance)
}

/// An [`ItemOrder`]'s message.
///
/// # Errors
///
/// None in practice; the field list is [`send_format`]'s.
pub fn encode_item_order(order: ItemOrder, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
    let (opcode, values): (u16, Vec<u32>) = match order {
        ItemOrder::Trade(trade) => return encode_trade_order(trade, provenance),
        ItemOrder::Transact(order) => return encode_transact_order(order, provenance),
        ItemOrder::Game(order) => return encode_game_order(order, provenance),
        ItemOrder::Destroy { item } => (CTOS_ITEM_DESTROY, vec![item]),
        ItemOrder::Interact { tool, item } => (CTOS_ITEM_INTERACT, vec![tool, item]),
        ItemOrder::Move {
            item,
            bag: eden_orders::BagId(bag_id),
            slot,
        } => (
            CTOS_ITEM_MOVE,
            vec![item, u32::from(bag_id), u32::from(slot)],
        ),
        ItemOrder::MoveQuantity {
            item,
            quantity,
            bag: eden_orders::BagId(bag_id),
            slot,
        } => (
            CTOS_ITEM_MOVE_QUANTITY,
            vec![item, quantity, u32::from(bag_id), u32::from(slot)],
        ),
        ItemOrder::Use { item } => (CTOS_ITEM_USE, vec![item]),
        ItemOrder::SetStatVis { value, mask } => (CtosOpcode::SetStatVis.code(), vec![value, mask]),
        ItemOrder::Drop { item, quantity } => (
            CtosOpcode::OrderDrop.code(),
            vec![item, u32::from(quantity)],
        ),
        ItemOrder::DropGold { amount } => (CtosOpcode::OrderDropGold.code(), vec![amount]),
        ItemOrder::CancelBuff { buff_id } => (CtosOpcode::OrderCancelBuff.code(), vec![buff_id]),
        ItemOrder::EquipSet { set } => (CtosOpcode::OrderEquipSet.code(), vec![u32::from(set)]),
        ItemOrder::QuestAbort { quest } => (CtosOpcode::ChallengeAbort.code(), vec![quest]),
        ItemOrder::QuestDesc { quest } => (CtosOpcode::ChallengeDesc.code(), vec![quest]),
        ItemOrder::QuestDeselect => (CtosOpcode::ChallengeDeselect.code(), vec![]),
        ItemOrder::QuestSelect { quest, need_marker } => (
            CtosOpcode::ChallengeSelect.code(),
            vec![quest, u32::from(need_marker)],
        ),
        ItemOrder::TransferGold { character, storage } => {
            (CTOS_TRANSFER_GOLD, vec![character, storage])
        }
        ItemOrder::SalvageBegin {
            inventory,
            kit,
            item,
        } => (CTOS_SALVAGE_BEGIN, vec![u32::from(inventory), kit, item]),
        ItemOrder::SalvageCancel => (CTOS_SALVAGE_CANCEL, vec![]),
        ItemOrder::SalvageEnd => (CTOS_SALVAGE_END, vec![]),
        ItemOrder::SalvageMaterial => (CTOS_SALVAGE_MATERIAL, vec![]),
        ItemOrder::Equip { item } => (CTOS_ITEM_EQUIP, vec![item]),
        ItemOrder::EquipHero { agent, item } => {
            (CtosOpcode::OrderEquipHero.code(), vec![agent, item])
        }
        ItemOrder::EquipBag { item, wire_slot } => {
            (CTOS_ITEM_EQUIP_BAG, vec![item, u32::from(wire_slot)])
        }
    };
    encode_words(opcode, &values, provenance)
}

/// A [`TransactOrder`]'s message.
///
/// # Errors
///
/// [`GameEncodeError`] for a count past [`TRANSACT_ITEMS`] or a string past
/// its bound.
#[allow(
    clippy::too_many_lines,
    clippy::items_after_statements,
    reason = "one arm per variant; `array` reads the headers above it"
)]
pub fn encode_transact_order(
    order: TransactOrder,
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    use CtosOpcode as C;
    let words = |s: &TransactSide| -> Vec<u8> {
        s.items
            .iter()
            .take(usize::from(s.count))
            .flat_map(|w| w.to_le_bytes())
            .collect()
    };
    let qty = |s: &TransactSide| -> Vec<u8> {
        s.quantities
            .iter()
            .take(usize::from(s.count))
            .copied()
            .collect()
    };
    let (op, ints_a, side_a, side_b, with_qty, flag): (
        C,
        u8,
        Option<TransactSide>,
        Option<TransactSide>,
        bool,
        Option<u8>,
    ) = match order {
        TransactOrder::Cancel { transaction } => {
            return encode_words(
                C::OrderTransactCancel.code(),
                &[u32::from(transaction)],
                provenance,
            );
        }
        TransactOrder::String { transaction, text } => {
            let parts = [
                Part::W(u32::from(transaction)),
                text_part(&text.units, text.len)?,
            ];
            return encode_parts(C::OrderTransactString, &parts, provenance);
        }
        TransactOrder::Transact {
            transaction,
            give,
            recv,
        } => (
            C::OrderTransact,
            transaction,
            Some(give),
            Some(recv),
            false,
            None,
        ),
        TransactOrder::Propose {
            transaction,
            flag,
            give,
            recv,
        } => (
            C::OrderTransactPropose,
            transaction,
            Some(give),
            Some(recv),
            false,
            Some(flag),
        ),
        TransactOrder::Quantity {
            transaction,
            give,
            recv,
        } => (
            C::OrderTransactQuantity,
            transaction,
            Some(give),
            Some(recv),
            true,
            None,
        ),
    };
    let op = op.code();
    let fields = send_format(op).unwrap_or(&[]);
    let (give, recv) = (side_a.unwrap_or_default(), side_b.unwrap_or_default());
    for side in [&give, &recv] {
        if usize::from(side.count) > TRANSACT_ITEMS {
            return Err(GameEncodeError::ArrayOverReserve {
                count: u32::from(side.count),
                reserve: u32::try_from(TRANSACT_ITEMS).unwrap_or(u32::MAX),
            });
        }
    }
    let (gw, rw, gq, rq) = (words(&give), words(&recv), qty(&give), qty(&recv));
    // The array descriptors in order: each header is one `Field::Array`.
    let headers: Vec<Descriptor> = fields
        .iter()
        .map(|&d| Descriptor::new(d))
        .filter(|d| d.kind() == Some(FieldKind::ArrayHeader))
        .collect();
    fn array<'b>(headers: &[Descriptor], i: usize, bytes: &'b [u8]) -> Field<'b> {
        let h = headers.get(i).copied().unwrap_or(Descriptor::new(0));
        Field::Array {
            elements: bytes,
            element_bytes: h.element_bytes(),
            reserve: h.param(),
        }
    }
    let h = &headers;
    let mut bound = vec![Field::Int(u32::from(ints_a))];
    bound.extend(flag.map(|f| Field::Int(u32::from(f))));
    bound.push(Field::Int(give.gold));
    if with_qty {
        bound.extend([
            array(h, 0, &gw),
            array(h, 1, &gq),
            Field::Int(recv.gold),
            array(h, 2, &rw),
            array(h, 3, &rq),
        ]);
    } else {
        bound.extend([array(h, 0, &gw), Field::Int(recv.gold), array(h, 1, &rw)]);
    }
    let mut out = Vec::new();
    encode(&mut out, op, fields, &bound, provenance)?;
    Ok(out)
}

/// A [`GameOrder`]'s message.
///
/// # Errors
///
/// [`GameEncodeError::ArrayOverReserve`] for more than 16 knots; otherwise
/// none in practice, the field lists are [`send_format`]'s.
#[allow(clippy::too_many_lines, reason = "one arm per GameOrder variant")]
pub fn encode_game_order(order: GameOrder, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
    use CtosOpcode as C;
    let (op, values): (CtosOpcode, Vec<u32>) = match order {
        GameOrder::AttribDec {
            agent,
            id,
            attribute,
        } => (C::AttribDec, vec![agent, id, attribute]),
        GameOrder::AttribInc {
            agent,
            id,
            attribute,
        } => (C::AttribInc, vec![agent, id, attribute]),
        GameOrder::CommandAiMode { agent, mode } => (C::CommandAiMode, vec![agent, mode]),
        GameOrder::CommandAiPriorityTarget { agent, target } => {
            (C::CommandAiPriorityTarget, vec![agent, target])
        }
        GameOrder::HeroDisableAi { agent, slot } => (C::CommandHotKeyDisableAi, vec![agent, slot]),
        GameOrder::MoveToPoint {
            agent,
            x_bits,
            y_bits,
            plane,
        } => {
            let xy = vector_bytes(Coord {
                x: f32::from_bits(x_bits),
                y: f32::from_bits(y_bits),
            });
            let mut out = Vec::new();
            encode(
                &mut out,
                C::CommandMoveToPoint.code(),
                send_format(C::CommandMoveToPoint.code()).unwrap_or(&[]),
                &[Field::Dword(agent), Field::Vector(&xy), Field::Int(plane)],
                provenance,
            )?;
            return Ok(out);
        }
        GameOrder::MoveToPointParty {
            x_bits,
            y_bits,
            plane,
        } => {
            let point = Coord {
                x: f32::from_bits(x_bits),
                y: f32::from_bits(y_bits),
            };
            return encode_point(C::CommandMoveToPointParty.code(), point, plane, provenance);
        }
        GameOrder::HeroPrioritize {
            agent,
            skill,
            copy,
            target,
        } => (
            C::CommandSkillPrioritizeCli,
            vec![agent, skill, copy, target],
        ),
        GameOrder::HeroUnprioritize { agent, skill, copy } => {
            (C::CommandSkillUnprioritizeCli, vec![agent, skill, copy])
        }
        GameOrder::AlertBuffSource { agent, buff } => (C::OrderAlertBuffSource, vec![agent, buff]),
        GameOrder::AlertSimple { alert, agent } => {
            (C::OrderAlertSimple, vec![u32::from(alert), agent])
        }
        GameOrder::AlertWielding {
            agent,
            first,
            second,
        } => (C::OrderAlertWielding, vec![agent, first, second]),
        GameOrder::Attack { agent, call } => (C::OrderAttack, vec![agent, u32::from(call)]),
        GameOrder::DrawMinimap {
            session,
            count,
            knots,
        } => {
            let op = C::OrderDrawMinimap.code();
            let fields = send_format(op).unwrap_or(&[]);
            let header = Descriptor::new(fields.get(1).copied().unwrap_or(0));
            let used =
                knots
                    .get(..usize::from(count))
                    .ok_or(GameEncodeError::ArrayOverReserve {
                        count: u32::from(count),
                        reserve: header.param(),
                    })?;
            let bytes: Vec<u8> = used.iter().flat_map(|k| k.to_le_bytes()).collect();
            let mut out = Vec::new();
            encode(
                &mut out,
                op,
                fields,
                &[
                    Field::Int(session),
                    Field::Array {
                        elements: &bytes,
                        element_bytes: header.element_bytes(),
                        reserve: header.param(),
                    },
                ],
                provenance,
            )?;
            return Ok(out);
        }
        GameOrder::DropBundleItem => (C::OrderDropBundleItem, vec![]),
        GameOrder::SetProfessionSecondary { agent, profession } => (
            C::OrderSetProfessionSecondary,
            vec![agent, u32::from(profession)],
        ),
        GameOrder::SetViewpointPlayer { player } => (C::OrderSetViewpointPlayer, vec![player]),
        GameOrder::Use { agent, call } => (C::OrderUse, vec![agent, u32::from(call)]),
        GameOrder::SetTitle { title } => (C::SetTitle, vec![title]),
        GameOrder::SkillSetHotKey {
            agent,
            hot_key,
            skill,
            copy,
        } => (
            C::SkillSetHotKey,
            vec![agent, u32::from(hot_key), skill, copy],
        ),
        GameOrder::SkillSetHotKeys {
            agent,
            count,
            skills,
        } => {
            let ids: Vec<SkillId> = skills
                .get(..usize::from(count))
                .ok_or(GameEncodeError::ArrayOverReserve {
                    count: u32::from(count),
                    reserve: u32::try_from(skills.len()).unwrap_or(u32::MAX),
                })?
                .iter()
                .map(|&s| SkillId(s))
                .collect();
            return encode_skill_set_hot_keys(AgentId(agent), &ids, provenance);
        }
        GameOrder::SkillSwapHotKeys {
            agent,
            skill_a,
            copy_a,
            skill_b,
            copy_b,
        } => (
            C::SkillSwapHotKeys,
            vec![agent, skill_a, copy_a, skill_b, copy_b],
        ),
        GameOrder::SkillSwapHotKeysBlank {
            agent,
            skill,
            copy,
            empty_hot_key,
        } => (
            C::SkillSwapHotKeysBlank,
            vec![agent, skill, copy, u32::from(empty_hot_key)],
        ),
        GameOrder::MoveAll { bag } => (C::OrderMoveAll, vec![u32::from(bag)]),
        GameOrder::TravelMission {
            mission,
            territory,
            district,
            language,
            flag,
        } => (
            C::TravelMission,
            vec![
                u32::from(mission),
                u32::from(territory),
                u32::from(district),
                u32::from(language),
                u32::from(flag),
            ],
        ),
        GameOrder::AgentSelection { active, secondary } => {
            (C::AgentSelection, vec![active, secondary])
        }
        GameOrder::OrderCancel => (C::OrderCancel, vec![]),
        GameOrder::Follow { agent } => (C::OrderFollow, vec![agent]),
        GameOrder::Interact { agent, call } => (C::OrderInteract, vec![agent, u32::from(call)]),
        GameOrder::InteractResponse { option } => (C::OrderInteractResponse, vec![option]),
        GameOrder::InteractSetHotKey { value } => (C::OrderInteractSetHotKey, vec![value]),
        GameOrder::Pickup { agent, call } => (C::OrderPickup, vec![agent, u32::from(call)]),
        GameOrder::UseResponse { option } => (C::OrderUseResponse, vec![option]),
        GameOrder::HeroActivate { hero } => (C::HeroActivate, vec![u32::from(hero)]),
        GameOrder::HeroDeactivate { hero } => (C::HeroDeactivate, vec![u32::from(hero)]),
        GameOrder::Unequip {
            equip_slot: a,
            bag_id: b,
            slot: c,
        } => (
            C::OrderUnequip,
            vec![u32::from(a), u32::from(b), u32::from(c)],
        ),
        GameOrder::UnequipHero {
            agent,
            equip_slot: a,
            bag_id: b,
            slot: c,
        } => (
            C::OrderUnequipHero,
            vec![agent, u32::from(a), u32::from(b), u32::from(c)],
        ),
        GameOrder::UseItem { agent, item } => (C::OrderUseItem, vec![agent, item]),
        GameOrder::FailedToLoad => (C::FailedToLoad, vec![]),
        GameOrder::FeatRequest { feat, cycle } => {
            (C::FeatRequest, vec![u32::from(feat), u32::from(cycle)])
        }
        GameOrder::ObserveGame { game } => (C::ObserveGame, vec![game]),
        GameOrder::ObserveGetList => (C::ObserveGetList, vec![]),
        GameOrder::SetLanguage { language } => (C::SetLanguage, vec![u32::from(language)]),
        GameOrder::SetAudioLanguage { language } => {
            (C::SetAudioLanguage, vec![u32::from(language)])
        }
        GameOrder::InviteAccept { party } => (C::InviteAccept, vec![u32::from(party)]),
        GameOrder::InviteCancel { party } => (C::InviteCancel, vec![u32::from(party)]),
        GameOrder::InviteDecline { party } => (C::InviteDecline, vec![u32::from(party)]),
        GameOrder::InviteHenchman { agent } => (C::InviteHenchman, vec![u32::from(agent)]),
        GameOrder::InviteMember { player } => (C::InviteMember, vec![u32::from(player)]),
        GameOrder::RemoveHenchman { agent } => (C::RemoveHenchman, vec![u32::from(agent)]),
        GameOrder::BattleUnregister => (C::BattleUnregisterRequest, vec![]),
        GameOrder::GetRedirectList => (C::GetRedirectList, vec![]),
        GameOrder::RedirectCancel => (C::RedirectCancelRequest, vec![]),
        GameOrder::SelectBattle { value, name } => {
            let parts = [Part::W(u32::from(value)), text_part(&name.units, name.len)?];
            return encode_parts(C::SelectBattleRequest, &parts, provenance);
        }
        GameOrder::SelectMissionRequestMission {
            mission,
            value,
            flag,
        } => (
            C::SelectMissionRequestMission,
            vec![u32::from(mission), value, u32::from(flag)],
        ),
        GameOrder::SelectOffer => (C::SelectOfferRequest, vec![]),
        GameOrder::SearchBegin { mode, text, value } => {
            let parts = [
                Part::W(u32::from(mode)),
                text_part(&text.units, text.len)?,
                Part::W(u32::from(value)),
            ];
            return encode_parts(C::SearchBeginRequest, &parts, provenance);
        }
        GameOrder::SearchEnd => (C::SearchEndRequest, vec![]),
        GameOrder::SearchInviteAdd { party } => (C::SearchInviteAddRequest, vec![u32::from(party)]),
        GameOrder::SearchInviteRemove { party } => {
            (C::SearchInviteRemoveRequest, vec![u32::from(party)])
        }
        GameOrder::SearchUpdateMode { mode } => (C::SearchUpdateMode, vec![u32::from(mode)]),
        GameOrder::TravelGuildHall {
            guild: GuidBytes(guild),
            flag,
        } => {
            let parts = [Part::Bytes(guild.to_vec()), Part::W(u32::from(flag))];
            return encode_parts(C::TravelGuildHall, &parts, provenance);
        }
        GameOrder::TravelMissionLogin { flag } => (C::TravelMissionLogin, vec![u32::from(flag)]),
        GameOrder::AttribSetAll {
            agent,
            count,
            attributes,
            ranks: values,
        } => {
            let n = usize::from(count);
            let parts = [
                Part::W(agent),
                array_part(&attributes, n, u32::to_le_bytes)?,
                array_part(&values, n, u32::to_le_bytes)?,
            ];
            return encode_parts(C::AttribSetAll, &parts, provenance);
        }
        GameOrder::AlertBuffTarget { agent, skill } => {
            (C::OrderAlertBuffTarget, vec![agent, skill])
        }
        GameOrder::AlertSkillUsage { agent, skill } => {
            (C::OrderAlertSkillUsage, vec![agent, skill])
        }
        GameOrder::SetTitleNone => (C::SetTitleNone, vec![]),
        GameOrder::SkillCaptureCancel => (C::SkillCaptureCancel, vec![]),
        GameOrder::SkillCaptureComplete { skill } => (C::SkillCaptureComplete, vec![skill]),
        GameOrder::CommandDropBundle { agent } => (C::CommandDropBundle, vec![agent]),
        GameOrder::SetViewpointAgent { agent } => (C::OrderSetViewpointAgent, vec![agent]),
        GameOrder::SetViewpointMarker { marker } => {
            (C::OrderSetViewpointMarker, vec![u32::from(marker)])
        }
        GameOrder::StorePrefs { len, bytes } => {
            let parts = [array_part(&bytes, usize::from(len), |b: u8| [b])?];
            return encode_parts(C::OrderStorePrefs, &parts, provenance);
        }
        GameOrder::Teleport {
            x_bits,
            y_bits,
            plane,
        } => {
            let point = Coord {
                x: f32::from_bits(x_bits),
                y: f32::from_bits(y_bits),
            };
            return encode_point(C::OrderTeleport.code(), point, plane, provenance);
        }
        GameOrder::SetAppearance { appearance } => (C::SetAppearance, vec![appearance]),
        GameOrder::SetMercenaryHero { hero, value } => {
            (C::SetMercenaryHero, vec![u32::from(hero), value])
        }
        GameOrder::BookPageRemove { a, b, c, d } => (
            C::OrderBookPageRemove,
            vec![a, u32::from(b), u32::from(c), u32::from(d)],
        ),
        GameOrder::Dye { item, count, dyes } => {
            let parts = [
                Part::W(item),
                array_part(&dyes, usize::from(count), u32::to_le_bytes)?,
            ];
            return encode_parts(C::OrderDye, &parts, provenance);
        }
        GameOrder::LearnSkill { item: a, skill: b } => (C::OrderLearnSkill, vec![a, b]),
        GameOrder::MarketRemove { item } => (C::OrderMarketRemove, vec![item]),
        GameOrder::MoveBag { from, to } => (C::OrderMoveBag, vec![u32::from(from), u32::from(to)]),
        GameOrder::SalvageRemove { slot } => (C::OrderSalvageRemove, vec![u32::from(slot)]),
        GameOrder::UnequipBag { item, bag_id, slot } => (
            C::OrderUnequipBag,
            vec![item, u32::from(bag_id), u32::from(slot)],
        ),
        GameOrder::UpgradeAdd {
            slot,
            component: item,
        } => (C::OrderUpgradeAdd, vec![u32::from(slot), item]),
        GameOrder::UpgradeBegin {
            inventory: a,
            item: b,
        } => (C::OrderUpgradeBegin, vec![u32::from(a), b]),
        GameOrder::UpgradeCancel => (C::OrderUpgradeCancel, vec![]),
        GameOrder::UpgradeEnd => (C::OrderUpgradeEnd, vec![]),
        GameOrder::PvpEquipSpecRequest { inventory } => {
            (C::PvpEquipSpecRequest, vec![u32::from(inventory)])
        }
        GameOrder::PvpItemCreate {
            inventory: a,
            item: b,
            count,
            unlocks: parts,
            color,
            slot,
            flag,
        } => {
            let values = [
                Part::W(u32::from(a)),
                Part::W(u32::from(b)),
                array_part(&parts, usize::from(count), u16::to_le_bytes)?,
                Part::W(u32::from(color)),
                Part::W(u32::from(slot)),
                Part::W(u32::from(flag)),
            ];
            return encode_parts(C::PvpItemCreate, &values, provenance);
        }
        GameOrder::ObserverAutoViewpoint { flag } => {
            (C::ObserverAutoViewpoint, vec![u32::from(flag)])
        }
        GameOrder::GuildAddService {
            cost,
            service,
            count,
            words,
        } => {
            let parts = [
                Part::W(cost),
                Part::W(u32::from(service)),
                array_part(&words, usize::from(count), u32::to_le_bytes)?,
            ];
            return encode_parts(C::OrderGuildAddService, &parts, provenance);
        }
        GameOrder::GuildAdjustFaction {
            value,
            faction,
            amount,
        } => (
            C::OrderGuildAdjustFaction,
            vec![value, u32::from(faction), amount],
        ),
        GameOrder::GuildCreate {
            price: value,
            name:
                WireText {
                    units: name,
                    len: name_len,
                },
            tag: WireText {
                units: tag,
                len: tag_len,
            },
        } => {
            let parts = [
                Part::W(value),
                text_part(&name, name_len)?,
                text_part(&tag, tag_len)?,
            ];
            return encode_parts(C::OrderGuildCreate, &parts, provenance);
        }
        GameOrder::GuildSetTabard {
            price: value,
            bytes,
            word,
            byte,
        } => {
            let mut v = vec![value];
            v.extend(bytes.iter().map(|&b| u32::from(b)));
            v.extend([u32::from(word), u32::from(byte)]);
            (C::OrderGuildSetTabard, v)
        }
        GameOrder::BookEnterMission { value } => (C::OrderBookEnterMission, vec![value]),
        GameOrder::BookPageAdd {
            values: [a, b],
            page,
        } => (C::OrderBookPageAdd, vec![a, b, u32::from(page)]),
        GameOrder::TournamentRequestParties { tournament, a, b } => (
            C::TournamentRequestParties,
            vec![tournament, u32::from(a), u32::from(b)],
        ),
        GameOrder::BattleRegister => (C::BattleRegisterRequest, vec![]),
        GameOrder::GuildDemote {
            value,
            name: WireText { units: name, len },
        } => {
            return name_order(C::RequestDemote, value, &name, len, provenance);
        }
        GameOrder::GuildDesignateLeader {
            value,
            name: WireText { units: name, len },
        } => {
            return name_order(C::RequestDesignateLeader, value, &name, len, provenance);
        }
        GameOrder::GuildInvite {
            value,
            name: WireText { units: name, len },
            kind,
        } => {
            let parts = [
                Part::W(value),
                text_part(&name, len)?,
                Part::W(u32::from(kind)),
            ];
            return encode_parts(C::RequestInvite, &parts, provenance);
        }
        GameOrder::GuildInviteAccept {
            value,
            guild: GuidBytes(guild),
            kind,
        } => {
            let parts = [
                Part::W(value),
                Part::Bytes(guild.to_vec()),
                Part::W(u32::from(kind)),
            ];
            return encode_parts(C::RequestInviteAccept, &parts, provenance);
        }
        GameOrder::GuildInviteDecline {
            value,
            guild: GuidBytes(guild),
            kind,
        } => {
            let parts = [
                Part::W(value),
                Part::Bytes(guild.to_vec()),
                Part::W(u32::from(kind)),
            ];
            return encode_parts(C::RequestInviteDecline, &parts, provenance);
        }
        GameOrder::GuildKickGuest {
            value,
            name: WireText { units: name, len },
        } => {
            return name_order(C::RequestKickGuest, value, &name, len, provenance);
        }
        GameOrder::GuildKickGuild { value, guild } => {
            (C::RequestKickGuild, vec![value, u32::from(guild)])
        }
        GameOrder::GuildKickMember {
            value,
            name: WireText { units: name, len },
        } => {
            return name_order(C::RequestKickMember, value, &name, len, provenance);
        }
        GameOrder::GuildLeave { value } => (C::RequestLeaveGuild, vec![value]),
        GameOrder::GuildLeaveAlliance { value } => (C::RequestLeaveAlliance, vec![value]),
        GameOrder::GuildPromote {
            value,
            name: WireText { units: name, len },
        } => {
            return name_order(C::RequestPromote, value, &name, len, provenance);
        }
        GameOrder::GuildSetMotd {
            value,
            text: WireText { units: text, len },
        } => {
            return name_order(C::RequestSetMotd, value, &text, len, provenance);
        }
        GameOrder::GuildUninvite {
            value,
            kind,
            name: WireText { units: name, len },
        } => {
            let parts = [
                Part::W(value),
                Part::W(u32::from(kind)),
                text_part(&name, len)?,
            ];
            return encode_parts(C::RequestUninvite, &parts, provenance);
        }
        GameOrder::VoteCast {
            name: WireText { units: name, len },
            vote,
        } => {
            let parts = [text_part(&name, len)?, Part::W(u32::from(vote))];
            return encode_parts(C::VoteCast, &parts, provenance);
        }
    };
    encode_words(op.code(), &values, provenance)
}

/// A `{u32, wstr}` order (the guild roster requests, `190`).
fn name_order(
    op: CtosOpcode,
    value: u32,
    units: &[u16],
    len: u8,
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    let parts = [Part::W(value), text_part(units, len)?];
    encode_parts(op, &parts, provenance)
}

/// A message of 4- and 1-byte integer fields, each value bound to its
/// descriptor's kind (a type-0 dword or an `Int`).
fn encode_words(opcode: u16, values: &[u32], provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
    let fields = send_format(opcode).unwrap_or(&[]);
    if values.len() > fields.len() {
        return Err(GameEncodeError::FieldMismatch {
            index: u32::try_from(fields.len()).unwrap_or(u32::MAX),
            descriptor: 0,
        });
    }
    let bound: Vec<Field<'_>> = fields
        .iter()
        .zip(values)
        .map(|(&raw, &value)| match Descriptor::new(raw).kind() {
            Some(FieldKind::Dword) => Field::Dword(value),
            _ => Field::Int(value),
        })
        .collect();
    let mut out = Vec::new();
    encode(&mut out, opcode, fields, &bound, provenance)?;
    Ok(out)
}

/// One value of a payload order, before it meets its descriptor.
enum Part {
    /// An integer: a type-0 dword or an `Int`, as the descriptor says.
    W(u32),
    /// A `wstr`'s little-endian units, a blob's bytes or an array's elements.
    Bytes(Vec<u8>),
}

/// The used units of a fixed `wstr` buffer, or `StringOverBound`.
fn text_part(units: &[u16], len: u8) -> Result<Part, GameEncodeError> {
    let used = units
        .get(..usize::from(len))
        .ok_or(GameEncodeError::StringOverBound {
            units: u32::from(len),
            bound: u32::try_from(units.len().saturating_add(1)).unwrap_or(u32::MAX),
        })?;
    Ok(Part::Bytes(
        used.iter().flat_map(|u| u.to_le_bytes()).collect(),
    ))
}

/// The used elements of a fixed array buffer, or `ArrayOverReserve`.
fn array_part<T: Copy, const N: usize>(
    items: &[T],
    count: usize,
    to_le: impl Fn(T) -> [u8; N],
) -> Result<Part, GameEncodeError> {
    let used = items
        .get(..count)
        .ok_or(GameEncodeError::ArrayOverReserve {
            count: u32::try_from(count).unwrap_or(u32::MAX),
            reserve: u32::try_from(items.len()).unwrap_or(u32::MAX),
        })?;
    Ok(Part::Bytes(used.iter().flat_map(|&v| to_le(v)).collect()))
}

/// A message whose values may be strings, blobs or arrays: each part bound
/// to the next descriptor (an array's data descriptor is its header's).
fn encode_parts(
    op: CtosOpcode,
    parts: &[Part],
    provenance: bool,
) -> Result<Vec<u8>, GameEncodeError> {
    let code = op.code();
    let fields = send_format(code).unwrap_or(&[]);
    let descriptors: Vec<Descriptor> = fields
        .iter()
        .map(|&d| Descriptor::new(d))
        .filter(|d| d.kind() != Some(FieldKind::ArrayData))
        .collect();
    if parts.len() != descriptors.len() {
        return Err(GameEncodeError::FieldMismatch {
            index: u32::try_from(parts.len()).unwrap_or(u32::MAX),
            descriptor: 0,
        });
    }
    let mut bound = Vec::with_capacity(parts.len());
    for (index, (d, part)) in descriptors.iter().zip(parts).enumerate() {
        let mismatch = GameEncodeError::FieldMismatch {
            index: u32::try_from(index).unwrap_or(u32::MAX),
            descriptor: d.raw(),
        };
        bound.push(match (d.kind(), part) {
            (Some(FieldKind::Dword), Part::W(v)) => Field::Dword(*v),
            (Some(FieldKind::Int), Part::W(v)) => Field::Int(*v),
            (Some(FieldKind::WStr), Part::Bytes(b)) => Field::Text(b),
            (Some(FieldKind::Blob), Part::Bytes(b)) => Field::Blob(b),
            (Some(FieldKind::ArrayHeader), Part::Bytes(b)) => Field::Array {
                elements: b,
                element_bytes: d.element_bytes(),
                reserve: d.param(),
            },
            _ => return Err(mismatch),
        });
    }
    let mut out = Vec::new();
    encode(&mut out, code, fields, &bound, provenance)?;
    Ok(out)
}

/// A `vec2` field's eight bytes, `x` then `y`, little-endian.
fn vector_bytes(v: Coord) -> [u8; 8] {
    let [x0, x1, x2, x3] = v.x.to_bits().to_le_bytes();
    let [y0, y1, y2, y3] = v.y.to_bits().to_le_bytes();
    [x0, x1, x2, x3, y0, y1, y2, y3]
}

/// The reports' session GUID: `blob(16)`, `0x1005` in both send formats.
pub const SESSION_GUID_LEN: usize = 16;

/// The CPUID vendor string: `blob(12)`, `0xc05` in `CtoS 10`'s format.
pub const CPU_VENDOR_LEN: usize = 12;

/// `CtoS 10`, the hardware report — **identifying data**; see the module
/// docs. The descriptor list is the client's.
#[derive(Clone, PartialEq, Eq)]
pub struct HardwareReport {
    /// The per-process session GUID (from `CoCreateGuid`, never persisted).
    pub session_guid: [u8; SESSION_GUID_LEN],
    /// OS major, minor, build (`RtlGetVersion`).
    pub os_version: [u32; 3],
    /// The 12-byte CPUID vendor string.
    pub cpu_vendor: [u8; CPU_VENDOR_LEN],
    /// Seven dwords: a CPUID `u16`, CPU count, RAM in MB, a D3D capability
    /// `u16`, and three more (assumed: adapter vendor, device and a third id).
    pub words: [u32; 7],
    /// `wstr[64]`: Assumed: the adapter description, fewer than 64 units.
    pub adapter: Vec<u16>,
    /// `wstr[20]`: Assumed: the driver version, fewer than 20 units.
    pub driver: Vec<u16>,
}

impl core::fmt::Debug for HardwareReport {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "HardwareReport([redacted; {} + {} units])",
            self.adapter.len(),
            self.driver.len()
        )
    }
}

impl HardwareReport {
    /// `CtoS 10` on the wire.
    ///
    /// # Errors
    ///
    /// [`GameEncodeError::StringOverBound`] if a string is not shorter than
    /// its bound.
    pub fn encode(&self, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
        let adapter = units_le(&self.adapter);
        let driver = units_le(&self.driver);
        let [major, minor, build] = self.os_version;
        let mut values = vec![
            Field::Blob(&self.session_guid),
            Field::Int(major),
            Field::Int(minor),
            Field::Int(build),
            Field::Blob(&self.cpu_vendor),
        ];
        values.extend(self.words.iter().map(|&w| Field::Int(w)));
        values.extend([Field::Text(&adapter), Field::Text(&driver)]);
        let mut out = Vec::new();
        encode(
            &mut out,
            CTOS_HARDWARE_REPORT,
            send_format(CTOS_HARDWARE_REPORT).unwrap_or(&[]),
            &values,
            provenance,
        )?;
        Ok(out)
    }
}

/// `CtoS 11`, the platform report — **identifying data**; see the module
/// docs.
#[derive(Clone, PartialEq, Eq)]
pub struct PlatformReport {
    /// The same per-process session GUID as [`HardwareReport`].
    pub session_guid: [u8; SESSION_GUID_LEN],
    /// The client's device type (the Steam Deck flag).
    pub device_type: u32,
    /// Connected `XInput` pads.
    pub gamepad_count: u32,
    /// The platform info: RAM in MB.
    pub ram_mb: u32,
    /// The platform info: CPU count.
    pub cpu_count: u32,
    /// `wstr[16]`: the OS name (`"Windows"` / `"Steam Deck"` in retail).
    pub os_name: Vec<u16>,
    /// `wstr[128]`: the client version text (the user agent string in
    /// retail).
    pub client_version: Vec<u16>,
}

impl core::fmt::Debug for PlatformReport {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "PlatformReport([redacted; {} + {} units])",
            self.os_name.len(),
            self.client_version.len()
        )
    }
}

impl PlatformReport {
    /// `CtoS 11` on the wire.
    ///
    /// # Errors
    ///
    /// [`GameEncodeError::StringOverBound`] if a string is not shorter than
    /// its bound.
    pub fn encode(&self, provenance: bool) -> Result<Vec<u8>, GameEncodeError> {
        let os = units_le(&self.os_name);
        let version = units_le(&self.client_version);
        let mut out = Vec::new();
        encode(
            &mut out,
            CTOS_PLATFORM_REPORT,
            send_format(CTOS_PLATFORM_REPORT).unwrap_or(&[]),
            &[
                Field::Blob(&self.session_guid),
                Field::Int(self.device_type),
                Field::Int(self.gamepad_count),
                Field::Int(self.ram_mb),
                Field::Int(self.cpu_count),
                Field::Text(&os),
                Field::Text(&version),
            ],
            provenance,
        )?;
        Ok(out)
    }
}

fn units_le(units: &[u16]) -> Vec<u8> {
    units.iter().flat_map(|u| u.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod wire_tests;

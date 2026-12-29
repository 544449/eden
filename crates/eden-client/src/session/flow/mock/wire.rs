//! The mock auth server's wire: `AtoC 7 / 17 / 22 / 3 / 9` built field by field
//! from the wire layouts, and the few
//! `CtoA` words the server reads back.
//!
//! Every message is assembled from the field tables, and every value is
//! invented. The `AtoC 9` address is `192.0.2.1` (RFC 5737 TEST-NET-1), which
//! routes nowhere.

use eden_account::msg::atoc::opcode as atoc_op;
use eden_account::msg::ctoa::opcode as ctoa_op;
use eden_account::msg::summary::{PIECE_SLOTS, V8_LEN, VERSION as SUMMARY_VERSION};
use eden_account::msg::{Guid, NetAddress, PROVENANCE_MASK};
use eden_assets::composite::AppearanceSlot;
use eden_core::Cursor;

use crate::pregame::CharacterCard;

/// `AtoC 9`'s game-server port, the retail one; the address beside it is
/// TEST-NET-1 and routes nowhere.
const REDIRECT_PORT: u16 = 6112;
/// `192.0.2.1` (RFC 5737 TEST-NET-1).
const REDIRECT_HOST: [u8; 4] = [192, 0, 2, 1];

/// One invented character on the mock account.
#[derive(Clone, PartialEq, Eq)]
pub struct MockCharacter {
    /// The name. Invented; never a real one.
    pub name: String,
    /// `lastOutpost` — `CtoA 41`'s and `AtoC 9`'s map id.
    pub last_outpost: u16,
    /// The appearance word (primary profession in bits 20..23).
    pub appearance_word: u32,
    /// 0 `PvP`, 1..3 the chapters.
    pub campaign: u8,
    /// At most 31.
    pub level: u8,
    /// The `PvP` bit.
    pub is_pvp: bool,
    /// The helm bit (14): the card draws its headgear.
    pub helm_shown: bool,
    /// A non-zero guild-hall GUID.
    pub has_guild: bool,
    /// The secondary profession.
    pub secondary_profession: u8,
    /// Up to five worn pieces: item id, dye colour, dye material.
    pub worn: Vec<(u16, u16, u8)>,
}

impl std::fmt::Debug for MockCharacter {
    /// No name: a fixture is still a name in a log line.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockCharacter")
            .field("last_outpost", &self.last_outpost)
            .field("level", &self.level)
            .finish_non_exhaustive()
    }
}

impl MockCharacter {
    /// A plain level-20 Prophecies character at outpost `last_outpost`: the
    /// mock player's professions (`MOCK_PLAYER_PROFESSIONS`), every other
    /// appearance slot 0.
    #[must_use]
    pub fn plain(name: &str, last_outpost: u16) -> Self {
        let (primary, secondary) = super::MOCK_PLAYER_PROFESSIONS;
        Self {
            name: name.to_owned(),
            last_outpost,
            appearance_word: u32::from(primary) << AppearanceSlot::Profession.desc().shift,
            campaign: 1,
            level: 20,
            is_pvp: false,
            helm_shown: true,
            has_guild: false,
            secondary_profession: secondary,
            worn: Vec::new(),
        }
    }

    /// `name` wearing `card`'s summary: the demo roster's looks, sent over the
    /// wire. `card`'s own name is unreadable (`CharacterName` has no accessor),
    /// hence the separate name.
    #[must_use]
    pub fn from_card(name: &str, card: &CharacterCard) -> Self {
        Self {
            name: name.to_owned(),
            last_outpost: card.last_outpost,
            appearance_word: card.appearance_word,
            campaign: card.campaign,
            level: card.level,
            is_pvp: card.is_pvp,
            helm_shown: card.helm_shown,
            has_guild: card.has_guild,
            secondary_profession: card.secondary_profession,
            worn: card
                .worn
                .iter()
                .zip(&card.dye)
                .map(|(&item, dye)| (item, dye.color, dye.material))
                .take(PIECE_SLOTS)
                .collect(),
        }
    }

    /// The 62-byte version-8 summary.
    pub(super) fn summary(&self) -> Vec<u8> {
        let mut bytes = vec![0u8; V8_LEN];
        put(&mut bytes, 0x00, &SUMMARY_VERSION.to_le_bytes());
        put(&mut bytes, 0x02, &self.last_outpost.to_le_bytes());
        put(&mut bytes, 0x08, &self.appearance_word.to_le_bytes());
        if self.has_guild {
            put(&mut bytes, 0x0c, &[0x77; 16]);
        }
        let flags = u16::from(self.campaign & 0xF)
            | (u16::from(self.level & 0x1F) << 4)
            | (u16::from(self.is_pvp) << 9)
            | (u16::from(self.secondary_profession & 0xF) << 10)
            | (u16::from(self.helm_shown) << 14);
        put(&mut bytes, 0x1c, &flags.to_le_bytes());
        let count = self.worn.len().min(PIECE_SLOTS);
        put(&mut bytes, 0x20, &[u8::try_from(count).unwrap_or(0)]);
        // `pieces[5]` at `+0x25`: `{u16 item, u16 colour, u8 material}`.
        if let Some(pieces) = bytes.get_mut(0x25..) {
            for (piece, &(item, colour, material)) in
                pieces.as_chunks_mut::<5>().0.iter_mut().zip(&self.worn)
            {
                let [i, c] = [item.to_le_bytes(), colour.to_le_bytes()];
                piece.copy_from_slice(&[i[0], i[1], c[0], c[1], material]);
            }
        }
        // As long as its pieces, no longer.
        bytes.truncate(count.saturating_mul(5).saturating_add(0x25));
        bytes
    }
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    if let Some(slot) = at
        .checked_add(value.len())
        .and_then(|end| bytes.get_mut(at..end))
    {
        slot.copy_from_slice(value);
    }
}

/// A `u16`-counted UTF-16 string as the wire carries it.
pub(in crate::session) fn wstr(s: &str) -> Vec<u8> {
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut out = u16::try_from(units.len())
        .unwrap_or(0)
        .to_le_bytes()
        .to_vec();
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn arr(bytes: &[u8]) -> Vec<u8> {
    let mut out = u16::try_from(bytes.len())
        .unwrap_or(0)
        .to_le_bytes()
        .to_vec();
    out.extend_from_slice(bytes);
    out
}

fn head(opcode: u16, trans: u32) -> Vec<u8> {
    let mut out = opcode.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out
}

/// `AtoC 21 AccessKeyType {trans, u64, u64, u32, u32 territory, u32}`: a
/// known key (invented values; `territory` the mock's).
pub(super) fn access_key_type(trans: u32, territory: u32) -> Vec<u8> {
    let mut out = head(atoc_op::ACCESS_KEY_TYPE, trans);
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&territory.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out
}

/// `AtoC 6 AccountAddCdKeyResult {trans, u64 ×4, u32}`: the key added
/// (invented zeros).
pub(super) fn add_key_result(trans: u32) -> Vec<u8> {
    let mut out = head(atoc_op::ACCOUNT_ADD_CD_KEY_RESULT, trans);
    out.extend_from_slice(&[0; 32]);
    out.extend_from_slice(&0_u32.to_le_bytes());
    out
}

/// `AtoC 7 CharacterListData`.
pub(super) fn character(trans: u32, guid: Guid, character: &MockCharacter) -> Vec<u8> {
    let mut out = head(atoc_op::CHARACTER_LIST_DATA, trans);
    out.extend_from_slice(guid.as_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&wstr(&character.name));
    out.extend_from_slice(&arr(&character.summary()));
    out
}

/// `AtoC 17 AccountInfo`. `features` empty is the re-select's reduced form.
pub(super) fn account_info(
    trans: u32,
    account: Guid,
    character: Guid,
    territory: u32,
    features: &[u32],
) -> Vec<u8> {
    let mut out = head(atoc_op::ACCOUNT_INFO, trans);
    out.extend_from_slice(&territory.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    // The login's content bits (synthetic: the three campaigns, masks
    // 0x0f, the demo's 0x0e plus the "any" bit), so the offline account owns
    // chapters; the re-select's reduced form carries zeros.
    let (major, minor) = if features.is_empty() {
        (0u64, 0u64)
    } else {
        (0x7, 0)
    };
    out.extend_from_slice(&major.to_le_bytes());
    out.extend_from_slice(&minor.to_le_bytes());
    out.extend_from_slice(account.as_bytes());
    out.extend_from_slice(character.as_bytes());
    out.extend_from_slice(&8u32.to_le_bytes()); // the billing info
    let mut bytes = Vec::new();
    for feature in features {
        bytes.extend_from_slice(&feature.to_le_bytes());
    }
    out.extend_from_slice(&arr(&bytes));
    // `+0x110`, the accepted EULA: the territory's
    // current one, so the offline login goes on to character select.
    out.push(crate::eula::eula(territory).map_or(0, |e| e.version));
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

/// `AtoC 1 RegisterResponse {u32, ETerritory}`: the login's gate.
pub(super) fn register(territory: u32) -> Vec<u8> {
    let mut out = atoc_op::REGISTER_RESPONSE.to_le_bytes().to_vec();
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&territory.to_le_bytes());
    out
}

/// `AtoC 38 ShopPromotionBits {trans, u32}`, answering `CtoA 53`.
pub(super) fn promotion_bits(trans: u32) -> Vec<u8> {
    let mut out = head(atoc_op::SHOP_PROMOTION_BITS, trans);
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

/// `AtoC 22 AccountAuthData {trans, arr(2048)}`: the account's prefs blob.
pub(super) fn account_auth_data(trans: u32, blob: &[u8]) -> Vec<u8> {
    let mut out = head(atoc_op::ACCOUNT_AUTH_DATA, trans);
    out.extend_from_slice(&arr(blob));
    out
}

/// `AtoC 3`: the transaction's completion.
pub(super) fn error_response(trans: u32, error: u32) -> Vec<u8> {
    let mut out = head(atoc_op::ERROR_RESPONSE, trans);
    out.extend_from_slice(&error.to_le_bytes());
    out
}

/// `AtoC 9 RedirectClientResponse` to TEST-NET-1, port 6112.
pub(super) fn redirect(trans: u32, map_id: u32) -> Vec<u8> {
    let mut out = head(atoc_op::REDIRECT_CLIENT_RESPONSE, trans);
    out.extend_from_slice(&0x0101_0001u32.to_le_bytes()); // map token, invented
    out.extend_from_slice(&map_id.to_le_bytes());
    out.extend_from_slice(&NetAddress::AF_INET.to_le_bytes());
    out.extend_from_slice(&REDIRECT_PORT.to_be_bytes());
    out.extend_from_slice(&REDIRECT_HOST);
    out.extend_from_slice(&[0u8; 16]);
    out.extend_from_slice(&0x0202_0002u32.to_le_bytes()); // player token, invented
    out
}

/// A decrypted client send, reduced to what the mock answers.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ClientSend {
    /// `CtoA 56`.
    Login { trans: u32 },
    /// `CtoA 10`, with the name's UTF-16 units.
    Select { trans: u32, name: Vec<u16> },
    /// `CtoA 7`.
    Delete { trans: u32 },
    /// `CtoA 9`: a character's summary.
    SetSummary { trans: u32, summary: Vec<u8> },
    /// `CtoA 41`, its third word.
    RequestInstance { trans: u32, map_id: u32 },
    /// `CtoA 37`: its words and the guild's `Guid`.
    RequestGuildHall {
        trans: u32,
        words: [u32; 4],
        guild: Guid,
    },
    /// `CtoA 53`.
    Promotion { trans: u32 },
    /// `CtoA 13`: the goodbye; the server closes.
    Goodbye,
    /// `CtoA 33`: an account prefs upload of `total` bytes begins.
    PrefsBegin { trans: u32, total: u32 },
    /// `CtoA 32`: one chunk of it.
    PrefsChunk { trans: u32, chunk: Vec<u8> },
    /// `CtoA 28`: a key check (the key is read past, never kept).
    KeyCheck { trans: u32 },
    /// `CtoA 30`: an add key and its `force` word (the key read past).
    AddKey { trans: u32, force: u32 },
    /// Anything else the mock does not answer (`CtoA 0`, 1, 2, 14, 22, 35).
    Other,
}

impl ClientSend {
    /// The transaction a send opened, if it opens one.
    pub(super) const fn trans(&self) -> Option<u32> {
        match self {
            Self::Login { trans }
            | Self::Select { trans, .. }
            | Self::Delete { trans }
            | Self::SetSummary { trans, .. }
            | Self::RequestInstance { trans, .. }
            | Self::RequestGuildHall { trans, .. }
            | Self::Promotion { trans }
            | Self::KeyCheck { trans }
            | Self::AddKey { trans, .. }
            | Self::PrefsBegin { trans, .. } => Some(*trans),
            Self::Goodbye | Self::Other | Self::PrefsChunk { .. } => None,
        }
    }
}

/// A `wstr`: `u16` count, then that many UTF-16LE units.
fn read_wstr(r: &mut Cursor<'_>) -> Option<Vec<u16>> {
    let count = usize::from(r.u16_le().ok()?);
    let bytes = r.take(count.checked_mul(2)?).ok()?;
    Some(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect(),
    )
}

/// `CtoA 9` past its opcode.
fn read_summary(r: &mut Cursor<'_>) -> Option<ClientSend> {
    let trans = r.u32_le().ok()?;
    read_wstr(r)?;
    let count = usize::from(r.u16_le().ok()?);
    let summary = r.take(count).ok()?.to_vec();
    Some(ClientSend::SetSummary { trans, summary })
}

/// Splits one write's plaintext into its messages, as `(opcode, send)`.
/// `None`: a message is truncated or its opcode is not one the client sends
/// on this path — the mock then treats the whole write as malformed.
pub(super) fn client_sends(plain: &[u8]) -> Option<Vec<(u16, ClientSend)>> {
    let mut r = Cursor::new(plain);
    let mut out = Vec::new();
    while !r.is_empty() {
        let opcode = r.u16_le().ok()? & !PROVENANCE_MASK;
        let send = match opcode {
            // `{u32}`: ping, status, language, MOTD crc.
            ctoa_op::PING
            | ctoa_op::SET_PLAYER_STATUS
            | ctoa_op::SET_LANGUAGE
            | ctoa_op::MOTD_CRC => {
                r.u32_le().ok()?;
                ClientSend::Other
            }
            ctoa_op::UNNAMED_1 => {
                read_wstr(&mut r)?;
                read_wstr(&mut r)?;
                ClientSend::Other
            }
            ctoa_op::UNNAMED_2 => {
                r.u32_le().ok()?;
                r.take(16).ok()?;
                ClientSend::Other
            }
            ctoa_op::CHARACTER_DELETE => {
                let trans = r.u32_le().ok()?;
                read_wstr(&mut r)?;
                ClientSend::Delete { trans }
            }
            ctoa_op::CHARACTER_SET_DATA => read_summary(&mut r)?,
            ctoa_op::CHARACTER_SELECT => ClientSend::Select {
                trans: r.u32_le().ok()?,
                name: read_wstr(&mut r)?,
            },
            ctoa_op::DISCONNECT => {
                r.u32_le().ok()?;
                ClientSend::Goodbye
            }
            ctoa_op::REQUEST_GAME_INSTANCE => {
                let trans = r.u32_le().ok()?;
                r.u32_le().ok()?;
                let map_id = r.u32_le().ok()?;
                r.take(12).ok()?;
                ClientSend::RequestInstance { trans, map_id }
            }
            ctoa_op::REQUEST_GUILD_HALL => {
                let trans = r.u32_le().ok()?;
                let words = [
                    r.u32_le().ok()?,
                    r.u32_le().ok()?,
                    r.u32_le().ok()?,
                    r.u32_le().ok()?,
                ];
                let guild = Guid::new(r.take(Guid::LEN).ok()?.try_into().ok()?);
                ClientSend::RequestGuildHall {
                    trans,
                    words,
                    guild,
                }
            }
            ctoa_op::SHOP_GET_PROMOTION_BITS => ClientSend::Promotion {
                trans: r.u32_le().ok()?,
            },
            ctoa_op::ACCOUNT_SET_AUTH_DATA_BEGIN => ClientSend::PrefsBegin {
                trans: r.u32_le().ok()?,
                total: r.u32_le().ok()?,
            },
            ctoa_op::ACCOUNT_SET_AUTH_DATA_CHUNK => {
                let trans = r.u32_le().ok()?;
                let count = usize::from(r.u16_le().ok()?);
                ClientSend::PrefsChunk {
                    trans,
                    chunk: r.take(count).ok()?.to_vec(),
                }
            }
            ctoa_op::ACCESS_KEY_GET_TYPE => {
                let trans = r.u32_le().ok()?;
                read_wstr(&mut r)?;
                ClientSend::KeyCheck { trans }
            }
            ctoa_op::ACCOUNT_ADD_CD_KEY => {
                let trans = r.u32_le().ok()?;
                let force = r.u32_le().ok()?;
                read_wstr(&mut r)?;
                ClientSend::AddKey { trans, force }
            }
            ctoa_op::ACCOUNT_LOGIN_PORTAL => {
                let trans = r.u32_le().ok()?;
                r.take(32).ok()?;
                read_wstr(&mut r)?;
                read_wstr(&mut r)?;
                ClientSend::Login { trans }
            }
            _ => return None,
        };
        out.push((opcode, send));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::{MockCharacter, client_sends};
    use eden_account::msg::CharacterSummary;

    #[test]
    fn a_truncated_or_unknown_send_is_none_and_never_a_panic() {
        assert_eq!(client_sends(&[]), Some(Vec::new()));
        assert_eq!(client_sends(&[0x38]), None);
        assert_eq!(
            client_sends(&[0x38, 0x80, 1, 0]),
            None,
            "56 without its trans"
        );
        // CtoA 10 declaring 200 units and carrying one.
        assert_eq!(
            client_sends(&[0x0A, 0x80, 1, 0, 0, 0, 200, 0, 0x41, 0]),
            None
        );
        assert_eq!(
            client_sends(&[0x29, 0x80, 1, 0, 0, 0, 0, 0]),
            None,
            "41 short"
        );
        assert_eq!(client_sends(&[0x00, 0x80]), None, "a ping without its word");
        assert_eq!(client_sends(&[0x63, 0x80, 0, 0, 0, 0]), None, "opcode 99");
    }

    #[test]
    fn the_mock_summary_decodes_as_the_client_reads_it() {
        let mut character = MockCharacter::plain("Test Alpha", 449);
        character.worn = vec![(7, 3, 1); 7];
        character.is_pvp = true;
        let summary = CharacterSummary::parse(&character.summary()).expect("a v8 summary");
        assert_eq!(summary.last_outpost, 449);
        assert_eq!(summary.level, 20);
        assert!(summary.is_pvp);
        assert_eq!(summary.worn(), &[7; 5], "five slots, clamped");
    }
}

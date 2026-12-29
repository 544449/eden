//! The pregame view model: what a character chooser renders, as plain owned
//! Rust values.
//!
//! The rule it implements: the UI never asks; it subscribes; no UI code may
//! query a state machine or hold its own copy of one. [`PregameCharacters`] is
//! the value that crosses that line.
//!
//! ```text
//! eden-account --decodes AtoC 7--> the session machine
//!                                         | owns the accumulating list
//!                                         v
//!                               PregameCharacters <- here: owned, no
//!                                    Vec<CharacterCard> lifetimes, no egui,
//!                                    account-level fields no GPU
//!                                         |
//!                                         v
//!                                     the surface
//! ```
//!
//! # Renderer-neutral, and what that costs
//!
//! Nothing here names a graphics crate, a widget, a font or a colour, and
//! nothing here borrows. That is deliberate on both counts:
//!
//! - **Owned**, because `eden_account::msg::CharacterListData<'a>` borrows the
//!   decode buffer and a surface outlives the frame the bytes arrived in.
//! - **Renderer-neutral**, because `eden-client` reaches the pre-game state
//!   with no rendering dependency and no surface.
//!
//! The decisive consequence is that the 62-byte summary is decoded **once, on
//! arrival**, and the raw blob never reaches here. That is what keeps the
//! summary's uninitialised-heap padding out of the surface **by construction**
//! rather than by discipline — see `eden_account::msg::summary`.
//!
//! # Character names: rendered, never logged
//!
//! The character chooser is the one place where the
//! user-facing rule and the logging rule deliberately disagree: a name must be
//! shown to the user choosing among characters, and must **never be logged,
//! never fixtured, never put in an error string**.
//!
//! [`CharacterCard::name`] is therefore a [`CharacterName`] — the redacting
//! newtype from [`crate::args`], which has **no accessor**. This module does
//! not add one. Rendering needs exactly one narrowly-named reader on that
//! type; until it exists a card can hold a name and nothing can read it out,
//! which is the safe direction to be incomplete in.
//!
//! Two consequences, both real rather than theoretical:
//!
//! 1. The wire suggests modelling the list as **upsert by name**. That is not
//!    implementable here — matching by name needs to read a name — so
//!    [`PregameCharacters::push`] appends. For the login transaction, which
//!    delivers each character exactly once, append and upsert agree. **They
//!    stop agreeing the moment anything re-sends a character**.
//! 2. Every test here uses a synthetic name. That is not a preference: the
//!    fixture prohibition covers character names *and*, independently, the
//!    summary blob.
//!
//! # What is deliberately not here
//!
//! | Not carried | Why |
//! |---|---|
//! | the character `Guid`, the account `Guid`, the guild-hall `Guid` | Nothing a card shows needs one. They may be stored in the session's memory — `CharacterSummary::guild_guid`, the handoff's two `Guid`s — but never logging them, so a card, which is rendered and traced, carries the guild `bool` only |
//! | a character *total* or a denominator | there is no count and no terminator on this wire. A grid rendering *"3 of 8"* renders a total nothing supplied. Cards appear as they arrive |
//! | a name for `last_outpost` | it is a mission id into a **897-entry** constant table that `eden-exedata` does not extract yet. Render the number; do not invent a table |
//! | `AtoC 17`'s two unnamed `u64`s | unnamed on the wire; assumed to be a rights bitmask. A view model should not carry a field nothing can render. If they are ever named they belong here, under the same never-cleared rule as the rest |
//!
//! # English names: campaigns only
//!
//! The client resolves profession and campaign names through its
//! encoded-string system, and so does Eden. **Where the pipeline can supply a
//! name, hardcoded English does not survive as a fallback**: a silent fallback
//! makes a dead extraction path look like a working one.
//!
//! The discriminant is whether a **string id can be cited**:
//!
//! - **Professions: none.** Their coded names are looked up by id, at most 10:
//!   [`crate::profession_string_id`] holds them and
//!   [`crate::PregameLabels`] resolves them. Nothing here names a
//!   profession.
//! - **Campaigns: kept, and this is deliberate.** The string ids of the
//!   client's campaign names are not known. Inventing the mapping would render
//!   plausible wrong text, which is worse than an obvious gap — so
//!   [`campaign_name`] stays four English words until they are known.

use eden_assets::composite::PieceDye;

use crate::args::CharacterName;
use crate::labels::PregameLabels;
use crate::qol::beta_modes::BetaModes;

/// One character, as a card renders it.
///
/// Every field is a plain owned value: no ids into a table this crate does
/// not hold, no borrows, and nothing that needs a renderer to be meaningful.
/// The two professions and the campaign are the raw ids. The campaign becomes
/// a word through [`campaign_name`]; the professions become words through the
/// snapshot's own [`PregameLabels`], because a profession name is the client's
/// localized string and this crate holds no English one. Both return
/// `None` for an id they cannot name rather than inventing one.
///
/// Built field by field rather than through a constructor, because a
/// nine-argument constructor of same-typed integers is the shape in which
/// `primary` and `secondary` get swapped.
#[derive(Debug)]
pub struct CharacterCard {
    /// The character's name.
    ///
    /// **Rendered, never logged.** Held in the redacting newtype, which has
    /// no accessor — see the module docs.
    pub name: CharacterName,

    /// The per-character net error from `AtoC 7`.
    ///
    /// **Surfaced, not interpreted**. A character whose record is not successful is unselectable
    /// and renders with this as a reason code; the *card* carries the name,
    /// the diagnostic does not.
    ///
    /// ⚠ The success value is `0`, declared canonically as
    /// `eden_account::msg::NET_SUCCESS` — **and the sentinel is `-1`
    /// (`NET_PENDING`), not `0`**. This crate has no edge to `eden-account`
    /// and so cannot cite the constant; deliberately, no predicate here
    /// hard-codes the `0` in its place. The surface compares against the
    /// constant, or the session machine sets this field having already done
    /// so.
    pub error: u32,

    /// The character's last outpost, as a mission id.
    ///
    /// A number, and it stays a number. See the module docs.
    pub last_outpost: u16,

    /// The campaign id — `0 = PvP`, `1 = Prophecies`, `2 = Factions`,
    /// `3 = Nightfall`.
    ///
    /// Four bits wide, so ids 4..=15 are reachable and mean nothing known.
    pub campaign: u8,

    /// The character's level, `0..=31`.
    pub level: u8,

    /// Whether this is a `PvP` character; it agrees with `campaign == 0`.
    pub is_pvp: bool,

    /// The summary's helm switch (`CharacterSummary::helm_shown`): the
    /// card draws its headgear (composite types 17 and 19) only when set.
    pub helm_shown: bool,

    /// Whether the character's last place is its own guild's hall, where a
    /// Play then goes; not whether it is in a guild.
    ///
    /// A boolean: the GUID itself stays on `CharacterSummary::guild_guid`
    /// (stored, never logged).
    pub has_guild: bool,

    /// The primary profession id. The bit position is GWCA's and Headquarter's.
    pub primary_profession: u8,

    /// The secondary profession id. Same source as
    /// [`primary_profession`](Self::primary_profession). Assumed: `0` is *no
    /// secondary profession*.
    pub secondary_profession: u8,

    /// The decoded appearance word.
    ///
    /// It is what makes this card draw as itself rather than as the developer
    /// default: it is `eden_assets::composite::resolve`'s first argument, and
    /// with [`worn`](Self::worn) it is the whole of what selects a character's
    /// geometry. The decoded word is **not** a redaction target; the raw
    /// 62-byte blob is, and it never reaches this crate.
    ///
    /// Not rendered by anything. A card shows the professions and the level;
    /// this is the geometry path's input, and it rides on the card because
    /// the card is what a chooser hands on when a character is picked.
    pub appearance_word: u32,

    /// The decoded worn armour, as **composite item ids**.
    ///
    /// The summary's `pieces[]` prefix, `piece_count` long and at most five.
    /// Not `.dat` file ids: GWCA's and Headquarter's name `pieces[].fileId` is
    /// wrong: the field is a composite id.
    ///
    /// Owned rather than borrowed, for the module's standing reason: the
    /// decode buffer does not outlive the frame the bytes arrived in. Five
    /// `u16` at most, so the `Vec` is a shape choice and not a cost.
    pub worn: Vec<u16>,

    /// Each worn piece's dye, **the same prefix as [`worn`](Self::worn)**.
    ///
    /// The summary's `pieces[]` element is `{u16 compositeId, u16 color,
    /// u8 material}`; [`worn`](Self::worn) is the first field of each slot and
    /// this is the other two, so `worn[i]` and `dye[i]` are one piece and the
    /// two vectors are always the same length. That is
    /// `eden_account::msg::CharacterSummary`'s own guarantee — `worn` and
    /// `worn_dyes` are the same `piece_count`-long prefix, and it has a test.
    ///
    /// **Not decoded here.** The two numbers are two encodings under one name
    /// and `material` is the discriminant; turning them into a colour needs the
    /// client's shipped 50 x 14 palette, which lives in `eden-assets`. This
    /// crate carries the pair and hands it to
    /// `eden_assets::composite::plan_item`, which is where the decode belongs
    /// — the same division the wire type makes one crate earlier.
    ///
    /// Typed as `eden-assets`' [`PieceDye`] rather than `eden-account`'s
    /// identical one because a card is the **geometry path's input**: this is
    /// the end the value is consumed at, so the one conversion between the two
    /// crates' spellings happens once, where the card is built.
    pub dye: Vec<PieceDye>,

    /// The beta modes the character was created with, from
    /// the summary's three bits (`CharacterSummary::dhuums_covenant`,
    /// `melandrus_accord`, `reforged`), as the badge word
    /// ([`BetaModes::from_summary`]). The character select's Info block draws
    /// one icon per set mode.
    pub beta_modes: BetaModes,
}

/// The access feature id `0x59`, counting paid renames bought.
pub const FEATURE_PAID_RENAMES: u16 = 0x59;

/// The whole of what a pregame surface renders: the account's characters,
/// plus the account-level facts that frame them.
///
/// # The account-level fields are set once and cannot be cleared
///
/// This is the type's one invariant, and it exists because a naive
/// implementation gets it wrong in a way the user sees. `AtoC 17 AccountInfo`
/// is **not idempotent in content**: the instance that answers a *character
/// re-select* carries zeros for both ownership words and an **empty**
/// access feature array, and re-sends no character list at all. A panel
/// repopulated from the newest `AccountInfo` therefore shows the user losing
/// what they own at the moment they change character.
///
/// The rule — *populate from the login transaction, never clear from a later
/// one* — is enforced structurally rather than by remembering it:
/// [`from_login`](Self::from_login) is the only way to supply the
/// account-level fields, and there is **no setter and no clear**. A reduced
/// re-select `AccountInfo` has nowhere to go.
///
/// # There is no total, and that is not an omission
///
/// The character list is `AtoC 7` repeated with **no count and no
/// terminator**. Nothing on the wire says how many to expect, so nothing here
/// offers a denominator: cards are shown as they arrive, and the only list
/// boundary is completion of the login transaction. An empty list after a
/// successful login is a **valid state**, not an error.
#[derive(Debug)]
pub struct PregameCharacters {
    territory: u32,
    billing: u32,
    access_features: Vec<u32>,
    /// The login `AtoC 17`'s content bits, as
    /// masks ([`ChapterMasks::from_content_bits`]); `None` until a session
    /// supplies them ([`Self::with_content_bits`]).
    chapter_masks: Option<ChapterMasks>,
    /// The same words raw, `[major, minor]` (Edit Account's content page);
    /// set with [`Self::chapter_masks`]. Account data: never logged.
    content_bits: Option<[u64; 2]>,
    characters: Vec<CharacterCard>,
    labels: PregameLabels,
    /// The paid renames used (`AtoC 17`); `None` without a login (the offline
    /// demo).
    paid_renames_used: Option<u32>,
}

impl PregameCharacters {
    /// The account-level facts, from the **login** transaction's `AtoC 17`.
    ///
    /// Call this with the login instance and no other. See the type docs for
    /// why there is no second way in.
    #[must_use]
    pub const fn from_login(territory: u32, billing: u32, access_features: Vec<u32>) -> Self {
        Self {
            territory,
            billing,
            access_features,
            chapter_masks: None,
            content_bits: None,
            characters: Vec::new(),
            labels: PregameLabels::NONE,
            paid_renames_used: None,
        }
    }

    /// The login `AtoC 17`'s content bits (major and minor), as the account's
    /// chapter masks under this roster's billing. A builder for the same reason
    /// as [`Self::with_labels`]: the reduced re-select record (both words zero)
    /// has nowhere to go.
    #[must_use]
    pub fn with_content_bits(mut self, major: u64, minor: u64) -> Self {
        self.chapter_masks = Some(ChapterMasks::from_content_bits(major, minor, self.billing));
        self.content_bits = Some([major, minor]);
        self
    }

    /// The login's paid renames used (`AtoC 17`).
    #[must_use]
    pub const fn with_paid_renames_used(mut self, used: u32) -> Self {
        self.paid_renames_used = Some(used);
        self
    }

    /// `from`'s chapter masks and paid renames used, for a copy of `from`
    /// assembled field by field.
    #[must_use]
    pub(crate) const fn with_login_extras_of(mut self, from: &Self) -> Self {
        self.chapter_masks = from.chapter_masks;
        self.content_bits = from.content_bits;
        self.paid_renames_used = from.paid_renames_used;
        self
    }

    /// Whether the rename button shows: it is hidden while the paid renames
    /// bought (feature `0x59`) equal the ones used. `false` without a login.
    #[must_use]
    pub fn rename_available(&self) -> bool {
        self.paid_renames_used
            .is_some_and(|used| self.feature_count(FEATURE_PAID_RENAMES) != used)
    }

    /// A paid rename succeeded: one more used.
    pub fn use_paid_rename(&mut self) {
        if let Some(used) = self.paid_renames_used.as_mut() {
            *used = used.saturating_add(1);
        }
    }

    /// The account's chapter masks from the login's content bits; `None`
    /// when none were supplied (the offline demo).
    #[must_use]
    pub const fn chapter_masks(&self) -> Option<ChapterMasks> {
        self.chapter_masks
    }

    /// The login's content bits as received, `[major, minor]`; `None` when
    /// none were supplied. Account data: never logged.
    #[must_use]
    pub const fn content_bits(&self) -> Option<[u64; 2]> {
        self.content_bits
    }

    /// Character select's restriction: the account owns no chapter, PvM and PvP
    /// masks both 0. `false` without masks.
    #[must_use]
    pub const fn account_restricted(&self) -> bool {
        matches!(self.chapter_masks, Some(ChapterMasks { pvm: 0, pvp: 0 }))
    }

    /// Attaches the surface's resolved text.
    ///
    /// **Consuming rather than a setter, and that is the same argument the
    /// account-level fields make one paragraph up.** A `&mut` setter would let
    /// a later, poorer resolution overwrite a good one — the exact shape of
    /// the reduced re-select `AccountInfo` that this type exists to refuse —
    /// whereas a builder can only be applied while the snapshot is being
    /// assembled.
    ///
    /// Not `const`: [`PregameLabels`] owns `String`s and a const context
    /// cannot drop the one being replaced.
    #[must_use]
    pub fn with_labels(mut self, labels: PregameLabels) -> Self {
        self.labels = labels;
        self
    }

    /// The surface's resolved text.
    ///
    /// [`PregameLabels::NONE`] until something resolves — which is the
    /// degraded state Eden treats as normal, not an error. The panel draws
    /// a bare string id for every label this does not hold, and never a word
    /// Eden made up.
    #[must_use]
    pub const fn labels(&self) -> &PregameLabels {
        &self.labels
    }

    /// Appends a character as its `AtoC 7` arrives.
    ///
    /// Appends rather than upserting by name; the module docs say why, and
    /// why the two agree for a login transaction.
    pub fn push(&mut self, card: CharacterCard) {
        self.characters.push(card);
    }

    /// Drops the character at `index` after its delete succeeded; the ones
    /// after it move down one. `None` for an index past the list.
    pub fn remove(&mut self, index: usize) -> Option<CharacterCard> {
        (index < self.characters.len()).then(|| self.characters.remove(index))
    }

    /// Puts `card` in the place of the character at `index`. `false` past the
    /// list.
    pub fn replace(&mut self, index: usize, card: CharacterCard) -> bool {
        let slot = self.characters.get_mut(index);
        slot.map(|slot| *slot = card).is_some()
    }

    /// A rename succeeded: the character at `index` takes `name` and its error
    /// clears. `false` past the list.
    pub fn rename(&mut self, index: usize, name: CharacterName) -> bool {
        let Some(card) = self.characters.get_mut(index) else {
            return false;
        };
        card.name = name;
        card.error = 0;
        true
    }

    /// This roster with `card` appended: the offline creation demo's fake
    /// server, for a roster that is
    /// shared (`Arc`) and so cannot be pushed to. Every card is copied, its
    /// name moved between redacted values unread. In memory only.
    #[must_use]
    pub fn with_created(&self, card: CharacterCard) -> Self {
        let mut out = self.copied(None);
        out.characters.push(card);
        out
    }

    /// This roster less the character at `index`: the offline demo's fake
    /// server answering a delete ([`Self::with_created`]'s counterpart, for a
    /// shared roster that cannot be removed from). Copied as
    /// [`Self::with_created`] copies. `None` for an index past the list.
    #[must_use]
    pub fn without(&self, index: usize) -> Option<Self> {
        (index < self.characters.len()).then(|| self.copied(Some(index)))
    }

    /// Every card but `skip` copied, the names moved between redacted values
    /// unread, with the account-level fields and labels.
    fn copied(&self, skip: Option<usize>) -> Self {
        let mut out = Self {
            territory: self.territory,
            billing: self.billing,
            access_features: self.access_features.clone(),
            chapter_masks: self.chapter_masks,
            content_bits: self.content_bits,
            characters: Vec::with_capacity(self.characters.len().saturating_add(1)),
            labels: self.labels.clone(),
            paid_renames_used: self.paid_renames_used,
        };
        for (i, c) in self.characters.iter().enumerate() {
            if Some(i) == skip {
                continue;
            }
            out.characters.push(CharacterCard {
                name: c.name.duplicate(),
                error: c.error,
                last_outpost: c.last_outpost,
                campaign: c.campaign,
                level: c.level,
                is_pvp: c.is_pvp,
                helm_shown: c.helm_shown,
                has_guild: c.has_guild,
                primary_profession: c.primary_profession,
                secondary_profession: c.secondary_profession,
                appearance_word: c.appearance_word,
                worn: c.worn.clone(),
                dye: c.dye.clone(),
                beta_modes: c.beta_modes,
            });
        }
        out
    }

    /// The characters, in arrival order.
    #[must_use]
    pub fn characters(&self) -> &[CharacterCard] {
        &self.characters
    }

    /// The territory, from the login `AtoC 17`.
    #[must_use]
    pub const fn territory(&self) -> u32 {
        self.territory
    }

    /// The billing info, from the login `AtoC 17`.
    #[must_use]
    pub const fn billing(&self) -> u32 {
        self.billing
    }

    /// The account's access feature entries, from the login `AtoC 17`.
    ///
    /// The login record carries them and the re-select record none, which is
    /// the whole reason this is not repopulated. See the type docs.
    #[must_use]
    pub fn access_features(&self) -> &[u32] {
        &self.access_features
    }

    /// The count of feature `id`, 0 when absent: each entry is
    /// `{u16 id, u16 count}` (low half the id).
    #[must_use]
    pub fn feature_count(&self, id: u16) -> u32 {
        self.access_features
            .iter()
            .map(|&f| f.to_le_bytes())
            .find(|f| u16::from_le_bytes([f[0], f[1]]) == id)
            .map_or(0, |f| u32::from(u16::from_le_bytes([f[2], f[3]])))
    }

    /// The character-slot capacity, the `SlotCount` line's total: feature 1's
    /// count + 2.
    #[must_use]
    pub fn slot_capacity(&self) -> u32 {
        self.feature_count(FEATURE_CHARACTER_SLOTS)
            .saturating_add(BASE_CHARACTER_SLOTS)
    }
}

/// The account's chapter masks as character select reads them when no
/// `StoC 380 ChapterMask` has come: derived from the login's content bits under
/// the billing. Bit `n` set = chapter `n` (bit 0 = any).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChapterMasks {
    /// The `PvE` chapter mask.
    pub pvm: u32,
    /// The `PvP` chapter mask.
    pub pvp: u32,
}

impl ChapterMasks {
    /// The masks of content words `major` / `minor` under `billing`
    /// (the billing info).
    #[must_use]
    pub fn from_content_bits(major: u64, minor: u64, billing: u32) -> Self {
        // The bits the content words imply.
        let (mut major, mut minor) = (major, minor);
        if major & 0x4000_0000_0000_0000 != 0 {
            if billing == 10 || billing == 12 {
                major |= 0x2d;
            } else {
                major |= 0x3f;
                minor |= 0x1_0002_0000;
            }
        }
        if major & 0x1000_0000_0000_0000 != 0 {
            major |= 0x10_0000;
            minor |= 0x80_0000_0000;
        }
        // The chapter masks' values.
        let bit = |word: u64, mask: u64, out: u32| if word & mask != 0 { out } else { 0 };
        let v0 = bit(major, 1, 2)
            | bit(major, 2, 4)
            | bit(major, 4, 8)
            | bit(minor, 0x2_0000, 0x10)
            | bit(minor, 0x2_0000_0000, 0x20);
        let v1 = bit(major, 9, 2)
            | bit(major, 0x12, 4)
            | bit(major, 0x24, 8)
            | bit(minor, 0x1_0002_0000, 0x10)
            | bit(minor, 0x2_0000_0000, 0x20);
        let v2 = bit(major, 0x10_0000, 2)
            | bit(major, 0x20_0000, 4)
            | bit(major, 0x40_0000, 8)
            | bit(minor, 0x4_0000, 0x10);
        let any = |v: u32| if v != 0 { v | 1 } else { 0 };
        Self {
            pvm: any(v2) | any(v0),
            pvp: any(v1),
        }
    }
}

/// The access feature id the character list counts: the extra character slots.
pub const FEATURE_CHARACTER_SLOTS: u16 = 1;
/// The slots every account has before its extra ones (the character list's `+ 2`).
pub const BASE_CHARACTER_SLOTS: u32 = 2;

/// The English name of a campaign id, or `None` for one with no known
/// meaning.
///
/// `campaign == 0` **iff** the `PvP` flag is set.
///
/// The field is four bits wide, so 4..=15 are reachable and unaccounted for.
/// **Eye of the North is not among these**: it is not a campaign in this
/// field.
#[must_use]
pub const fn campaign_name(id: u8) -> Option<&'static str> {
    match id {
        0 => Some("PvP"),
        1 => Some("Prophecies"),
        2 => Some("Factions"),
        3 => Some("Nightfall"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BetaModes, ChapterMasks, CharacterCard, CharacterName, PregameCharacters, PregameLabels,
        campaign_name,
    };

    /// A card with a synthetic name. **No test here uses a real one** — see
    /// the module docs.
    fn card(name: &str, campaign: u8, level: u8) -> CharacterCard {
        CharacterCard {
            name: CharacterName::new(name.to_owned()),
            error: 0,
            last_outpost: 449,
            campaign,
            level,
            is_pvp: campaign == 0,
            helm_shown: true,
            has_guild: false,
            primary_profession: 1,
            secondary_profession: 3,
            appearance_word: 1 << 20,
            worn: Vec::new(),
            dye: Vec::new(),
            beta_modes: BetaModes::NONE,
        }
    }

    /// A delete drops one card, the later ones move down, and an index past
    /// the list removes nothing.
    #[test]
    fn a_deleted_card_leaves_the_list_and_the_rest_close_up() {
        let mut p = PregameCharacters::from_login(2, 8, vec![1]);
        p.push(card("Synthetic One", 1, 1));
        p.push(card("Synthetic Two", 2, 2));
        p.push(card("Synthetic Three", 3, 3));

        assert!(p.remove(3).is_none(), "past the list");
        assert_eq!(p.remove(1).map(|c| c.level), Some(2));
        let levels: Vec<u8> = p.characters().iter().map(|c| c.level).collect();
        assert_eq!(levels, [1, 3]);
        assert_eq!(p.access_features(), &[1], "the account fields stay");
    }

    /// The shared-roster delete: a copy less the middle card (neither end,
    /// so a pop or a skip of the first cannot pass), the source untouched,
    /// the account fields carried; an index past the list is `None`.
    #[test]
    fn without_copies_the_roster_less_one_card() {
        let mut p = PregameCharacters::from_login(2, 8, vec![1, 2]);
        p.push(card("Synthetic One", 1, 1));
        p.push(card("Synthetic Two", 2, 2));
        p.push(card("Synthetic Three", 3, 3));
        let levels =
            |p: &PregameCharacters| -> Vec<u8> { p.characters().iter().map(|c| c.level).collect() };

        assert!(p.without(3).is_none(), "past the list");
        let q = p.without(1).expect("a card at 1");
        assert_eq!(levels(&q), [1, 3]);
        assert_eq!(levels(&p), [1, 2, 3], "the source is unchanged");
        assert_eq!((q.territory(), q.billing()), (2, 8));
        assert_eq!(q.access_features(), &[1, 2]);
    }

    /// A reduced re-select `AtoC 17` cannot blank the account-level fields.
    ///
    /// The proof is structural rather than behavioural: the only way to
    /// supply those fields is [`PregameCharacters::from_login`], and pushing
    /// and removing characters — the only mutations this type has — leave them
    /// alone. The
    /// test states the invariant a future session machine must not
    /// reintroduce a setter for; it cannot prove that nobody adds one later.
    #[test]
    fn a_reduced_account_info_cannot_clear_the_login_fields() {
        let mut p = PregameCharacters::from_login(2, 8, vec![1, 2, 3, 4, 5]);
        p.push(card("Synthetic One", 1, 20));

        assert_eq!(p.territory(), 2);
        assert_eq!(p.billing(), 8);
        assert_eq!(p.access_features().len(), 5);
    }

    /// `with_labels` replaces the text and leaves everything else alone.
    ///
    /// Fails if the builder is written to merge rather than replace, or if it
    /// drops the characters it was given — both of which compile.
    #[test]
    fn attaching_labels_changes_only_the_text() {
        let mut p = PregameCharacters::from_login(2, 8, vec![1, 2, 3, 4, 5]);
        p.push(card("Synthetic One", 1, 20));
        assert!(p.labels().is_empty());

        let p = p.with_labels(PregameLabels::unavailable());

        assert!(p.labels().is_empty(), "unavailable resolves nothing");
        assert_eq!(p.characters().len(), 1);
        assert_eq!(p.territory(), 2);
        assert_eq!(p.access_features().len(), 5);
    }

    /// A card's `Debug` renders the redaction marker, never the name.
    ///
    /// This is the mechanical half of the chooser rule: the name is in the
    /// value and cannot reach a log through the one route every logging
    /// macro takes. It does **not** prove the name is unreachable — a
    /// narrowly-named display accessor is coming, and it is that accessor's
    /// call sites, not this test, that need watching.
    #[test]
    fn a_card_never_debug_prints_the_character_name() {
        let rendered = format!("{:?}", card("Synthetic One", 1, 20));

        assert!(!rendered.contains("Synthetic"), "{rendered}");
        assert!(rendered.contains("[redacted character name]"), "{rendered}");
    }

    /// The whole account is safe to `Debug` for the same reason, composed.
    #[test]
    fn the_view_model_never_debug_prints_a_character_name() {
        let mut p = PregameCharacters::from_login(2, 8, Vec::new());
        p.push(card("Synthetic One", 1, 20));

        assert!(!format!("{p:?}").contains("Synthetic"));
    }

    /// A snapshot with nothing resolved names no profession at all.
    ///
    /// **This is the removed English table's replacement test, and it asserts
    /// the opposite thing on purpose.** The old one proved a hardcoded map was
    /// total over 1..=10; there is no such map now, and what has to be true
    /// instead is that a surface handed an unresolved snapshot gets nothing to
    /// draw. It fails the moment anyone reintroduces an Eden-authored English
    /// name behind this accessor, which is what the rule forbids.
    #[test]
    fn an_unresolved_snapshot_names_no_profession() {
        let p = PregameCharacters::from_login(2, 8, Vec::new());
        for id in 0..=u8::MAX {
            assert_eq!(
                p.labels().profession(id),
                None,
                "id {id} must have no name until the client's text supplies one"
            );
        }
    }

    /// The feature count: `{u16 id, u16 count}` per entry; the
    /// slot capacity is feature 1's count + 2 (8 slots = 6 + 2).
    #[test]
    fn the_slot_capacity_is_feature_ones_count_plus_two() {
        let p = PregameCharacters::from_login(0, 0, vec![1 | (6 << 16), 2 | (9 << 16)]);
        assert_eq!(p.feature_count(1), 6);
        assert_eq!(p.feature_count(2), 9);
        assert_eq!(p.feature_count(3), 0, "absent");
        assert_eq!(p.slot_capacity(), 8);
        let none = PregameCharacters::from_login(0, 0, Vec::new());
        assert_eq!(none.slot_capacity(), 2, "every account's base");
    }

    /// The four campaigns are named and nothing else is.
    #[test]
    fn campaigns_are_named_over_0_to_3_and_nowhere_else() {
        assert_eq!(campaign_name(0), Some("PvP"));
        assert_eq!(campaign_name(1), Some("Prophecies"));
        assert_eq!(campaign_name(2), Some("Factions"));
        assert_eq!(campaign_name(3), Some("Nightfall"));
        for id in 4..=u8::MAX {
            assert_eq!(campaign_name(id), None, "id {id} must not be named");
        }
    }

    /// The content bits and their chapter masks, worked by hand.
    #[test]
    fn content_bits_give_the_clients_chapter_masks() {
        let m = |major, minor, billing| ChapterMasks::from_content_bits(major, minor, billing);
        assert_eq!(m(0, 0, 8), ChapterMasks { pvm: 0, pvp: 0 });
        // Major bit 0 (chapter 1): value 0 bit 1 and value 1 bit 1, each | 1.
        assert_eq!(m(1, 0, 8), ChapterMasks { pvm: 3, pvp: 3 });
        // Bit 62 under ordinary billing: major | 0x3f, minor | 0x1_0002_0000.
        let all = m(0x4000_0000_0000_0000, 0, 8);
        assert_eq!(
            all,
            ChapterMasks {
                pvm: 0x1f,
                pvp: 0x1f
            }
        );
        // Under billing 10 or 12: major | 0x2d only.
        assert_eq!(
            m(0x4000_0000_0000_0000, 0, 10),
            ChapterMasks { pvm: 0xb, pvp: 0xb }
        );
        assert_eq!(
            m(0x4000_0000_0000_0000, 0, 12),
            ChapterMasks { pvm: 0xb, pvp: 0xb }
        );
        // Bit 60: major | 0x10_0000, chapter 1 of the PvE mask only.
        assert_eq!(
            m(0x1000_0000_0000_0000, 0, 8),
            ChapterMasks { pvm: 3, pvp: 0 }
        );
        // Minor 0x2_0000_0000: chapter 5 in both.
        assert_eq!(
            m(0, 0x2_0000_0000, 8),
            ChapterMasks {
                pvm: 0x21,
                pvp: 0x21
            }
        );
    }

    /// The restriction needs masks: none supplied is not restricted, both
    /// zero is, and a copy keeps them.
    #[test]
    fn an_account_without_chapters_is_restricted() {
        let bare = PregameCharacters::from_login(2, 8, Vec::new());
        assert!(!bare.account_restricted() && bare.chapter_masks().is_none());
        let none = PregameCharacters::from_login(2, 8, Vec::new()).with_content_bits(0, 0);
        assert!(none.account_restricted());
        let owned = PregameCharacters::from_login(2, 8, Vec::new()).with_content_bits(1, 0);
        assert!(!owned.account_restricted());
        assert_eq!(
            owned.with_created(card("Qz", 1, 1)).chapter_masks(),
            Some(ChapterMasks { pvm: 3, pvp: 3 })
        );
    }

    /// The rename button shows while feature `0x59` (bought) differs from the
    /// renames used; a paid rename counts one used; no login, no button.
    #[test]
    fn the_rename_button_follows_paid_renames_left() {
        // `{u16 id, u16 count}`: two paid renames bought.
        let feature = 0x59 | (2 << 16);
        let one_used = PregameCharacters::from_login(2, 8, vec![feature]).with_paid_renames_used(1);
        assert!(one_used.rename_available());
        let mut view = one_used;
        view.use_paid_rename();
        assert!(!view.rename_available(), "both used");
        assert!(
            view.copied(None).paid_renames_used == Some(2),
            "a copy keeps it"
        );
        assert!(!PregameCharacters::from_login(2, 8, Vec::new()).rename_available());
    }
}

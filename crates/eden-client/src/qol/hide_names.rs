//! GWToolbox's Obfuscator (`Modules/Obfuscator.cpp`, defaults
//! `Obfuscator.h`): player names drawn on screen are swapped for names
//! from a pool of NPC names, the same swap for the same name.
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `obfuscated_name_pool` (66–244), shuffled by `Reset` (541) | [`NAME_POOL`], [`HideNames::new`] |
//! | `GetObfuscatedName` (296–323) | [`HideNames::name`] |
//! | `ObfuscateName` (325–359): sanitized, looked up, else a pool name | [`HideNames::name`] |
//! | `UnobfuscateName` (361–373); `OnSendChat` (741–770) | [`HideNames::unobfuscate`] |
//! | `ObfuscateMessage` (375–395): every known name replaced in a message holding `0x107` | [`Rewrite::apply`] |
//! | `ObfuscateGuildRoster` (475–526): the current name, the invited one copied | [`HideNames::alias`] |
//! | `Settings` (`Obfuscator.h`): `obfuscate` off, `rename_other_players` off, `rename_self` off | [`HidePrefs`] |
//!
//! GWToolbox rewrites the packets and UI messages that carry names (player
//! spawn, chat, party search, guild roster, dialogs, cinematics) before the
//! client sees them. Eden rewrites where every one of those ends up: a
//! coded string as the string service resolves it
//! (`crate::ui_strings::StringService::set_name_rewrite`), so every
//! surface that draws a coded string — name tags, chat, the party, guild
//! and friends windows — shows the same swap.
//!
//! **OURS**: the swap applies at once and stays for the session while the
//! switch is on (GWToolbox applies it at the next map change and reshuffles at
//! each `Reset`), so the chat history never shows a real name again after a map
//! change; only a literal run (`0x107` … `0x1`) is searched (GWToolbox searches
//! the whole message, encoded words too); a pool name is drawn by a seeded
//! shuffle (GWToolbox: `std::shuffle` with a time-seeded
//! `default_random_engine`).
//!
//! `rename_friends_to_alias` (default **on**; `upstream/dev`
//! `e49e6ad6f` `Obfuscator.cpp` 294–306, the checkbox 975) — a friend's
//! character shows the friend's alias ([`Seen::friends`]), only while the
//! Obfuscator is on, as GWToolbox's hooks are.
//!
//! "Set own character name" (`own_player_name`, 988-997) is the Options list
//! `ListId::HideNamesOwn` (one row) handed to [`HideNames::with_own_name`].
//!
//! **Not ported**: the character select's summaries and the account name (the character select
//! is the login screen's), the mercenary heroes' names (Eden does not
//! name them yet), the streaming-app detection (compiled out in GWToolbox).
//!
//! **A name is personal data**: `Debug` prints counts only.
//!
//! Source: behaviour and the name pool transcribed from GWToolbox++
//! `Obfuscator.{h,cpp}`, `TextUtils::SanitizePlayerName` (`origin/dev`
//! `090f4ef59`).

use std::collections::BTreeMap;

use eden_text::TERM_INTERMEDIATE;

use super::attention::sanitize_name;

/// `obfuscated_name_pool`, in GWToolbox's order.
pub const NAME_POOL: [&str; 177] = [
    "Abbot Ramoth",
    "Acolyte of Dwayna",
    "Acolyte of Grenth",
    "Acolyte of Lyssa",
    "Acolyte of Melandru",
    "Admiral Chiggen",
    "Admiral Kantoh",
    "Admiral Kaya",
    "Am Fah Courier",
    "Am Fah Leader",
    "Argo",
    "Arius Dark Apostle",
    "Ashlyn Spiderfriend",
    "Auri the Skull Wand",
    "Aurora",
    "Bairn the Sinless",
    "Bonetti",
    "Bosun Mohrti",
    "Braima the Callous",
    "Brogan the Punisher",
    "Calamitous",
    "Captain Alsin",
    "Captain Bei Chi",
    "Captain Blood Farid",
    "Captain Chichor",
    "Captain Denduru",
    "Captain Kavaka",
    "Captain Kuruk",
    "Captain Lumanda",
    "Captain Mhedi",
    "Captain Mwende",
    "Captain Nebo",
    "Captain Shehnahr",
    "Carnak the Hungry",
    "Cerris",
    "Chae Plan",
    "Cho Spirit Empath",
    "Chung the Attuned",
    "Colonel Chaklin",
    "Colonel Custo",
    "Colonel Kajo",
    "Commander Bahreht",
    "Commander Kubeh",
    "Commander Noss",
    "Commander SadiBelai",
    "Commander Sehden",
    "Commander Wahli",
    "Confessor Isaiah",
    "Corbin the Upright",
    "Corporal Argon",
    "Corporal Luluh",
    "Corporal Suli",
    "Corsair Commander",
    "Cultist Milthuran",
    "Cultist Rajazan",
    "Cursed Salihm",
    "Cuthbert the Chaste",
    "Daeman",
    "Danthor the Adamant",
    "Darwym the Spiteful",
    "Degaz the Cynical",
    "Dimsur Cheefai",
    "Drinkmaster Tahnu",
    "Edgar the Iron Fist",
    "Edred the Bruiser",
    "Elvina the Pious",
    "En Fa the Awakened",
    "Ensign Charehli",
    "Ensign Jahan",
    "Ensign Lumi",
    "Erulai the Inimical",
    "Executioner Vekil",
    "Galrath",
    "Ganshu the Scribe",
    "Garr the Merciful",
    "General Kahyet",
    "Gilroy the Stoic",
    "Gowan Chobak",
    "Heifan Kanko",
    "Imuk the Pungent",
    "Inquisitor Bauer",
    "Inquisitor Lashona",
    "Inquisitor Lovisa",
    "Insatiable Vakar",
    "Ironfist",
    "Irwyn the Severe",
    "Jacqui The Reaver",
    "Jang Wen",
    "Jin the Skull Bow",
    "Jin the Purifier",
    "Joh the Hostile",
    "Julen the Devout",
    "Justiciar Amilyn",
    "Justiciar Hablion",
    "Justiciar Kasandra",
    "Justiciar Kimii",
    "Justiciar Marron",
    "Justiciar Sevaan",
    "Kahli the Stiched",
    "Kai Shi Jo",
    "Kathryn the Cold",
    "Kayali the Brave",
    "Kenric the Believer",
    "Kenshi Steelhand",
    "Lai Graceful Blade",
    "Lale the Vindictive",
    "Lars the Obeisant",
    "Leijun Ano",
    "Lerita the Lewd",
    "Lev the Condemned",
    "Li Ho Yan",
    "Liam Shanglui",
    "Lian Dragon's Petal",
    "Lieutenant Kayin",
    "Lieutenant Mahrik",
    "Lieutenant Nali",
    "Lieutenant Shagu",
    "Lieutenant Silmok",
    "Lieutenant Vanahk",
    "Lorelle Jade Cutter",
    "Lou of the Knives",
    "Major Jeahr",
    "Markis",
    "Marnta Doomspeaker",
    "Maxine Coldstone",
    "Melikos",
    "Merki The Reaver",
    "Midshipman Bennis",
    "Midshipman Beraidun",
    "Midshipman Morolah",
    "Mina Shatter Storm",
    "Minea the Obscene",
    "Ming the Judgment",
    "Oswald the Amiable",
    "Overseer Boktek",
    "Overseer Haubeh",
    "Pah Pei",
    "Pei the Skull Blade",
    "Pleoh the Ugly",
    "Quufu",
    "Ramm the Benevolent",
    "Rei Bi",
    "Reisen the Phoenix",
    "Rien the Martyr",
    "Riseh the Harmless",
    "Royen Beastkeeper",
    "Samira Dhulnarim",
    "Seaguard Eli",
    "Seaguard Gita",
    "Seaguard Hala",
    "Seiran of the Cards",
    "Selenas the Blunt",
    "Selwin the Fervent",
    "Sergeant Behnwa",
    "Shen the Magistrate",
    "Sheng Pai",
    "Shensang Jinzao",
    "Sun the Quivering",
    "Suunshi Haisang",
    "Tachi Forvent",
    "Talous the Mad",
    "Taskmaster Suli",
    "Taskmaster Vanahk",
    "Teral the Punisher",
    "The Dark Blade",
    "Torr the Relentless",
    "Tuila the Club",
    "Uris Tong of Ash",
    "Valis the Rampant",
    "Ven the Conservator",
    "Vess the Disputant",
    "Waeng",
    "Wing Three Blade",
    "Xien",
    "Yinnai Qi",
    "Zaln the Jaded",
    "Zu Jin the Quick",
];

/// The string encoder's literal parameter (`%str1%` kind 7): a literal run starts
/// after it and ends at [`TERM_INTERMEDIATE`].
pub const LITERAL: u16 = 0x107;

/// The Obfuscator's switches (`Obfuscator.h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct HidePrefs {
    /// `obfuscate` ("Randomize character names on-screen"), off.
    pub enabled: bool,
    /// `rename_friends_to_alias`, **on**.
    pub rename_friends: bool,
    /// `rename_other_players`, off.
    pub rename_others: bool,
    /// `rename_self`, off.
    pub rename_self: bool,
}

impl Default for HidePrefs {
    /// GWToolbox's (`Obfuscator.h`): only `rename_friends_to_alias` on.
    fn default() -> Self {
        Self {
            enabled: false,
            rename_friends: true,
            rename_others: false,
            rename_self: false,
        }
    }
}

/// Where a name is seen (`GetObfuscatedName`'s `in_char_select` and
/// `GW::Map::GetIsMapLoaded`), and the player's own names
/// (`GetPlayerName`, `GetPlayerInvitedName`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen<'a> {
    /// The character select's or the account's names.
    pub in_char_select: bool,
    /// A map is loaded.
    pub map_loaded: bool,
    /// The player's own names, sanitized.
    pub own: &'a [Vec<u16>],
    /// Friends' characters and each one's alias (GWToolbox's
    /// `FriendListWindow::GetFriend(name)->GetAliasW`; Eden's
    /// `crate::friend_alias::alias_for`), the names sanitized.
    pub friends: &'a [(Vec<u16>, Vec<u16>)],
}

/// The swaps a resolved string goes through: GWToolbox's
/// `obfuscated_by_original`, in its order (`std::map<std::wstring>`).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Rewrite {
    pairs: Vec<(Vec<u16>, Vec<u16>)>,
}

impl std::fmt::Debug for Rewrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rewrite")
            .field("names", &self.pairs.len())
            .finish()
    }
}

/// Replaces every `from` in `run` by `to`, left to right, not inside a
/// replacement (`ObfuscateMessage`'s loop, 386–391).
fn replace_all(run: &mut Vec<u16>, from: &[u16], to: &[u16]) -> bool {
    if from.is_empty() {
        return false;
    }
    let mut changed = false;
    let mut at = 0;
    while let Some(found) = run
        .get(at..)
        .and_then(|rest| rest.windows(from.len()).position(|w| w == from))
    {
        let start = at.saturating_add(found);
        let end = start.saturating_add(from.len());
        run.splice(start..end, to.iter().copied());
        at = start.saturating_add(to.len());
        changed = true;
    }
    changed
}

impl Rewrite {
    /// `ObfuscateMessage(units)`: `None` without a literal run or a swap;
    /// else the units with every known name in a literal run swapped.
    #[must_use]
    pub fn apply(&self, units: &[u16]) -> Option<Vec<u16>> {
        if self.pairs.is_empty() || !units.contains(&LITERAL) {
            return None;
        }
        let mut out = Vec::with_capacity(units.len());
        let mut changed = false;
        let mut i = 0;
        while let Some(&u) = units.get(i) {
            out.push(u);
            i = i.saturating_add(1);
            if u != LITERAL {
                continue;
            }
            let rest = units.get(i..).unwrap_or_default();
            let len = rest
                .iter()
                .position(|&c| c == TERM_INTERMEDIATE)
                .unwrap_or(rest.len());
            let mut run = rest.get(..len).unwrap_or_default().to_vec();
            for (from, to) in &self.pairs {
                changed |= replace_all(&mut run, from, to);
            }
            out.extend(run);
            i = i.saturating_add(len);
        }
        changed.then_some(out)
    }

    /// No swaps.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }
}

/// splitmix64: the shuffle's generator (**OURS**).
fn next_random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The Obfuscator's state while on: the shuffled pool, the next pool name,
/// and the swaps both ways.
#[derive(Clone)]
pub struct HideNames {
    prefs: HidePrefs,
    order: Vec<usize>,
    next: usize,
    by_original: BTreeMap<Vec<u16>, Vec<u16>>,
    by_obfuscated: BTreeMap<Vec<u16>, Vec<u16>>,
    /// GWToolbox's `friends_aliases`: each alias handed out, and
    /// the character it stands for.
    friend_aliases: BTreeMap<Vec<u16>, Vec<u16>>,
    version: u32,
    /// `own_player_name_w` ("Set own character name"); empty: none.
    own_name: Vec<u16>,
}

impl std::fmt::Debug for HideNames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HideNames")
            .field("prefs", &self.prefs)
            .field("names", &self.by_original.len())
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl HideNames {
    /// `Reset`: the pool shuffled by `seed`, no swaps yet.
    #[must_use]
    pub fn new(prefs: HidePrefs, seed: u64) -> Self {
        let mut order: Vec<usize> = (0..NAME_POOL.len()).collect();
        let mut state = seed;
        // Fisher-Yates, as `std::ranges::shuffle`.
        for i in (1..order.len()).rev() {
            let bound = u64::try_from(i).unwrap_or(0).saturating_add(1);
            let j = usize::try_from(next_random(&mut state).checked_rem(bound).unwrap_or(0))
                .unwrap_or(0);
            order.swap(i, j);
        }
        Self {
            prefs,
            order,
            next: 0,
            by_original: BTreeMap::new(),
            by_obfuscated: BTreeMap::new(),
            friend_aliases: BTreeMap::new(),
            version: 0,
            own_name: Vec::new(),
        }
    }

    /// `own_player_name_w`: the name the player's own names take with
    /// `rename_self` (empty: a pool name). Set at the start, as GWToolbox's
    /// edit calls `Reset`.
    #[must_use]
    pub fn with_own_name(mut self, name: &str) -> Self {
        self.own_name = name.encode_utf16().collect();
        self
    }

    /// The own name it was made with (empty: none).
    #[must_use]
    pub fn own_name(&self) -> &[u16] {
        &self.own_name
    }

    /// The switches it was made with.
    #[must_use]
    pub const fn prefs(&self) -> HidePrefs {
        self.prefs
    }

    /// Bumped by every new swap.
    #[must_use]
    pub const fn version(&self) -> u32 {
        self.version
    }

    /// `GetObfuscatedName`'s refusals (296–323) after the own-name and
    /// alias steps: not the player's own name (or, in the
    /// character select with a map loaded, any) unless `rename_self`; in
    /// the world only with `rename_other_players`.
    fn wants(&self, original: &[u16], seen: Seen<'_>) -> bool {
        let own = seen.own.iter().any(|n| n.as_slice() == original)
            || (seen.in_char_select && seen.map_loaded);
        if !self.prefs.rename_self && own {
            return false;
        }
        self.prefs.rename_others || seen.in_char_select
    }

    /// `ObfuscateName(original)`: its swap, made on first sight from the
    /// next pool name (wrapping), or `None` when it keeps its name.
    pub fn name(&mut self, original: &[u16], seen: Seen<'_>) -> Option<Vec<u16>> {
        if original.is_empty() {
            return None;
        }
        let original = sanitize_name(original);
        if let Some(found) = self.by_original.get(&original) {
            return Some(found.clone());
        }
        // (`GetObfuscatedName` 291-293): with `rename_self`, the own name
        // for the player's (and, before a map loads, every character select
        // name).
        let own = seen.own.contains(&original) || (seen.in_char_select && !seen.map_loaded);
        if !self.own_name.is_empty() && self.prefs.rename_self && own {
            let name = self.own_name.clone();
            return Some(self.record(original, name));
        }
        // (`GetObfuscatedName`): a friend's character takes the
        // friend's alias (not in the character select before a map loads);
        // an alias already handed out keeps its name.
        if self.prefs.rename_friends && (!seen.in_char_select || seen.map_loaded) {
            if self.friend_aliases.contains_key(&original) {
                return None;
            }
            let alias = seen
                .friends
                .iter()
                .find(|(c, _)| *c == original)
                .map(|(_, a)| a.clone())
                .filter(|a| !a.is_empty() && *a != original);
            if let Some(alias) = alias {
                self.friend_aliases.insert(alias.clone(), original.clone());
                return Some(self.record(original, alias));
            }
        }
        if !self.wants(&original, seen) {
            return None;
        }
        if self.next >= self.order.len() {
            self.next = 0;
        }
        let pick = self.order.get(self.next).copied().unwrap_or(0);
        self.next = self.next.saturating_add(1);
        let out: Vec<u16> = NAME_POOL.get(pick)?.encode_utf16().collect();
        Some(self.record(original, out))
    }

    /// `ObfuscateName`'s bookkeeping (both ways), `out` returned.
    fn record(&mut self, original: Vec<u16>, out: Vec<u16>) -> Vec<u16> {
        self.by_obfuscated
            .entry(out.clone())
            .or_insert_with(|| original.clone());
        self.by_original.insert(original, out.clone());
        self.version = self.version.wrapping_add(1);
        out
    }

    /// `ObfuscateGuildRoster`'s copy (507–509): `original` (an invited
    /// name) shows as `swap` too.
    pub fn alias(&mut self, original: &[u16], swap: &[u16]) {
        let original = sanitize_name(original);
        if original.is_empty() || self.by_original.contains_key(&original) {
            return;
        }
        self.by_original.insert(original, swap.to_vec());
        self.version = self.version.wrapping_add(1);
    }

    /// `UnobfuscateName(name)`: the real name behind a swap.
    #[must_use]
    pub fn unobfuscate(&self, name: &[u16]) -> Option<&[u16]> {
        self.by_obfuscated
            .get(&sanitize_name(name))
            .map(Vec::as_slice)
    }

    /// The swaps, for the string service.
    #[must_use]
    pub fn rewrite(&self) -> Rewrite {
        Rewrite {
            pairs: self
                .by_original
                .iter()
                .map(|(a, b)| (a.clone(), b.clone()))
                .collect(),
        }
    }
}

/// The whisper designator (`ChatTab::Whisper`, `"`).
const WHISPER: u16 = crate::chat::channel::designator::WHISPER;
/// The whisper name's end (`OnSendChat`: `wcschr(message, ',')`).
const SEPARATOR: u16 = 0x2c;

/// `OnSendChat` (741–770): a whisper to a swapped name goes to the real
/// one; `None` for any other line or an unknown name.
#[must_use]
pub fn whisper_recipient(names: &HideNames, text: &[u16]) -> Option<Vec<u16>> {
    let (&first, rest) = text.split_first()?;
    if first != WHISPER {
        return None;
    }
    let comma = rest.iter().position(|&u| u == SEPARATOR)?;
    let real = names.unobfuscate(rest.get(..comma)?)?;
    let mut out = vec![WHISPER];
    out.extend_from_slice(real);
    out.extend_from_slice(rest.get(comma..)?);
    Some(out)
}

/// `CreateCommand(L"obfuscate")`, `CreateCommand(L"hideme")` (905–906):
/// the typed line is one of them (its first word, after `/`).
#[must_use]
pub fn is_command(typed: &[u16]) -> bool {
    let text = String::from_utf16_lossy(typed);
    let Some(rest) = text.strip_prefix('/') else {
        return false;
    };
    matches!(
        rest.split(' ').next().unwrap_or_default(),
        "obfuscate" | "hideme"
    )
}

#[cfg(test)]
mod tests;

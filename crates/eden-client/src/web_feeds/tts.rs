//! GWToolbox's TTS voice (`Modules/TextToSpeechModule.cpp`, `727a07bbb`): the
//! NPC's line goes to the chosen provider ([`Provider`], default
//! `tts.gwtoolbox.com`) and an MP3 comes back. Sans-IO: the requests, the
//! voice tables and the cache key. The composition root posts them
//! (`eden-web`) and plays the MP3 (`eden-audio`). GWToolbox has no other
//! voice: without an MP3 nothing is said.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`TTS_URL`], [`TIMEOUT`] | `gwtts_hostname` (43), `PostJson`'s 2 s default (1063), `Accept: audio/mpeg` (1164) |
//! | [`VoiceRequest::body`] | `GenerateVoiceGWDevHub` (1134–1168) |
//! | [`VoiceRequest::dialog`] | `PendingNPCAudio`'s constructor (535–547): the coded name, line and language |
//! | [`race_by_file_id`], [`gender_by_file_id`], [`agent_gender`] | `GetRaceByFileId` (307–325), `GetGenderByFileId` (268–305), `GetAgentGender` (353–361) |
//! | [`death_sound`] | `GetDeathSoundForModelFileId` (164–181) |
//! | [`descriptive_file_id`] | `GetDescriptiveModelFileId` (252–265) |
//! | [`VoiceRequest::cache_key`], [`language_dir`] | `GenerateOptimizedCacheKey` (1050–1054), `LanguageToAbbreviation` (388–416) |
//! | [`providers`] | the other providers, the voice profiles and the custom voices |
//!
//! **Sending.** Every provider sends the line to a web service (Kokoro to
//! the player's own server). Eden's NPC speech master switch is default
//! **off**, so nothing is sent until the player turns speech on; the other
//! providers also need the player's own key.
//!
//! Source: behaviour and wire format transcribed from GWToolbox++
//! (MIT).

use std::fmt::Write as _;
use std::time::Duration;

pub mod providers;
pub use providers::{
    Provider, ProviderKeys, ProviderRequest, VoiceProfile, preprocess_encoded, preprocess_wire,
    special_voice, voice_profile,
};

/// `{gwtts_hostname}/decode.mp3` (1165).
pub const TTS_URL: &str = "https://tts.gwtoolbox.com/decode.mp3";
/// `PostJson`'s `timeout_sec = 2`.
pub const TIMEOUT: Duration = Duration::from_secs(2);
/// The reply's media type asked for.
pub const ACCEPT: &str = "audio/mpeg";

/// `GWRace` (95).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Race {
    /// 0.
    Human,
    /// 1.
    Charr,
    /// 2.
    Norn,
    /// 3.
    Asura,
    /// 4.
    Tengu,
    /// 5.
    Dwarf,
    /// 6.
    Centaur,
}

impl Race {
    /// Every race, in `GWRace`'s order (the "Play speech from:" boxes,
    /// 1966–1973).
    pub const ALL: [Self; 7] = [
        Self::Human,
        Self::Charr,
        Self::Norn,
        Self::Asura,
        Self::Tengu,
        Self::Dwarf,
        Self::Centaur,
    ];

    /// `GetRaceName` (327–347).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Human => "Human",
            Self::Charr => "Charr",
            Self::Norn => "Norn",
            Self::Asura => "Asura",
            Self::Tengu => "Tengu",
            Self::Dwarf => "Dwarf",
            Self::Centaur => "Centaur",
        }
    }
}

/// `Gender` (128).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Gender {
    /// 0.
    Male,
    /// 1.
    Female,
    /// 2.
    Unknown,
}

impl Gender {
    /// The wire letter: `m` for male, else `f` (1057–1060).
    #[must_use]
    pub const fn letter(self) -> &'static str {
        match self {
            Self::Male => "m",
            Self::Female | Self::Unknown => "f",
        }
    }
}

/// The descriptive model file ids GWToolbox maps to a race (anything else
/// is human).
const DWARF_FILES: [u32; 2] = [0x8b56, 0x17390];
const ASURA_FILES: [u32; 1] = [0x4c29e];
const NORN_FILES: [u32; 2] = [0x4a4a8, 0x4c47a];
const CENTAUR_FILES: [u32; 1] = [0x12b3d];
const CHARR_FILES: [u32; 2] = [0x6ef5, 0x4f19];
/// The ones GWToolbox maps to a male voice.
const MALE_FILES: [u32; 18] = [
    0x4f19, 0x6ef5, 0x8b56, 0x12b3d, 0x13e25, 0x13eaa, 0x13ef3, 0x13f49, 0x13f6f, 0x13fdb, 0x16dfc,
    0x17390, 0x2d145, 0x2f15d, 0x2f1a1, 0x37614, 0x37794, 0x4a4a8,
];
/// The ones GWToolbox maps to a female voice.
const FEMALE_FILES: [u32; 10] = [
    0x97fa, 0x13e4f, 0x13ece, 0x13f22, 0x13f93, 0x16dcf, 0x203e4, 0x2f17e, 0x4541c, 0x4c47a,
];

/// `GetRaceByFileId`: the NPC's descriptive model file id (its death
/// sound's file, else its first model file: `GetDescriptiveModelFileId`).
#[must_use]
pub fn race_by_file_id(file_id: u32) -> Race {
    if DWARF_FILES.contains(&file_id) {
        Race::Dwarf
    } else if ASURA_FILES.contains(&file_id) {
        Race::Asura
    } else if NORN_FILES.contains(&file_id) {
        Race::Norn
    } else if CENTAUR_FILES.contains(&file_id) {
        Race::Centaur
    } else if CHARR_FILES.contains(&file_id) {
        Race::Charr
    } else {
        Race::Human
    }
}

/// `GetGenderByFileId`.
#[must_use]
pub fn gender_by_file_id(file_id: u32) -> Gender {
    if MALE_FILES.contains(&file_id) {
        Gender::Male
    } else if FEMALE_FILES.contains(&file_id) {
        Gender::Female
    } else {
        Gender::Unknown
    }
}

/// `GetAgentGender`: an Asura's gender is its appearance's low bit (1:
/// female); anyone else's comes from the file id.
#[must_use]
pub fn agent_gender(file_id: u32, appearance: u32) -> Gender {
    if race_by_file_id(file_id) == Race::Asura {
        if appearance & 1 == 1 {
            Gender::Female
        } else {
            Gender::Male
        }
    } else {
        gender_by_file_id(file_id)
    }
}

/// A model file's animation-file names (`BBC_FileReferences`).
const FILE_REFERENCES: u32 = 0x0BBC;
/// A model file's additional-file names (`BBD_AnimationRefs`), read when it
/// has no [`FILE_REFERENCES`].
const ANIMATION_REFS: u32 = 0x0BBD;
/// An animation file's asset names, fixed three units each
/// (`Type8_AssetRefs`); the first is its death sound.
const ASSET_REFS: u32 = 0x01;
/// The animation file's `ffna` type.
const FFNA_ANIMATION: u8 = 8;
/// One fixed asset name's bytes (`FileName`: three UTF-16 units).
const ASSET_NAME_LEN: usize = 6;

/// `FindChunk`: the payload of the first chunk `id` of an `ffna` file; a
/// chunk running past the end ends the walk.
fn ffna_chunk(bytes: &[u8], id: u32) -> Option<&[u8]> {
    if bytes.get(..4)? != b"ffna" {
        return None;
    }
    let word = |at: usize| -> Option<u32> {
        let b = bytes.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(b.try_into().ok()?))
    };
    let mut at = 5_usize;
    loop {
        let (chunk, size) = (word(at)?, usize::try_from(word(at.checked_add(4)?)?).ok()?);
        let start = at.checked_add(8)?;
        let body = bytes.get(start..start.checked_add(size)?)?;
        if chunk == id {
            return Some(body);
        }
        at = start.checked_add(size)?;
    }
}

/// `FileHashToFileId` of the name starting at byte `at` of `payload` (up to
/// four units read, as the hash test reads them).
fn name_id(payload: &[u8], at: usize) -> Option<u32> {
    let units: Vec<u16> = payload
        .get(at..)?
        .as_chunks::<2>()
        .0
        .iter()
        .take(4)
        .map(|&b| u16::from_le_bytes(b))
        .collect();
    eden_assets::animation::merge::file_id_from_name(&units).filter(|&id| id != 0)
}

/// `GetDeathSoundForModelFileId` (164–181): the death sound of NPC model
/// file `model_file_id`, read through `read` (a file's decompressed
/// bytes): the model's first animation file (its `0x0BBC` list's first
/// name; without one, the first name of its `0x0BBD` list, whose own
/// `0x0BBC` names it), which must be an `ffna` type 8, and that file's
/// first asset name. `None` when any step is missing.
pub fn death_sound(
    mut read: impl FnMut(u32) -> Option<Vec<u8>>,
    model_file_id: u32,
) -> Option<u32> {
    // A name list's payload: a word, the count, then the names.
    const NAMES_AT: usize = 8;
    let model = read(model_file_id)?;
    let animation = if let Some(refs) = ffna_chunk(&model, FILE_REFERENCES) {
        name_id(refs, NAMES_AT)?
    } else {
        let other = read(name_id(ffna_chunk(&model, ANIMATION_REFS)?, NAMES_AT)?)?;
        name_id(ffna_chunk(&other, FILE_REFERENCES)?, NAMES_AT)?
    };
    let animation = read(animation)?;
    if animation.get(4) != Some(&FFNA_ANIMATION) {
        return None;
    }
    let assets = ffna_chunk(&animation, ASSET_REFS)?;
    if assets.len() < ASSET_NAME_LEN {
        return None;
    }
    name_id(assets, 0)
}

/// `GetDescriptiveModelFileId` (252–265): the death sound when there is
/// one, else the NPC's first model piece (0 without pieces).
#[must_use]
pub fn descriptive_file_id(death_sound: Option<u32>, first_piece: u32) -> u32 {
    death_sound.unwrap_or(first_piece)
}

/// `LanguageToAbbreviation`: the cache's folder for a `GW::Constants::Language`.
#[must_use]
pub const fn language_dir(language: u32) -> &'static str {
    match language {
        1 => "ko",
        2 => "fr",
        3 => "de",
        4 => "it",
        5 => "es",
        6 => "zh",
        8 => "ja",
        9 => "pl",
        10 => "ru",
        17 => "sv",
        _ => "en",
    }
}

/// One line to voice (`PendingNPCAudio`, 460–470).
#[derive(Clone, PartialEq, Eq)]
pub struct VoiceRequest {
    /// The line's encoded string, wire units.
    pub encoded: Vec<u16>,
    /// The decoded line as it will be spoken, UTF-16 units.
    pub decoded: Vec<u16>,
    /// The NPC's encoded name (empty: left out).
    pub npc_name: Vec<u16>,
    /// The audio language (`NumberPreference::LanguageAudio`).
    pub language: u32,
    /// The speaker's race.
    pub race: Race,
    /// The speaker's gender.
    pub gender: Gender,
    /// The player character's gender.
    pub player_gender: Gender,
}

/// Lines and names stay out of the logs.
impl std::fmt::Debug for VoiceRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceRequest")
            .field("language", &self.language)
            .field("race", &self.race)
            .field("gender", &self.gender)
            .finish_non_exhaustive()
    }
}

/// `[n, n, ...]`.
fn units(u: &[u16]) -> String {
    let items: Vec<String> = u.iter().map(u16::to_string).collect();
    format!("[{}]", items.join(","))
}

impl VoiceRequest {
    /// An NPC's line (`PendingNPCAudio`, 535–547): `encoded` the line as
    /// the wire carried it (`None`: a goodbye or greeting, whose encoded
    /// message is empty, 934 / 1018), `decoded` the text to speak, `name`
    /// the speaker's coded name (`GetAgentEncName`), the speaker's
    /// descriptive model file id (`GetDescriptiveModelFileId`) and
    /// appearance, the player's gender and the language. The units stay
    /// inside this crate's types until the request's body is built.
    #[must_use]
    pub fn dialog(
        (encoded, name): (
            Option<&crate::ui_strings::WireText>,
            Option<&crate::ui_strings::WireText>,
        ),
        decoded: &str,
        file_id: u32,
        appearance: u32,
        player_gender: Gender,
        language: u32,
    ) -> Self {
        Self {
            encoded: encoded.map_or_else(Vec::new, |e| e.units().to_vec()),
            decoded: decoded.encode_utf16().collect(),
            npc_name: name.map_or_else(Vec::new, |n| n.units().to_vec()),
            language,
            race: race_by_file_id(file_id),
            gender: agent_gender(file_id, appearance),
            player_gender,
        }
    }

    /// `GenerateVoiceGWDevHub`'s body as `glz::write_json` writes a
    /// `glz::generic` object (keys in `std::map` order).
    #[must_use]
    pub fn body(&self) -> String {
        let mut out = format!(
            "{{\"decoded\":{},\"encoded\":{},\"language\":{}",
            units(&self.decoded),
            units(&self.encoded),
            self.language
        );
        if !self.npc_name.is_empty() {
            let _ = write!(out, ",\"npc_name\":{}", units(&self.npc_name));
        }
        let _ = write!(
            out,
            ",\"player_gender\":\"{}\",\"speaker_gender\":\"{}\",\"speaker_race\":\"{}\"}}",
            self.player_gender.letter(),
            self.gender.letter(),
            self.race.name()
        );
        out
    }

    /// `GenerateOptimizedCacheKey`:
    /// `{race}_{gender}_{language}_{hash:x}_{len}.mp3`, where the hash is
    /// MSVC's `std::hash<std::wstring>` (FNV-1a, 64-bit, over the UTF-16LE
    /// bytes) of the decoded line.
    #[must_use]
    pub fn cache_key(&self) -> String {
        format!(
            "{}_{}_{}_{:x}_{}.mp3",
            self.race as u8,
            self.gender as u8,
            self.language,
            fnv1a_utf16(&self.decoded),
            self.decoded.len()
        )
    }
}

/// MSVC's `_Fnv1a_append_bytes` over `units` as little-endian bytes.
#[must_use]
pub fn fnv1a_utf16(units: &[u16]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    units
        .iter()
        .flat_map(|u| u.to_le_bytes())
        .fold(OFFSET, |h, b| (h ^ u64::from(b)).wrapping_mul(PRIME))
}

#[cfg(test)]
mod tests;

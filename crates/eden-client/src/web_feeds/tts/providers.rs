//! GWToolbox's TTS providers (`Modules/TextToSpeechModule.cpp`, `727a07bbb`):
//! the provider list, the voice profiles and each provider's request. Sans-IO:
//! the driver (`eden-cli` `web_feeds::tts`) posts what [`ProviderRequest`]
//! holds and reads the reply with [`Provider::audio`].
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`Provider`] | `api_configs` (106–113), `GetCurrentAPIConfig` (115–119), a missing one read as the first (`LoadSettings` 1800) |
//! | [`Provider::locked_down`] | `is_api_locked_down` (1883), `NeedToPreprocessEncodedStr` (130–134) |
//! | [`VoiceProfile`], [`voice_profile`] | `VoiceProfile` (432–442), `GetVoiceProfile` (838–865), `voice_matrix` (1498–1550) |
//! | [`special_voice`] | `special_npc_voices` (445, 1813–1830, 1996) |
//! | [`preprocess_encoded`] | `PreprocessEncodedTextForTTS` (769–805) |
//! | [`VoiceRequest::provider_request`] | `GenerateVoiceOpenAI` (1087–1106), `…ElevenLabs` (1108–1132), `…GWDevHub` (1134–1168), `…Kokoro` (1170–1217), `…Google` (1219–1254), `…PlayHT` (1256–1281), `PostJson` (1063–1085) |
//! | [`Provider::audio`] | Google's `audioContent` (1239–1253) |
//!
//! Each body is written as `glz::write_json` writes a `glz::generic` object:
//! keys in `std::map` order, numbers as doubles (a `float` widened).
//!
//! Source: behaviour and wire formats transcribed from GWToolbox++
//! (MIT).

use std::fmt::Write as _;
use std::time::Duration;

use super::{Gender, Race, TIMEOUT, VoiceRequest, language_dir};

/// One of GWToolbox's providers, in `api_configs`' order (a pref's value is
/// its index).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Provider {
    /// "`GWDevHub` TTS", the default: `tts.gwtoolbox.com`.
    #[default]
    GwDevHub,
    /// "`ElevenLabs`".
    ElevenLabs,
    /// "`OpenAI`".
    OpenAi,
    /// "Google Cloud".
    Google,
    /// "Play.ht".
    PlayHt,
    /// "Kokoro (Self-Hosted)".
    Kokoro,
}

impl Provider {
    /// Every provider, in `api_configs`' order.
    pub const ALL: [Self; 6] = [
        Self::GwDevHub,
        Self::ElevenLabs,
        Self::OpenAi,
        Self::Google,
        Self::PlayHt,
        Self::Kokoro,
    ];

    /// The provider at `index` (the pref's value); an unknown one is the
    /// first (`LoadSettings` 1800).
    #[must_use]
    pub fn from_index(index: u32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i))
            .copied()
            .unwrap_or_default()
    }

    /// `APIConfig::name`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::GwDevHub => "GWDevHub TTS",
            Self::ElevenLabs => "ElevenLabs",
            Self::OpenAi => "OpenAI",
            Self::Google => "Google Cloud",
            Self::PlayHt => "Play.ht",
            Self::Kokoro => "Kokoro (Self-Hosted)",
        }
    }

    /// `APIConfig::signup_url` (Play.ht's is GWToolbox's own, as written).
    #[must_use]
    pub const fn signup_url(self) -> &'static str {
        match self {
            Self::GwDevHub => "",
            Self::ElevenLabs | Self::PlayHt => "https://elevenlabs.io/app/settings/api-keys",
            Self::OpenAi => "https://platform.openai.com/api-keys",
            Self::Google => "https://console.cloud.google.com/apis/credentials",
            Self::Kokoro => "https://github.com/remsky/Kokoro-FastAPI",
        }
    }

    /// `APIConfig::has_user_id`.
    #[must_use]
    pub const fn has_user_id(self) -> bool {
        matches!(self, Self::PlayHt)
    }

    /// No sign-up page (`is_api_locked_down`): no key, no custom voices,
    /// the coded line sent as it came (`NeedToPreprocessEncodedStr`).
    #[must_use]
    pub const fn locked_down(self) -> bool {
        self.signup_url().is_empty()
    }

    /// The success line's name (`"OpenAI voice generation successful"`…).
    const fn success_name(self) -> &'static str {
        match self {
            Self::GwDevHub => "GWDevHub",
            Self::Google => "Google",
            Self::Kokoro => "Kokoro",
            other => other.name(),
        }
    }

    /// The reply as an MP3 (Google's: its `audioContent` decoded) and the
    /// voice log's success line, or the failure's line.
    ///
    /// # Errors
    ///
    /// Google's reply without its audio, as the voice log's line.
    pub fn audio(self, reply: Vec<u8>) -> Result<(Vec<u8>, String), &'static str> {
        if self != Self::Google {
            let line = format!(
                "{} voice generation successful, received {} bytes",
                self.success_name(),
                reply.len()
            );
            return Ok((reply, line));
        }
        let text = String::from_utf8_lossy(&reply);
        let content = crate::qol::builds::json::parse(&text)
            .ok()
            .and_then(|v| {
                v.get("audioContent")
                    .and_then(|c| c.as_str().map(str::to_owned))
            })
            .ok_or("Failed to parse Google TTS response JSON")?;
        if content.is_empty() {
            return Err("Google TTS returned empty audio content");
        }
        let mp3 = base64(&content);
        let line = format!(
            "Google voice generation successful, decoded {} bytes",
            mp3.len()
        );
        Ok((mp3, line))
    }
}

/// `TextUtils::Base64Decode`: the standard alphabet; anything else ends it.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "in-range letters; under 14 bits held"
)]
fn base64(text: &str) -> Vec<u8> {
    let value = |c: u8| -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some(u32::from(c - b'A')),
            b'a'..=b'z' => Some(u32::from(c - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(c - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0_u32, 0_u32);
    for v in text.bytes().map_while(value) {
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.extend(u8::try_from((acc >> bits) & 0xff));
        }
    }
    out
}

/// A provider's key and user id (`APIConfig::api_key`, `user_id`; Kokoro's
/// key field holds its server's address).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ProviderKeys {
    /// `api_key`.
    pub api_key: String,
    /// `user_id`.
    pub user_id: String,
}

/// Keys stay out of the logs.
impl std::fmt::Debug for ProviderKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProviderKeys { .. }")
    }
}

/// `voice_id_human_male` (39).
pub const VOICE_HUMAN_MALE: &str = "2EiwWnXFnvU5JabPnv8n";
/// `voice_id_human_female` (40).
pub const VOICE_HUMAN_FEMALE: &str = "EXAVITQu4vr4xnSDxMaL";
/// `voice_id_dwarven_male` (41).
pub const VOICE_DWARVEN_MALE: &str = "N2lVS1w4EtoT3dr4eOWO";
/// `playht_voice_male_default` (121).
const PLAYHT_MALE: &str =
    "s3://voice-cloning-zero-shot/a61556e4-d465-492d-9aac-1daac5f0e7cc/original/manifest.json";
/// `playht_voice_female_default` (122).
const PLAYHT_FEMALE: &str =
    "s3://voice-cloning-zero-shot/f28a58a7-269f-4881-bf64-2d9ab025e326/original/manifest.json";

/// `VoiceProfile` (432–442): the voice and its settings (the accent word is
/// read by no request).
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceProfile {
    /// `voice_id` (an `ElevenLabs` voice).
    pub voice_id: String,
    /// `stability`.
    pub stability: f32,
    /// `similarity`.
    pub similarity: f32,
    /// `style`.
    pub style: f32,
    /// `speaking_rate`.
    pub speaking_rate: f32,
}

impl VoiceProfile {
    fn new(voice_id: &str, [stability, similarity, style, speaking_rate]: [f32; 4]) -> Self {
        Self {
            voice_id: voice_id.to_owned(),
            stability,
            similarity,
            style,
            speaking_rate,
        }
    }
}

/// `voice_matrix`'s human rows (1499–1540): `GW::Region`, then the male's
/// and the female's stability, similarity, style and speaking rate.
const HUMAN_VOICES: [(u32, [f32; 4], [f32; 4]); 21] = [
    (2, [0.7, 0.6, 0.5, 0.95], [0.6, 0.7, 0.6, 1.0]),
    (0, [0.5, 0.7, 0.4, 1.0], [0.4, 0.8, 0.5, 1.05]),
    (1, [0.6, 0.5, 0.6, 0.90], [0.5, 0.6, 0.7, 0.95]),
    (5, [0.7, 0.4, 0.3, 0.85], [0.6, 0.5, 0.4, 0.90]),
    (3, [0.8, 0.3, 0.4, 0.80], [0.7, 0.4, 0.5, 0.85]),
    (19, [0.9, 0.2, 0.3, 0.75], [0.8, 0.3, 0.4, 0.80]),
    (11, [0.3, 0.7, 0.2, 1.0], [0.2, 0.8, 0.3, 1.05]),
    (8, [0.4, 0.6, 0.3, 1.0], [0.3, 0.7, 0.4, 1.0]),
    (9, [0.5, 0.5, 0.4, 0.95], [0.4, 0.6, 0.5, 1.0]),
    (10, [0.5, 0.6, 0.4, 0.95], [0.4, 0.7, 0.5, 1.0]),
    (15, [0.4, 0.7, 0.5, 1.0], [0.3, 0.8, 0.6, 1.05]),
    (12, [0.7, 0.5, 0.4, 0.90], [0.6, 0.6, 0.5, 0.95]),
    (13, [0.3, 0.8, 0.6, 1.1], [0.2, 0.9, 0.7, 1.15]),
    (14, [0.8, 0.3, 0.2, 0.85], [0.7, 0.4, 0.3, 0.90]),
    (17, [0.4, 0.6, 0.3, 1.05], [0.3, 0.7, 0.4, 1.10]),
    (18, [0.6, 0.4, 0.3, 0.85], [0.5, 0.5, 0.4, 0.90]),
    (20, [0.9, 0.2, 0.2, 0.80], [0.8, 0.3, 0.3, 0.85]),
    (4, [0.6, 0.7, 0.8, 1.0], [0.5, 0.8, 0.9, 1.05]),
    (6, [0.4, 0.6, 0.3, 0.90], [0.3, 0.7, 0.4, 0.95]),
    (16, [0.8, 0.3, 0.2, 0.85], [0.7, 0.4, 0.3, 0.90]),
    (21, [0.4, 0.6, 0.4, 1.0], [0.3, 0.7, 0.5, 1.05]),
];

/// `special_npc_voices[npc_id]`: the last of `voices` (`(npc id, voice id)`,
/// the custom assignments) naming `npc_id` with a voice, as a profile of
/// GWToolbox's fixed settings (1996).
#[must_use]
pub fn special_voice(voices: &[(u32, String)], npc_id: u32) -> Option<VoiceProfile> {
    voices
        .iter()
        .rev()
        .find(|(id, voice)| *id == npc_id && !voice.is_empty())
        .map(|(_, voice)| VoiceProfile::new(voice, [0.5, 0.5, 0.5, 1.0]))
}

/// `GetVoiceProfile` (846–864) past its agent checks: the NPC's custom
/// voice ([`special_voice`]), else none for an unknown gender, else the
/// matrix's `{gender, race, region}`, `{gender, race, any}`, then
/// `{gender, Human, any}`. `region` is the map's `GW::Region`.
#[must_use]
pub fn voice_profile(
    special: Option<VoiceProfile>,
    race: Race,
    gender: Gender,
    region: Option<u32>,
) -> Option<VoiceProfile> {
    if special.is_some() {
        return special;
    }
    let female = match gender {
        Gender::Male => false,
        Gender::Female => true,
        Gender::Unknown => return None,
    };
    let pick = |(_, m, f): &(u32, [f32; 4], [f32; 4])| if female { *f } else { *m };
    let human = if female {
        VOICE_HUMAN_FEMALE
    } else {
        VOICE_HUMAN_MALE
    };
    // Only humans have regional rows; the any-region key is the defaults'.
    let regional = HUMAN_VOICES.iter().find(|row| Some(row.0) == region);
    match (race, regional) {
        (Race::Human, Some(row)) => Some(VoiceProfile::new(human, pick(row))),
        (Race::Charr, _) => Some(VoiceProfile::new(
            human,
            pick(&(0, [0.8, 0.4, 0.3, 0.85], [0.7, 0.5, 0.4, 0.90])),
        )),
        (Race::Dwarf, _) => Some(VoiceProfile::new(
            VOICE_DWARVEN_MALE,
            pick(&(0, [0.9, 0.3, 0.4, 0.80], [0.8, 0.4, 0.5, 0.85])),
        )),
        _ => Some(VoiceProfile::new(human, [0.5, 0.5, 0.5, 1.0])),
    }
}

/// `PreprocessEncodedTextForTTS` (769–805), for a provider that is not
/// locked down: the player's name argument (`0xBA9 0x107 … 0x1`) becomes
/// "Chosen", and each number argument (`0x101`–`0x104`, its units from
/// `0x8100` up and one more) goes.
#[must_use]
pub fn preprocess_encoded(text: &[u16]) -> Vec<u16> {
    const NAME: [u16; 2] = [0xBA9, 0x107];
    let chosen_units: Vec<u16> = "Chosen".encode_utf16().collect();
    let mut chosen = Vec::with_capacity(text.len());
    let mut i = 0_usize;
    while i < text.len() {
        if text.get(i..i.saturating_add(2)) == Some(&NAME[..]) {
            let body = i.saturating_add(2);
            let end = text
                .get(body..)
                .and_then(|rest| rest.iter().position(|&u| u == 0x1))
                .map(|p| body.saturating_add(p));
            if let Some(end) = end.filter(|&e| e != body) {
                chosen.extend_from_slice(&NAME);
                chosen.extend_from_slice(&chosen_units);
                chosen.push(0x1);
                i = end.saturating_add(1);
                continue;
            }
        }
        chosen.extend(text.get(i).copied());
        i = i.saturating_add(1);
    }
    let mut out = Vec::with_capacity(chosen.len());
    let mut i = 0_usize;
    while let Some(&c) = chosen.get(i) {
        if !(0x101..=0x104).contains(&c) {
            out.push(c);
            i = i.saturating_add(1);
            continue;
        }
        let mut end = i.saturating_add(1);
        while chosen.get(end).is_some_and(|&u| u >= 0x8100) {
            end = end.saturating_add(1);
        }
        if end < chosen.len() {
            end = end.saturating_add(1);
        } else if end == i.saturating_add(1) {
            out.push(c);
            i = i.saturating_add(1);
            continue;
        }
        i = end;
    }
    out
}

/// [`preprocess_encoded`] over a coded line (the units stay sealed).
#[must_use]
pub fn preprocess_wire(text: &crate::ui_strings::WireText) -> crate::ui_strings::WireText {
    crate::ui_strings::WireText::from_wire(preprocess_encoded(text.units()))
}

/// One provider's request: where it goes, what it sends, how long it may
/// take.
#[derive(Clone, PartialEq, Eq)]
pub struct ProviderRequest {
    /// The provider.
    pub provider: Provider,
    /// The address; never a secret (it is printed in failure lines).
    pub url: String,
    /// The JSON body.
    pub body: String,
    /// The headers past `Content-Type: application/json`.
    pub headers: Vec<(&'static str, String)>,
    /// `PostJson`'s timeout (2 s; Kokoro 120 s).
    pub timeout: Duration,
}

impl ProviderRequest {
    /// `PostJson`'s failure lines: `"{service} returned HTTP {status} for
    /// {url}"`.
    #[must_use]
    pub fn status_line(&self, status: u16) -> String {
        format!(
            "{} returned HTTP {status} for {}",
            self.provider.service_name(),
            self.url
        )
    }

    /// `"{service} request to {url} failed (timeout {s} s): {error}"`.
    #[must_use]
    pub fn failed_line(&self, error: &str) -> String {
        format!(
            "{} request to {} failed (timeout {} s): {error}",
            self.provider.service_name(),
            self.url,
            self.timeout.as_secs()
        )
    }
}

impl Provider {
    /// `PostJson`'s `service_name`: `api_config->name`, `"GWDevHub"` for
    /// its own.
    const fn service_name(self) -> &'static str {
        match self {
            Self::GwDevHub => "GWDevHub",
            other => other.name(),
        }
    }
}

/// Addresses, keys, lines and voices stay out of the logs.
impl std::fmt::Debug for ProviderRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderRequest")
            .field("provider", &self.provider)
            .finish_non_exhaustive()
    }
}

/// A float as `glz` writes the widened double.
fn num(x: f32) -> String {
    format!("{}", f64::from(x))
}

impl VoiceRequest {
    /// The UTF-8 line (`WStringToString(decoded_message)`).
    fn text(&self) -> String {
        String::from_utf16_lossy(&self.decoded)
    }

    /// `provider`'s request for this line (`GenerateVoice*`): `keys` its
    /// key and user id, `profile` the speaker's voice; the voice log's line
    /// when one is missing ("No Audio Profile", "No API Key", "No User ID").
    ///
    /// # Errors
    ///
    /// That line, when the profile, the key or the user id is missing.
    #[allow(clippy::too_many_lines, reason = "one arm per provider")]
    pub fn provider_request(
        &self,
        provider: Provider,
        keys: &ProviderKeys,
        profile: Option<&VoiceProfile>,
    ) -> Result<ProviderRequest, &'static str> {
        use super::super::json_string as s;
        let request =
            |url: String, body: String, headers: Vec<(&'static str, String)>| ProviderRequest {
                provider,
                url,
                body,
                headers,
                timeout: TIMEOUT,
            };
        let devhub = || {
            request(
                super::TTS_URL.to_owned(),
                self.body(),
                vec![("Accept", super::ACCEPT.to_owned())],
            )
        };
        if provider == Provider::GwDevHub {
            return Ok(devhub());
        }
        let profile = profile.ok_or("No Audio Profile")?;
        let key = keys.api_key.as_str();
        if key.is_empty() && provider != Provider::Kokoro {
            return Err("No API Key");
        }
        let female_voice = profile.voice_id == VOICE_HUMAN_FEMALE;
        let rate = num(profile.speaking_rate);
        let language = language_dir(self.language);
        Ok(match provider {
            Provider::OpenAi => request(
                "https://api.openai.com/v1/audio/speech".to_owned(),
                format!(
                    "{{\"input\":{},\"language\":{},\"model\":\"gpt-4o-mini-tts\",\"response_format\":\"mp3\",\"speed\":{rate},\"voice\":\"{}\"}}",
                    s(&self.text()),
                    s(language),
                    if female_voice { "nova" } else { "onyx" }
                ),
                vec![("Authorization", format!("Bearer {key}"))],
            ),
            Provider::ElevenLabs => request(
                format!(
                    "https://api.elevenlabs.io/v1/text-to-speech/{}",
                    profile.voice_id
                ),
                format!(
                    "{{\"language\":{},\"model_id\":\"eleven_flash_v2_5\",\"text\":{},\"voice_settings\":{{\"similarity_boost\":{},\"stability\":{},\"style\":{},\"use_speaker_boost\":true}}}}",
                    s(language),
                    s(&self.text()),
                    num(profile.similarity),
                    num(profile.stability),
                    num(profile.style)
                ),
                vec![
                    ("xi-api-key", key.to_owned()),
                    ("Accept", super::ACCEPT.to_owned()),
                ],
            ),
            Provider::Kokoro => {
                let mut base = if key.is_empty() {
                    "http://localhost:8880".to_owned()
                } else {
                    key.to_owned()
                };
                if base.ends_with('/') {
                    base.pop();
                }
                let lang = match self.language {
                    5 => "e",
                    2 => "f",
                    4 => "i",
                    8 => "j",
                    6 => "z",
                    _ => "a",
                };
                let voice = if self.gender == Gender::Female {
                    "af_bella"
                } else {
                    "am_adam"
                };
                ProviderRequest {
                    timeout: KOKORO_TIMEOUT,
                    ..request(
                        format!("{base}/v1/audio/speech"),
                        format!(
                            "{{\"input\":{},\"lang_code\":\"{lang}\",\"model\":\"kokoro\",\"response_format\":\"mp3\",\"speed\":{rate},\"voice\":\"{voice}\"}}",
                            s(&self.text())
                        ),
                        Vec::new(),
                    )
                }
            }
            // The key goes in a header: the address is printed in the voice
            // log's failure lines and must carry no secret.
            Provider::Google => request(
                "https://texttospeech.googleapis.com/v1/text:synthesize".to_owned(),
                format!(
                    "{{\"audioConfig\":{{\"audioEncoding\":\"MP3\",\"pitch\":0,\"speakingRate\":{rate}}},\"input\":{{\"text\":{}}},\"voice\":{{\"languageCode\":\"en-US\",\"name\":\"{}\"}}}}",
                    s(&self.text()),
                    if female_voice {
                        "en-US-Studio-O"
                    } else {
                        "en-US-Studio-Q"
                    }
                ),
                vec![("X-Goog-Api-Key", key.to_owned())],
            ),
            Provider::PlayHt => {
                if keys.user_id.is_empty() {
                    return Err("No User ID");
                }
                let voice = if self.gender == Gender::Female {
                    PLAYHT_FEMALE
                } else {
                    PLAYHT_MALE
                };
                let engine = if language == "en" {
                    "PlayHT2.0-turbo"
                } else {
                    "PlayHT2.0"
                };
                let mut body = String::new();
                let _ = write!(
                    body,
                    "{{\"output_format\":\"mp3\",\"quality\":\"medium\",\"speed\":{rate},\"text\":{},\"voice\":\"{voice}\",\"voice_engine\":\"{engine}\"}}",
                    s(&self.text())
                );
                request(
                    "https://api.play.ht/api/v2/tts".to_owned(),
                    body,
                    vec![
                        ("Authorization", format!("Bearer {key}")),
                        ("X-User-ID", keys.user_id.clone()),
                        ("Accept", super::ACCEPT.to_owned()),
                    ],
                )
            }
            Provider::GwDevHub => devhub(),
        })
    }
}

/// Kokoro's `PostJson` timeout (1214): its server may take a minute.
pub const KOKORO_TIMEOUT: Duration = Duration::from_secs(120);

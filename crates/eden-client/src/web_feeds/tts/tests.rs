//! The `GWDevHub` voice request over literal values: no socket.

use super::*;

fn request() -> VoiceRequest {
    VoiceRequest {
        encoded: vec![0x8101, 0x1234],
        decoded: "Hi.".encode_utf16().collect(),
        npc_name: vec![0x8102, 0x55],
        language: 3,
        race: Race::Norn,
        gender: Gender::Female,
        player_gender: Gender::Male,
    }
}

/// `GenerateVoiceGWDevHub`'s body: sorted keys, units as numbers, `m` / `f`,
/// the race's name; no `npc_name` without a name.
///
/// Fails when `speaker_gender` is written before `player_gender` (unsorted).
#[test]
fn the_request_body_is_gwtoolbox_s() {
    assert_eq!(
        request().body(),
        r#"{"decoded":[72,105,46],"encoded":[33025,4660],"language":3,"npc_name":[33026,85],"player_gender":"m","speaker_gender":"f","speaker_race":"Norn"}"#
    );
    let unnamed = VoiceRequest {
        npc_name: Vec::new(),
        gender: Gender::Unknown,
        ..request()
    };
    assert!(!unnamed.body().contains("npc_name"));
    assert!(
        unnamed.body().contains(r#""speaker_gender":"f""#),
        "unknown speaks as f"
    );
}

/// The race and gender tables, and the Asura's appearance bit.
#[test]
fn the_voice_tables_match_gwtoolbox() {
    assert_eq!(race_by_file_id(0x8b56), Race::Dwarf);
    assert_eq!(race_by_file_id(0x4c29e), Race::Asura);
    assert_eq!(race_by_file_id(0x4c47a), Race::Norn);
    assert_eq!(race_by_file_id(0x12b3d), Race::Centaur);
    assert_eq!(race_by_file_id(0x4f19), Race::Charr);
    assert_eq!(race_by_file_id(1), Race::Human);
    assert_eq!(gender_by_file_id(0x4a4a8), Gender::Male);
    assert_eq!(gender_by_file_id(0x4c47a), Gender::Female);
    assert_eq!(gender_by_file_id(0x4c29e), Gender::Unknown);
    assert_eq!(agent_gender(0x4c29e, 1), Gender::Female);
    assert_eq!(agent_gender(0x4c29e, 2), Gender::Male);
    assert_eq!(agent_gender(0x97fa, 1), Gender::Female);
    assert_eq!(
        (
            language_dir(0),
            language_dir(3),
            language_dir(17),
            language_dir(7)
        ),
        ("en", "de", "sv", "en")
    );
    assert_eq!(
        Provider::default(),
        Provider::GwDevHub,
        "GWToolbox's default provider"
    );
}

/// `api_configs`: the order (a pref's value), the names, an unknown value
/// read as the first, only `GWDevHub` locked down, only Play.ht with a user
/// id. Catches the order or the default moved.
#[test]
fn the_providers_are_gwtoolbox_s() {
    let names: Vec<&str> = Provider::ALL.iter().map(|p| p.name()).collect();
    assert_eq!(
        names,
        [
            "GWDevHub TTS",
            "ElevenLabs",
            "OpenAI",
            "Google Cloud",
            "Play.ht",
            "Kokoro (Self-Hosted)"
        ]
    );
    assert_eq!(Provider::from_index(4), Provider::PlayHt);
    assert_eq!(Provider::from_index(99), Provider::GwDevHub);
    let locked: Vec<bool> = Provider::ALL.iter().map(|p| p.locked_down()).collect();
    assert_eq!(locked, [true, false, false, false, false, false]);
    assert!(Provider::PlayHt.has_user_id() && !Provider::OpenAi.has_user_id());
}

/// `GetVoiceProfile`: a custom voice first (any gender), none for an
/// unknown gender, a human's region row, the Charr and Dwarf rows (a
/// dwarf woman with the dwarven male voice, as GWToolbox), else the gender's
/// default. Catches a region row or the fall-back order lost.
#[test]
fn the_voice_profile_follows_the_matrix() {
    let p = |race, gender, region| voice_profile(None, race, gender, region);
    let ascalon = p(Race::Human, Gender::Female, Some(2)).expect("a profile");
    assert_eq!(ascalon.voice_id, providers::VOICE_HUMAN_FEMALE);
    assert_eq!(
        (
            ascalon.stability,
            ascalon.similarity,
            ascalon.style,
            ascalon.speaking_rate
        ),
        (0.6, 0.7, 0.6, 1.0)
    );
    let presearing = p(Race::Human, Gender::Male, Some(7)).expect("the default");
    assert_eq!(
        (presearing.voice_id.as_str(), presearing.speaking_rate),
        (providers::VOICE_HUMAN_MALE, 1.0)
    );
    let dwarf = p(Race::Dwarf, Gender::Female, Some(3)).expect("the dwarf row");
    assert_eq!(
        (dwarf.voice_id.as_str(), dwarf.stability),
        (providers::VOICE_DWARVEN_MALE, 0.8)
    );
    assert_eq!(
        p(Race::Charr, Gender::Male, None).map(|v| v.stability),
        Some(0.8)
    );
    assert_eq!(
        p(Race::Norn, Gender::Male, Some(19)).map(|v| v.stability),
        Some(0.5)
    );
    assert_eq!(p(Race::Human, Gender::Unknown, Some(2)), None);
    let voices = [
        (12, "first".to_owned()),
        (12, "last".to_owned()),
        (13, String::new()),
    ];
    let special = special_voice(&voices, 12);
    assert_eq!(special.as_ref().map(|v| v.voice_id.as_str()), Some("last"));
    assert_eq!(special_voice(&voices, 13), None, "no voice: not assigned");
    assert_eq!(
        voice_profile(special, Race::Human, Gender::Unknown, None).map(|v| v.voice_id),
        Some("last".to_owned())
    );
}

/// `PreprocessEncodedTextForTTS`: the player's name argument becomes
/// "Chosen", a number argument and its units go. Catches the name sent to a
/// third-party provider.
#[test]
fn a_coded_line_loses_the_player_s_name_for_other_providers() {
    let chosen: Vec<u16> = "Chosen".encode_utf16().collect();
    let line = [
        0x8101, 0xBA9, 0x107, 0x41, 0x42, 0x1, 0x102, 0x8105, 0x0102, 0x9,
    ];
    let mut want = vec![0x8101, 0xBA9, 0x107];
    want.extend_from_slice(&chosen);
    want.extend_from_slice(&[0x1, 0x9]);
    assert_eq!(preprocess_encoded(&line), want);
    assert_eq!(
        preprocess_encoded(&[0x103]),
        [0x103],
        "a lone control unit stays"
    );
}

fn profile() -> VoiceProfile {
    voice_profile(None, Race::Human, Gender::Female, Some(2)).expect("a profile")
}

fn keys(api_key: &str, user_id: &str) -> ProviderKeys {
    ProviderKeys {
        api_key: api_key.to_owned(),
        user_id: user_id.to_owned(),
    }
}

/// Each provider's request as GWToolbox posts it: the address, the sorted
/// body with the UTF-8 line and the widened floats, the headers, Kokoro's
/// long timeout; a missing profile, key or user id is the voice log's line.
/// Catches a provider's body or address drifting.
#[test]
fn each_provider_s_request_is_gwtoolbox_s() {
    let line = request();
    let v = profile();
    let k = keys("K", "U");
    let open = line
        .provider_request(Provider::OpenAi, &k, Some(&v))
        .expect("OpenAI");
    assert_eq!(open.url, "https://api.openai.com/v1/audio/speech");
    assert_eq!(
        open.body,
        r#"{"input":"Hi.","language":"de","model":"gpt-4o-mini-tts","response_format":"mp3","speed":1,"voice":"nova"}"#
    );
    assert_eq!(open.headers, [("Authorization", "Bearer K".to_owned())]);
    let eleven = line
        .provider_request(Provider::ElevenLabs, &k, Some(&v))
        .expect("11");
    assert_eq!(
        eleven.url,
        "https://api.elevenlabs.io/v1/text-to-speech/EXAVITQu4vr4xnSDxMaL"
    );
    assert!(eleven.body.ends_with(
        r#""voice_settings":{"similarity_boost":0.699999988079071,"stability":0.6000000238418579,"style":0.6000000238418579,"use_speaker_boost":true}}"#
    ));
    let google = line
        .provider_request(Provider::Google, &k, Some(&v))
        .expect("Google");
    assert!(google.url.ends_with("text:synthesize"));
    assert!(google.body.starts_with(
        r#"{"audioConfig":{"audioEncoding":"MP3","pitch":0,"speakingRate":1},"input":{"text":"Hi."}"#
    ));
    let kokoro = line
        .provider_request(Provider::Kokoro, &keys("", ""), Some(&v))
        .expect("Kokoro needs no key");
    assert_eq!(kokoro.url, "http://localhost:8880/v1/audio/speech");
    assert_eq!(kokoro.timeout, providers::KOKORO_TIMEOUT);
    assert!(kokoro.body.contains(r#""lang_code":"a","model":"kokoro""#));
    assert!(kokoro.body.ends_with(r#""voice":"af_bella"}"#));
    let errors = [
        line.provider_request(Provider::OpenAi, &k, None),
        line.provider_request(Provider::OpenAi, &keys("", ""), Some(&v)),
        line.provider_request(Provider::PlayHt, &keys("K", ""), Some(&v)),
    ]
    .map(Result::err);
    assert_eq!(
        errors,
        [
            Some("No Audio Profile"),
            Some("No API Key"),
            Some("No User ID")
        ]
    );
    let hub = line
        .provider_request(Provider::GwDevHub, &keys("", ""), None)
        .expect("no key, no profile");
    assert_eq!((hub.url.as_str(), hub.body.clone()), (TTS_URL, line.body()));
    assert_eq!(
        hub.status_line(500),
        format!("GWDevHub returned HTTP 500 for {TTS_URL}")
    );
}

/// The Google key travels in a header, never in the address, so the voice
/// log's failure lines (which print the address) cannot show it.
/// **Fails if** the key goes back into the URL.
#[test]
fn the_google_key_is_a_header_and_never_in_a_log_line() {
    const KEY: &str = "secret-google-key";
    let google = request()
        .provider_request(Provider::Google, &keys(KEY, ""), Some(&profile()))
        .expect("Google");
    assert!(!google.url.contains("key="), "{}", google.url);
    assert_eq!(google.headers, [("X-Goog-Api-Key", KEY.to_owned())]);
    assert!(!google.status_line(403).contains(KEY));
    assert!(!google.failed_line("timed out").contains(KEY));
}

/// Google's reply is JSON with the MP3 in base64; a bad reply is its log
/// line. Catches the reply played as an MP3.
#[test]
fn google_s_reply_is_decoded() {
    let (mp3, line) = Provider::Google
        .audio(br#"{"audioContent":"SGk="}"#.to_vec())
        .expect("decoded");
    assert_eq!(
        (mp3.as_slice(), line.as_str()),
        (
            b"Hi".as_slice(),
            "Google voice generation successful, decoded 2 bytes"
        )
    );
    assert_eq!(
        Provider::Google.audio(b"{}".to_vec()).err(),
        Some("Failed to parse Google TTS response JSON")
    );
    let (same, line) = Provider::OpenAi.audio(vec![1, 2]).expect("an MP3");
    assert_eq!(
        (same, line.as_str()),
        (
            vec![1, 2],
            "OpenAI voice generation successful, received 2 bytes"
        )
    );
}

/// The cache key: race, gender, language, MSVC's FNV-1a of the UTF-16LE
/// line, its length.
///
/// Fails when the units are hashed as UTF-8 text.
#[test]
fn the_cache_key_is_gwtoolbox_s() {
    assert_eq!(fnv1a_utf16(&[]), 0xcbf2_9ce4_8422_2325, "the offset basis");
    // FNV-1a 64 of the bytes 61 00 ("a" as UTF-16LE).
    assert_eq!(fnv1a_utf16(&[0x61]), 0x089b_e207_b544_f1e4);
    let key = request().cache_key();
    assert!(
        key.starts_with("2_1_3_") && key.ends_with("_3.mp3"),
        "{key}"
    );
}

/// File `id`'s name: two units the hash test accepts, then a NUL
/// (`(0xff + id) - 0xff00ff + 0x100 * 0xff00 == id`).
fn name(id: u16) -> Vec<u8> {
    [id.wrapping_add(0xff), 0x100, 0]
        .iter()
        .flat_map(|u: &u16| u.to_le_bytes())
        .collect()
}

/// An `ffna` file of `kind` with these chunks.
fn ffna(kind: u8, chunks: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"ffna".to_vec();
    out.push(kind);
    for (id, body) in chunks {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&u32::try_from(body.len()).unwrap_or(0).to_le_bytes());
        out.extend_from_slice(body);
    }
    out
}

/// A name list's payload: a word, the count, the names.
fn names(ids: &[u16]) -> Vec<u8> {
    let mut out = 1_u32.to_le_bytes().to_vec();
    out.extend_from_slice(&u32::try_from(ids.len()).unwrap_or(0).to_le_bytes());
    for &id in ids {
        out.extend_from_slice(&name(id));
    }
    out
}

/// `GetDeathSoundForModelFileId`: the model's `0x0BBC` first file (or,
/// without one, the `0x0BBD` file's `0x0BBC`), an `ffna` type 8, its first
/// asset name; any step missing is none, and the descriptive id falls back
/// to the first piece. Catches the `0x0BBD` route lost or a non-type-8 file
/// read.
#[test]
fn the_death_sound_is_read_as_gwtoolbox_reads_it() {
    let files = |id: u32| -> Option<Vec<u8>> {
        Some(match id {
            10 => ffna(2, &[(0xFA0, vec![0; 4]), (0x0BBC, names(&[20, 21]))]),
            11 => ffna(2, &[(0x0BBD, names(&[12]))]),
            12 => ffna(2, &[(0x0BBC, names(&[20]))]),
            13 => ffna(2, &[(0x0BBC, names(&[21]))]),
            20 => ffna(
                8,
                &[(0x02, vec![0; 3]), (0x01, [name(30), name(31)].concat())],
            ),
            21 => ffna(2, &[(0x01, name(30))]),
            _ => return None,
        })
    };
    assert_eq!(death_sound(files, 10), Some(30));
    assert_eq!(death_sound(files, 11), Some(30), "through 0x0BBD");
    assert_eq!(death_sound(files, 13), None, "not an animation file");
    assert_eq!(death_sound(files, 99), None, "no file");
    assert_eq!(descriptive_file_id(death_sound(files, 13), 0x8b56), 0x8b56);
    assert_eq!(descriptive_file_id(Some(30), 0x8b56), 30);
}

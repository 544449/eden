#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;

/// `EdenPref::env` names exactly these run switches,
/// every other pref none (the default arm). A pref given a variable, or one
/// losing it, changes this list on purpose. Catches an arm dropped or added by
/// accident, now that no None list names every pref.
#[test]
fn the_env_switches_are_these() {
    let named: Vec<(EdenPref, &str)> = EdenPref::ALL
        .iter()
        .filter_map(|&p| Some((p, p.env()?)))
        .collect();
    assert_eq!(
        named,
        [
            (EdenPref::Shadows, "EDEN_SHADOWS"),
            (EdenPref::Oit, "EDEN_OIT"),
            (EdenPref::AmbientOcclusion, "EDEN_AO"),
            (EdenPref::WaterReflections, "EDEN_WATER_REFLECT"),
            (EdenPref::HeatHaze, "EDEN_HEAT_HAZE"),
            (EdenPref::Particles, "EDEN_PARTICLES"),
            (EdenPref::TerrainGloss, "EDEN_TERRAIN_SHINY"),
            (EdenPref::CloudSheet, "EDEN_CLOUD_SHEET"),
            (EdenPref::ShoreFoam, "EDEN_SHORE"),
            (EdenPref::StageClamp, "EDEN_STAGE_CLAMP"),
            (EdenPref::RenderScale, "EDEN_RENDER_SCALE"),
            (EdenPref::ShadowSize, "EDEN_SHADOW_SIZE"),
            (EdenPref::AoHalf, "EDEN_AO_HALF"),
            (EdenPref::ReflectionProbe, "EDEN_PROBE"),
            (EdenPref::AgentShadowCut, "EDEN_SHADOW_AGENT_CUT"),
            (EdenPref::ShadowFarHalf, "EDEN_SHADOW_FAR_HALF"),
            (EdenPref::ShadowTransmit, "EDEN_SHADOW_TRANSMIT"),
            (EdenPref::ContactShadows, "EDEN_CONTACT"),
            (EdenPref::WaterDepth, "EDEN_WATER_DEPTH"),
            (EdenPref::SnowGlint, "EDEN_SNOW_GLINT"),
            (EdenPref::DownloadSpeed, "EDEN_FILE_MAX_WINDOW"),
        ]
    );
}

/// `EdenPref::ALL` (the tabs' order, not the declaration's) holds every
/// variant exactly once: its discriminants, sorted, are `0..len`, so none
/// is skipped or repeated. Every Eden `SPECS` row names a pref in it, so a
/// variant added with its spec but left out of `ALL` fails here, not
/// silently. Catches a variant missing from `ALL` (a gap in the discriminants),
/// a duplicate, or a spec for a pref `ALL` lacks.
#[test]
fn all_is_every_variant_once_and_every_spec_is_in_it() {
    let mut seen: Vec<usize> = EdenPref::ALL.iter().map(|&p| p as usize).collect();
    seen.sort_unstable();
    let want: Vec<usize> = (0..EdenPref::ALL.len()).collect();
    assert_eq!(seen, want, "a variant missing from ALL, or listed twice");
    for s in SPECS {
        if let PrefId::Eden(pref) = s.id {
            assert!(EdenPref::ALL.contains(&pref), "{} ({pref:?})", s.key);
        }
    }
}

/// Catches a duplicate row (the index keeps the first, so a second row would
/// be dead) or an index built off by one: `spec` answers every id with its
/// own row.
#[test]
fn every_key_and_id_is_unique_and_every_default_is_in_its_domain() {
    for (i, a) in SPECS.iter().enumerate() {
        assert_eq!(clamp(a.domain, a.default), a.default, "{}", a.key);
        assert!(!a.key.contains(' '), "{}", a.key);
        // By value, not by address: `SPECS` is a `const`, so two uses of it
        // may point at two copies of the table.
        assert_eq!(spec(a.id), Some(a), "{:?}: row {i}", a.id);
        for b in &SPECS[i + 1..] {
            assert_ne!(a.key, b.key);
            assert_ne!(a.id, b.id, "{}", a.key);
        }
    }
    for &pref in EdenPref::ALL {
        assert!(spec(PrefId::Eden(pref)).is_some(), "{pref:?}");
    }
}

#[test]
fn out_of_range_is_the_minimum_as_the_client_clamps() {
    // The generic value clamp: above the maximum is the minimum, not the maximum.
    let mut p = OptionsPrefs::new();
    assert!(p.set(PrefId::Value(value::CAMERA_FOV), 300));
    assert_eq!(p.get(PrefId::Value(value::CAMERA_FOV)), 50);
    // Below the minimum is the minimum too: a stored 10 reads 50.
    p.set(PrefId::Value(value::CAMERA_FOV), 75);
    p.set(PrefId::Value(value::CAMERA_FOV), 10);
    assert_eq!(p.get(PrefId::Value(value::CAMERA_FOV)), 50);
    p.set(PrefId::Value(value::VOL_MASTER), 200);
    assert_eq!(p.get(PrefId::Value(value::VOL_MASTER)), 0);
    p.set(PrefId::Enum(enum_pref::INTERFACE_SIZE), 9);
    assert_eq!(
        p.get(PrefId::Enum(enum_pref::INTERFACE_SIZE)),
        INTERFACE_SMALL
    );
    // The mobile interface's starts at Larger, its largest.
    let mobile = PrefId::Value(value::MOBILE_UI_SCALE);
    assert_eq!(p.get(mobile), 2);
    p.set(mobile, 3);
    assert_eq!(p.get(mobile), INTERFACE_SMALL);
}

/// The line widths default to GWToolbox's (quest path 1 gwinch, navmesh world
/// map 1 pixel); Eden's earlier quest path thickness (whole pixels) loads as
/// that many pixels and is written under the new keys only. **Fails if** the
/// old key reads as gwinches, stays in the file, or the defaults swap units.
#[test]
fn the_old_quest_thickness_reads_as_pixels() {
    use crate::maps::line_width::LineWidth;
    let fresh = OptionsPrefs::new();
    assert_eq!(fresh.quest_path().width(), LineWidth::gwinches(1.0));
    assert_eq!(
        fresh.navmesh_overlay().world_width(),
        LineWidth::pixels(1.0)
    );
    let old = format!("{HEADER}\nEdenQuestPathThickness 3\n");
    let (p, notes) = OptionsPrefs::decode(&old);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(p.quest_path().width(), LineWidth::pixels(3.0));
    let text = p.merge_into(&old);
    assert!(!text.contains("EdenQuestPathThickness"), "{text}");
    assert!(text.contains("EdenQuestPathWidthPixels 1\n"), "{text}");
    assert_eq!(
        OptionsPrefs::decode(&text).0.quest_path().width(),
        LineWidth::pixels(3.0)
    );
}

/// The old name tag, friend tag colour and "Replace the sky" keys are dropped unread, as
/// GWToolbox erases its own when the Agent Appearance rules took them over;
/// the lines beside them stay. **Fails if** an old key sets a pref, is kept
/// on write, or takes a neighbour with it.
#[test]
fn the_old_name_tag_colour_keys_are_erased() {
    let old = "eden-prefs 1\nEdenNametagNpc 4294901760\nEdenFriendNameTag 1\n\
               EdenFriendNameTagColour 255\nLater 7\nEdenDayNightSky 1\nVolUi 40\n";
    let (p, notes) = OptionsPrefs::decode(old);
    assert_eq!(notes, <[std::string::String; 0]>::default());
    let mut only_ui = OptionsPrefs::new();
    only_ui.set(PrefId::Value(value::VOL_UI), 40);
    assert_eq!(p, only_ui, "an old key sets nothing");
    let text = p.merge_into(old);
    assert_eq!(text, "eden-prefs 1\nLater 7\nVolUi 40\n");
    for key in specs::ERASED_KEYS {
        assert!(!SPECS.iter().any(|s| s.key == key), "{key} is a pref again");
    }
}

/// The client's keys are written; Eden's earlier keys still load and are
/// rewritten under the client's. The quality sets take every client level,
/// and the mission map inset starts open.
#[test]
fn old_keys_load_as_the_clients_and_client_levels_are_kept() {
    let old = "eden-prefs 1\nFrameLimiter 2\nAskBeforeUrl 0\nGamepadModifierToggle 1\n";
    let (p, notes) = OptionsPrefs::decode(old);
    assert_eq!(notes, <[std::string::String; 0]>::default());
    assert_eq!(p.get(PrefId::Enum(enum_pref::FRAME_LIMITER)), 2);
    assert!(!p.flag(flag::ASK_URL));
    assert!(p.flag(flag::GAMEPAD_MODIFIER_TOGGLE));
    let text = p.merge_into(old);
    for (old_key, key) in KEY_ALIASES {
        assert!(!text.contains(old_key), "{old_key} kept in {text:?}");
        assert_eq!(current_key(old_key), *key);
    }
    assert!(text.contains("FpsLimit 2\n") && text.contains("EnableGamepad 1\n"));
    assert_eq!(OptionsPrefs::decode(&text).0, p);

    let mut p = OptionsPrefs::new();
    assert!(p.flag(flag::MISSION_MAP_INSET));
    for (id, top) in [
        (enum_pref::TERRAIN_QUALITY, 4),
        (enum_pref::SHADOW_QUALITY, 4),
        (enum_pref::SHADER_QUALITY, 3),
        (enum_pref::REFLECTIONS, 3),
        (enum_pref::FRAME_LIMITER, 3),
    ] {
        for level in [0, top] {
            p.set(PrefId::Enum(id), level);
            assert_eq!(p.get(PrefId::Enum(id)), level, "enum {id}");
        }
        p.set(PrefId::Enum(id), top + 1);
        assert_eq!(p.get(PrefId::Enum(id)), 0, "enum {id} past its set");
    }
}

#[test]
fn the_rarity_border_is_off_until_set_and_round_trips_through_the_file() {
    let p = OptionsPrefs::new();
    assert!(!p.flag(flag::ITEM_RARITY_BORDER));
    assert!(!p.is_set(PrefId::Flag(flag::ITEM_RARITY_BORDER)));
    // The chat's line and a later Eden's line survive a write.
    let old = "eden-prefs 1\nChatState 3\nItemRarityBorder 1\nLater 7\n";
    let (mut p, notes) = OptionsPrefs::decode(old);
    assert_eq!(notes, <[std::string::String; 0]>::default());
    assert!(p.flag(flag::ITEM_RARITY_BORDER));
    p.set(PrefId::Value(value::CLOCK_MODE), 2);
    let text = p.merge_into(old);
    assert_eq!(
        text,
        "eden-prefs 1\nChatState 3\nLater 7\nClockMode 2\nItemRarityBorder 1\n"
    );
    assert_eq!(OptionsPrefs::decode(&text).0, p);
}

/// The forced climate is the session's only, as GWToolbox's
/// `auto_climate_override` ("not saved"): it is not written, an older file's
/// line is neither read nor kept, and the other weather settings still
/// round-trip. Catches the climate being saved or restored again.
#[test]
fn a_fresh_start_has_no_forced_climate() {
    let climate = PrefId::Eden(EdenPref::WeatherClimate);
    let fog = PrefId::Eden(EdenPref::WeatherFog);
    let old = "eden-prefs 1\nEdenWeatherClimate 5\nEdenWeatherFog 1\n";
    let (mut p, notes) = OptionsPrefs::decode(old);
    assert_eq!(notes, <[std::string::String; 0]>::default());
    assert!(!p.is_set(climate), "an older file's climate is not read");
    assert_eq!(p.get(climate), 0);
    assert_eq!(p.get(fog), 1);
    p.set(climate, 3);
    let text = p.merge_into(old);
    assert_eq!(text, "eden-prefs 1\nEdenWeatherFog 1\n");
    let (fresh, _) = OptionsPrefs::decode(&text);
    assert_eq!(fresh.get(climate), 0, "a restart forces no climate");
    assert_eq!(fresh.get(fog), 1, "the rest stays saved");
}

/// `SkillbarWidget`'s "Text size": Eden's 24 px until set, read from the
/// file, and past its range the minimum.
#[test]
fn the_recharge_text_size_is_24_px_until_set() {
    assert_eq!(OptionsPrefs::new().timers().skill_text_px, 24);
    let (mut p, notes) = OptionsPrefs::decode("eden-prefs 1\nEdenSkillTextPx 36\n");
    assert_eq!(notes, <[std::string::String; 0]>::default());
    assert_eq!(p.timers().skill_text_px, 36);
    p.set(PrefId::Eden(EdenPref::SkillTextSize), 64);
    assert_eq!(p.timers().skill_text_px, timer::TEXT_PX_MIN);
}

#[test]
fn a_bad_value_is_skipped_and_a_foreign_file_sets_nothing() {
    let (p, notes) = OptionsPrefs::decode("eden-prefs 1\nCameraFov x\nVolUi 40\n");
    assert_eq!(notes.len(), 1);
    assert_eq!(p.get(PrefId::Value(value::CAMERA_FOV)), 75);
    assert_eq!(p.get(PrefId::Value(value::VOL_UI)), 40);
    let (p, notes) = OptionsPrefs::decode("eden-dev 1\nVolUi 40\n");
    assert_eq!(notes.len(), 1);
    assert_eq!(p, OptionsPrefs::new());
}

#[test]
fn the_quality_slider_writes_the_clients_presets_and_reads_them_back() {
    let mut p = OptionsPrefs::new();
    for q in 0..4 {
        p.apply_quality(q);
        assert_eq!(p.quality(), q);
    }
    p.apply_quality(0);
    assert_eq!(p.get(PrefId::Value(value::TEXTURE_LOD)), 1);
    assert!(!p.flag(flag::POST_PROCESS));
}

/// The text each switch is handed to its reader as, and that no two values
/// of one row share a text (the reader could not tell them apart).
#[test]
fn an_eden_switch_spells_each_of_its_values() {
    assert_eq!(EdenPref::Oit.env_text(0), "0");
    assert_eq!(EdenPref::Oit.env_text(1), "1");
    assert_eq!(EdenPref::Shadows.env_text(0), "dynamic");
    assert_eq!(EdenPref::Shadows.env_text(1), "baked");
    assert_eq!(EdenPref::Shadows.env_text(2), "off");
    // The shadow map size; an unknown value is the default 4096.
    assert_eq!(EdenPref::ShadowSize.env_text(SHADOW_SIZE_2048), "2048");
    assert_eq!(EdenPref::ShadowSize.env_text(SHADOW_SIZE_4096), "4096");
    assert_eq!(EdenPref::ShadowSize.env_text(1), "4096");
    assert_eq!(
        spec(PrefId::Eden(EdenPref::ShadowSize)).unwrap().default,
        SHADOW_SIZE_4096
    );
    assert_eq!(EdenPref::AoHalf.env(), Some("EDEN_AO_HALF"));
    assert_eq!(spec(PrefId::Eden(EdenPref::AoHalf)).unwrap().default, 1);
    for &pref in EdenPref::ALL {
        let Some(_) = pref.env() else { continue };
        let spec = spec(PrefId::Eden(pref)).unwrap();
        let values = [0, 1, 2, spec.default].map(|v| clamp(spec.domain, v));
        for a in values {
            for b in values {
                assert_eq!(a == b, pref.env_text(a) == pref.env_text(b), "{pref:?}");
            }
        }
    }
}

/// GWToolbox's Download Speed row (`EdenDownloadSpeed`): on by default,
/// live (the next file connection reads it), `EDEN_FILE_MAX_WINDOW` its
/// switch, and off saved and read back.
#[test]
fn download_speed_is_on_by_default_and_round_trips() {
    let id = PrefId::Eden(EdenPref::DownloadSpeed);
    let mut p = OptionsPrefs::new();
    assert!(p.on(id));
    assert!(p.set(id, 0));
    let text = p.merge_into("eden-prefs 1\n");
    assert!(text.contains("EdenDownloadSpeed 0\n"), "{text}");
    let (back, notes) = OptionsPrefs::decode(&text);
    assert_eq!(notes, <[std::string::String; 0]>::default());
    assert!(!back.on(id));
}

#[test]
fn hidden_windows_round_trip_and_restore_shows_them() {
    let mut p = OptionsPrefs::new();
    assert!(p.on(PrefId::WindowVisible(7)));
    assert!(p.set(PrefId::WindowVisible(7), 0));
    assert!(p.set(PrefId::WindowVisible(0x22), 0));
    let text = p.merge_into("eden-prefs 1\nChatState 1\n");
    assert_eq!(text, "eden-prefs 1\nChatState 1\nHiddenWindows 7,34\n");
    let (back, notes) = OptionsPrefs::decode(&text);
    assert_eq!(notes, <[std::string::String; 0]>::default());
    assert_eq!(back, p);
    assert_eq!(p.show_all_windows(), vec![7, 0x22]);
    assert!(p.on(PrefId::WindowVisible(7)));
}

/// "Fade distant name tags" (`CheckTargetTagDistanceFadeEnable`, flag
/// `0x3c`, stored as "no fade"): the box cleared sets the flag and the name
/// tags' fade stops (the name's fade init): a tag 3000 units
/// from the eye draws at 0.55 with the fade, 1.0 without.
#[test]
fn the_fade_option_reaches_the_name_tags() {
    use crate::agent_text::place::fade_opacity;
    let far = [3000.0, 0.0, 0.0];
    let mut p = OptionsPrefs::new();
    assert!(!p.name_prefs().no_fade, "the fade runs by default");
    let faded = fade_opacity([0.0; 3], far, p.name_prefs().no_fade);
    assert!((faded - 0.55).abs() < 1e-6);
    assert!(p.set(PrefId::Flag(flag::NO_NAME_FADE), 1));
    assert!(p.name_prefs().no_fade);
    let full = fade_opacity([0.0; 3], far, p.name_prefs().no_fade);
    assert!((full - 1.0).abs() < 1e-6);
}

/// A fresh profile has the quest path off (so no
/// planner exists) with GWToolbox's surface defaults under it, and a corrupt
/// line is skipped.
#[test]
fn the_quest_path_is_off_until_set_and_a_corrupt_line_is_skipped() {
    let fresh = OptionsPrefs::new().quest_path();
    assert_eq!(
        fresh,
        QuestPathPrefs {
            enabled: false,
            compass: true,
            mission_map: true,
            world_map: false,
            terrain: false,
            recalc_distance: quest_path::RECALC_DEFAULT,
            marker: None,
            double_click_travel: true,
            world_map_quest_menu: true,
            keep_current_quest: false,
            fetch_missing_info: true,
            dotted: true,
            width_bits: 1.0_f32.to_bits(),
            width_pixels: false,
            // GWToolbox's `GameWorldRenderer` defaults.
            line_colour: 0xFF22_EF22,
            line_distance: 5000,
            line_fog_percent: 50,
            line_occlude: false,
            // `z_lift` 2.
            line_lift: 2,
            // `lerp_steps_per_line` 10.
            line_lerp: 10,
            all_quests: false,
        }
    );
    let (p, notes) = OptionsPrefs::decode(
        "eden-prefs 1\nEdenQuestPath banana\nEdenQuestPathRecalc -3\nEdenQuestPathWorldMap 1\n",
    );
    assert_eq!(notes.len(), 2);
    let q = p.quest_path();
    assert!(!q.enabled);
    assert_eq!(q.recalc_distance, quest_path::RECALC_DEFAULT);
    assert!(q.world_map);
}

/// The custom marker is none until placed, and its four prefs survive
/// the file.
#[test]
fn the_custom_marker_is_kept_in_the_file() {
    assert_eq!(OptionsPrefs::new().quest_path().marker, None);
    let mut p = OptionsPrefs::new();
    for (pref, v) in MARKER_PREFS.into_iter().zip([1, 3, 19_752, 1_234]) {
        p.set(PrefId::Eden(pref), v);
    }
    assert_eq!(p.quest_path().marker, Some([3, 19_752, 1_234]));
    let text = p.merge_into("");
    let (back, notes) = OptionsPrefs::decode(&text);
    assert_eq!(notes, <[std::string::String; 0]>::default());
    assert_eq!(back.quest_path().marker, Some([3, 19_752, 1_234]));
}

/// Every category has a label of its own: the client's string, or an Eden
/// string with English. Catches two categories on one label, or an Eden label
/// with no English.
#[test]
fn every_category_has_its_own_label() {
    use crate::ui_strings::{Language, StringKey};
    for (i, a) in Category::ALL.iter().enumerate() {
        for b in &Category::ALL[i + 1..] {
            assert_ne!(a.label(), b.label(), "{a:?} {b:?}");
        }
        if let StringKey::Eden { text, .. } = a.label() {
            let english = crate::eden_text::template(text, Language::ENGLISH);
            assert!(!english.is_empty(), "{a:?}");
        } else {
            assert!(matches!(a.label(), StringKey::Id(id) if id != 0), "{a:?}");
        }
    }
}

/// The run's archive LOCAL INI (file id 3, read only) answers `TexFilterMode`,
/// and importing it lands in the model; prints the value (a pref, no personal
/// data: `LOCAL_INI` keeps no `Email` / `Security`).
#[test]
#[ignore = "EDEN_GAME_DAT: the client's own LOCAL INI"]
fn the_clients_tex_filter_mode_imports() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let pairs = super::wire::read_local(std::path::Path::new(&dat)).expect("file id 3");
    let raw = pairs
        .iter()
        .find(|(k, _)| *k == "TexFilterMode")
        .map(|(_, v)| v.clone());
    println!("client TexFilterMode = {raw:?}");
    let mut prefs = OptionsPrefs::new();
    let _ = super::wire::import_ini(&mut prefs, &pairs);
    let id = PrefId::Value(super::value::TEX_FILTER_MODE);
    println!("imported: {}", prefs.get(id));
    if let Some(v) = raw.and_then(|v| v.trim().parse::<u32>().ok()) {
        assert_eq!(
            prefs.get(id),
            v.min(1),
            "the client's value reaches the model"
        );
    }
}

/// The three rows start at GWToolbox's defaults
/// (smoothing off, 1.00x, controller box off); the multiplier scales the
/// rotation speed the camera gets; in gamepad mode the controller box, not
/// the mouse one, picks the smoothing (`GameSettings.cpp` 2042). Fails when
/// `camera` ignores the multiplier.
#[test]
fn camera_smoothing_prefs_default_scale_and_follow_gamepad_mode() {
    let mut p = OptionsPrefs::new();
    let c = p.camera();
    assert!(!c.free_cam_smoothing && !c.no_smoothing_with_pad);
    // GWToolbox's `cam_speed` and `cam_max_distance` defaults.
    assert_eq!((c.free_cam_speed, c.max_distance), (1000.0, 900.0));
    assert_eq!(p.get(PrefId::Eden(EdenPref::CameraRotationMultiplier)), 100);
    let base = c.rotation_speed;
    assert!(p.set(PrefId::Eden(EdenPref::CameraRotationMultiplier), 250));
    assert!((p.camera().rotation_speed - base * 2.5).abs() < 1e-6);
    p.set(PrefId::Eden(EdenPref::CameraRotationMultiplier), 20);
    assert_eq!(
        p.get(PrefId::Eden(EdenPref::CameraRotationMultiplier)),
        50,
        "below the slider: its minimum"
    );
    let smoothing = p.camera().smoothing;
    assert_eq!(p.camera().in_gamepad_mode(false).smoothing, smoothing);
    assert!(
        p.camera().in_gamepad_mode(true).smoothing,
        "box off: smoothed"
    );
    p.set(PrefId::Eden(EdenPref::CameraNoSmoothingPad), 1);
    assert!(!p.camera().in_gamepad_mode(true).smoothing, "box on: none");
    assert_eq!(
        p.camera().in_gamepad_mode(false).smoothing,
        smoothing,
        "mouse"
    );
}

/// A fresh profile starts in the client's first-run configuration: its
/// graphics rows as the client sets them, and every Eden render feature the
/// client lacks off (the sun shadow baked) except OIT, which starts on; a
/// saved value still wins.
/// Catches a default moved back to Eden's richer set.
#[test]
fn a_fresh_profile_starts_with_the_clients_configuration() {
    let p = OptionsPrefs::new();
    let eden = |pref| p.get(PrefId::Eden(pref));
    assert_eq!(EdenPref::Shadows.env_text(eden(EdenPref::Shadows)), "baked");
    assert_eq!(eden(EdenPref::Oit), 1, "OIT starts on");
    for pref in [
        EdenPref::ShadowTransmit,
        EdenPref::ContactShadows,
        EdenPref::ReflectionProbe,
        EdenPref::ShadowFarHalf,
    ] {
        assert_eq!(eden(pref), 0, "{pref:?} starts off");
    }
    assert_eq!(
        EdenPref::RenderScale.env_text(eden(EdenPref::RenderScale)),
        "100"
    );
    // The client's SSAO starts on (post-processing on), so Eden's AO does.
    assert!(p.flag(flag::POST_PROCESS) && p.flag(flag::SSAO));
    assert_eq!(eden(EdenPref::AmbientOcclusion), 1);
    assert!(p.flag(flag::VERTICAL_SYNC) && p.flag(flag::BLOOM_HD));
    assert_eq!(p.get(PrefId::Enum(enum_pref::SHADOW_QUALITY)), 2);
    assert_eq!(p.get(PrefId::Value(value::TEX_FILTER_MODE)), 0);
    assert_eq!(p.get(PrefId::Enum(enum_pref::SHADER_QUALITY)), 3);
    assert_eq!(p.get(PrefId::Enum(enum_pref::TERRAIN_QUALITY)), 3);
    assert_eq!(p.get(PrefId::Value(value::TEXTURE_LOD)), 0);
    assert_eq!(p.get(PrefId::AntiAlias), 0);
    assert_eq!(p.get(PrefId::Enum(enum_pref::FRAME_LIMITER)), 0);
    // A saved profile keeps its values.
    let (saved, notes) = OptionsPrefs::decode(&format!(
        "{HEADER}\nEdenShadows 0\nEdenOit 0\nEdenShadowTransmit 1\nShadowQuality 4\n"
    ));
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(saved.get(PrefId::Eden(EdenPref::Shadows)), 0);
    assert_eq!(saved.get(PrefId::Eden(EdenPref::Oit)), 0);
    assert_eq!(saved.get(PrefId::Eden(EdenPref::ShadowTransmit)), 1);
    assert_eq!(saved.get(PrefId::Enum(enum_pref::SHADOW_QUALITY)), 4);
    assert_eq!(saved.get(PrefId::Eden(EdenPref::ContactShadows)), 0);
}

/// Party Broadcast uploads by default, as GWToolbox does: its module is
/// enabled and `send_anonymous_gameplay_info` is on unless the player turns
/// it off.
#[test]
fn party_broadcast_is_on_by_default_like_gwtoolbox() {
    let p = OptionsPrefs::new();
    assert_eq!(p.get(PrefId::Eden(EdenPref::PartyBroadcast)), 1);
}

/// The Market purchase report is on by default, as GWToolbox gates it on
/// `send_anonymous_gameplay_info`, which is on unless the player turns it off.
#[test]
fn market_purchase_report_is_on_by_default_like_gwtoolbox() {
    let p = OptionsPrefs::new();
    assert_eq!(p.get(PrefId::Eden(EdenPref::MarketPurchaseReport)), 1);
}

/// The client's pref tables: within each table no two rows share a serial
/// at one location (a record names one pref), the 10 ACCT values, and the
/// blob's serials (camera invert 5, `ClockMode` 40, weapon set 1 CHAR 10);
/// window 74 is the one LOCAL window and 97 the one CHAR. Catches a row shifted
/// or a location column out of place.
#[test]
fn the_pref_tables_name_each_record_once() {
    use wire::Location::{Acct, Char, Local};
    for table in [wire::flags(), wire::values(), wire::windows()] {
        let mut seen: Vec<wire::Wire> = Vec::new();
        for &w in table {
            assert!(!seen.contains(&w), "{w:?} twice");
            seen.push(w);
        }
    }
    assert_eq!(wire::values().iter().filter(|w| w.1 == Acct).count(), 10);
    let (flags, values) = (wire::flags(), wire::values());
    assert_eq!(flags[usize::from(flag::INVERT_CAMERA)], (5, Acct));
    assert_eq!(values[usize::from(value::CLOCK_MODE)], (40, Acct));
    assert_eq!(flags[usize::from(flag::WEAPON_SET_1)], (10, Char));
    let at = |l| wire::windows().iter().position(|w| w.1 == l);
    assert_eq!((at(Local), at(Char)), (Some(74), Some(97)));
}

/// Of the options an import changes, only the servers' without a value here
/// are kept, at their value before it, the character's under its own key; put
/// over the older file's model they are its own again. **Fails if** one with a
/// value is kept (the file has it) or one on this machine only.
#[test]
fn the_servers_options_without_a_value_are_kept_and_put_back() {
    let account = PrefId::Flag(flag::INVERT_CAMERA);
    let held = PrefId::Value(value::CLOCK_MODE);
    let own = PrefId::Flag(flag::WEAPON_SET_1);
    let local = PrefId::Eden(EdenPref::AoHalf);
    let mut prefs = OptionsPrefs::new();
    prefs.set_character(Some("aa".repeat(16)));
    let served = 1 - prefs.get(account);
    let worn = 1 - prefs.get(own);
    assert!(prefs.import(account, served) && prefs.import(own, worn));
    prefs.set(held, 2);
    let kept = prefs.unset_on_servers([account, held, own, local]);
    assert_eq!(kept.set_values().collect::<Vec<_>>(), [(account, served)]);
    assert_eq!(kept.character_values().collect::<Vec<_>>(), [(own, worn)]);

    let (kept, notes) = OptionsPrefs::decode(&kept.merge_into(""));
    assert!(notes.is_empty(), "{notes:?}");
    let mut back = OptionsPrefs::new();
    assert!(back.put_over(&kept));
    back.set_character(Some("aa".repeat(16)));
    assert!(back.import(account, 1 - served) && back.import(own, 1 - worn));
    assert_eq!([back.get(account), back.get(own)], [served, worn]);
    assert!(!back.put_over(&OptionsPrefs::new()));
}

/// **A saved line of a removed setting loads without a note**, and the
/// lines after it still load (the AO method row, `EdenAoMethod`, and the
/// grass rim blend row, `EdenOitRimBlend`, are gone).
/// Fails on a note for the line, or a lost next pref.
#[test]
fn a_removed_settings_line_loads_without_a_note() {
    let text = format!("{HEADER}\nEdenAoMethod 1\nEdenOitRimBlend 1\nEdenAoHalf 0\n");
    let (prefs, notes) = OptionsPrefs::decode(&text);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(prefs.get(PrefId::Eden(EdenPref::AoHalf)), 0);
}

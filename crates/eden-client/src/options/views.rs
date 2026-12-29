//! The typed views of the model that the features read.
use super::{EdenPref, OptionsPrefs, PrefId, enum_pref, flag, value};
use crate::agent_text::filter::NamePrefs;

/// The client's camera options, as the camera takes them.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent client and GWToolbox switches"
)]
pub struct CameraPrefs {
    /// `CameraFov`, whole degrees (diagonal on 4:3).
    pub fov_degrees: u32,
    /// The camera's rotation speed argument: `CameraRotationSpeed / 100`,
    /// times GWToolbox's speed multiplier
    /// ([`EdenPref::CameraRotationMultiplier`] / 100).
    pub rotation_speed: f32,
    /// The camera's invert (flag `0x16`).
    pub invert: bool,
    /// Eden's camera smoothing.
    pub smoothing: bool,
    /// [`EdenPref::FreeCamKeepHeight`].
    pub free_cam_keep_height: bool,
    /// [`EdenPref::FreeCamSmoothing`].
    pub free_cam_smoothing: bool,
    /// [`EdenPref::FreeCamSpeed`], world units a second.
    pub free_cam_speed: f32,
    /// [`EdenPref::CameraMaxDistance`], world units.
    pub max_distance: f32,
    /// [`EdenPref::CameraNoSmoothingPad`] ([`Self::in_gamepad_mode`]).
    pub no_smoothing_with_pad: bool,
    /// [`EdenPref::StopScreenShake`].
    pub stop_screen_shake: bool,
    /// The drop filter ([`OptionsPrefs::drop_rules`]), for the
    /// drawn set the camera looks at.
    pub drops: crate::drop_filter::DropRules,
    /// [`EdenPref::BlockDropSparkle`].
    pub block_drop_sparkle: bool,
    /// [`EdenPref::BlockAvatarForm`].
    pub block_avatar_form: bool,
}

impl CameraPrefs {
    /// The prefs while the client's gamepad mode is `on`. GWToolbox's `Update`
    /// (`GameSettings.cpp` 2042) reads its mouse box (Eden's
    /// [`Self::smoothing`], inverted) only out of controller mode and
    /// [`Self::no_smoothing_with_pad`] only in it.
    #[must_use]
    pub const fn in_gamepad_mode(mut self, on: bool) -> Self {
        if on {
            self.smoothing = !self.no_smoothing_with_pad;
        }
        self
    }
}

/// The GWToolbox-origin inventory features (the Eden tab).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, not a mode"
)]
pub struct InventoryFeatures {
    /// The rarity tint behind a slot (client flag `0x58`).
    pub rarity_border: bool,
    /// GWToolbox's outline on usable items.
    pub highlight: bool,
    /// The Identify All rows on an identification kit.
    pub identify_all: bool,
    /// The Salvage All rows on a salvage kit.
    pub salvage_all: bool,
    /// The Sort Inventory row.
    pub sort: bool,
    /// [`EdenPref::SortEquipmentPack`].
    pub sort_pack: bool,
    /// [`EdenPref::InventoryWholeStacks`].
    pub whole_stacks: bool,
    /// The slot menu in an explorable area, in an outpost.
    pub menu_in: [bool; 2],
    /// The bags Salvage All takes from (backpack, belt
    /// pouch, bag 1, bag 2).
    pub salvage_bags: [bool; 4],
    /// [`EdenPref::SalvageRareMats`],
    /// [`EdenPref::SalvageNicholasItems`].
    pub salvage_rules: crate::inventory::tools::SalvageRules,
    /// [`EdenPref::IdentifyGreens`].
    pub identify_greens: bool,
    /// [`EdenPref::ReuseSalvageKit`].
    pub reuse_salvage_kit: bool,
    /// [`EdenPref::ReuseIdKit`].
    pub reuse_id_kit: bool,
    /// [`EdenPref::InventoryWikiLink`].
    pub wiki_link: bool,
    /// [`EdenPref::InventoryMarketSearch`].
    pub market_search: bool,
    /// The item overlay in an explorable area,
    /// in an outpost ([`EdenPref::ItemOverlayExplorable`],
    /// [`EdenPref::ItemOverlayOutpost`]).
    pub overlay_in: [bool; 2],
}

/// The quest-path mod's settings ([`OptionsPrefs::quest_path`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct QuestPathPrefs {
    /// [`EdenPref::QuestPath`]: off means no planner exists.
    pub enabled: bool,
    /// [`EdenPref::QuestPathCompass`].
    pub compass: bool,
    /// [`EdenPref::QuestPathMissionMap`].
    pub mission_map: bool,
    /// [`EdenPref::QuestPathWorldMap`].
    pub world_map: bool,
    /// [`EdenPref::QuestPathTerrain`].
    pub terrain: bool,
    /// [`EdenPref::QuestPathRecalc`], game units.
    pub recalc_distance: u32,
    /// The custom marker as stored: `None` unless [`EdenPref::QuestMarker`];
    /// `(world, x, y)` ([`crate::maps::marker::CustomMarker::from_prefs`]).
    pub marker: Option<[u32; 3]>,
    /// [`EdenPref::QuestDoubleClickTravel`].
    pub double_click_travel: bool,
    /// [`EdenPref::WorldMapQuestMenu`].
    pub world_map_quest_menu: bool,
    /// [`EdenPref::QuestKeepCurrent`].
    pub keep_current_quest: bool,
    /// [`EdenPref::QuestFetchMissing`].
    pub fetch_missing_info: bool,
    /// [`EdenPref::QuestPathDotted`].
    pub dotted: bool,
    /// [`EdenPref::QuestPathWidth`], the float's bits ([`Self::width`]).
    pub width_bits: u32,
    /// [`EdenPref::QuestPathWidthPixels`].
    pub width_pixels: bool,
    /// [`EdenPref::QuestLineColour`], `0xAARRGGBB`.
    pub line_colour: u32,
    /// [`EdenPref::QuestLineDistance`], game units.
    pub line_distance: u32,
    /// [`EdenPref::QuestLineFog`], percent.
    pub line_fog_percent: u32,
    /// [`EdenPref::QuestLineOcclude`].
    pub line_occlude: bool,
    /// [`EdenPref::QuestLineLift`], game units.
    pub line_lift: u32,
    /// [`EdenPref::QuestLineLerp`], steps.
    pub line_lerp: u32,
    /// [`EdenPref::QuestPathAllQuests`].
    pub all_quests: bool,
}

impl QuestPathPrefs {
    /// The path's width (`QuestModule`'s `line_width`).
    #[must_use]
    pub fn width(&self) -> crate::maps::line_width::LineWidth {
        crate::maps::line_width::LineWidth::from_prefs(self.width_bits, self.width_pixels)
    }
}

/// GWToolbox's skill bar and effect monitor countdowns (the Eden: Interface
/// tab).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct TimerPrefs {
    /// The skill bar's recharge countdown, border and paint.
    pub skill_recharge: bool,
    /// Round whole seconds up.
    pub skill_round_up: bool,
    /// Decimals below this many ms.
    pub skill_decimal_ms: u32,
    /// Paint each skill by its effect's time left.
    pub skill_paint: bool,
    /// Long to medium colour below this many ms.
    pub medium_ms: u32,
    /// Medium to short colour below this many ms.
    pub short_ms: u32,
    /// The countdown's text size, device px (`font_recharge`).
    pub skill_text_px: u32,
    /// The effect monitor's duration countdown.
    pub effect_durations: bool,
    /// Round whole seconds up.
    pub effect_round_up: bool,
    /// Decimals below this many ms.
    pub effect_decimal_ms: u32,
    /// No countdown over this many seconds.
    pub effect_max_seconds: u32,
    /// The monitor's text size, px
    /// ([`EdenPref::EffectsTextSize`]).
    pub effect_text_px: u32,
    /// The skill bar's colours.
    pub skill_colours: crate::qol::colour::SkillColours,
    /// The monitor's "Text color", "Text
    /// shadow" and "Effect duration background", `0xAARRGGBB`.
    pub effect_colours: [u32; 3],
}

/// The prefs the quality preset writes and each one's value at quality 0 to 3.
#[rustfmt::skip]
pub const QUALITY_PRESETS: [(PrefId, [u32; 4]); 8] = [
    (PrefId::Enum(enum_pref::TERRAIN_QUALITY), [1, 2, 3, 3]),
    (PrefId::Enum(enum_pref::REFLECTIONS),     [0, 1, 2, 3]),
    (PrefId::Enum(enum_pref::SHADER_QUALITY),  [1, 2, 3, 3]),
    (PrefId::Value(value::TEXTURE_LOD),        [1, 0, 0, 0]),
    (PrefId::Enum(enum_pref::SHADOW_QUALITY),  [1, 2, 3, 4]),
    (PrefId::Value(value::TEX_FILTER_MODE),    [0, 0, 0, 1]),
    (PrefId::Flag(flag::POST_PROCESS),         [0, 0, 1, 1]),
    (PrefId::Flag(flag::PLAYER_RESOLUTION),    [0, 0, 0, 1]),
];

impl OptionsPrefs {
    /// The graphics dialog's quality change: the visual-quality slider's preset
    /// over the graphics prefs. `q` past 3 is 3.
    pub fn apply_quality(&mut self, q: u32) {
        let q = usize::try_from(q.min(3)).unwrap_or(3);
        for (id, rows) in QUALITY_PRESETS {
            if let Some(&value) = rows.get(q) {
                self.set(id, value);
            }
        }
    }

    /// The quality slider's position: the reflections row, or 3 with
    /// reflections 3 and shadows 4.
    #[must_use]
    pub fn quality(&self) -> u32 {
        let reflections = self.get(PrefId::Enum(enum_pref::REFLECTIONS));
        let shadows = self.get(PrefId::Enum(enum_pref::SHADOW_QUALITY));
        match reflections {
            0 => 0,
            1 => 1,
            3 if shadows == 4 => 3,
            _ => 2,
        }
    }

    /// The name tags' prefs (`agent_text::filter`).
    #[must_use]
    pub fn name_prefs(&self) -> NamePrefs {
        NamePrefs {
            nearby_pvp: self.flag(flag::NEARBY_NAMES_PVP),
            no_fade: self.flag(flag::NO_NAME_FADE),
            ally_names: self.flag(flag::ALLY_NAMES),
            foe_names: self.flag(flag::FOE_NAMES),
        }
    }

    /// The camera options.
    #[must_use]
    pub fn camera(&self) -> CameraPrefs {
        let get = |p| self.eden(p);
        let on = |p| self.eden_on(p);
        #[allow(clippy::cast_precision_loss, reason = "25..=175, exact in f32")]
        let speed = self.get(PrefId::Value(value::CAMERA_ROTATION_SPEED)) as f32;
        #[allow(clippy::cast_precision_loss, reason = "50..=500, exact in f32")]
        let multiplier = get(EdenPref::CameraRotationMultiplier) as f32;
        let free_cam_speed = u16::try_from(get(EdenPref::FreeCamSpeed)).unwrap_or(u16::MAX);
        let max_distance = u16::try_from(get(EdenPref::CameraMaxDistance)).unwrap_or(u16::MAX);
        CameraPrefs {
            fov_degrees: self.get(PrefId::Value(value::CAMERA_FOV)),
            rotation_speed: speed / 100.0 * multiplier / 100.0,
            invert: self.flag(flag::INVERT_CAMERA),
            smoothing: on(EdenPref::CameraSmoothing),
            free_cam_keep_height: on(EdenPref::FreeCamKeepHeight),
            free_cam_smoothing: on(EdenPref::FreeCamSmoothing),
            free_cam_speed: f32::from(free_cam_speed),
            max_distance: f32::from(max_distance),
            no_smoothing_with_pad: on(EdenPref::CameraNoSmoothingPad),
            stop_screen_shake: on(EdenPref::StopScreenShake),
            drops: self.drop_rules(),
            block_drop_sparkle: on(EdenPref::BlockDropSparkle),
            block_avatar_form: on(EdenPref::BlockAvatarForm),
        }
    }

    /// GWToolbox's drop filter (`crate::drop_filter`).
    #[must_use]
    pub fn drop_rules(&self) -> crate::drop_filter::DropRules {
        let on = |p| self.eden_on(p);
        // The Item Filter module off: no drop hidden.
        if !on(EdenPref::ItemFilterModule) {
            return crate::drop_filter::DropRules::default();
        }
        crate::drop_filter::DropRules {
            purple: on(EdenPref::HideDropPurple),
            gold: on(EdenPref::HideDropGold),
            green: on(EdenPref::HideDropGreen),
            party_purple: on(EdenPref::HideDropPartyPurple),
            party_gold: on(EdenPref::HideDropPartyGold),
            party_green: on(EdenPref::HideDropPartyGreen),
            white: on(EdenPref::HideDropWhite),
            blue: on(EdenPref::HideDropBlue),
            party_white: on(EdenPref::HideDropPartyWhite),
            party_blue: on(EdenPref::HideDropPartyBlue),
        }
    }

    /// GWToolbox's consumable effect blocks (`crate::consumable_fx`).
    #[must_use]
    pub fn fx_rules(&self) -> crate::consumable_fx::FxRules {
        let on = |p| self.eden_on(p);
        crate::consumable_fx::FxRules {
            tonics: on(EdenPref::BlockTonicFx),
            sweets: on(EdenPref::BlockSweetFx),
            bottle_rockets: on(EdenPref::BlockBottleRocketFx),
            party_poppers: on(EdenPref::BlockPartyPopperFx),
            snowmen: on(EdenPref::BlockSnowmanFx),
            fireworks: on(EdenPref::BlockFireworkFx),
        }
    }

    /// GWToolbox's Chat Log: keep the chat across a character change.
    #[must_use]
    pub fn keep_chat(&self) -> bool {
        self.eden_on(EdenPref::KeepChat)
    }

    /// The chat saved to disk per account (opt-in, off by default).
    #[must_use]
    pub fn save_chat(&self) -> bool {
        self.eden_on(EdenPref::SaveChat)
    }

    /// The chat box suggests commands.
    #[must_use]
    pub fn command_suggest(&self) -> bool {
        self.eden_on(EdenPref::CommandSuggest)
    }

    /// The inventory window's switches.
    #[must_use]
    pub fn inventory(&self) -> InventoryFeatures {
        let on = |p| self.eden_on(p);
        InventoryFeatures {
            rarity_border: self.flag(flag::ITEM_RARITY_BORDER),
            highlight: on(EdenPref::ItemHighlight),
            identify_all: on(EdenPref::IdentifyAllMenu),
            salvage_all: on(EdenPref::SalvageAllMenu),
            sort: on(EdenPref::SortInventoryMenu),
            sort_pack: on(EdenPref::SortEquipmentPack),
            whole_stacks: on(EdenPref::InventoryWholeStacks),
            menu_in: [
                EdenPref::InventoryMenuExplorable,
                EdenPref::InventoryMenuOutpost,
            ]
            .map(on),
            salvage_bags: [
                EdenPref::SalvageFromBackpack,
                EdenPref::SalvageFromBeltPouch,
                EdenPref::SalvageFromBag1,
                EdenPref::SalvageFromBag2,
            ]
            .map(on),
            salvage_rules: crate::inventory::tools::SalvageRules {
                rare_mats: on(EdenPref::SalvageRareMats),
                nicholas: on(EdenPref::SalvageNicholasItems),
            },
            identify_greens: on(EdenPref::IdentifyGreens),
            reuse_salvage_kit: on(EdenPref::ReuseSalvageKit),
            reuse_id_kit: on(EdenPref::ReuseIdKit),
            wiki_link: on(EdenPref::InventoryWikiLink),
            market_search: on(EdenPref::InventoryMarketSearch),
            overlay_in: [
                EdenPref::ItemOverlayExplorable,
                EdenPref::ItemOverlayOutpost,
            ]
            .map(on),
        }
    }

    /// GWToolbox's countdowns.
    #[must_use]
    pub fn timers(&self) -> TimerPrefs {
        let on = |p| self.eden_on(p);
        let get = |p| self.eden(p);
        TimerPrefs {
            skill_recharge: on(EdenPref::SkillRecharge),
            skill_round_up: on(EdenPref::SkillRoundUp),
            skill_decimal_ms: get(EdenPref::SkillDecimals),
            skill_paint: on(EdenPref::SkillDurationPaint),
            medium_ms: get(EdenPref::SkillMediumThreshold),
            short_ms: get(EdenPref::SkillShortThreshold),
            skill_text_px: get(EdenPref::SkillTextSize),
            effect_durations: on(EdenPref::EffectDurations),
            effect_round_up: on(EdenPref::EffectRoundUp),
            effect_decimal_ms: get(EdenPref::EffectDecimals),
            effect_max_seconds: get(EdenPref::EffectMaxSeconds),
            effect_text_px: get(EdenPref::EffectsTextSize),
            skill_colours: crate::qol::colour::FeatureColours::from_prefs(self).skill,
            effect_colours: [
                get(EdenPref::EffectsColourText),
                get(EdenPref::EffectsColourShadow),
                get(EdenPref::EffectsColourBackground),
            ],
        }
    }

    /// The quest-path mod's settings.
    #[must_use]
    pub fn quest_path(&self) -> QuestPathPrefs {
        let get = |p| self.eden(p);
        let on = |p| self.eden_on(p);
        // The Quest module's switches read off while it is; the terrain line
        // is drawn by the In-game rendering module too.
        let quest = on(EdenPref::QuestModule);
        let module = |p| quest && on(p);
        QuestPathPrefs {
            enabled: on(EdenPref::QuestPath),
            compass: module(EdenPref::QuestPathCompass),
            mission_map: module(EdenPref::QuestPathMissionMap),
            world_map: module(EdenPref::QuestPathWorldMap),
            terrain: module(EdenPref::QuestPathTerrain) && on(EdenPref::WorldRendererModule),
            recalc_distance: get(EdenPref::QuestPathRecalc),
            marker: on(EdenPref::QuestMarker).then(|| {
                [
                    EdenPref::QuestMarkerWorld,
                    EdenPref::QuestMarkerX,
                    EdenPref::QuestMarkerY,
                ]
                .map(get)
            }),
            double_click_travel: module(EdenPref::QuestDoubleClickTravel),
            world_map_quest_menu: on(EdenPref::WorldMapQuestMenu),
            keep_current_quest: module(EdenPref::QuestKeepCurrent),
            fetch_missing_info: module(EdenPref::QuestFetchMissing),
            dotted: on(EdenPref::QuestPathDotted),
            width_bits: get(EdenPref::QuestPathWidth),
            width_pixels: on(EdenPref::QuestPathWidthPixels),
            line_colour: get(EdenPref::QuestLineColour),
            line_distance: get(EdenPref::QuestLineDistance),
            line_fog_percent: get(EdenPref::QuestLineFog),
            line_occlude: on(EdenPref::QuestLineOcclude),
            line_lift: get(EdenPref::QuestLineLift),
            line_lerp: get(EdenPref::QuestLineLerp),
            all_quests: module(EdenPref::QuestPathAllQuests),
        }
    }

    /// The Skill Range Rings module's settings.
    #[must_use]
    pub fn skill_rings(&self) -> crate::skill_rings::SkillRingPrefs {
        let on = |p| self.eden_on(p);
        let get = |p| self.eden(p);
        crate::skill_rings::SkillRingPrefs {
            enabled: on(EdenPref::SkillRingsEnabled),
            at_target: on(EdenPref::SkillRingsAtTarget),
            max_distance: get(EdenPref::SkillRingsDistance),
            thickness: get(EdenPref::SkillRingsThickness),
            opacity_percent: get(EdenPref::SkillRingsOpacity),
            lift: get(EdenPref::SkillRingsLift),
            aoe: get(EdenPref::SkillRingsAoeColour),
            earshot: get(EdenPref::SkillRingsEarshotColour),
            effect: get(EdenPref::SkillRingsEffectColour),
        }
    }

    /// The Loot Beacons module's settings.
    #[must_use]
    pub fn loot_beacons(&self) -> crate::loot_beacons::LootBeaconPrefs {
        let on = |p| self.eden_on(p);
        crate::loot_beacons::LootBeaconPrefs {
            enabled: on(EdenPref::LootBeaconsEnabled),
            rarities: [
                EdenPref::LootBeaconsWhite,
                EdenPref::LootBeaconsBlue,
                EdenPref::LootBeaconsPurple,
                EdenPref::LootBeaconsGold,
                EdenPref::LootBeaconsGreen,
            ]
            .map(on),
            show_reserved: on(EdenPref::LootBeaconsReserved),
            beam_height: self.eden(EdenPref::LootBeaconsBeamHeight),
            values: [
                (
                    EdenPref::LootBeaconsValueLow,
                    EdenPref::LootBeaconsValueLowThreshold,
                    EdenPref::LootBeaconsValueLowColour,
                ),
                (
                    EdenPref::LootBeaconsValueHigh,
                    EdenPref::LootBeaconsValueHighThreshold,
                    EdenPref::LootBeaconsValueHighColour,
                ),
            ]
            .map(
                |(on_pref, threshold, colour)| crate::loot_beacons::ValueTier {
                    enabled: on(on_pref),
                    threshold: self.eden(threshold),
                    argb: self.eden(colour),
                },
            ),
        }
    }

    /// The Danger Rings module's settings.
    #[must_use]
    pub fn danger_rings(&self) -> crate::danger_rings::DangerRingPrefs {
        let get = |p| self.eden(p);
        crate::danger_rings::DangerRingPrefs {
            enabled: self.eden_on(EdenPref::DangerRingsEnabled),
            max_distance: get(EdenPref::DangerRingsDistance),
            thickness: get(EdenPref::DangerRingsThickness),
            rim_percent: get(EdenPref::DangerRingsRimOpacity),
            fill_percent: get(EdenPref::DangerRingsFillOpacity),
            lift: get(EdenPref::DangerRingsLift),
            pulse_centihz: get(EdenPref::DangerRingsPulse),
        }
    }

    /// The navmesh overlay's settings.
    #[must_use]
    pub fn navmesh_overlay(&self) -> crate::navmesh_overlay::NavmeshOverlayPrefs {
        let on = |p| self.eden_on(p);
        let get = |p| self.eden(p);
        crate::navmesh_overlay::NavmeshOverlayPrefs {
            enabled: on(EdenPref::NavmeshOverlay),
            sample_spacing: get(EdenPref::NavmeshSampleSpacing),
            wall: get(EdenPref::NavmeshWallColour),
            wall_hi: get(EdenPref::NavmeshWallColourHi),
            connection: get(EdenPref::NavmeshConnectionColour),
            connection_hi: get(EdenPref::NavmeshConnectionColourHi),
            in_world: on(EdenPref::WorldRendererModule),
            world_width_bits: get(EdenPref::NavmeshWorldWidth),
            world_width_pixels: on(EdenPref::NavmeshWorldWidthPixels),
        }
    }
}

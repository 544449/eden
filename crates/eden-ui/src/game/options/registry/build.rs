//! What the rows of [`super::SETTINGS`] are made of: the groups, the drop
//! lists, the GWToolbox files and one function per kind of row.

use eden_client::eden_text::EdenText;
use eden_client::options::{Category, EdenPref, PrefId};
use eden_client::qol::lists::ListId;
use eden_client::qol::text_size;

use super::super::pages::{Action, BackupLine, Status, Text, Ts3Line, TtsLine};
use super::{Control, Group, Origin, Setting, Target};

/// A row that edits no pref (a button, a list, a line the host sets) under
/// [`QOL`], from GWToolbox's `file`.
pub(super) const fn no_pref(
    target: Target,
    category: Category,
    label: EdenText,
    control: Control,
    keywords: &'static [&'static str],
    file: &'static str,
) -> Setting {
    Setting {
        target,
        category,
        group: QOL,
        label,
        description: None,
        keywords,
        control,
        origin: gwtb(file),
    }
}

/// `list`'s editor on `category`'s page under [`QOL`],
/// labelled by its heading, from GWToolbox's `file`.
pub(super) const fn list(list: ListId, category: Category, file: &'static str) -> Setting {
    let label = list.spec().title;
    no_pref(
        Target::List(list),
        category,
        label,
        Control::List,
        &["list"],
        file,
    )
}

/// The texture packs' list (Eden's own; Graphics > Mods).
pub(super) const MODS: Setting = Setting {
    group: Group {
        header: Text::Eden(EdenText::NestMods),
        note: Some(Text::Eden(EdenText::ModsApplyNote)),
    },
    keywords: &["list", "mod", "gmod", "texmod", "tpf", "texture", "pack"],
    origin: Origin::Eden,
    ..list(ListId::Mods, Category::Graphics, "")
};

pub(super) const fn eden(text: EdenText) -> Text {
    Text::Eden(text)
}

pub(super) const fn group(header: Text) -> Group {
    Group { header, note: None }
}

/// The Graphics group: today's header and when its settings apply.
pub(super) const GRAPHICS: Group = Group {
    header: eden(EdenText::OptionsGraphicsHeader),
    note: Some(eden(EdenText::OptionsRestartNote)),
};
pub(super) const CAMERA: Group = group(eden(EdenText::OptionsCameraHeader));
/// Eden's own interface settings ("Eden Interface Options").
pub(super) const EDEN_INTERFACE: Group = group(eden(EdenText::OptionsInterfaceHeader));
/// The client's "Party" (the Start menu's `0x357`).
pub(super) const PARTY: Group = group(Text::Client(0x357));
pub(super) const EXPERIENCE: Group = group(eden(EdenText::OptionsExperienceHeader));
pub(super) const SKILLBAR: Group = group(eden(EdenText::OptionsSkillbarHeader));
pub(super) const EFFECTS: Group = group(eden(EdenText::OptionsEffectsHeader));
pub(super) const CHAT_LOG: Group = group(eden(EdenText::OptionsChatLogHeader));
/// The client's "Inventory" (the Start menu's `0x351`).
pub(super) const INVENTORY: Group = group(Text::Client(0x351));
pub(super) const MAP_MODS: Group = group(eden(EdenText::OptionsMapModsHeader));
/// GWToolbox's "Chat Colors" and "Chat Token Colors" trees.
pub(super) const CHAT_COLOURS: Group = group(eden(EdenText::OptionsChatColoursHeader));
pub(super) const CHAT_TOKEN_COLOURS: Group = group(eden(EdenText::OptionsChatTokenColoursHeader));
/// The client's "Quests" (`0x10de7`).
pub(super) const QUESTS: Group = group(Text::Client(0x10de7));
/// The Alcohol widget's title (`AlcoholWidget.cpp:159`).
pub(super) const ALCOHOL: Group = group(eden(EdenText::AlcoholTitle));
/// The Pcons window's title (`PconsWindow::Name`).
pub(super) const PCONS: Group = group(eden(EdenText::PconsTitle));
/// GWToolbox's `CartographerWidget` settings.
pub(super) const CARTO: Group = group(eden(EdenText::OptionsCartoHeader));

pub(super) const fn setting(
    pref: EdenPref,
    category: Category,
    group: Group,
    label: EdenText,
    control: Control,
    origin: Origin,
) -> Setting {
    Setting {
        target: Target::Pref(pref),
        category,
        group,
        label,
        description: None,
        keywords: &[],
        control,
        origin,
    }
}

pub(super) const CHECK: Control = Control::Check { enabled_by: None };

pub(super) const fn sub(parent: EdenPref) -> Control {
    Control::Check {
        enabled_by: Some(PrefId::Eden(parent)),
    }
}

pub(super) const fn slider(min: u32, max: u32) -> Control {
    Control::Slider { min, max }
}

/// GWToolbox's `GuiUtils::LineWidthInput` as two rows, the same everywhere:
/// the value (a float, 0.1-1000, the pref's domain clamps the low end)…
pub(super) const LINE_WIDTH_VALUE: Control = Control::Decimal {
    max: eden_client::maps::line_width::VALUE_RANGE.1.to_bits(),
    enabled_by: None,
};

/// …and its unit, the combo's "gwinches" / "pixels" (a pixels switch).
pub(super) const LINE_WIDTH_UNIT: Control = Control::Drop {
    name: "EdenLineWidthUnit",
    items: &[
        (Text::Eden(EdenText::LineWidthGwinches), 0),
        (Text::Eden(EdenText::LineWidthPixels), 1),
    ],
};

pub(super) const fn gwtb(file: &'static str) -> Origin {
    Origin::Gwtb { file }
}

pub(super) const fn graphics(
    pref: EdenPref,
    label: EdenText,
    keywords: &'static [&'static str],
) -> Setting {
    Setting {
        keywords,
        ..setting(
            pref,
            Category::Graphics,
            GRAPHICS,
            label,
            CHECK,
            Origin::Eden,
        )
    }
}

pub(super) const SKILLBAR_FILE: &str = "SkillbarWidget.cpp";
pub(super) const EFFECTS_FILE: &str = "EffectsMonitorWidget.cpp";
pub(super) const QUEST_FILE: &str = "QuestModule.cpp";
pub(super) const ALCOHOL_FILE: &str = "AlcoholWidget.cpp";

/// The quality-of-life group: GWToolbox's quality-of-life heading.
pub(super) const QOL: Group = group(eden(EdenText::OptionsQolHeader));
pub(super) const GAME: &str = "GameSettings.cpp";
pub(super) const HEALTH: &str = "HealthWidget.cpp";
pub(super) const DISTANCE: &str = "DistanceWidget.cpp";
pub(super) const CLOCK: &str = "ClockWidget.cpp";
pub(super) const NOTEPAD: &str = "NotePadWindow.cpp";
pub(super) const CHAT_SETTINGS: &str = "ChatSettings.cpp";
pub(super) const ENEMY: &str = "EnemyWindow.cpp";
pub(super) const BONDS: &str = "BondsWidget.cpp";
pub(super) const BOUNTY_KILLS: &str = "BountyKillTrackerWidget.cpp";
pub(super) const INVENTORY_MANAGER: &str = "InventoryManager.cpp";
pub(super) const CORPSES: &str = "ExploitableCorpseWidget.cpp";
pub(super) const CHAT_FILTER: &str = "ChatFilter.cpp";
pub(super) const DROP_TRACKER: &str = "DropTrackerWindow.cpp";
pub(super) const OBFUSCATOR: &str = "Obfuscator.cpp";

/// One of `ChatFilter`'s categories: a qol switch on the Chat page.
pub(super) const fn chat_filter(pref: EdenPref, label: EdenText) -> Setting {
    qol(pref, Category::Chat, label, CHECK, CHAT_FILTER)
}
/// Under the client's "Show chat messages timestamp" box (flag `0x56`).
pub(super) const CHAT_TIMESTAMPS: Control = Control::Check {
    enabled_by: Some(PrefId::Flag(eden_client::options::flag::CHAT_TIMESTAMPS)),
};

/// The toast groups: GWToolbox's three settings headings.
pub(super) const TOASTS: Group = group(eden(EdenText::OptionsToastHeader));
pub(super) const FLASHES: Group = group(eden(EdenText::OptionsToastFlashHeader));
pub(super) const ALLOW: Group = group(eden(EdenText::OptionsToastAllowHeader));

/// A notification switch (System, a check box) under `group`.
pub(super) const fn toast(pref: EdenPref, group: Group, label: EdenText) -> Setting {
    setting(
        pref,
        Category::System,
        group,
        label,
        CHECK,
        gwtb("ToastNotifications.cpp"),
    )
}

/// A qol switch under [`QOL`], from GWToolbox's `file`.
pub(super) const fn qol(
    pref: EdenPref,
    category: Category,
    label: EdenText,
    control: Control,
    file: &'static str,
) -> Setting {
    setting(pref, category, QOL, label, control, gwtb(file))
}

/// A `FavorTracker` button (Interface, under [`QOL`]).
pub(super) const fn favor_button(
    action: Action,
    label: EdenText,
    keywords: &'static [&'static str],
) -> Setting {
    no_pref(
        Target::Action(action),
        Category::Interface,
        label,
        Control::Button,
        keywords,
        FAVOR_FILE,
    )
}

/// GWToolbox's Backup module file.
pub(super) const BACKUP_FILE: &str = "BackupModule.cpp";

/// A module switch with no row of its own: its box in [`MODULES`] is its
/// only control, and it belongs with that list (`ToolboxSettings.cpp`'s
/// optional module toggles).
pub(super) const fn module_switch(pref: EdenPref, label: EdenText) -> Setting {
    qol(
        pref,
        Category::System,
        label,
        Control::NoRow,
        "ToolboxSettings.cpp",
    )
}

/// GWToolbox's Teamspeak 3 module file.
pub(super) const TS3_FILE: &str = "TeamspeakModule.cpp";
/// Its rows' search words.
pub(super) const TS3_KEYS: &[&str] = &["teamspeak", "ts3", "integration"];

/// The modules' headers (each `Name()`: "Teamspeak 3", "Teamspeak 5").
pub(super) const TS3_GROUP: Group = group(eden(EdenText::NestTeamspeak3));
pub(super) const TS5_GROUP: Group = group(eden(EdenText::NestTeamspeak5));

/// A `TeamspeakModule` line the host sets (Chat, under [`TS3_GROUP`]).
pub(super) const fn ts3_line(line: Ts3Line, label: EdenText) -> Setting {
    let line = Target::Status(Status::Teamspeak3(line));
    in_group(
        TS3_GROUP,
        no_pref(
            line,
            Category::Chat,
            label,
            Control::NoRow,
            TS3_KEYS,
            TS3_FILE,
        ),
    )
}

/// GWToolbox's Teamspeak 5 module file.
pub(super) const TS5_FILE: &str = "Teamspeak5Module.cpp";
/// Its rows' search words.
pub(super) const TS5_KEYS: &[&str] = &["teamspeak", "ts5", "integration"];

/// A `Teamspeak5Module` line the host sets (Chat, under [`TS5_GROUP`]).
pub(super) const fn ts5_line(line: Ts3Line, label: EdenText) -> Setting {
    let line = Target::Status(Status::Teamspeak5(line));
    in_group(
        TS5_GROUP,
        no_pref(
            line,
            Category::Chat,
            label,
            Control::NoRow,
            TS5_KEYS,
            TS5_FILE,
        ),
    )
}

/// GWToolbox's Twitch module file.
pub(super) const TWITCH_FILE: &str = "TwitchModule.cpp";
/// Its rows' search words.
pub(super) const TWITCH_KEYS: &[&str] = &["twitch", "irc", "stream", "integration"];

/// A `TwitchModule` row (Chat, under [`QOL`]).
pub(super) const fn twitch(pref: EdenPref, label: EdenText, control: Control) -> Setting {
    Setting {
        keywords: TWITCH_KEYS,
        ..qol(pref, Category::Chat, label, control, TWITCH_FILE)
    }
}

/// A `TwitchModule` button.
pub(super) const fn twitch_action(action: Action, label: EdenText) -> Setting {
    no_pref(
        Target::Action(action),
        Category::Chat,
        label,
        Control::Button,
        TWITCH_KEYS,
        TWITCH_FILE,
    )
}

/// `DiscordModule`'s indented rows (shown while it is enabled).
pub(super) const DISCORD_SUB: Control = sub(EdenPref::DiscordEnabled);

/// A `DiscordModule` switch (Chat, under [`QOL`]).
pub(super) const fn discord(pref: EdenPref, label: EdenText, control: Control) -> Setting {
    Setting {
        keywords: &["discord", "integration"],
        ..qol(pref, Category::Chat, label, control, "DiscordModule.cpp")
    }
}

/// A `BackupModule` button (System, under [`QOL`]).
pub(super) const fn backup_button(action: Action, label: EdenText) -> Setting {
    let keywords = &["backup", "restore", "zip"];
    no_pref(
        Target::Action(action),
        Category::System,
        label,
        Control::Button,
        keywords,
        BACKUP_FILE,
    )
}

/// A `BackupModule` line the host sets (System, under [`QOL`]).
pub(super) const fn backup_line(line: BackupLine, label: EdenText) -> Setting {
    let line = Target::Status(Status::Backup(line));
    no_pref(
        line,
        Category::System,
        label,
        Control::NoRow,
        &["backup", "restore"],
        BACKUP_FILE,
    )
}

/// A text-to-speech line the host sets: "Recent Activity:" and the voice
/// log (Interface, under [`QOL`]).
pub(super) const fn tts_status(line: u8) -> Setting {
    let line = Target::Status(Status::VoiceLog(line));
    no_pref(
        line,
        Category::Interface,
        EdenText::OptionsTtsVoiceLog,
        Control::NoRow,
        &["voice", "log"],
        TTS_FILE,
    )
}

/// `Modules/TextToSpeechModule.cpp`.
pub(super) const TTS_FILE: &str = "TextToSpeechModule.cpp";

/// A text-to-speech line the host shows by the provider, labelled `label`
/// (Interface, under [`QOL`]).
pub(super) const fn tts_line(line: TtsLine, label: EdenText) -> Setting {
    let line = Target::Status(Status::Tts(line));
    no_pref(
        line,
        Category::Interface,
        label,
        Control::NoRow,
        &["tts", "voice"],
        TTS_FILE,
    )
}

/// A text-to-speech list (a provider's key, the custom voices; Interface).
pub(super) const fn tts_list(id: ListId) -> Setting {
    Setting {
        keywords: &["tts", "voice", "list"],
        ..list(id, Category::Interface, TTS_FILE)
    }
}

/// A `FavorTracker` line the host sets (Interface, under [`QOL`]).
pub(super) const fn favor_status(status: Status, label: EdenText) -> Setting {
    no_pref(
        Target::Status(status),
        Category::Interface,
        label,
        Control::NoRow,
        &["favor"],
        FAVOR_FILE,
    )
}

/// `FontLoader::font_sizes` as drop list rows.
pub(super) const SIZE_ROWS: [(Text, u32); 6] = [
    (eden(EdenText::TextSize16), text_size::font_size::TEXT),
    (eden(EdenText::TextSize18), text_size::font_size::HEADER2),
    (eden(EdenText::TextSize20), text_size::font_size::HEADER1),
    (
        eden(EdenText::TextSize24),
        text_size::font_size::WIDGET_LABEL,
    ),
    (
        eden(EdenText::TextSize40),
        text_size::font_size::WIDGET_SMALL,
    ),
    (
        eden(EdenText::TextSize48),
        text_size::font_size::WIDGET_LARGE,
    ),
];
/// "Not drawn" (`HealthWidget.cpp` 111: size 0), then [`SIZE_ROWS`].
pub(super) const SIZE_OR_NOT_DRAWN_ROWS: [(Text, u32); 7] = [
    (eden(EdenText::TextSizeNotDrawn), text_size::NOT_DRAWN),
    SIZE_ROWS[0],
    SIZE_ROWS[1],
    SIZE_ROWS[2],
    SIZE_ROWS[3],
    SIZE_ROWS[4],
    SIZE_ROWS[5],
];

/// A widget's text size drop list under [`QOL`] (a page
/// takes a header at each group change: the effect monitor's too, after
/// the quality-of-life rows), "Not drawn" first where the pref offers it
/// (`eden_client::qol::text_size::PREFS`).
pub(super) const fn text_size(
    pref: EdenPref,
    category: Category,
    label: EdenText,
    file: &'static str,
) -> Setting {
    let mut not_drawn = false;
    let mut rest: &[_] = &text_size::PREFS;
    while let [(row, _, row_not_drawn), tail @ ..] = rest {
        if *row as u32 == pref as u32 {
            not_drawn = *row_not_drawn;
        }
        rest = tail;
    }
    let items: &'static [(Text, u32)] = if not_drawn {
        &SIZE_OR_NOT_DRAWN_ROWS
    } else {
        &SIZE_ROWS
    };
    let control = Control::Drop {
        name: TEXT_SIZE_DROP,
        items,
    };
    setting(pref, category, QOL, label, control, gwtb(file))
}

/// The text size drop lists' frame name.
pub const TEXT_SIZE_DROP: &str = "EdenTextSize";
/// The colour controls' frame name.
pub const COLOUR_CONTROL: &str = "EdenColour";
/// `Widgets/TitleTrackerWidget.cpp`.
pub(super) const TITLE_TRACKER_FILE: &str = "TitleTrackerWidget.cpp";

/// A colour row under [`QOL`].
pub(super) const fn colour(
    pref: EdenPref,
    category: Category,
    label: EdenText,
    file: &'static str,
) -> Setting {
    qol(pref, category, label, Control::Colour, file)
}

/// GWToolbox's main window's own settings (Interface).
pub(super) const MAIN_WINDOW: Group = group(eden(EdenText::OptionsMainWindow));
/// Each window's "Show in main window" box.
pub(super) const SHOW_IN_MAIN: Group = group(eden(EdenText::OptionsShowInMainWindow));
/// GWToolbox's per-window settings, each under its window's
/// title (its `DrawSettingsInternal`).
pub(super) const TRADE: Group = group(eden(EdenText::TradeWindowTitle));
pub(super) const BUILDS: Group = group(eden(EdenText::BuildsTitle));
pub(super) const HERO_BUILDS: Group = group(eden(EdenText::HeroBuildsTitle));
pub(super) const TRAVEL: Group = group(eden(EdenText::TravelTitle));
/// The two Observer windows' own rows, each under its
/// window's name (both have "Show cancels (C)", one page).
pub(super) const OBS_PARTY: Group = group(eden(EdenText::OptionsObserverPartyWindow));
pub(super) const OBS_PLAYER: Group = group(eden(EdenText::OptionsObserverPlayerWindow));

/// `s` under `group` in place of its own.
pub(super) const fn in_group(group: Group, s: Setting) -> Setting {
    Setting { group, ..s }
}

/// A check box of GWToolbox `file`'s window under `group`.
pub(super) const fn window_check(
    pref: EdenPref,
    category: Category,
    group: Group,
    label: EdenText,
    file: &'static str,
) -> Setting {
    setting(pref, category, group, label, CHECK, gwtb(file))
}

/// Toolbox window `slot`'s layout rows
/// (`super::super::super::toolbox::WINDOWS`), under its title, from its window's
/// GWToolbox file (the rows are `ToolboxUIElement`'s, drawn in every
/// window's own settings).
pub(super) const fn window_layout(slot: u8) -> Setting {
    let (title, origin) =
        match super::super::super::toolbox::WINDOWS.split_at_checked(slot as usize) {
            Some((_, [w, ..])) => (
                w.title,
                match w.file {
                    Some(file) => gwtb(file),
                    None => Origin::Eden,
                },
            ),
            _ => (EdenText::OptionsTbLayout, Origin::Eden),
        };
    let keywords = &["titlebar", "close", "auto size", "collapse", "layout"];
    Setting {
        group: group(eden(title)),
        origin,
        ..no_pref(
            Target::Window(slot),
            Category::Interface,
            EdenText::OptionsTbLayout,
            Control::ToolboxWindow,
            keywords,
            "",
        )
    }
}

/// One of the main window's settings under [`MAIN_WINDOW`].
pub(super) const fn main_window(pref: EdenPref, label: EdenText) -> Setting {
    setting(
        pref,
        Category::Interface,
        MAIN_WINDOW,
        label,
        CHECK,
        gwtb("MainWindow.cpp"),
    )
}

/// A window's "Show in main window" box under [`SHOW_IN_MAIN`], labelled
/// as its button.
pub(super) const fn in_main(pref: EdenPref) -> Setting {
    setting(
        pref,
        Category::Interface,
        SHOW_IN_MAIN,
        eden_client::qol::main_window::label_of(pref),
        CHECK,
        gwtb("ToolboxUIElement.cpp"),
    )
}

/// A window's "Show breakout button" box
/// (`ToolboxUIElement.cpp` 555), on its window's page after "Show in main
/// window" (`nest`).
pub(super) const fn breakout(pref: EdenPref) -> Setting {
    setting(
        pref,
        Category::Interface,
        SHOW_IN_MAIN,
        EdenText::OptionsBreakoutButton,
        CHECK,
        gwtb("ToolboxUIElement.cpp"),
    )
}

pub(super) const PCONS_FILE: &str = "PconsWindow.cpp";
pub(super) const CARTO_FILE: &str = "CartographerWidget.cpp";

/// The shadow mode's rows.
pub(super) const SHADOW_MODES: &[(Text, u32)] = &[
    (eden(EdenText::OptionsShadowsDynamic), 0),
    (eden(EdenText::OptionsShadowsBaked), 1),
    (eden(EdenText::OptionsShadowsOff), 2),
];

/// [`EdenPref::BreakoutSnap`]'s items, the button's side
/// over 2, 3, 4.
pub(super) const BREAKOUT_SNAPS: &[(Text, u32)] = &[
    (eden(EdenText::OptionsBreakoutSnapHalf), 2),
    (eden(EdenText::OptionsBreakoutSnapThird), 3),
    (eden(EdenText::OptionsBreakoutSnapQuarter), 4),
];

/// The compass click keys' items
/// (`available_modifiers_combo`, `Minimap.cpp` 65).
pub(super) const MINIMAP_CLICK_KEYS: &[(Text, u32)] = &[
    (eden(EdenText::OptionsClickKeyNone), 0),
    (eden(EdenText::OptionsClickKeyCtrl), 1),
    (eden(EdenText::OptionsClickKeyShift), 2),
    (eden(EdenText::OptionsClickKeyAlt), 3),
    (eden(EdenText::OptionsClickKeyDisabled), 4),
];

/// [`EdenPref::CompassFlagLayout`]'s items
/// (`eden_client::maps::compass::flags::FlagLayout`).
pub(super) const COMPASS_FLAG_LAYOUTS: &[(Text, u32)] = &[
    (eden(EdenText::OptionsCompassFlagClient), 0),
    (eden(EdenText::OptionsCompassFlagRow), 1),
    (eden(EdenText::OptionsCompassFlagArc), 2),
    // GWToolbox's "Hide GW compass flagging
    // controls" (`Minimap.cpp` 1057).
    (eden(EdenText::OptionsCompassFlagHidden), 3),
];

/// `FriendListWindow`'s "Show as" modes
/// (`"Window\0Widget\0Hidden"`).
pub(super) const FRIENDS_SHOW_AS: &[(Text, u32)] = &[
    (eden(EdenText::OptionsFriendsShowAsWindow), 0),
    (eden(EdenText::OptionsFriendsShowAsWidget), 1),
    (eden(EdenText::OptionsFriendsShowAsHidden), 2),
];

/// [`EdenPref::PathingMapCompass`]'s items
/// (`eden_client::maps::compass::pathing::PathingMode`).
pub(super) const PATHING_MAP_MODES: &[(Text, u32)] = &[
    (eden(EdenText::OptionsPathingMapOff), 0),
    (eden(EdenText::OptionsPathingMapOver), 1),
    (eden(EdenText::OptionsPathingMapReplace), 2),
];

/// GWToolbox's Performance file.
pub(super) const PERFORMANCE: &str = "PerformanceWindow.cpp";
/// GWToolbox's Packet Logger file.
pub(super) const PACKET_LOGGER: &str = "PacketLoggerWindow.cpp";
/// `chat_window_font_names` (`ChatSettings.cpp` 30).
pub(super) const CHAT_FONT_SIZES: &[(Text, u32)] = &[
    (eden(EdenText::ChatFontDefault), 0),
    (eden(EdenText::ChatFontLarge), 1),
    (eden(EdenText::ChatFontLarger), 2),
    (eden(EdenText::ChatFontLargest), 3),
];

/// `DrawSettingsInternal`'s three timestamp radio buttons.
pub(super) const PACKET_LOGGER_TIMESTAMPS: &[(Text, u32)] = &[
    (eden(EdenText::PacketLoggerNoTimestamp), 0),
    (eden(EdenText::PacketLoggerLocalTimestamp), 1),
    (eden(EdenText::PacketLoggerInstanceTimestamp), 2),
];

/// [`EdenPref::ShadowSize`]'s items, the default first
/// (`eden_client::options::SHADOW_SIZES`).
pub(super) const SHADOW_SIZE_ITEMS: &[(Text, u32)] = &[
    (
        eden(EdenText::OptionsShadowSize4096),
        eden_client::options::SHADOW_SIZE_4096,
    ),
    (
        eden(EdenText::OptionsShadowSize3072),
        eden_client::options::SHADOW_SIZE_3072,
    ),
    (
        eden(EdenText::OptionsShadowSize2048),
        eden_client::options::SHADOW_SIZE_2048,
    ),
];

/// [`EdenPref::RenderScale`]'s items
/// (`eden_client::options::RENDER_SCALES`).
pub(super) const RENDER_SCALE_ITEMS: &[(Text, u32)] = &[
    (
        eden(EdenText::OptionsRenderScaleOff),
        eden_client::options::RENDER_SCALE_OFF,
    ),
    (
        eden(EdenText::OptionsRenderScale150),
        eden_client::options::RENDER_SCALE_150,
    ),
    (
        eden(EdenText::OptionsRenderScale200),
        eden_client::options::RENDER_SCALE_200,
    ),
];

/// GWToolbox's drop filter module.
pub(super) const ITEM_DROPS: &str = "ItemDrops.cpp";
/// GWToolbox's Duping window file.
pub(super) const DUPING: &str = "DupingWindow.cpp";
/// GWToolbox's `/cam unlock` module.
pub(super) const CAMERA_UNLOCK: &str = "CameraUnlockModule.cpp";
/// GWToolbox's Skill Range Rings module, under its
/// name.
pub(super) const SKILL_RINGS: Group = group(eden(EdenText::OptionsSkillRingsHeader));
pub(super) const SKILL_RINGS_FILE: &str = "SkillRangeRingsModule.cpp";
/// GWToolbox's Danger Rings module, under its name.
pub(super) const DANGER_RINGS: Group = group(eden(EdenText::OptionsDangerRingsHeader));
pub(super) const DANGER_RINGS_FILE: &str = "DangerRingsModule.cpp";
/// Day and Night's clocks ("Clock").
pub(super) const DAY_NIGHT_CLOCKS: &[(Text, u32)] = &[
    (Text::Eden(EdenText::DayNightClockSystem), 0),
    (Text::Eden(EdenText::DayNightClockCycle), 1),
    (Text::Eden(EdenText::DayNightClockFixed), 2),
    (Text::Eden(EdenText::DayNightClockMap), 3),
];

/// A row of Day and Night, under its own heading.
pub(super) const fn day_night(pref: EdenPref, label: EdenText, control: Control) -> Setting {
    setting(
        pref,
        Category::Graphics,
        group(eden(EdenText::DayNightTitle)),
        label,
        control,
        gwtb("GwForeverWindow.cpp"),
    )
}

/// A setting of Day and Night with no row on the page.
pub(super) const fn day_night_unlisted(pref: EdenPref, label: EdenText) -> Setting {
    day_night(pref, label, Control::NoRow)
}
/// GWToolbox's Loot Beacons module, under its name.
pub(super) const LOOT_BEACONS: Group = group(eden(EdenText::OptionsLootBeaconsHeader));
/// GWToolbox's weather module file.
pub(super) const WEATHER_FILE: &str = "WeatherModule.cpp";
/// Each climate group's heading and its chances,
/// for the "Clear weather: x %" line under them (`nest::rows`).
pub const WEATHER_REMAINDERS: [(Text, &[PrefId]); 6] = [
    (
        WEATHER_TEMPERATE.header,
        &[
            PrefId::Eden(EdenPref::WeatherChanceTemperateLightRain),
            PrefId::Eden(EdenPref::WeatherChanceTemperateHeavyRain),
            PrefId::Eden(EdenPref::WeatherChanceTemperateFog),
        ],
    ),
    (
        WEATHER_TROPICAL.header,
        &[
            PrefId::Eden(EdenPref::WeatherChanceTropicalHeavyRain),
            PrefId::Eden(EdenPref::WeatherChanceTropicalLightRain),
            PrefId::Eden(EdenPref::WeatherChanceTropicalFog),
        ],
    ),
    (
        WEATHER_ARID.header,
        &[PrefId::Eden(EdenPref::WeatherChanceAridLightRain)],
    ),
    (
        WEATHER_DESERTOUS.header,
        &[
            PrefId::Eden(EdenPref::WeatherChanceDesertousLightRain),
            PrefId::Eden(EdenPref::WeatherChanceDesertousSandstorm),
        ],
    ),
    (
        WEATHER_MOUNTAINOUS.header,
        &[
            PrefId::Eden(EdenPref::WeatherChanceMountainousSnow),
            PrefId::Eden(EdenPref::WeatherChanceMountainousBlizzard),
        ],
    ),
    (
        WEATHER_VOLCANIC.header,
        &[
            PrefId::Eden(EdenPref::WeatherChanceVolcanicAshfall),
            PrefId::Eden(EdenPref::WeatherChanceVolcanicFog),
        ],
    ),
];
/// GWToolbox's "Climates" (1534).
pub(super) const WEATHER_CLIMATES: Group = group(eden(EdenText::OptionsWeatherClimatesHeader));
/// The forced climate's items
/// (`eden_client::weather::climate_row`).
pub(super) const WEATHER_CLIMATE_ITEMS: [(Text, u32); 7] = [
    (eden(EdenText::OptionsWeatherClimateNone), 0),
    (eden(EdenText::OptionsWeatherClimateNameTemperate), 1),
    (eden(EdenText::OptionsWeatherClimateNameArid), 2),
    (eden(EdenText::OptionsWeatherClimateNameDesertous), 3),
    (eden(EdenText::OptionsWeatherClimateNameTropical), 4),
    (eden(EdenText::OptionsWeatherClimateNameMountainous), 5),
    (eden(EdenText::OptionsWeatherClimateNameVolcanic), 6),
];
/// The conditions' `Enabled` rows.
pub(super) const WEATHER_CONDITIONS: Group = group(eden(EdenText::OptionsWeatherConditionsHeader));
/// Temperate's chances.
pub(super) const WEATHER_TEMPERATE: Group = group(eden(EdenText::OptionsWeatherClimateTemperate));
/// Tropical's chances.
pub(super) const WEATHER_TROPICAL: Group = group(eden(EdenText::OptionsWeatherClimateTropical));
/// Arid's chances.
pub(super) const WEATHER_ARID: Group = group(eden(EdenText::OptionsWeatherClimateArid));
/// Desertous's chances.
pub(super) const WEATHER_DESERTOUS: Group = group(eden(EdenText::OptionsWeatherClimateDesertous));
/// Mountainous's chances.
pub(super) const WEATHER_MOUNTAINOUS: Group =
    group(eden(EdenText::OptionsWeatherClimateMountainous));
/// Volcanic's chances.
pub(super) const WEATHER_VOLCANIC: Group = group(eden(EdenText::OptionsWeatherClimateVolcanic));
pub(super) const LOOT_BEACONS_FILE: &str = "LootBeaconsModule.cpp";

/// GWToolbox's timer widget file.
pub(super) const TIMER: &str = "TimerWidget.cpp";
/// `Widgets/InventoryOverlayWidget.cpp`.
pub(super) const INVENTORY_OVERLAY: &str = "InventoryOverlayWidget.cpp";
/// GWToolbox's latency widget file.
pub(super) const LATENCY: &str = "LatencyWidget.cpp";
/// GWToolbox's gold widget file.
pub(super) const GOLD_FILE: &str = "GoldWidget.cpp";
/// GWToolbox's FPS widget file.
pub(super) const FPS_FILE: &str = "FpsWidget.cpp";
/// GWToolbox's active quest widget file.
pub(super) const ACTIVE_QUEST_FILE: &str = "ActiveQuestWidget.cpp";

/// The Favor overlay's GWToolbox file.
pub(super) const FAVOR_FILE: &str = "FavorTracker.cpp";
/// The Current Playbook widget's GWToolbox file.
pub(super) const PLAYBOOK_FILE: &str = "PlaybookWidget.cpp";
/// The Playbooks window's GWToolbox file.
pub(super) const PLAYBOOKS_FILE: &str = "PlaybooksWindow.cpp";
/// The Daily Quests window's GWToolbox file.
pub(super) const DAILY_FILE: &str = "DailyQuestsWindow.cpp";
/// `alias_types` (`FriendListWindow.cpp:83`).
pub(super) const FRIEND_ALIAS_MODES: &[(Text, u32)] = &[
    (
        Text::Eden(EdenText::FriendAliasNone),
        eden_client::friend_alias::mode::NONE,
    ),
    (
        Text::Eden(EdenText::FriendAliasAppend),
        eden_client::friend_alias::mode::APPEND,
    ),
    (
        Text::Eden(EdenText::FriendAliasReplace),
        eden_client::friend_alias::mode::REPLACE,
    ),
];

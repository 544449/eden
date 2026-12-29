//! The command table ([`COMMANDS`]) and the pieces its arguments share.

use super::{Arg, Command, Kind, Need, Side, Source};
use crate::eden_text::EdenText as T;
use crate::options::EdenPref;

const fn req(name: T, kind: Kind) -> Arg {
    Arg {
        name,
        need: Need::Required,
        kind,
    }
}

const fn opt(name: T, kind: Kind) -> Arg {
    Arg {
        name,
        need: Need::Optional,
        kind,
    }
}

const fn rest(name: T, kind: Kind) -> Arg {
    Arg {
        name,
        need: Need::Rest,
        kind,
    }
}

const fn command(
    side: Side,
    names: &'static [&'static str],
    args: &'static [Arg],
    about: T,
) -> Command {
    Command {
        names,
        args,
        about,
        side,
        module: None,
    }
}

const fn eden(names: &'static [&'static str], args: &'static [Arg], about: T) -> Command {
    command(Side::Eden, names, args, about)
}

const fn client(names: &'static [&'static str], args: &'static [Arg], about: T) -> Command {
    command(Side::Client, names, args, about)
}

const fn server(names: &'static [&'static str], args: &'static [Arg], about: T) -> Command {
    command(Side::Server, names, args, about)
}

/// An emote that takes nothing but `*` (in step with others).
const fn emote(names: &'static [&'static str]) -> Command {
    command(Side::Emote, names, IN_STEP, T::CommandAboutEmote)
}

/// Any whole number.
const ANY: Kind = Kind::Number(0, u32::MAX);
/// An id or a count: not 0.
const FROM_ONE: Kind = Kind::Number(1, u32::MAX);
/// A hero's place in the party, for `/disableheroskill`.
const HERO_PLACE: Kind = Kind::Number(1, 7);
/// The place `/load` takes: the player, then the heroes.
const LOAD_PLACE: Kind = Kind::Number(1, 8);
/// The largest count an item order takes.
const COUNT_MAX: u32 = 0xFFFF;

const IN_STEP: &[Arg] = &[opt(T::CommandArgInStep, Kind::Words(&["*"]))];
const DAY_OR_TAKE: &[Arg] = &[opt(
    T::CommandArgWhen,
    Kind::Words(&["tomorrow", "take", "travel"]),
)];
const DAY: &[Arg] = &[opt(T::CommandArgWhen, Kind::Words(&["tomorrow"]))];
const ON_OFF: Kind = Kind::Words(&["on", "off"]);
const WINDOW: Kind = Kind::WordsOr(&["all"], &Kind::Source(Source::Window));
const ONE_WINDOW: &[Arg] = &[opt(T::CommandArgWindow, WINDOW)];
const AMOUNT_OF_ITEMS: &[Arg] = &[
    req(
        T::CommandArgAmount,
        Kind::WordsOr(&["max", "all"], &Kind::Number(0, COUNT_MAX)),
    ),
    opt(T::CommandArgModels, Kind::Text),
];
const DYE: Arg = opt(
    T::CommandArgDye,
    Kind::Words(&[
        "0", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13",
    ]),
);
/// What follows a kind of target.
const TARGET_NAME: &[Arg] = &[opt(T::CommandArgNameOrId, Kind::Text)];
const CAM_NUMBER: &[Arg] = &[opt(T::CommandArgNumber, Kind::WordsOr(&["default"], &ANY))];
const SECTION: Arg = req(
    T::CommandArgSection,
    Kind::Words(&[crate::qol::config_cmd::SECTION]),
);
const KEY: Arg = req(T::CommandArgSetting, Kind::Source(Source::Setting));
const KEY_VALUE: &[Arg] = &[SECTION, KEY, req(T::CommandArgValue, Kind::Text)];
const KEY_ONLY: &[Arg] = &[SECTION, KEY];
/// A transmo list name or `reset`.
const LOOK: Kind = Kind::WordsOr(&["reset"], &Kind::Source(Source::Transmo));
/// A size in percent, after a look.
const SIZE: Arg = opt(
    T::CommandArgSize,
    Kind::Number(
        crate::qol::transmo::SCALE_RANGE.0,
        crate::qol::transmo::SCALE_RANGE.1,
    ),
);
const MESSAGE: &[Arg] = &[req(T::CommandArgMessage, Kind::Text)];
const WORDS: &[Arg] = &[opt(T::CommandArgWords, Kind::Text)];
/// A saved profile's name.
const PROFILE: &[Arg] = &[opt(T::CommandArgProfile, Kind::Source(Source::Profile))];
const CHARACTER: &[Arg] = &[req(T::CommandArgCharacter, Kind::Text)];
const NUMBER: &[Arg] = &[opt(T::CommandArgNumber, FROM_ONE)];

/// Every command. The player's own aliases are not here
/// ([`super::Context`]).
pub const COMMANDS: &[Command] = &[
    eden(&["tick"], &[], T::CommandAboutTick),
    eden(&["hm", "hardmode"], &[], T::CommandAboutHm),
    eden(&["nm", "normalmode"], &[], T::CommandAboutNm),
    eden(&["leave"], &[], T::CommandAboutLeave),
    eden(&["morale"], &[], T::CommandAboutMorale),
    eden(&["call"], &[], T::CommandAboutCall),
    eden(&["quest"], &[], T::CommandAboutQuest),
    eden(
        &["marktarget"],
        &[opt(
            T::CommandArgAction,
            Kind::Words(&["clear", "remove", "clearall"]),
        )],
        T::CommandAboutMarkTarget,
    ),
    eden(&["clearmarktarget"], &[], T::CommandAboutClearMarkTarget),
    eden(&["chest", "xunlai"], &[], T::CommandAboutChest),
    eden(&["duncan"], &[], T::CommandAboutDuncan),
    eden(&["exportskills"], &[], T::CommandAboutExportSkills),
    eden(&["version"], &[], T::CommandAboutVersion),
    eden(&["explore"], &[], T::CommandAboutExplore),
    eden(&["bug"], &[], T::CommandAboutBug),
    eden(&["ts"], &[], T::CommandAboutTs),
    eden(&["ts3"], &[], T::CommandAboutTs3),
    eden(&["ts5"], &[], T::CommandAboutTs5),
    eden(&["today", "daily", "dailies"], &[], T::CommandAboutToday),
    eden(&["tomorrow"], &[], T::CommandAboutTomorrow),
    eden(&["age2"], &[], T::CommandAboutAge2),
    eden(
        &["resettimer", "timerreset"],
        &[],
        T::CommandAboutResetTimer,
    ),
    eden(&["obfuscate", "hideme"], &[], T::CommandAboutObfuscate),
    eden(&["zm"], DAY_OR_TAKE, T::CommandAboutZm),
    eden(&["zb"], DAY_OR_TAKE, T::CommandAboutZb),
    eden(&["zc"], DAY_OR_TAKE, T::CommandAboutZc),
    eden(&["zv"], DAY_OR_TAKE, T::CommandAboutZv),
    eden(&["vanguard"], DAY_OR_TAKE, T::CommandAboutVanguard),
    eden(&["wanted"], DAY_OR_TAKE, T::CommandAboutWanted),
    eden(&["nicholas"], DAY, T::CommandAboutNicholas),
    eden(&["weekly"], DAY, T::CommandAboutWeekly),
    eden(
        &["tp", "to", "travel"],
        &[
            req(
                T::CommandArgOutpost,
                Kind::WordsOr(
                    &["gh", "zm", "zb", "zv", "outpost", "nick", "quest", "stop"],
                    &Kind::Source(Source::Outpost),
                ),
            ),
            opt(T::CommandArgDistrict, Kind::Text),
        ],
        T::CommandAboutTp,
    ),
    eden(&["show"], ONE_WINDOW, T::CommandAboutShow),
    eden(&["hide"], ONE_WINDOW, T::CommandAboutHide),
    eden(
        &["toggle"],
        &[
            req(T::CommandArgWindow, WINDOW),
            opt(T::CommandArgState, ON_OFF),
        ],
        T::CommandAboutToggle,
    ),
    eden(
        &["tb"],
        &[opt(
            T::CommandArgWindow,
            Kind::Sub(
                &[
                    ("show", &[]),
                    ("hide", &[]),
                    ("toggle", &[]),
                    ("reset", &[opt(T::CommandArgWindows, Kind::Words(&["all"]))]),
                    // A profile's name is the rest of the line (it may hold
                    // spaces; `/tb` joins its words). Save takes a new one
                    // as well.
                    ("save", PROFILE),
                    ("load", PROFILE),
                ],
                &[
                    opt(T::CommandArgWindow, Kind::Source(Source::Window)),
                    opt(T::CommandArgState, Kind::Words(&["show", "hide", "toggle"])),
                ],
            ),
        )],
        T::CommandAboutTb,
    ),
    eden(
        &["hero"],
        &[
            req(
                T::CommandArgOrder,
                Kind::Words(&["avoid", "guard", "attack", "target"]),
            ),
            opt(T::CommandArgHero, Kind::Source(Source::PartyHero)),
            opt(T::CommandArgSilent, Kind::Words(&["silent"])),
        ],
        T::CommandAboutHero,
    ),
    eden(
        &["addhero"],
        &[req(T::CommandArgHero, Kind::Source(Source::Hero))],
        T::CommandAboutAddHero,
    ),
    eden(
        &["addhenchman"],
        &[req(T::CommandArgHenchman, Kind::Source(Source::Henchman))],
        T::CommandAboutAddHenchman,
    ),
    eden(
        &["disableheroskill"],
        &[
            req(T::CommandArgHero, HERO_PLACE),
            req(T::CommandArgSlot, Kind::Number(1, 8)),
            opt(T::CommandArgState, Kind::Words(&["1", "0"])),
        ],
        T::CommandAboutDisableHeroSkill,
    ),
    eden(
        &["useskill"],
        &[req(
            T::CommandArgSlot,
            Kind::WordsOr(
                &["stop", "off"],
                &Kind::Number(0, crate::qol::use_skill::MAX_SLOT),
            ),
        )],
        T::CommandAboutUseSkill,
    ),
    eden(
        &["dropbuff"],
        &[req(T::CommandArgSkill, ANY)],
        T::CommandAboutDropBuff,
    ),
    eden(
        &["load"],
        &[
            req(T::CommandArgBuild, Kind::Source(Source::Build)),
            opt(T::CommandArgHero, LOAD_PLACE),
        ],
        T::CommandAboutLoad,
    ),
    eden(
        &["pingbuild"],
        &[rest(T::CommandArgBuild, Kind::Source(Source::Build))],
        T::CommandAboutPingBuild,
    ),
    eden(
        &["pingitem"],
        &[req(
            T::CommandArgItem,
            Kind::Words(&[
                "weapon", "offhand", "shield", "weapons", "head", "chest", "gloves", "hands",
                "legs", "boots", "feet", "armor", "costume",
            ]),
        )],
        T::CommandAboutPingItem,
    ),
    eden(
        &["dropitem"],
        &[
            req(T::CommandArgModel, FROM_ONE),
            opt(T::CommandArgAmount, Kind::Number(1, COUNT_MAX)),
        ],
        T::CommandAboutDropItem,
    ),
    eden(&["withdraw"], AMOUNT_OF_ITEMS, T::CommandAboutWithdraw),
    eden(&["deposit"], AMOUNT_OF_ITEMS, T::CommandAboutDeposit),
    eden(
        &["pc"],
        &[req(T::CommandArgItem, Kind::Text)],
        T::CommandAboutPc,
    ),
    eden(
        &[crate::armory::ARMORY_COMMAND],
        &[
            req(
                T::CommandArgPiece,
                Kind::WordsOr(
                    &[
                        "reset",
                        "NoHead",
                        "NoChest",
                        "NoGloves",
                        "NoLegs",
                        "NoBoots",
                        "NoRightHand",
                        "NoLeftHand",
                        "NoCostume",
                        "NoCostumeHead",
                    ],
                    &Kind::Source(Source::Piece),
                ),
            ),
            DYE,
            DYE,
            DYE,
            DYE,
        ],
        T::CommandAboutArmory,
    ),
    eden(
        &["target", "tgt"],
        &[req(
            T::CommandArgTarget,
            Kind::Sub(
                &[
                    ("closest", TARGET_NAME),
                    ("ee", &[]),
                    ("hos", &[]),
                    ("vipers", &[]),
                    (
                        "priority",
                        &[opt(T::CommandArgMember, Kind::Source(Source::PartyMember))],
                    ),
                    ("item", TARGET_NAME),
                    ("npc", TARGET_NAME),
                    ("gadget", TARGET_NAME),
                    ("player", TARGET_NAME),
                    ("ally", TARGET_NAME),
                    ("enemy", TARGET_NAME),
                    ("getid", &[]),
                    ("getpos", &[]),
                ],
                &[req(T::CommandArgNameOrId, Kind::Text)],
            ),
        )],
        T::CommandAboutTarget,
    ),
    eden(
        &["reroll"],
        &[req(
            T::CommandArgCharacter,
            Kind::WordsOr(
                &[
                    "warrior",
                    "ranger",
                    "monk",
                    "necromancer",
                    "mesmer",
                    "elementalist",
                    "assassin",
                    "ritualist",
                    "paragon",
                    "dervish",
                ],
                &Kind::Source(Source::Character),
            ),
        )],
        T::CommandAboutReroll,
    ),
    eden(
        &["title", "settitle"],
        &[opt(T::CommandArgTitle, Kind::Source(Source::Title))],
        T::CommandAboutTitle,
    ),
    eden(
        &["hom"],
        &[opt(
            T::CommandArgCharacter,
            Kind::WordsOr(&["me"], &Kind::Text),
        )],
        T::CommandAboutHom,
    ),
    eden(
        &["chat"],
        &[req(
            T::CommandArgChannel,
            Kind::Words(&["all", "guild", "team", "trade", "alliance", "whisper"]),
        )],
        T::CommandAboutChat,
    ),
    eden(
        &["afk"],
        &[opt(T::CommandArgMessage, Kind::Text)],
        T::CommandAboutAfk,
    ),
    eden(
        &[crate::qol::dialog::COMMAND],
        &[req(T::CommandArgDialog, Kind::WordsOr(&["take"], &ANY))],
        T::CommandAboutDialog,
    ),
    eden(
        &["button"],
        &[rest(T::CommandArgLabel, Kind::Text)],
        T::CommandAboutButton,
    ),
    eden(
        &["enter"],
        &[opt(T::CommandArgArea, Kind::Words(&["fow", "uw"]))],
        T::CommandAboutEnter,
    ),
    eden(
        &["custommarker"],
        &[req(
            T::CommandArgPlace,
            Kind::Sub(
                &[("clear", &[])],
                &[req(T::CommandArgX, ANY), req(T::CommandArgY, ANY)],
            ),
        )],
        T::CommandAboutCustomMarker,
    ),
    eden(
        &["litecensus"],
        &[opt(
            T::CommandArgMap,
            Kind::Sub(
                &[("all", &[opt(T::CommandArgAmount, ANY)])],
                &[opt(T::CommandArgMap, ANY)],
            ),
        )],
        T::CommandAboutLiteCensus,
    ),
    eden(
        &["fps"],
        &[opt(
            T::CommandArgNumber,
            Kind::Number(0, crate::options::FRAME_CAP_MAX),
        )],
        T::CommandAboutFps,
    ),
    eden(
        &["resize"],
        &[req(T::CommandArgWidth, ANY), req(T::CommandArgHeight, ANY)],
        T::CommandAboutResize,
    ),
    eden(
        &["volume"],
        &[
            opt(
                T::CommandArgSound,
                Kind::Words(&["master", "music", "background", "effects", "dialog", "ui"]),
            ),
            req(
                T::CommandArgPercent,
                Kind::Number(0, crate::qol::chat_commands::VOLUME_MAX),
            ),
        ],
        T::CommandAboutVolume,
    ),
    Command {
        module: Some(EdenPref::CameraUnlockModule),
        ..eden(
            &["cam", "camera"],
            &[req(
                T::CommandArgAction,
                Kind::Sub(
                    &[
                        ("lock", &[]),
                        ("unlock", &[]),
                        ("fog", &[req(T::CommandArgState, ON_OFF)]),
                        ("speed", CAM_NUMBER),
                        ("distance", CAM_NUMBER),
                    ],
                    &[],
                ),
            )],
            T::CommandAboutCam,
        )
    },
    eden(
        &["weather"],
        &[opt(
            T::CommandArgCondition,
            Kind::Sub(
                &[("auto", &[]), ("off", &[]), ("clear", &[])],
                &[
                    opt(T::CommandArgCondition, Kind::Source(Source::Condition)),
                    opt(T::CommandArgState, Kind::Words(&["on", "off", "toggle"])),
                ],
            ),
        )],
        T::CommandAboutWeather,
    ),
    eden(
        &["climate"],
        &[opt(
            T::CommandArgClimate,
            Kind::Words(&[
                "auto",
                "off",
                "temperate",
                "arid",
                "desertous",
                "tropical",
                "mountainous",
                "volcanic",
            ]),
        )],
        T::CommandAboutClimate,
    ),
    eden(
        &["pref"],
        &[
            req(
                T::CommandArgPreference,
                Kind::WordsOr(&["list"], &Kind::Source(Source::Preference)),
            ),
            opt(T::CommandArgValue, ANY),
        ],
        T::CommandAboutPref,
    ),
    eden(
        &["config"],
        &[req(
            T::CommandArgAction,
            Kind::Sub(
                &[
                    ("set", KEY_VALUE),
                    ("get", KEY_ONLY),
                    ("toggle", KEY_VALUE),
                    ("load", KEY_ONLY),
                ],
                &[],
            ),
        )],
        T::CommandAboutConfig,
    ),
    eden(
        &[crate::qol::config_cmd::TB_SETTING],
        &[KEY, opt(T::CommandArgValue, Kind::Text)],
        T::CommandAboutTbSetting,
    ),
    eden(
        &["transmo"],
        &[opt(
            T::CommandArgLook,
            Kind::Sub(
                &[
                    ("add", &[]),
                    (
                        "model",
                        &[
                            req(T::CommandArgNpc, ANY),
                            req(T::CommandArgFileId, ANY),
                            req(T::CommandArgFile, ANY),
                            req(T::CommandArgFlags, ANY),
                            SIZE,
                        ],
                    ),
                ],
                &[opt(T::CommandArgLook, LOOK), SIZE],
            ),
        )],
        T::CommandAboutTransmo,
    ),
    eden(
        &["transmotarget"],
        &[req(T::CommandArgLook, LOOK), SIZE],
        T::CommandAboutTransmoTarget,
    ),
    eden(
        &["transmoparty"],
        &[opt(T::CommandArgLook, LOOK), SIZE],
        T::CommandAboutTransmoParty,
    ),
    eden(
        &["transmoagent"],
        &[
            req(T::CommandArgAgent, ANY),
            req(T::CommandArgLook, LOOK),
            SIZE,
        ],
        T::CommandAboutTransmoAgent,
    ),
    eden(&["scwiki"], WORDS, T::CommandAboutScWiki),
    client(
        &[crate::chat::compose::WIKI_TOKEN],
        WORDS,
        T::CommandAboutWiki,
    ),
    client(
        &[crate::chat::compose::REPORT_TOKEN],
        &[],
        T::CommandAboutReport,
    ),
    client(&crate::chat::compose::HELP_TOKENS, &[], T::CommandAboutHelp),
    server(&["age"], &[], T::CommandAboutAge),
    server(&["deaths"], &[], T::CommandAboutDeaths),
    server(&["health", "hp"], &[], T::CommandAboutHealth),
    server(&["favor"], &[], T::CommandAboutFavor),
    server(&["ip"], &[], T::CommandAboutIp),
    server(&["invite"], CHARACTER, T::CommandAboutInvite),
    server(&["kick", "uninvite"], CHARACTER, T::CommandAboutKick),
    server(&["resign", "giveup"], &[], T::CommandAboutResign),
    server(&["stuck"], &[], T::CommandAboutStuck),
    server(
        &["namepet", "petname"],
        &[opt(T::CommandArgName, Kind::Text)],
        T::CommandAboutNamePet,
    ),
    server(&["bonus"], &[], T::CommandAboutBonus),
    server(&["bonusitems", "preorder"], &[], T::CommandAboutBonusItems),
    server(&["special"], &[], T::CommandAboutSpecial),
    server(
        &["roll"],
        &[req(T::CommandArgSides, Kind::Number(2, 100))],
        T::CommandAboutRoll,
    ),
    server(&["a"], MESSAGE, T::CommandAboutA),
    server(&["ally"], MESSAGE, T::CommandAboutAlly),
    server(&["g"], MESSAGE, T::CommandAboutG),
    server(&["p"], MESSAGE, T::CommandAboutP),
    server(&["trade", "tr"], MESSAGE, T::CommandAboutTrade),
    server(
        &["whisper", "w", "t", "tell"],
        &[req(T::CommandArgCharacterMessage, Kind::Text)],
        T::CommandAboutWhisper,
    ),
    emote(&["agree"]),
    emote(&["aion", "wings"]),
    emote(&["attention"]),
    emote(&["beckon"]),
    emote(&["beg"]),
    emote(&["boo", "scare"]),
    emote(&["bored"]),
    emote(&["bow"]),
    emote(&["bowhead", "head"]),
    emote(&["catchbreath", "breath"]),
    emote(&["cheer"]),
    emote(&["clap"]),
    emote(&["congrats"]),
    emote(&["cough"]),
    emote(&["dance"]),
    emote(&["dancenew"]),
    emote(&["doh"]),
    emote(&["doubletake"]),
    emote(&["drums", "drum"]),
    emote(&["excited"]),
    command(
        Side::Emote,
        &["fame", "rank"],
        &[opt(T::CommandArgNumber, Kind::Number(1, 5))],
        T::CommandAboutFame,
    ),
    emote(&["fistshake"]),
    emote(&["flex"]),
    emote(&["flute"]),
    emote(&["goteam", "encourage"]),
    command(
        Side::Emote,
        &["guild", "ladder", "champion"],
        NUMBER,
        T::CommandAboutGuild,
    ),
    emote(&["guitar", "airguitar"]),
    emote(&["helpme"]),
    emote(&["highfive", "five"]),
    emote(&["jump"]),
    emote(&["kneel"]),
    emote(&["laugh"]),
    emote(&["moan"]),
    emote(&["no"]),
    emote(&["paper"]),
    emote(&["pickme"]),
    emote(&["point"]),
    emote(&["ponder"]),
    emote(&["pout"]),
    emote(&["ready"]),
    emote(&["roar"]),
    emote(&["rock"]),
    emote(&["salute"]),
    emote(&["scissors", "scis"]),
    emote(&["scratch"]),
    emote(&["shoo"]),
    emote(&["sigh"]),
    emote(&["sit"]),
    emote(&["sorry"]),
    emote(&["stand"]),
    emote(&["taunt", "rude"]),
    emote(&["violin"]),
    emote(&["wave"]),
    emote(&["yawn"]),
    emote(&["yes"]),
    command(
        Side::Emote,
        &["zaishen", "zrank"],
        NUMBER,
        T::CommandAboutZaishen,
    ),
];

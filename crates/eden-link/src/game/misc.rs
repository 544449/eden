//! The `Misc` family, link by link, to its feeds.

use super::{
    CharacterMisc, CharacterSignal, Feeds, ItemMessage, JournalHandling, KindEvent, MapMessage,
    MiscMessage, PartyEvent, PartyMessage, WordList,
};

impl Feeds {
    /// The `Misc` family: the state it sets, then the feed of the kind of
    /// message it is, else the guild feed or a trace.
    #[allow(clippy::too_many_lines, reason = "a table, an arm per message")]
    pub(super) fn misc(&mut self, misc: MiscMessage, value: &mut Option<u32>) -> JournalHandling {
        match misc {
            // GWToolbox's Vanquish widget
            // (`GetFoesKilled` / `GetFoesToKill`).
            MiscMessage::VanquishStatus { killed, active } => {
                self.vanquish = (killed, active);
                *value = Some(active);
                JournalHandling::Handled
            }

            // `444`: the district list's travel wait ends on it
            // (`MapMessage::PartyError`); still traced as an error.
            MiscMessage::PartyError { code } => {
                tracing::warn!(code, "StoC 444 party error");
                self.map_events.push(MapMessage::PartyError { code });
                // Its text goes to the chat.
                self.item_events.push(ItemMessage::PartyBattle(misc));
                JournalHandling::Handled
            }

            // `271` / `272`, a map prop's colour and team, for the
            // map's props.
            MiscMessage::PropColor { tag, color } => {
                self.map_events.push(MapMessage::PropColor { tag, color });
                JournalHandling::Handled
            }

            // `282`, the guild capture table's
            // entry, for the world map's alliance emblems.
            MiscMessage::GuildCapture {
                mission,
                bytes,
                value,
                name,
                tag,
                tail,
            } => {
                self.map_events.push(MapMessage::Capture {
                    mission,
                    bytes,
                    value,
                    name,
                    tag,
                    tabard: tail,
                });
                JournalHandling::Handled
            }

            MiscMessage::PropTeam { tag, team } => {
                self.map_events.push(MapMessage::PropTeam { tag, team });
                JournalHandling::Handled
            }

            // `486`: the travel confirm (`maps_hud::travel_warning`); the
            // journal names the party warning.
            MiscMessage::PartyWarning { warning } => {
                tracing::info!(warning, "StoC 486 party warning");
                *value = Some(u32::from(warning));
                self.map_events.push(MapMessage::PartyWarning { warning });
                JournalHandling::Handled
            }

            // `181 Prefs`: the character's preference blob (the
            // Options model's import and the base of `CtoS 0x45`).
            MiscMessage::Character(CharacterMisc::Prefs { bytes }) => {
                self.char_prefs = Some(bytes);
                JournalHandling::Handled
            }

            // The NPC service messages: the merchant window's feed,
            // with the inventory's; and
            // `172 ObserverViewpointAgent`, the observer's camera agent;
            // the score messages (`191` / `193` / `194`), the Score
            // Chart's history.
            MiscMessage::Character(c)
                if c.is_service()
                    || c.is_score()
                    // `48`–`50`: the Hero window's account page.
                    || matches!(
                        c,
                        CharacterMisc::ViewpointAgent { .. }
                            // `173 ObserverViewpointMarker`, the camera on a
                            // mission-map marker.
                            | CharacterMisc::ViewpointMarker { .. }
                            // `170`: the party windows' team agents.
                            | CharacterMisc::TeamDisplay { .. }
                            | CharacterMisc::AcctNameData { .. }
                            | CharacterMisc::AcctName { .. }
                            | CharacterMisc::AcctStats { .. }
                            // `107`, the Alcohol widget;
                            // `108`, the Pcons window's dungeon completion.
                            | CharacterMisc::Intoxication { .. }
                            | CharacterMisc::DungeonReward { .. }
                            // `113`, the instance's henchmen (the
                            // Party Search window's page).
                            | CharacterMisc::HenchmanAgent { .. }
                            // `61`, the Game view's
                            // banner.
                            | CharacterMisc::Banner { .. }
                            // `51`, the Announcement window.
                            | CharacterMisc::Announcement { .. }
                            // `122` / `123`, the
                            // Hint window.
                            | CharacterMisc::Hint { .. }
                            | CharacterMisc::HintCancel { .. }
                            // `253`, the report window.
                            | CharacterMisc::VoteBegin { .. }
                            // `176`, a player's party size
                            // (the Party Search window's local rows).
                            | CharacterMisc::PartyInfo { .. }
                            // `177`, a player's
                            // character-client party (the consider
                            // colour's party size).
                            | CharacterMisc::PlayerParty { .. }
                            // `178` / `179` / `180`, the party
                            // window's pets and their names.
                            | CharacterMisc::PetAdd { .. }
                            | CharacterMisc::PetRemove { .. }
                            | CharacterMisc::PetRename { .. }
                            // `212`–`216`, the
                            // Signet of Capture dialog.
                            | CharacterMisc::Signal(
                                CharacterSignal::SkillCaptureBegin
                                    | CharacterSignal::SkillCaptureCancel
                            )
                            | CharacterMisc::Words {
                                list: WordList::SkillCaptureSkillList
                                    | WordList::SkillCaptureBossList,
                                ..
                            }
                            | CharacterMisc::SkillCaptureComplete { .. }
                    ) =>
            {
                tracing::debug!(?c, "StoC service message");
                self.item_events.push(ItemMessage::Service(c));
                JournalHandling::Handled
            }

            // `434 Assign`, sent with every map load: whether the player leads
            // the party. `458` says so only when it changes.
            MiscMessage::PartyAssign { flag, .. } => {
                self.party_events
                    .push(PartyEvent::Message(PartyMessage::Leadership {
                        leader: flag,
                    }));
                JournalHandling::Handled
            }
            misc => match kind_of(misc) {
                Ok(kind) => {
                    self.kind_events.push(kind);
                    JournalHandling::Handled
                }
                Err(misc) => match item_of(misc) {
                    Ok(item) => {
                        self.item_events.push(item);
                        JournalHandling::Handled
                    }
                    Err(misc) => self.misc_guild_or_trace(&misc),
                },
            },
        }
    }

    /// The `Misc` family's last link: the guild feed, or a trace.
    pub(super) fn misc_guild_or_trace(&mut self, misc: &MiscMessage) -> JournalHandling {
        // The guild table's feed; still traced (keys redact).
        let guild = if let MiscMessage::Guild(guild) = &misc {
            self.guild_events.push(guild.clone());
            true
        } else {
            false
        };
        if misc.is_error() {
            tracing::warn!(?misc, "StoC error (no consumer)");
        } else {
            tracing::debug!(?misc, "StoC (no consumer)");
        }
        if guild {
            JournalHandling::Handled
        } else {
            JournalHandling::Typed
        }
    }
}

/// The `Misc` family's gadget and character messages for the kind feed; any
/// other message comes back.
#[allow(
    clippy::result_large_err,
    reason = "no error: the message goes on to the next table"
)]
fn kind_of(misc: MiscMessage) -> Result<KindEvent, MiscMessage> {
    Ok(match misc {
        // `277 State`: a gadget's clip, for the
        // agent view (`eden_client::agent_model::gadget`).
        MiscMessage::GadgetState { agent, state } => KindEvent::GadgetState { agent, state },

        // `274` / `276`, a gadget's colour and team
        // messages, for the agent view.
        MiscMessage::GadgetColor { agent, color } => KindEvent::GadgetColor { agent, color },

        MiscMessage::GadgetTeam { agent, team } => KindEvent::GadgetTeam { agent, team },

        // `264 ClassInvisible`, the class's invisible flag, for the select
        // guard (`eden_client::qol::select_guard`).
        MiscMessage::GadgetClassInvisible { class } => KindEvent::GadgetClassInvisible { class },

        // `72 CapeVisUpdate`: a player's cape shown or hidden
        // for the agent view
        // (`eden_client::agent_model::dress::shown_cape`).
        MiscMessage::Character(CharacterMisc::CapeVisible { agent, visible }) => {
            KindEvent::CapeVisible {
                agent,
                visible: visible != 0,
            }
        }

        // `60 BadgeUpdate`, a player's beta-mode badges
        // (`eden_client::qol::beta_modes`).
        MiscMessage::Character(CharacterMisc::BadgeUpdate {
            a,
            values: [set, clear],
        }) => KindEvent::Badges {
            player: u32::from(a),
            set,
            clear,
        },

        // `69`–`71`, the screen shake, for the camera
        // (`eden_client::walk::camera::shake`).
        MiscMessage::Character(CharacterMisc::CameraShake { bits, at }) => {
            KindEvent::CameraShake { bits, at }
        }

        // `174 OverrideClass`, for the agent view
        // (`eden_client::agent_model::class_override`).
        MiscMessage::Character(CharacterMisc::OverrideClass { agent, class }) => {
            KindEvent::ClassOverride { agent, class }
        }
        misc => return Err(misc),
    })
}

/// The `Misc` family's messages that are the item feed's as they stand: `PvP`
/// specs, faction maxima, the observer, team-party, tournament and
/// party-search lists, texts, unlocks, attributes, the item store and the
/// salvage and upgrade sessions. Any other message comes back.
#[allow(
    clippy::too_many_lines,
    clippy::result_large_err,
    reason = "a table, a row per message; what it has no row for goes on"
)]
fn item_of(misc: MiscMessage) -> Result<ItemMessage, MiscMessage> {
    Ok(match misc {
        // No consumer yet: typed, and traced; texts print
        // their length only.
        // `348` / `349`: the inventory feed's (the template dialogs').
        MiscMessage::PvpEquipSpec { inventory, entries } => {
            ItemMessage::PvpEquipSpec { inventory, entries }
        }

        // `234`–`237`: the Hero window's faction maxima (the item feed).
        MiscMessage::FactionMax { faction, max } => ItemMessage::FactionMax { faction, max },

        // `413` / `414`: the observer window's list (the item feed).
        m @ (MiscMessage::ObserveGameEntry(_) | MiscMessage::ObserveGameListFinalize) => match m {
            MiscMessage::ObserveGameEntry(e) => ItemMessage::ObserveGameEntry(e),
            _ => ItemMessage::ObserveGameListFinalize,
        },

        // `428`–`430`: the team-party table (the observed parties' HUD,
        // the item feed).
        m @ (MiscMessage::TeamPartyAccount { .. }
        | MiscMessage::TeamPartyBase { .. }
        | MiscMessage::TeamPartyGuild { .. }) => ItemMessage::TeamParty(m),

        // The auto-tournament catalog and a
        // viewed tournament's parties (the Tournament Information
        // window, the item feed).
        m @ (MiscMessage::AutoTournCatalogBatch { .. }
        | MiscMessage::AutoTournEntry { .. }
        | MiscMessage::AutoTournEntryRemove { .. }
        | MiscMessage::AutoTournEntryReset { .. }
        | MiscMessage::AutoTournParticipate { .. }
        | MiscMessage::AutoTournParticipateStop { .. }
        | MiscMessage::AutoTournParty { .. }
        | MiscMessage::AutoTournPartyFinalize { .. }) => ItemMessage::AutoTourn(m),

        // `476`–`482`, the district's party
        // search table (the Party Search window, the item feed).
        m @ (MiscMessage::SearchParty(_)
        | MiscMessage::SearchPartyClient { .. }
        | MiscMessage::SearchInvitation { .. }
        | MiscMessage::SearchPartyRemove { .. }
        | MiscMessage::SearchPartyCount { .. }
        | MiscMessage::SearchPartyMode { .. }) => ItemMessage::PartySearch(m),

        // `431`, the Objective Timer's
        // `DoACompleteZone` (the item feed); `378`,
        // the buffer shown as the Game view's banner; `379`, as its
        // NotifyText line; `78`, a challenge mission's reward screen.
        m @ (MiscMessage::MissionTextData { .. }
        | MiscMessage::ChallengeMissionReward { .. }
        | MiscMessage::MissionBanner { .. }
        | MiscMessage::MissionBlurb) => ItemMessage::MissionText(m),

        // `435`–`442`, `445`, `470`, `483`, `484`, the guild battle guide
        // and the party's wait (the item feed); the errors are still traced.
        m @ (MiscMessage::BattleListEntry { .. }
        | MiscMessage::BattleListClear
        | MiscMessage::BattleListFinalize
        | MiscMessage::BattleListRemove { .. }
        | MiscMessage::BattleRegisterError { .. }
        | MiscMessage::BattleRegistered
        | MiscMessage::BattleUnregistered
        | MiscMessage::PartyGlobalStateFlags { .. }
        | MiscMessage::RedirectCancelError { .. }
        | MiscMessage::SelectError { .. }
        | MiscMessage::SelectMessage { .. }) => {
            if m.is_error() {
                tracing::warn!(?m, "StoC battle error");
            }
            ItemMessage::PartyBattle(m)
        }

        // `23 UnlockedHero`, the unlock blurb (the item feed).
        m @ MiscMessage::HeroUnlocked { .. } => ItemMessage::Unlock(m),

        // `310`–`312`, the book window (the item feed).
        m @ (MiscMessage::BookEnterMission { .. }
        | MiscMessage::BookOpen { .. }
        | MiscMessage::BookPage { .. }) => ItemMessage::Book(m),

        // `472`, GWToolbox's `kPartyDefeated` (the
        // item feed).
        MiscMessage::RedirectOffer => ItemMessage::RedirectOffer,

        // `471`, the Select Mission dialog's list (the item feed).
        MiscMessage::RedirectList { missions, options } => {
            ItemMessage::RedirectList { missions, options }
        }

        // `15` / `28`: the account's feature rows and skill unlocks
        // (the Priest of Balthazar's skill page, the item feed).
        // `340`, a skill tome's use (the tome window).
        m @ (MiscMessage::AccountFeature { .. }
        | MiscMessage::SkillUnlocked { .. }
        | MiscMessage::LearnSkill { .. }) => ItemMessage::Account(m),

        // `314`, an item's custom name (the merchant
        // filters, the item feed).
        MiscMessage::ItemCustomize { item, name } => ItemMessage::ItemCustomize { item, name },

        // `53`: the agent view's attack timing (`CastFeed`), carried
        // with the item stream as the HUD takes it.
        MiscMessage::Character(CharacterMisc::AttackInterval { agent, bits }) => {
            ItemMessage::AttackInterval { agent, bits }
        }

        // `56`–`59`, the agents' attributes and points
        // (the attribute manager), for the Skills and Attributes window;
        // `55 AttribInit` (the state's first points);
        // `54 AttribAck` (the pending change's sequence comes back)
        // and `248 UnreportAgent`.
        MiscMessage::Character(
            attrib @ (CharacterMisc::AttribPoints { .. }
            | CharacterMisc::AttribAck { .. }
            | CharacterMisc::UnreportAgent { .. }
            | CharacterMisc::AttribInit { .. }
            | CharacterMisc::Attribs { .. }
            | CharacterMisc::AttribUpdate { .. }),
        ) => ItemMessage::Attrib(attrib),

        // `346 GAME_SMSG_ITEM_SET_PROFESSION`.
        MiscMessage::ItemProfession { item, profession } => {
            ItemMessage::Profession { item, profession }
        }

        MiscMessage::PvpItemReady { item, old } => ItemMessage::PvpItemReady { item, old },

        // `359`: the salvage session's (the game view answers `121`).
        MiscMessage::SalvageRemove { slot } => ItemMessage::SalvageRemove { slot },

        // `361`–`363`: the upgrade session's (the game view answers
        // `362` with `127`, opens the window on `361`, closes it on
        // `363`).
        MiscMessage::UpgradeAdd { a, b } => ItemMessage::UpgradeAdd { a, b },

        MiscMessage::UpgradeBegin { a, b, words } => ItemMessage::UpgradeBegin { a, b, words },

        MiscMessage::UpgradeCancel => ItemMessage::UpgradeCancel,
        misc => return Err(misc),
    })
}

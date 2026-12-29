//! GWToolbox's `/withdraw` and `/deposit` (`ChatCommands.cpp`
//! `CmdGoldItemCommand` 1756-1783) over Eden's gold transfer (`CtoS 124`, the
//! storage window's own send) and storage moves (`CtoS 114` / `117`, the
//! Ctrl+click path), `eden_client::qol::gold_move`.
//!
//! The player's own typed command: nothing is sent otherwise. GWCA's
//! `CanAccessXunlaiChest` gates the gold; the item half sends only in an
//! outpost (GWCA's `OnMoveItem_UIMessage` refuses storage moves elsewhere,
//! `ItemMgr.cpp` 922-926).
//!
//! Source: GWToolbox++ (MIT) / GWCA. Both gates
//! are GWCA code with no client counterpart (the client opens storage on the
//! server's chest interaction, ungated; `qol::gold_move`'s notes).

use eden_client::agent_text::filter::MissionMap;
use eden_client::chat::CommType;
use eden_client::eden_text::{EdenText, template};
use eden_client::qol::QolPrefs;
use eden_client::qol::gold_move::{self, GoldItemArg};

use super::WorldUi;

impl WorldUi {
    /// `CmdWithdraw` (`withdraw`) or `CmdDeposit`.
    pub(super) fn cmd_gold(&mut self, arg: Option<GoldItemArg>, withdraw: bool) {
        let Some(arg) = arg else {
            self.gold_syntax_line(if withdraw {
                EdenText::CmdWithdrawSyntax
            } else {
                EdenText::CmdDepositSyntax
            });
            return;
        };
        let outpost = self.name_context.map == Some(MissionMap::Outpost);
        let access = gold_move::can_access_storage(
            outpost,
            self.gold_pre_searing(),
            self.qol_melandrus_accord(),
        );
        let prefs = QolPrefs::from_prefs(self.options.prefs()).storage;
        let material_max = self.storage_sizing(u16::MAX).material_max;
        let host = &self.inventory_host;
        let Some(inv) = host.player_inventory() else {
            return;
        };
        let orders = match arg {
            GoldItemArg::Gold(amount) => {
                if !access {
                    tracing::debug!("/withdraw /deposit: no storage access here");
                    return;
                }
                let totals = (inv.gold, inv.gold_account);
                let after = if withdraw {
                    gold_move::withdraw(amount, totals)
                } else {
                    gold_move::deposit(amount, totals)
                };
                after
                    .map(gold_move::transfer)
                    .into_iter()
                    .collect::<Vec<_>>()
            }
            GoldItemArg::Items { quantity, models } => {
                if !outpost {
                    tracing::debug!("/withdraw /deposit: items move in an outpost only");
                    return;
                }
                let lookup = |i: u32| host.item(i);
                if withdraw {
                    gold_move::refill_up_to(
                        (quantity, &models),
                        inv,
                        &lookup,
                        (prefs, material_max),
                    )
                } else {
                    let pane = (host.open_storage_pane(), prefs);
                    gold_move::store_items((quantity, &models), inv, &lookup, pane, material_max)
                }
            }
        };
        if !orders.is_empty() {
            tracing::info!(
                orders = orders.len(),
                withdraw,
                "/withdraw /deposit: CtoS 124 / 114 / 117 sent"
            );
        }
        self.inventory_host.push_orders(orders);
    }

    /// `CmdReapplyTitle` (`eden_client::qol::title_cmd`): the
    /// typed title, else the map's, else `default_title_id`; the active title
    /// removed (`CtoS 89`) then the new one set (`CtoS 88`).
    #[allow(clippy::option_option, reason = "no title / clear / a title")]
    pub(super) fn cmd_title(&mut self, arg: Option<Option<u32>>) {
        use eden_client::qol::title_cmd;
        let typed = match arg {
            Some(None) => {
                self.gold_syntax_line(EdenText::CmdTitleSyntax);
                return;
            }
            Some(Some(t)) => Some(t),
            None => None,
        };
        let controlled = self.party_host.controlled();
        let mission = self.alcohol.mission();
        let map_ready = mission.is_some() && controlled.is_some();
        let map_title = mission.and_then(|m| {
            let missions = self
                .daily
                .missions
                .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
            let area = u16::try_from(m)
                .ok()
                .and_then(|id| Some((missions.region(id)?, missions.continent(id)?)));
            title_cmd::title_for_map(m, area)
        });
        let me = controlled
            .and_then(|a| self.party_host.player_of(a))
            .and_then(|p| u16::try_from(p).ok());
        let current = self.titles.active_title(me);
        let default = self.options.prefs().get(eden_client::options::PrefId::Eden(
            eden_client::options::EdenPref::TitleCommandDefault,
        ));
        let Some(plan) = title_cmd::plan(typed, default, (map_ready, map_title), current) else {
            return;
        };
        if plan.remove {
            tracing::info!("/title: the active title removed (CtoS 89)");
            self.requests.push(super::WorldRequest::game(
                eden_client::game_order::GameOrder::SetTitleNone,
            ));
        }
        if let Some(title) = plan.set {
            tracing::info!(title, "/title: title set (CtoS 88)");
            self.requests.push(super::WorldRequest::game(
                eden_client::game_order::GameOrder::SetTitle { title },
            ));
        }
        if let Some(bad) = plan.invalid {
            let language = self.chat_language();
            let line =
                template(EdenText::CmdTitleInvalid, language).replace("%num1%", &bad.to_string());
            self.chat.system_text(CommType::Global.wire(), &line);
        }
    }

    /// `IsPreSearing` for the map shown (the mission table's region).
    pub(super) fn gold_pre_searing(&mut self) -> bool {
        let mission = self.alcohol.mission();
        let missions = self
            .daily
            .missions
            .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
        let region = mission
            .and_then(|m| u16::try_from(m).ok())
            .and_then(|m| missions.region(m));
        eden_client::daily_quests::is_pre_searing(region)
    }

    /// GWToolbox's `Log::Error("Incorrect syntax:\n%s", syntax)` as a system
    /// line.
    fn gold_syntax_line(&mut self, text: EdenText) {
        let language = self.chat_language();
        self.chat
            .system_text(CommType::Global.wire(), template(text, language));
    }
}

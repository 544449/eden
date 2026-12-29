//! The client's reward screen on the world UI
//! (`eden_ui::game::reward_screen`, rules `eden_client::qol::reward_screen`).
//!
//! - **The callers**: `108 DungeonReward` (the dungeon chest) and `251
//!   VanquishMission`, and a mission's end: `150 MissionReward`, or `152
//!   MissionRewardMedalList` a row and then `151 MissionRewardMedalFinalize`;
//!   and `78 ChallengeMissionReward`. Each is a [`Completion`].
//! - **The sounds** are its model's own ([`RewardScreenHost::take_sounds`]).
//! - **A map change** closes it, and drops rows whose `151` never came.
//! - **The chat**: the screen's lines go to chat channel 10 when the message
//!   comes, whether or not the screen shows.
//! - **GWToolbox's two switches hide the screen only**:
//!   `block_vanquish_complete_popup` (`GameSettings.cpp` 1243 hides the
//!   vanquish popup) and `hide_dungeon_chest_popup` (2336 blocks `108`
//!   itself). Eden never drops `108` (the Pcons window's "off on dungeon" and
//!   the timers read it) and keeps its chat line.
//!
//! Eden-original glue; the rules are the modules named above.

use eden_feeds::wire_release::release_all;
use std::time::Instant;

use eden_client::agent_model::{AgentKind, ModelSound};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::reward_screen::{
    Completion, MAX_ROWS, NOTICE_CHANNEL, RewardRecord, ScreenKind,
};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::{CharacterMisc, ItemMessage, MiscMessage, MissionMessage};
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::reward_screen::{REWARD_MODEL, RewardScreen};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{Resources, Tree};

use super::super::WorldUi;
use eden_figures::ui_viewport_scene::doll_worker::DollBuilt;

use eden_figures::ui_viewport_scene::doll_worker::DollFraming;

use eden_figures::ui_viewport_scene::doll_worker::DollWorker;
use eden_figures::ui_viewport_scene::reward_model::RewardModel;

use eden_figures::ui_viewport_scene::reward_model::Stage;

/// The shot page: the vanquish screen, or the one [`SHOT_ENV`] names.
pub const SHOT_PAGE: &str = "hud_reward_screen";

/// **OURS**, shots only: a mission's end on [`SHOT_PAGE`]: `medal1`, `medal3`,
/// `medal3hard`, `bonus` or `challenge`.
const SHOT_ENV: &str = "EDEN_UI_SHOT_REWARD";

/// **OURS**, shots only: the seconds into its sequence the model stands at on
/// [`SHOT_PAGE`] (3 without it, at most 60).
const SHOT_AT_ENV: &str = "EDEN_UI_SHOT_REWARD_AT";

/// The screen and what it waits on.
#[derive(Debug, Default)]
pub(crate) struct RewardScreenHost {
    shown: Option<RewardScreen>,
    /// Completions since the last frame.
    pending: Vec<Completion>,
    /// `152`'s rows, until their `151`.
    rows: Vec<RewardRecord>,
    /// Another map loaded: the shown screen goes at the next frame.
    map_closed: bool,
    /// The last frame's time.
    last_tick: Option<Instant>,
    /// The shown screen's coded lines.
    wires: Vec<WireHandle>,
    /// The shot page is shown ([`SHOT_PAGE`]).
    shot: bool,
    /// The model the last message asked for (taken by
    /// [`Self::feed`]).
    model_ask: Option<ScreenKind>,
    /// The model asked of the worker or shown, until it closes.
    asked: Option<ScreenKind>,
    /// The arrived model's sequence length, for the screen's timer (taken by
    /// the next frame).
    model_arrived: Option<f32>,
    /// The shown model ([`REWARD_MODEL`]'s scene).
    model: Option<RewardModel>,
    /// The screen draws its model (the frame side's, for [`Self::feed`]).
    model_up: bool,
    /// The screen's aspect, `w / h` (its frame's).
    aspect: f32,
}

impl WorldUi {
    /// One item message: `108`'s dungeon chest, `78`'s challenge, `150`'s
    /// mission without medals, `152`'s rows and `151`'s medal.
    pub(in crate::world_ui) fn reward_screen_item(&mut self, m: &ItemMessage) {
        match m {
            ItemMessage::Service(CharacterMisc::DungeonReward { values }) => {
                tracing::info!("StoC 108 dungeon reward: the reward screen");
                self.reward_screen_completion(Completion::dungeon(*values));
            }
            ItemMessage::MissionText(MiscMessage::ChallengeMissionReward { values }) => {
                tracing::info!("StoC 78 challenge reward: the reward screen");
                self.reward_screen_completion(Completion::challenge(*values));
            }
            ItemMessage::Mission(MissionMessage::MissionReward { a, b, c, d, e }) => {
                tracing::info!(a, b, "StoC 150 mission reward: the reward screen");
                let hard = self.party_host.hard_mode();
                let end = Completion::mission_parts([*a, *b, *c, *d, *e], hard);
                self.reward_screen_completion(end);
            }
            ItemMessage::Mission(MissionMessage::MedalList { medal, values }) => {
                let rows = &mut self.hud.reward_screen.rows;
                if rows.len() < MAX_ROWS {
                    rows.push(RewardRecord {
                        medal: u32::from(*medal),
                        values: *values,
                    });
                }
            }
            ItemMessage::Mission(MissionMessage::MedalFinalize { medal, notes }) => {
                let rows = std::mem::take(&mut self.hud.reward_screen.rows);
                tracing::info!(medal, rows = rows.len(), "StoC 151 mission medal");
                let mission = self.alcohol.mission().and_then(|m| u16::try_from(m).ok());
                let names = &eden_base::game_tables::exe_tables().0;
                let continent = mission.and_then(|m| names.continent(m)).unwrap_or(0);
                self.reward_screen_completion(Completion::medal(
                    u32::from(*medal),
                    (continent, self.party_host.hard_mode()),
                    notes.0.clone(),
                    rows,
                    mission.and_then(|m| names.name_id(m)),
                ));
            }
            _ => {}
        }
    }

    /// The shown model's sounds since the last call, for the world's audio.
    pub fn take_reward_sounds(&mut self) -> Vec<ModelSound> {
        self.hud.reward_screen.take_sounds()
    }

    /// `251 VanquishMission`'s two values.
    pub fn reward_screen_vanquish(&mut self, a: u32, b: u32) {
        tracing::info!("StoC 251 vanquish: the reward screen");
        self.reward_screen_completion(Completion::vanquish(a, b));
    }

    /// A completion: its chat lines now; the screen at the next frame
    /// unless its GWToolbox switch is on.
    fn reward_screen_completion(&mut self, c: Completion) {
        for line in c.chat_lines() {
            self.chat.system_line(NOTICE_CHANNEL, line);
        }
        let pref = match c.kind {
            ScreenKind::Vanquish => Some(EdenPref::BlockVanquishCompletePopup),
            ScreenKind::Mission => Some(EdenPref::HideDungeonChestPopup),
            // GWToolbox hides neither of a mission's, nor a challenge's.
            ScreenKind::MissionEnd(_) | ScreenKind::Quest => None,
        };
        if pref.is_some_and(|pref| self.options.prefs().get(PrefId::Eden(pref)) != 0) {
            tracing::info!(?c.kind, "reward screen hidden (GWToolbox's switch)");
            return;
        }
        self.hud.reward_screen.pending.push(c);
    }

    /// Each frame: the asked screens, then the shown one's timers and
    /// layout.
    pub fn reward_screen_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let host = &mut self.hud.reward_screen;
        let now = Instant::now();
        let dt = host
            .last_tick
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        host.close_for_map(tree);
        for c in std::mem::take(&mut host.pending) {
            host.show(tree, service, &c);
        }
        host.start_model(tree, None);
        host.advance(tree, res, service, dt);
        host.note_model(tree);
    }

    /// The shot page's screen (`shot_names`, each pass): opened once, laid
    /// out each pass; no timers run.
    pub fn reward_screen_shot(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let host = &mut self.hud.reward_screen;
        if !host.shot {
            return;
        }
        if host.shown.is_none() {
            let name = std::env::var(SHOT_ENV).ok();
            host.show(tree, service, &shot_completion(name.as_deref()));
            let lines = host.shown.as_ref().map(RewardScreen::children);
            for f in lines.into_iter().flatten().flatten() {
                tree.set_opacity(f, 1.0);
            }
            // The model's slot from the first pass (its
            // scene arrives at this pass's feed, before the render).
            host.start_model(tree, Some(SHOT_MODEL_SECONDS));
        }
        if let Some(s) = host.shown.as_ref() {
            s.layout(tree, res);
        }
        host.note_model(tree);
    }
}

/// **OURS**: the shot's model holds this long (a shot runs no timers).
const SHOT_MODEL_SECONDS: f32 = 3600.0;

/// **OURS**: the shot's model's moment ([`SHOT_AT_ENV`]), in seconds.
fn shot_model_at() -> f32 {
    std::env::var(SHOT_AT_ENV)
        .ok()
        .and_then(|at| at.parse::<f32>().ok())
        .unwrap_or(3.0)
        .clamp(0.0, 60.0)
}

/// **OURS**: the screen the shot page shows for [`SHOT_ENV`]'s `name`, with
/// values of its own.
fn shot_completion(name: Option<&str>) -> Completion {
    let medal = |medal: u32, hard: bool| {
        let rows = (1..=medal).map(|medal| RewardRecord {
            medal,
            values: [medal.saturating_mul(1000), medal, medal.saturating_mul(100)],
        });
        // "Your party completed the mission.", coded.
        let notes = vec![0x5d3];
        Completion::medal(medal, (2, hard), notes, rows.collect(), None)
    };
    match name {
        Some("medal1") => medal(1, false),
        Some("medal3") => medal(3, false),
        Some("medal3hard") => medal(3, true),
        Some("bonus") => Completion::mission_parts([1, 3, 1000, 100, 1], false),
        Some("challenge") => Completion::challenge([1000, 200, 3]),
        _ => Completion::vanquish(4500, 1200),
    }
}

impl RewardScreenHost {
    /// The arrived model starts on the shown screen (the screen's timer runs
    /// from now), or `shot`'s length in a shot; with no screen it is let go.
    fn start_model(&mut self, tree: &mut Tree, shot: Option<f32>) {
        let Some(seconds) = shot.or_else(|| self.model_arrived.take()) else {
            return;
        };
        if let Some(s) = self.shown.as_mut() {
            s.start_model(tree, seconds);
        }
    }

    /// The model's sounds since the last call.
    fn take_sounds(&mut self) -> Vec<ModelSound> {
        self.model
            .as_mut()
            .map_or_default(|model| std::mem::take(&mut model.sounds))
    }

    /// Another map loaded: the screen goes, with what was still to show and
    /// the rows still without their `151`.
    pub(super) fn map_loaded(&mut self) {
        self.pending.clear();
        self.rows.clear();
        self.map_closed = true;
    }

    /// The shown screen removed after [`Self::map_loaded`]; its model goes
    /// at the next feed.
    fn close_for_map(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.map_closed)
            && let Some(s) = self.shown.take()
        {
            s.close(tree);
            self.model_ask = None;
        }
    }

    /// The renderer was lost with the model's scene: a model on its way or
    /// shown is asked for again, and plays from its start.
    pub(super) fn new_renderer(&mut self) {
        self.model = None;
        self.model_arrived = None;
        self.model_ask = self.model_ask.or(self.asked.take());
    }

    /// What [`Self::feed`] reads of the frame: the model drawn, and the
    /// screen's aspect.
    fn note_model(&mut self, tree: &Tree) {
        self.model_up = self.shown.as_ref().is_some_and(RewardScreen::model_up);
        if let Some(r) = self
            .shown
            .as_ref()
            .and_then(|s| tree.rect(s.frame))
            .filter(|r| r.w > 0.0 && r.h > 0.0)
        {
            self.aspect = r.w / r.h;
        }
    }

    /// Each frame (`WorldUi::feed_viewports`): a message's model is asked of
    /// the dolls' worker (the old model closes first) and shown when it
    /// arrives, its length then starting the screen's timer; it animates while
    /// the screen draws it and goes when the timer ends or with the screen.
    ///
    /// # Errors
    ///
    /// A GPU condition building or showing the scene.
    pub(crate) fn feed(
        &mut self,
        viewports: &mut UiViewports,
        worker: &mut DollWorker,
    ) -> Result<(), eden_render::RenderError> {
        if let Some(kind) = self.model_ask.take() {
            self.asked = Some(kind);
            self.model = None;
            self.model_arrived = None;
            RewardModel::close(viewports, Stage::Reward);
            let key = AgentKind::Npc {
                model_file_id: kind.model(),
            };
            worker.request(
                viewports,
                REWARD_MODEL,
                key,
                DollFraming::Reward {
                    sequence: kind.sequence(),
                },
            );
        }
        if let Some(arrival) = worker.take(REWARD_MODEL) {
            match arrival.built? {
                DollBuilt::Reward(built) if self.shown.is_some() => {
                    let (mut model, seconds) = RewardModel::show(viewports, built);
                    if self.shot {
                        // In small steps, as frames move it.
                        let (mut at, end) = (0.0, shot_model_at());
                        while at < end {
                            model.step(viewports, self.aspect, 1.0 / 30.0);
                            at += 1.0 / 30.0;
                        }
                    }
                    if let Some(seconds) = seconds {
                        self.model = Some(model);
                        self.model_arrived = Some(seconds);
                    } else {
                        self.asked = None;
                        tracing::warn!("reward screen: the model has no sequence");
                        RewardModel::close(viewports, Stage::Reward);
                    }
                }
                _ => self.asked = None,
            }
        }
        // Closed: the timer ran, or the screen went (a start still pending
        // keeps it).
        if self.model.is_some() && !self.model_up && self.model_arrived.is_none() {
            self.model = None;
            self.asked = None;
            RewardModel::close(viewports, Stage::Reward);
        }
        if let Some(model) = self.model.as_mut() {
            model.animate(viewports, self.aspect);
        }
        Ok(())
    }

    /// The screen (made when absent) takes the completion: its lines replaced,
    /// and its model asked for ([`Self::feed`]).
    fn show(&mut self, tree: &mut Tree, service: &mut StringService, c: &Completion) {
        let mut line = |units: Option<Vec<u16>>| -> Option<LabelText> {
            let wire = eden_client::agent_text::names::wire_name(&units?)?;
            let h = service.submit_wire(wire);
            self.wires.push(h);
            Some(LabelText::Client(TextSlot::new(StringKey::Wire(h))))
        };
        let notes = line(c.notes.clone());
        let rewards = line(c.blurb());
        let screen = self.shown.get_or_insert_with(|| {
            let root = tree.root();
            RewardScreen::open(tree, root)
        });
        // The model comes when built: down until then (the old one closes).
        screen.show(tree, None, notes, rewards);
        self.model_ask = Some(c.kind);
    }

    /// The timers and the layout; the coded lines let go once the screen
    /// is gone.
    fn advance(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        dt: f32,
    ) {
        if let Some(s) = self.shown.as_mut() {
            if s.advance(tree, dt) {
                s.layout(tree, res);
            } else {
                self.shown = None;
            }
        }
        if self.shown.is_none() {
            release_all(service, self.wires.drain(..));
        }
    }

    /// The shot page's screen laid out again each frame: its lines land
    /// after `shot_names` opened it (a shot runs no timers).
    pub(crate) fn layout_shot(&self, tree: &mut Tree, res: &mut Resources) {
        if let Some(s) = self.shown.as_ref().filter(|_| self.shot) {
            s.layout(tree, res);
        }
    }

    /// The shot page asked (opened by `WorldUi::reward_screen_shot`).
    pub(crate) const fn want_shot(&mut self) {
        self.shot = true;
    }

    /// The shot page's screen removed (the page's end); its model goes at
    /// the next feed.
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.shot)
            && let Some(s) = self.shown.take()
        {
            s.close(tree);
            self.model_up = false;
        }
    }

    /// The shown screen (a probe).
    #[cfg(test)]
    pub(super) fn shown(&self) -> Option<&RewardScreen> {
        self.shown.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::ui_strings::StringService;
    use eden_link::game::{CharacterMisc, ItemMessage, MiscMessage, MissionMessage};
    use eden_link::kinds::EncodedText;

    use crate::world_ui::WorldUi;
    use crate::world_ui::test_support::on_1280x800 as tree;
    use eden_ui::game::test_support::stepped_resources as res;

    /// The shot page's rewards line lands after `shot_names` opened the
    /// screen; the next frame lays it out on one line. Fails without
    /// `layout_shot` in `after_input` (width 0, one letter a line).
    #[test]
    fn the_shot_screen_takes_its_line_size_once_it_lands() {
        use std::sync::Arc;

        use eden_client::ui_art::RichText;
        use eden_client::ui_strings::{Landed, UiText};
        use eden_ui::game::test_support;
        use eden_ui::game::widgets::label::Label;

        use eden_feeds::ui_content::Content;

        let mut res = test_support::resources();
        test_support::insert_ascii_faces(&mut res);
        let mut tree = test_support::tree([1280, 800]);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.hud.want_reward_screen_shot();
        ui.reward_screen_shot(&mut tree, &mut res, &mut service);
        let line = ui.hud.reward_screen.shown().and_then(|s| s.children()[1]);
        let line = line.expect("the rewards line");
        let key = tree.control_mut::<Label>(line).and_then(|l| l.text_key());
        let key = key.expect("a client line");
        assert_eq!(tree.rect(line).map(|r| r.w), Some(0.0), "pending");
        let epoch = res.strings().epoch();
        res.strings().land(Landed {
            key,
            epoch,
            result: Ok(Arc::new(UiText::from_rich(RichText::plain(
                "You have earned 4,500 experience and 1,200 gold!",
            )))),
        });
        ui.after_input(&mut tree, &mut res);
        let r = tree.rect(line).expect("laid out");
        assert!(r.w > 200.0 && r.h > 0.0 && r.h < 20.0, "one line: {r:?}");
    }

    fn dungeon() -> ItemMessage {
        ItemMessage::Service(CharacterMisc::DungeonReward {
            values: [1000, 200, 3],
        })
    }

    /// `108` and `251` each open the reward screen with its rewards
    /// line and put the line in the chat; with GWToolbox's switch on, the
    /// screen stays shut and the chat line still comes. Fails when the switch
    /// is not read.
    #[test]
    fn the_callers_open_the_screen_unless_switched_off() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        let lines = |ui: &WorldUi| ui.chat.queued();
        let before = lines(&ui);
        ui.reward_screen_item(&dungeon());
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        let shown = ui
            .hud
            .reward_screen
            .shown()
            .expect("the dungeon chest's screen");
        assert!(shown.children()[1].is_some(), "the rewards line");
        assert_eq!(lines(&ui), before + 1, "its chat line");
        ui.hud.reward_screen.shown = None;
        ui.set_option_pref(PrefId::Eden(EdenPref::HideDungeonChestPopup), 1);
        ui.reward_screen_item(&dungeon());
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        assert!(ui.hud.reward_screen.shown().is_none(), "hidden");
        assert_eq!(lines(&ui), before + 2, "the chat line still comes");
        ui.reward_screen_vanquish(4500, 1200);
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        assert!(ui.hud.reward_screen.shown().is_some(), "the vanquish's");
        ui.hud.reward_screen.shown = None;
        ui.set_option_pref(PrefId::Eden(EdenPref::BlockVanquishCompletePopup), 1);
        ui.reward_screen_vanquish(4500, 1200);
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        assert!(ui.hud.reward_screen.shown().is_none(), "hidden");
        assert_eq!(lines(&ui), before + 4);
    }

    /// `152`'s rows wait for their `151`, which opens the screen with its
    /// notes and one text of rows, and says the notes and a line a row; the
    /// next `151` has none of them. `150` opens it too, whatever GWToolbox's
    /// switches say. A map loaded closes it. Fails when the rows are not taken,
    /// `150` is under the chest's switch, or there is no close.
    #[test]
    fn a_mission_s_end_opens_the_screen_until_the_map_changes() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.set_option_pref(PrefId::Eden(EdenPref::HideDungeonChestPopup), 1);
        let children = |ui: &WorldUi| {
            let shown = ui.hud.reward_screen.shown();
            shown.map(|s| s.children().map(|c| c.is_some()))
        };
        let row = |medal| {
            let values = [1, 2, 3];
            ItemMessage::Mission(MissionMessage::MedalList { medal, values })
        };
        let medal = ItemMessage::Mission(MissionMessage::MedalFinalize {
            medal: 2,
            notes: EncodedText(vec![0x102, 0]),
        });
        let before = ui.chat.queued();
        for m in [row(1), row(2)] {
            ui.reward_screen_item(&m);
        }
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        assert_eq!(children(&ui), None, "rows alone");
        ui.reward_screen_item(&medal);
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        assert_eq!(children(&ui), Some([true, true]));
        assert_eq!(ui.chat.queued(), before + 3, "the notes and two rows");
        ui.reward_screen_item(&medal);
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        assert_eq!(
            children(&ui),
            Some([true, false]),
            "its rows were the first's"
        );
        ui.hud.reward_screen.map_loaded();
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        assert_eq!(children(&ui), None, "another map");
        ui.reward_screen_item(&ItemMessage::Mission(MissionMessage::MissionReward {
            a: 1,
            b: 0,
            c: 1000,
            d: 0,
            e: 1,
        }));
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        assert_eq!(children(&ui), Some([false, true]));
        assert_eq!(ui.chat.queued(), before + 6, "the part and the rewards");
    }

    /// `78` opens the challenge's screen with its rewards and says nothing in
    /// the chat, whatever GWToolbox's chest switch says. Fails when it is under
    /// that switch, or the rewards are logged.
    #[test]
    fn a_challenge_s_reward_opens_the_screen() {
        use eden_client::qol::reward_screen::ScreenKind;
        let mut res = res();
        let mut tree = tree(&res);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.set_option_pref(PrefId::Eden(EdenPref::HideDungeonChestPopup), 1);
        let before = ui.chat.queued();
        let values = [1000, 200, 3];
        let reward = MiscMessage::ChallengeMissionReward { values };
        ui.game_label_item(&ItemMessage::MissionText(reward));
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        let host = &ui.hud.reward_screen;
        let shown = host.shown().expect("the challenge's screen");
        assert_eq!(shown.children().map(|c| c.is_some()), [false, true]);
        assert_eq!(host.model_ask, Some(ScreenKind::Quest));
        assert_eq!(ui.chat.queued(), before);
    }

    /// Rows whose `151` never came go with their map: the next map's medal
    /// has its own only. Fails when the rows are kept.
    #[test]
    fn rows_without_their_medal_go_with_the_map() {
        let mut ui = WorldUi::default();
        let row = ItemMessage::Mission(MissionMessage::MedalList {
            medal: 1,
            values: [1, 2, 3],
        });
        ui.reward_screen_item(&row);
        assert_eq!(ui.hud.reward_screen.rows.len(), 1);
        ui.hud.reward_screen.map_loaded();
        assert_eq!(ui.hud.reward_screen.rows, []);
    }

    /// A message asks for its kind's model (the
    /// vanquish's), the screen draws none until it arrives, and the arrived
    /// length starts the screen's timer on the next frame. Fails on no ask,
    /// the model up before it arrives, or the arrival not starting it.
    #[test]
    fn a_message_asks_its_model_and_the_arrival_starts_it() {
        use eden_client::qol::reward_screen::ScreenKind;
        let mut res = res();
        let mut tree = tree(&res);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.reward_screen_vanquish(4500, 1200);
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        let host = &mut ui.hud.reward_screen;
        assert_eq!(host.model_ask, Some(ScreenKind::Vanquish));
        assert!(!host.model_up, "not built yet");
        host.model_arrived = Some(7.17);
        ui.reward_screen_frame(&mut tree, &mut res, &mut service);
        let host = &ui.hud.reward_screen;
        assert!(host.model_arrived.is_none(), "taken");
        assert!(
            host.shown()
                .is_some_and(eden_ui::game::reward_screen::RewardScreen::model_up)
        );
        assert!(host.model_up);
        assert!((host.aspect - 1280.0 / 800.0).abs() < 1e-4, "the screen's");
    }

    /// The shown model's sounds are handed out once, and go with the model.
    /// Fails when the sounds are copied, not taken.
    #[test]
    fn the_models_sounds_are_taken_once() {
        use eden_client::agent_model::{MODEL_SOUND_FLAGS, ModelSound};

        use eden_figures::ui_viewport_scene::reward_model::RewardModel;

        let mut ui = WorldUi::default();
        assert_eq!(ui.take_reward_sounds(), [], "no model");
        let sound = ModelSound {
            agent_id: 1,
            file: 86_337,
            position: [0.0; 3],
            local: [0.0; 3],
            instance: 1,
            param: 0.0,
            flags: MODEL_SOUND_FLAGS,
        };
        ui.hud.reward_screen.model = Some(RewardModel::with_sounds(vec![sound]));
        assert_eq!(ui.take_reward_sounds(), [sound]);
        assert_eq!(ui.take_reward_sounds(), [], "taken");
    }

    /// A model on its way or shown when the renderer is lost is asked for
    /// again; one that closed is not. Fails if the ask is not kept, or is
    /// kept past the model.
    #[test]
    fn a_new_renderer_asks_the_reward_model_again() {
        use eden_client::qol::reward_screen::ScreenKind;
        let mut host = super::RewardScreenHost {
            asked: Some(ScreenKind::Vanquish),
            model_arrived: Some(7.17),
            ..super::RewardScreenHost::default()
        };
        host.new_renderer();
        assert_eq!(host.model_ask, Some(ScreenKind::Vanquish));
        assert!(host.model_arrived.is_none(), "the lost model's");
        // A newer message's model wins.
        host.asked = Some(ScreenKind::Quest);
        host.new_renderer();
        assert_eq!(host.model_ask, Some(ScreenKind::Vanquish));
        let mut closed = super::RewardScreenHost::default();
        closed.new_renderer();
        assert_eq!(closed.model_ask, None);
    }
}

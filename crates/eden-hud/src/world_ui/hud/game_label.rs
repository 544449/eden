//! The Game view's full-screen label on the world UI
//! (`eden_ui::game::game_label`, rules `eden_client::qol::game_label`).
//!
//! - **The area's name** when a map loads (kMapLoaded: the name context
//!   leaves Loading), the mission label's rule over the maps' mission,
//!   outpost flag and displayed type (`eden_maps::maps_hud::MapsHud::
//!   label_here`); GWToolbox's `block_enter_area_message`
//!   (`EdenPref::BlockEnterAreaMessage`, off) hides it (`GameSettings.cpp`
//!   1229 hides the Game view's label frame at the map load).
//! - **The server's banners**: `StoC 61 Banner` and `378 BannerFinalize` over
//!   `431`'s text buffer, each through the banner label.
//! - A new label replaces the shown one (it fades out over a second).
//!
//! Eden-original glue; the rules are the modules named above.

use eden_feeds::wire_release::release_all;
use std::time::Instant;

use eden_client::agent_text::filter::MissionMap;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::game_label::{self, LabelLine, LabelSpec};
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::{CharacterMisc, ItemMessage, MiscMessage};
use eden_ui::game::game_label::GameLabel;
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{Resources, Tree};

use super::super::WorldUi;

/// The shot page: the area label in the middle of the screen.
pub const SHOT_PAGE: &str = "hud_game_label";

/// The most units `431`'s buffer keeps (Eden's bound: 32 chunks).
const MAX_MISSION_TEXT: usize = 32 * 122;

/// The labels and what they wait on.
#[derive(Debug, Default)]
pub(crate) struct GameLabelHost {
    shown: Option<GameLabel>,
    /// Replaced labels' frames, still fading out.
    leaving: Vec<eden_ui::game::FrameId>,
    /// Labels asked since the last frame.
    pending: Vec<LabelSpec>,
    /// `431`'s mission text buffer.
    mission_text: Vec<u16>,
    /// The map kind at the last frame (a change out of Loading is a map
    /// load).
    last_map: Option<MissionMap>,
    /// The last frame's time.
    last_tick: Option<Instant>,
    /// The exe's mission names (read once).
    missions: Option<MissionNames>,
    /// The shown labels' coded lines.
    wires: Vec<WireHandle>,
    /// The shot page is shown ([`SHOT_PAGE`]).
    shot: bool,
    /// A dropped pack's toast.
    pub(super) pack_toast: eden_feeds::options::lists::PackToast,
}

impl WorldUi {
    /// One item message: `61` and `378` ask a banner; `431` fills the
    /// mission text buffer (as the client's, also read by the timers).
    pub(in crate::world_ui) fn game_label_item(&mut self, m: &ItemMessage) {
        // The reward screen's messages.
        self.reward_screen_item(m);
        // `122` / `123`, the Hint window.
        self.hints_item(m);
        // `51`, the Announcement window.
        self.announcement_item(m);
        // `253`, the report window.
        self.report_item(m);
        // `340` / `28`, the skill tome window.
        self.skill_tome_item(m);
        // `212`–`216`, the Signet of Capture dialog.
        self.hud.skill_capture.item(m);
        let host = &mut self.hud.game_label;
        match m {
            ItemMessage::Service(CharacterMisc::Banner {
                title,
                text,
                flag,
                color,
            }) => {
                tracing::info!("StoC 61 banner: the Game view's label");
                host.pending.push(game_label::banner(
                    &title.0,
                    &text.0,
                    u32::from(*flag),
                    *color,
                ));
            }
            ItemMessage::MissionText(MiscMessage::MissionTextData { text }) => {
                let room = MAX_MISSION_TEXT.saturating_sub(host.mission_text.len());
                host.mission_text
                    .extend(text.0.iter().take_while(|&&u| u != 0).take(room));
            }
            ItemMessage::MissionText(MiscMessage::MissionBanner { style }) => {
                tracing::info!(style, "StoC 378 banner: the Game view's label");
                let text = std::mem::take(&mut host.mission_text);
                host.pending.push(game_label::mission_banner(&text, *style));
            }
            ItemMessage::MissionText(MiscMessage::MissionBlurb) => {
                tracing::info!("StoC 379 blurb: the NotifyText window");
                let text = std::mem::take(&mut host.mission_text);
                self.hud.notify_text.push(text);
            }
            _ => {}
        }
    }

    /// Each frame: the map label at a map load (unless blocked), the
    /// asked banners, and the shown labels' timers and layout. `here`: the
    /// maps' `label_here`.
    pub fn game_label_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        here: Option<(u32, bool, u32)>,
    ) {
        let map = self.name_context.map;
        let blocked = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::BlockEnterAreaMessage))
            != 0;
        let host = &mut self.hud.game_label;
        let loaded = map.is_some_and(|m| m != MissionMap::Loading)
            && host.last_map.is_none_or(|m| m == MissionMap::Loading);
        host.last_map = map;
        if loaded && let Some((mission, outpost, shown)) = here {
            let names = host
                .missions
                .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
            let name = u16::try_from(mission).ok().and_then(|m| names.name_id(m));
            if let Some(spec) = game_label::mission_label(mission, outpost, shown, name) {
                if blocked {
                    tracing::info!(mission, "map label hidden (GWToolbox's switch)");
                } else {
                    host.pending.push(spec);
                }
            }
        }
        let now = Instant::now();
        let dt = host
            .last_tick
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        for spec in std::mem::take(&mut host.pending) {
            host.show(tree, service, spec);
        }
        host.advance(tree, res, service, dt);
        host.pack_toast.frame(tree);
        // The reward screen.
        self.reward_screen_frame(tree, res, service);
        // The Hint window.
        self.hints_frame(tree, res, service);
        // The NotifyText window.
        self.notify_text_frame(tree, res, service);
        // The Book window.
        self.book_frame(tree, res, service);
        // The Announcement window.
        self.announcement_frame(tree, res, service);
        // The agent dialogue panel.
        self.agent_dialogue_frame(tree, res, service);
        // The interaction list.
        self.proximity_frame(tree, res, service);
        // The unlock blurb.
        self.unlock_blurb_frame(tree, res, service);
        // The skill tome window.
        self.skill_tome_frame(tree, res, service);
        // The Signet of Capture dialog.
        self.skill_capture_frame(tree, res, service);
        // `StoC 130`'s skill place dialog.
        self.skill_place_frame(tree, res);
    }
}

impl WorldUi {
    /// The shot page's label (`shot_names`, each pass): opened once, laid
    /// out each pass; no timers run.
    pub fn game_label_shot(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        // The reward screen's shot page.
        self.reward_screen_shot(tree, res, service);
        // The Hint window's shot page.
        if self.hud.hints_shot() {
            self.hints_frame(tree, res, service);
        }
        // The agent dialogue panel's shot page.
        if self.agent_dialogue.is_shot() {
            self.agent_dialogue_frame(tree, res, service);
        }
        // The interaction list's shot page.
        self.proximity_shot(tree);
        // The unlock blurb's shot page.
        if self.unlock_blurb.is_shot() {
            self.unlock_blurb_frame(tree, res, service);
        }
        // The skill tome's shot page (a no-op without it).
        self.skill_tome_frame(tree, res, service);
        // The capture dialog's shot page (likewise).
        self.skill_capture_frame(tree, res, service);
        // The skill place dialog's shot page (likewise).
        self.skill_place_frame(tree, res);
        // The NPC skill option hover shot page (likewise).
        self.npc_hover_shot(tree, service);
        // The faction donation page's shot page.
        if self.hud.faction_shot {
            self.hud.vendor.faction_shot(tree, res, service);
        }
        let host = &mut self.hud.game_label;
        if !host.shot {
            return;
        }
        if host.shown.is_none() {
            host.open_shot(tree, service);
        }
        if let Some(l) = host.shown.as_ref() {
            l.layout(tree, res);
        }
    }
}

impl WorldUi {
    /// A label asked from outside the item messages (the
    /// cinematic's statement 76), shown at the next [`WorldUi::game_label_frame`].
    pub(in crate::world_ui) fn game_label_ask(&mut self, spec: LabelSpec) {
        self.hud.game_label.pending.push(spec);
    }

    /// The label hide ([`GameLabelHost::hide_all`]).
    pub(in crate::world_ui) fn game_label_hide_all(&mut self, tree: &mut Tree) {
        self.hud.game_label.hide_all(tree);
    }
}

impl GameLabelHost {
    /// The banner label / the mission label: the shown label fades out,
    /// the new one opens over the root.
    fn show(&mut self, tree: &mut Tree, service: &mut StringService, spec: LabelSpec) {
        if let Some(old) = self.shown.take() {
            self.leaving.push(old.frame);
            old.replace(tree);
        }
        let mut line = |l: &Option<LabelLine>| -> Option<LabelText> {
            let key = match l.as_ref()? {
                LabelLine::Id(id) => StringKey::Id(*id),
                LabelLine::Coded(units) => {
                    let wire = eden_client::agent_text::names::wire_name(units)?;
                    let h = service.submit_wire(wire);
                    self.wires.push(h);
                    StringKey::Wire(h)
                }
            };
            Some(LabelText::Client(TextSlot::new(key)))
        };
        let text = line(&spec.text);
        let sub_text = line(&spec.sub_text);
        let root = tree.root();
        let label = GameLabel::open(tree, root, spec, text, sub_text);
        // The Game view's labels are not game controls; a
        // cinematic's banners show while it hides the controls.
        tree.set_not_a_control(label.frame);
        self.shown = Some(label);
    }

    /// The game view's label hide (called by
    /// a cinematic's start): the shown label fades out as a replaced one does.
    fn hide_all(&mut self, tree: &mut Tree) {
        if let Some(old) = self.shown.take() {
            self.leaving.push(old.frame);
            old.replace(tree);
        }
    }

    /// The timers, the layout, and the coded lines let go once no label
    /// is left.
    fn advance(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        dt: f32,
    ) {
        self.leaving.retain(|&f| tree.rect(f).is_some());
        if let Some(l) = self.shown.as_mut() {
            if l.advance(tree, dt) {
                l.layout(tree, res);
            } else {
                self.shown = None;
            }
        }
        if self.shown.is_none() && self.leaving.is_empty() {
            release_all(service, self.wires.drain(..));
        }
    }

    /// The shot page [`SHOT_PAGE`]: Kamadan's outpost label, both lines
    /// fully faded in (the timers' end state before the hold).
    fn open_shot(&mut self, tree: &mut Tree, service: &mut StringService) {
        /// Kamadan, Jewel of Istan.
        const KAMADAN: u32 = 449;
        let names = self
            .missions
            .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
        let name = u16::try_from(KAMADAN).ok().and_then(|m| names.name_id(m));
        // Its displayed type from the archive's map table (0 without one).
        let md = usize::try_from(KAMADAN)
            .ok()
            .and_then(|m| eden_maps::maps_hud::map_tables().zones.get(m).copied())
            .unwrap_or_default();
        let bits = eden_client::maps::world_map::icons::MissionBits::default();
        let shown = eden_client::maps::world_map::icons::displayed_type(KAMADAN, &md, &bits);
        if let Some(spec) = game_label::mission_label(KAMADAN, true, shown, name) {
            self.show(tree, service, spec);
        }
        if let Some(l) = self.shown.as_ref() {
            for f in l.lines() {
                tree.set_opacity(f, 1.0);
            }
        }
    }

    /// The shot page asked (opened by `WorldUi::game_label_shot`, which has
    /// the string service).
    pub(crate) const fn want_shot(&mut self) {
        self.shot = true;
    }

    /// The shot page's label removed (the page's end).
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.shot)
            && let Some(l) = self.shown.take()
        {
            l.close(tree);
        }
    }

    /// The shown label (a probe).
    #[cfg(test)]
    pub(super) fn shown(&self) -> Option<&GameLabel> {
        self.shown.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_text::filter::MissionMap;
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::ui_strings::StringService;
    use eden_link::game::{CharacterMisc, ItemMessage, MiscMessage};
    use eden_link::guild::EncodedText;

    use crate::world_ui::WorldUi;

    use crate::world_ui::test_support::on_1280x800 as tree;
    use eden_base::world_types::NameContext;
    use eden_ui::game::test_support::stepped_resources as res;

    fn map(ui: &mut WorldUi, map: MissionMap) {
        ui.set_name_context(NameContext {
            map: Some(map),
            ..NameContext::default()
        });
    }

    /// `s` as the link's literal coded text.
    fn coded(s: &str) -> EncodedText {
        let mut v = vec![0x108, 0x107];
        v.extend(s.encode_utf16());
        v.push(0x1);
        EncodedText(v)
    }

    /// A map load into an outpost shows the area label (the client's
    /// mission label), once; with GWToolbox's `block_enter_area_message`
    /// on, none. Fails when the switch is not read.
    #[test]
    fn a_map_load_shows_the_area_label_unless_blocked() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        let here = Some((449, true, 0));
        map(&mut ui, MissionMap::Loading);
        ui.game_label_frame(&mut tree, &mut res, &mut service, here);
        assert!(ui.hud.game_label.shown().is_none(), "loading");
        map(&mut ui, MissionMap::Outpost);
        ui.game_label_frame(&mut tree, &mut res, &mut service, here);
        let first = ui.hud.game_label.shown().map(|l| l.frame);
        assert!(first.is_some(), "the map load");
        ui.game_label_frame(&mut tree, &mut res, &mut service, here);
        assert_eq!(ui.hud.game_label.shown().map(|l| l.frame), first, "once");
        ui.set_option_pref(PrefId::Eden(EdenPref::BlockEnterAreaMessage), 1);
        map(&mut ui, MissionMap::Loading);
        ui.game_label_frame(&mut tree, &mut res, &mut service, here);
        ui.hud.game_label.shown = None;
        map(&mut ui, MissionMap::Outpost);
        ui.game_label_frame(&mut tree, &mut res, &mut service, here);
        assert!(ui.hud.game_label.shown().is_none(), "blocked");
    }

    /// `61 Banner` and `378 BannerFinalize` (over `431`'s text) each show
    /// a banner, the newer replacing the shown one. Fails when `378` is not
    /// read.
    #[test]
    fn the_servers_banners_show_and_replace() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.game_label_item(&ItemMessage::Service(CharacterMisc::Banner {
            title: coded("Hall"),
            text: coded("Won"),
            flag: 1,
            color: 0xff00_ff00,
        }));
        ui.game_label_frame(&mut tree, &mut res, &mut service, None);
        let first = ui.hud.game_label.shown().map(|l| l.frame);
        assert!(first.is_some(), "61");
        ui.game_label_item(&ItemMessage::MissionText(MiscMessage::MissionTextData {
            text: coded("Vanquished"),
        }));
        ui.game_label_item(&ItemMessage::MissionText(MiscMessage::MissionBanner {
            style: 1,
        }));
        ui.game_label_frame(&mut tree, &mut res, &mut service, None);
        let second = ui.hud.game_label.shown().map(|l| l.frame);
        assert!(second.is_some() && second != first, "378 replaced it");
        assert!(
            first.is_some_and(|f| tree.is_fading(f)),
            "the old one fades out"
        );
    }

    /// `379 BlurbFinalize` (over `431`'s text) queues a `NotifyText` line,
    /// not a banner, and empties the buffer: a second `379` with no text
    /// adds none. Fails when `379` is not read.
    #[test]
    fn a_blurb_shows_as_a_notify_text_line() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.game_label_item(&ItemMessage::MissionText(MiscMessage::MissionTextData {
            text: coded("Find the scrolls."),
        }));
        ui.game_label_item(&ItemMessage::MissionText(MiscMessage::MissionBlurb));
        ui.game_label_item(&ItemMessage::MissionText(MiscMessage::MissionBlurb));
        ui.game_label_frame(&mut tree, &mut res, &mut service, None);
        assert!(ui.hud.game_label.shown().is_none(), "no banner");
        assert_eq!(ui.hud.notify_text.frames().len(), 1, "one line");
    }

    /// **A map load drops the `NotifyText` lines** (the client's map change
    /// destroys the in-game UI, its frame queue with it): the shown line
    /// and the queued one go at once, a line asked before the load in the
    /// same batch never shows, and one asked after it does. Fails without the
    /// clear on the map load.
    #[test]
    fn a_map_load_drops_the_notify_text_lines() {
        use eden_feeds::party_feed::PartyFeedItem;
        let mut res = res();
        let mut tree = tree(&res);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        let blurb = |ui: &mut WorldUi, s: &str| {
            ui.game_label_item(&ItemMessage::MissionText(MiscMessage::MissionTextData {
                text: coded(s),
            }));
            ui.game_label_item(&ItemMessage::MissionText(MiscMessage::MissionBlurb));
        };
        blurb(&mut ui, "Find the scrolls.");
        blurb(&mut ui, "Return to the camp.");
        ui.game_label_frame(&mut tree, &mut res, &mut service, None);
        let before = ui.hud.notify_text.frames();
        assert_eq!(before.len(), 2, "shown and queued");
        blurb(&mut ui, "Asked before the load.");
        ui.hud
            .pump_party(&[PartyFeedItem::ServerTime { filetime: 0 }]);
        ui.game_label_frame(&mut tree, &mut res, &mut service, None);
        assert!(ui.hud.notify_text.frames().is_empty(), "all gone");
        assert!(
            before.iter().all(|&(_, f)| tree.rect(f).is_none()),
            "the frames removed, unfaded"
        );
        blurb(&mut ui, "Asked after the load.");
        ui.game_label_frame(&mut tree, &mut res, &mut service, None);
        assert_eq!(ui.hud.notify_text.frames().len(), 1, "the new map's line");
    }
}

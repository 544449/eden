//! GWToolbox's title tracker
//! (`eden_client::title_track`) in the world, and its order of the Hero
//! window's Titles page. Nothing is sent: it reads the title book the Titles
//! page keeps (`super::titles`, `243`–`246`), the current map, the faction
//! points (character stat 1 and 3, the caps `234`/`235`) and the Options.
//!
//! Hidden while the map loads (as the Favor overlay; assumed for this widget:
//! GWToolbox's `Draw` has no such test).
//!
//! Eden-original glue; the rules are `eden_client::title_track`'s.

use eden_client::agent_text::filter::MissionMap;
use eden_client::options::{EdenPref, PrefId};
use eden_client::title_track::{self, Selection, TrackRow};
use eden_client::titles::TitleBook;
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::{StringKey, StringService, WireHandle, WireText};
use eden_ui::game::Tree;
use eden_ui::game::title_track::{TitleTrackWidget, TrackRowView};

/// The tracker's state.
#[derive(Debug, Default)]
pub(crate) struct TitleTrackHost {
    widget: Option<TitleTrackWidget>,
    /// The map's mission data row (its region and continent), read once.
    missions: Option<MissionNames>,
    /// The rows' wire texts, reused while a row's text is the same.
    wires: Vec<(WireText, WireHandle)>,
    /// The shot page's book (**invented**; no session).
    shot: Option<TitleBook>,
}

impl TitleTrackHost {
    /// `text`'s handle: the last frame's when it is the same text.
    fn wire(
        old: &mut Vec<(WireText, WireHandle)>,
        new: &mut Vec<(WireText, WireHandle)>,
        service: &mut StringService,
        text: WireText,
    ) -> StringKey {
        let handle = match old.iter().position(|(t, _)| *t == text) {
            Some(i) => old.swap_remove(i).1,
            None => service.submit_wire(text.clone()),
        };
        new.push((text, handle));
        StringKey::Wire(handle)
    }

    /// `rows` as the widget draws them; `name` a title's name id.
    fn views(
        &mut self,
        service: &mut StringService,
        rows: Vec<TrackRow>,
        name: impl Fn(u32) -> Option<u32>,
    ) -> Vec<TrackRowView> {
        let mut old = std::mem::take(&mut self.wires);
        let mut new = Vec::new();
        let views = rows
            .into_iter()
            .map(|r| TrackRowView {
                title: name(r.title).map(StringKey::Id),
                tier: r.tier.map(|t| Self::wire(&mut old, &mut new, service, t)),
                overlay: Some(Self::wire(&mut old, &mut new, service, r.overlay)),
                percent: r.percent,
                secondary: r.secondary,
            })
            .collect();
        for (_, h) in old {
            service.release(h);
        }
        self.wires = new;
        views
    }

    /// The shot page's book (`title_track::shot_book`, **invented**).
    pub(crate) fn open_shot(&mut self) {
        self.shot = Some(title_track::shot_book());
    }

    /// Closes the widget (a shot page's reset); its wire texts are released
    /// by the next frame's rows.
    pub(crate) fn close(&mut self, tree: &mut Tree) {
        self.shot = None;
        if let Some(w) = self.widget.take() {
            w.close(tree);
        }
    }
}

impl super::WorldUi {
    /// The shot pass (`shot_names`): the tracker's page only, so the other
    /// pages keep the client's Titles order.
    pub(super) fn title_track_shot(&mut self, tree: &mut Tree, service: &mut StringService) {
        if self.title_track.shot.is_some() {
            self.title_track_frame(tree, service);
        }
    }

    /// Each frame with the resources, the tracker
    /// fitted to its text and kept on the screen.
    pub(super) fn title_track_fit(&self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = &self.title_track.widget {
            w.fit(tree, res);
        }
    }

    /// Each frame (with the string service): the Hero window's order and
    /// the tracker.
    pub(super) fn title_track_frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        let prefs = self.options.prefs();
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        let current_tier = on(EdenPref::TitleTierProgress);
        self.titles
            .set_sort(on(EdenPref::TitleHeroSort).then_some(current_tier));
        let shown = on(EdenPref::TitleTracker);
        let bar_px = prefs.get(PrefId::Eden(EdenPref::TitleBarHeight));
        let show = [
            prefs.get(PrefId::Eden(EdenPref::TitleShowLow)),
            prefs.get(PrefId::Eden(EdenPref::TitleShowHigh)),
        ];
        let hide_completed = on(EdenPref::TitleHideCompleted);
        let auto_map = on(EdenPref::TitleAutoMap);
        let loading = self.name_context.map == Some(MissionMap::Loading);
        let host = &mut self.title_track;
        let rows = if let Some(book) = &host.shot {
            let sel = Selection {
                show: [u32::MAX, title_track::HIGH_ALL],
                auto: &[],
                hide_completed: false,
                current_tier: false,
            };
            title_track::rows(book, &sel, [(0, 0), (7_500, 10_000)])
        } else if shown && !loading {
            let auto = match self.alcohol.mission().and_then(|m| u16::try_from(m).ok()) {
                Some(m) if auto_map => {
                    let missions = host
                        .missions
                        .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
                    title_track::titles_for_map(
                        u32::from(m),
                        missions.region(m),
                        missions.continent(m),
                    )
                }
                _ => &[],
            };
            let sel = Selection {
                show,
                auto,
                hide_completed,
                current_tier,
            };
            let faction = self.faction_points();
            title_track::rows(self.titles.book(), &sel, faction)
        } else {
            Vec::new()
        };
        let data = self.skill_host.data();
        let name = |t: u32| {
            u8::try_from(t)
                .ok()
                .and_then(|t| data.as_ref()?.title_name_id(t))
        };
        // The colours, read every frame.
        let colours =
            eden_client::qol::colour::FeatureColours::from_prefs(self.options.prefs()).title;
        let host = &mut self.title_track;
        let views = host.views(service, rows, name);
        #[allow(clippy::cast_precision_loss, reason = "a height in px")]
        let bar = bar_px as f32;
        match (views.is_empty(), host.widget.as_ref()) {
            (false, Some(w)) => w.update(tree, &views, bar),
            (false, None) => host.widget = Some(TitleTrackWidget::open(tree, &views, bar)),
            (true, Some(_)) => {
                if let Some(w) = host.widget.take() {
                    w.close(tree);
                }
            }
            (true, None) => {}
        }
        if let Some(w) = host.widget.as_ref() {
            w.set_colours(tree, colours);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use eden_client::options::{EdenPref, PrefId};
    use eden_client::title_track::title;
    use eden_client::ui_strings::StringService;
    use eden_link::game::{TitleInv, TitleMessage};
    use eden_link::guild::EncodedText;
    use eden_ui::game::Tree;
    use eden_ui::game::title_track::FRAME_NAME;

    use super::super::WorldUi;
    use crate::world_ui::test_support::plain_1280x800 as tree;

    /// A `246` for `t` with a progress text.
    fn full(t: u32, points: u32, next_points: u32) -> TitleMessage {
        let progress = eden_client::title_track::identity_text();
        TitleMessage::UpdateFull {
            title: t,
            inv: TitleInv {
                points,
                next_points,
                ..TitleInv::default()
            },
            progress: EncodedText(progress),
            name: EncodedText(Vec::new()),
        }
    }

    /// A title reaching its top tier (a full update at `TOP` with
    /// another tier than the book's) is "maxed" once; the first record of a
    /// title, or one below the top, is not. Fails when the tier compare is
    /// dropped (the first record counts).
    #[test]
    fn a_title_reaching_its_top_tier_is_maxed_once() {
        use eden_client::titles::TOP;
        let mut ui = WorldUi::default();
        let at = |tier: u32, next: u32| {
            let mut m = full(title::NORN, 1, next);
            if let TitleMessage::UpdateFull { inv, .. } = &mut m {
                inv.tier = tier;
            }
            m
        };
        ui.titles.pump(&at(5, TOP));
        assert!(!ui.titles.take_maxed(), "first record");
        ui.titles.pump(&at(4, 9));
        ui.titles.pump(&at(4, 10));
        assert!(!ui.titles.take_maxed(), "below the top");
        ui.titles.pump(&at(5, TOP));
        assert!(ui.titles.take_maxed());
        assert!(!ui.titles.take_maxed(), "once");
    }

    /// The tracker is hidden by default; on, it draws the picked titles
    /// from the Titles page's book, and the completed one only when they do
    /// not hide. Catches the widget ignoring its option, the picks, or "Hide
    /// completed titles".
    #[test]
    fn the_tracker_draws_the_picked_titles_from_the_book() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.titles.pump(&full(title::NORN, 40_000, 80_000));
        ui.titles
            .pump(&full(title::GAMER, 9, eden_client::titles::TOP));
        ui.options.set_pref(
            PrefId::Eden(EdenPref::TitleShowHigh),
            1 << (title::NORN - 32) | 1 << (title::ASURAN - 32),
        );
        ui.options
            .set_pref(PrefId::Eden(EdenPref::TitleShowLow), 1 << title::GAMER);
        ui.title_track_frame(&mut tree, &mut service);
        let root = tree.root();
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
        ui.options.set_pref(PrefId::Eden(EdenPref::TitleTracker), 1);
        ui.title_track_frame(&mut tree, &mut service);
        assert!(tree.find_child_by_name(root, FRAME_NAME).is_some());
        let rows =
            |ui: &WorldUi, tree: &mut Tree| ui.title_track.widget.as_ref().unwrap().rows(tree);
        let drawn = rows(&ui, &mut tree);
        assert_eq!(drawn.len(), 1, "Norn only: Gamer is complete, no Asura row");
        assert!(
            (drawn[0].percent - 0.25).abs() < 1e-6,
            "overall: 40 000 / 160 000"
        );
        ui.options
            .set_pref(PrefId::Eden(EdenPref::TitleHideCompleted), 0);
        ui.title_track_frame(&mut tree, &mut service);
        assert_eq!(rows(&ui, &mut tree).len(), 2);
        // Nothing picked and no map: the widget closes.
        ui.options.set_pref(PrefId::Eden(EdenPref::TitleShowLow), 0);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::TitleShowHigh), 0);
        ui.title_track_frame(&mut tree, &mut service);
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
    }

    /// GWToolbox's Hero window order is on by default and follows the
    /// option. Catches the override not reaching the Titles page.
    #[test]
    fn the_hero_window_order_follows_the_option() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.title_track_frame(&mut tree, &mut service);
        assert_eq!(ui.titles.sort(), Some(false));
        ui.options
            .set_pref(PrefId::Eden(EdenPref::TitleTierProgress), 1);
        ui.title_track_frame(&mut tree, &mut service);
        assert_eq!(ui.titles.sort(), Some(true));
        ui.options
            .set_pref(PrefId::Eden(EdenPref::TitleHeroSort), 0);
        ui.title_track_frame(&mut tree, &mut service);
        assert_eq!(ui.titles.sort(), None);
    }

    /// The open tracker takes its five colour rows at
    /// the next frame (GWToolbox's defaults until set). Fails when the host
    /// does not hand over the colours.
    #[test]
    fn the_tracker_takes_its_colours_at_once() {
        use eden_client::qol::colour::TitleColours;
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.titles.pump(&full(title::NORN, 40_000, 80_000));
        ui.options.set_pref(
            PrefId::Eden(EdenPref::TitleShowHigh),
            1 << (title::NORN - 32),
        );
        ui.options.set_pref(PrefId::Eden(EdenPref::TitleTracker), 1);
        ui.title_track_frame(&mut tree, &mut service);
        let colours =
            |ui: &WorldUi, tree: &mut Tree| ui.title_track.widget.as_ref().unwrap().colours(tree);
        assert_eq!(colours(&ui, &mut tree), Some(TitleColours::default()));
        ui.options
            .set_pref(PrefId::Eden(EdenPref::TitleColourBar), 0xff00_ff00);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::TitleColourLabel), 0xff12_3456);
        ui.title_track_frame(&mut tree, &mut service);
        let got = colours(&ui, &mut tree).unwrap();
        assert_eq!((got.bar, got.label), (0xff00_ff00, 0xff12_3456));
    }
}

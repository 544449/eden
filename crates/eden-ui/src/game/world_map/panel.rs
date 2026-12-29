//! **OURS**: the map panel's switches and the elite marker filters.

use super::WorldMap;
use super::controls::{BUTTON_MIN_W, BUTTON_STYLE, CONTROL_LAYER, MISSION_MAP_AT, set_changed};
use crate::game::measure::{Measure, label_size};
use crate::game::text::LabelText;
use crate::game::widgets::button::{self, Button, ButtonSkin};
use crate::game::widgets::tooltip::{self};
use crate::game::{FrameId, FrameSpec, Notify, Rect, Resources, TextSource, Tree, Unit};
use eden_client::eden_text::EdenText;
use eden_client::maps::world_map::elites::Settings as EliteSettings;
use eden_client::ui_strings::StringKey;

// ---- the elite marker filters -----------------------

/// One switch of the world map panel: the map switches
/// (GWToolbox `WorldMapWidget::Draw`'s panel, `WorldMapWidget.cpp`
/// 1063–1156), then the elite marker filters (GWToolbox `WorldMapWidget`'s
/// settings, `eden_client::maps::world_map::elites`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EliteToggle {
    /// A switch of the panel's first column.
    Map(MapSwitch),
    /// A profession's bit of `show_elite_capture_locations_val`.
    Profession(u8),
    /// A campaign's bit of `show_elite_capture_locations_campaign_val`.
    Campaign(u8),
    /// `hide_captured_elites`.
    HideCaptured,
}

/// The panel's own switches, GWToolbox's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapSwitch {
    /// "Cartographer" (`CartographerWidget::GetEnabled`).
    Cartographer,
    /// "Show all areas" (`showing_all_outposts`).
    ShowAllAreas,
    /// "Highlight locked areas" (`highlight_locked_areas`; only under
    /// "Show all areas").
    HighlightLocked,
    /// "Hard mode" (`GetIsPartyInHardMode`; only in an outpost).
    HardMode,
    /// "Show toolbox minimap lines" (`show_lines_on_world_map`: the markers
    /// file's lines on the world map, each its own width).
    ToolboxLines,
    /// "Color skill icons by profession" (`color_elite_icons_by_profession`;
    /// under the elite markers' switch, as GWToolbox's indented row).
    ProfessionColours,
    /// "Show quest path" (the quest module's `draw_quest_path_on_world_map`).
    QuestPath,
    /// "Show quest markers for all quests" (`showing_all_quests`).
    AllQuests,
    /// "Apply quest marker color overlays" (`apply_quest_colors`).
    QuestColours,
    /// "Show playbooks" (the Playbooks window's `draw_on_world_map`).
    Playbooks,
}

/// What the panel's boxes show when it opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "one per panel check box")]
pub struct PanelSettings {
    /// The elite settings (their rows only while the markers show).
    pub elites: EliteSettings,
    /// The Cartographer on.
    pub cartographer: bool,
    /// "Show all areas".
    pub show_all: bool,
    /// The party's hard mode; `None` outside an outpost (no row).
    pub hard_mode: Option<bool>,
    /// "Show toolbox minimap lines".
    pub toolbox_lines: bool,
    /// "Highlight locked areas".
    pub highlight_locked: bool,
    /// "Show quest path".
    pub quest_path: bool,
    /// "Show quest markers for all quests".
    pub all_quests: bool,
    /// "Apply quest marker color overlays".
    pub quest_colours: bool,
    /// "Show playbooks".
    pub playbooks: bool,
}

/// `show_elite_capture_locations[11]`: a toggle per profession id.
const ELITE_PROFESSIONS: u8 = 11;
/// `show_elite_capture_locations_campaign[4]`, by bit.
const ELITE_CAMPAIGNS: [EdenText; 4] = [
    EdenText::WorldMapEliteCore,
    EdenText::WorldMapEliteProphecies,
    EdenText::WorldMapEliteFactions,
    EdenText::WorldMapEliteNightfall,
];
/// The button's corner, top-down (Mission Map's inset, [`MISSION_MAP_AT`],
/// from the top-left).
const ELITE_BUTTON_AT: [Unit; 2] = MISSION_MAP_AT;
/// The gap between the panel's two columns, and under the button.
const ELITE_GAP: Unit = 8.0;

impl EliteToggle {
    /// The panel's switches for `now`, its order: the map switches
    /// (column 0; "Hard mode" only in an outpost, "Color skill icons by
    /// profession" only while the elite markers show), then, while the
    /// markers show, the professions (column 1), the campaigns and "Hide
    /// captured elites" (column 2).
    /// The professions from 1, as GWToolbox's settings list
    /// them (`for (size_t i = 1; ...)`, `WorldMapWidget.cpp` 1140): no row
    /// for profession 0 (none).
    fn rows(now: PanelSettings) -> Vec<Self> {
        let elites = now.elites.show;
        let mut out = vec![
            Self::Map(MapSwitch::Cartographer),
            Self::Map(MapSwitch::ShowAllAreas),
        ];
        // GWToolbox's indented row under "Show all
        // areas", "Show toolbox minimap lines" after "Hard mode", then the
        // quest switches.
        if now.show_all {
            out.push(Self::Map(MapSwitch::HighlightLocked));
        }
        if now.hard_mode.is_some() {
            out.push(Self::Map(MapSwitch::HardMode));
        }
        let rest = [
            MapSwitch::ToolboxLines,
            MapSwitch::QuestPath,
            MapSwitch::AllQuests,
            MapSwitch::QuestColours,
            MapSwitch::Playbooks,
        ];
        out.extend(rest.map(Self::Map));
        if elites {
            out.push(Self::Map(MapSwitch::ProfessionColours));
            out.extend((1..ELITE_PROFESSIONS).map(Self::Profession));
            out.extend((0..4).map(Self::Campaign));
            out.push(Self::HideCaptured);
        }
        out
    }

    /// Its label: the client's profession name, Eden's campaign names and
    /// Eden's "Hide captured elites".
    fn label(self) -> (LabelText, TextSource) {
        let eden = |text| {
            (
                LabelText::Client(crate::game::strings::TextSlot::new(StringKey::Eden {
                    text,
                    num: None,
                })),
                TextSource::Runtime,
            )
        };
        match self {
            Self::Map(s) => eden(match s {
                MapSwitch::Cartographer => EdenText::WorldMapPanelCartographer,
                MapSwitch::ShowAllAreas => EdenText::WorldMapPanelShowAll,
                MapSwitch::HardMode => EdenText::WorldMapPanelHardMode,
                MapSwitch::ToolboxLines => EdenText::WorldMapPanelToolboxLines,
                MapSwitch::ProfessionColours => EdenText::WorldMapPanelProfColours,
                MapSwitch::HighlightLocked => EdenText::WorldMapPanelHighlightLocked,
                MapSwitch::QuestPath => EdenText::WorldMapPanelQuestPath,
                MapSwitch::AllQuests => EdenText::WorldMapPanelAllQuests,
                MapSwitch::QuestColours => EdenText::WorldMapPanelQuestColours,
                MapSwitch::Playbooks => EdenText::WorldMapPanelPlaybooks,
            }),
            Self::Profession(p) => {
                let id = eden_client::profession_string_id(p).unwrap_or(0);
                (LabelText::client(id), TextSource::Authored(id))
            }
            Self::Campaign(c) => eden(
                ELITE_CAMPAIGNS
                    .get(usize::from(c))
                    .copied()
                    .unwrap_or(EdenText::WorldMapEliteCore),
            ),
            Self::HideCaptured => eden(EdenText::WorldMapEliteHideCaptured),
        }
    }

    /// Whether `now` has it on.
    fn is_on(self, now: PanelSettings) -> bool {
        let bit = |mask: u32, i: u8| mask.checked_shr(u32::from(i)).unwrap_or(0) & 1 != 0;
        let elites = now.elites;
        match self {
            Self::Map(MapSwitch::Cartographer) => now.cartographer,
            Self::Map(MapSwitch::ShowAllAreas) => now.show_all,
            Self::Map(MapSwitch::HardMode) => now.hard_mode.unwrap_or(false),
            Self::Map(MapSwitch::ToolboxLines) => now.toolbox_lines,
            Self::Map(MapSwitch::ProfessionColours) => elites.profession_colours,
            Self::Map(MapSwitch::HighlightLocked) => now.highlight_locked,
            Self::Map(MapSwitch::QuestPath) => now.quest_path,
            Self::Map(MapSwitch::AllQuests) => now.all_quests,
            Self::Map(MapSwitch::QuestColours) => now.quest_colours,
            Self::Map(MapSwitch::Playbooks) => now.playbooks,
            Self::Profession(p) => bit(elites.professions, p),
            Self::Campaign(c) => bit(elites.campaigns, c),
            Self::HideCaptured => elites.hide_captured,
        }
    }

    /// `now` with it set to `on` (the map switches other than
    /// [`MapSwitch::ProfessionColours`] are not elite settings: `now`).
    #[must_use]
    pub fn apply(self, mut now: EliteSettings, on: bool) -> EliteSettings {
        let set = |mask: u32, i: u8| {
            let bit = 1u32.checked_shl(u32::from(i)).unwrap_or(0);
            if on { mask | bit } else { mask & !bit }
        };
        match self {
            Self::Map(MapSwitch::ProfessionColours) => now.profession_colours = on,
            Self::Map(_) => {}
            Self::Profession(p) => now.professions = set(now.professions, p),
            Self::Campaign(c) => now.campaigns = set(now.campaigns, c),
            Self::HideCaptured => now.hide_captured = on,
        }
        now
    }

    /// The panel's column.
    const fn column(self) -> usize {
        match self {
            Self::Map(_) => 0,
            Self::Profession(_) => 1,
            Self::Campaign(_) | Self::HideCaptured => 2,
        }
    }
}

/// **OURS** (GWToolbox keeps these in its settings
/// window): a button on the world map that opens a panel of the elite
/// marker filters — a check box per profession and campaign and "Hide
/// captured elites". Built of the client's controls: the map's own button
/// (`BUTTON_STYLE`), the client's check boxes, the tip skin the map's
/// title wears ([`tooltip::SKIN`]).
/// GWToolbox's world map panel (`WorldMapWidget::Draw`,
/// an `ImGui` window at the map's top-left): the button is always there
/// ("World Map", GWToolbox's window name) and the panel's first column holds
/// its switches in its order (Cartographer, Show all areas, Hard mode in an
/// outpost, then under the elite markers' switch Color skill icons by
/// profession); the elite filters follow in two columns while the markers
/// show. Not here: "Show toolbox minimap lines" (an Options row).
/// "Highlight locked areas" (under "Show all areas")
/// and the two quest-marker switches join the first column; their three
/// colours are Options rows (the panel holds check boxes only).
#[derive(Debug)]
pub struct EliteFilters {
    map: FrameId,
    button: FrameId,
    panel: Option<(FrameId, Vec<(FrameId, EliteToggle)>)>,
    /// The open panel's scrolling view, the rows' parent.
    view: Option<FrameId>,
    /// The settings the open panel's boxes show.
    shown: PanelSettings,
}

impl EliteFilters {
    /// The button's label.
    fn button_label() -> LabelText {
        LabelText::Client(crate::game::strings::TextSlot::new(StringKey::Eden {
            text: EdenText::WorldMapPanel,
            num: None,
        }))
    }

    /// Adds the button over `map`, the panel closed.
    pub fn open(tree: &mut Tree, map: &WorldMap) -> Self {
        let button = tree.add(
            map.frame,
            FrameSpec::new(
                Rect::default(),
                Box::new(Button::new(
                    Self::button_label(),
                    TextSource::Runtime,
                    ButtonSkin::of_style(BUTTON_STYLE),
                )),
            ),
        );
        tree.set_layer(button, CONTROL_LAYER);
        Self {
            map: map.frame,
            button,
            panel: None,
            view: None,
            shown: PanelSettings::default(),
        }
    }

    /// `id` is the button.
    #[must_use]
    pub fn is_button(&self, id: FrameId) -> bool {
        id == self.button
    }

    /// The button's press: the panel opens showing `now`, or closes.
    pub fn toggle_panel(&mut self, tree: &mut Tree, now: PanelSettings) {
        if let Some((panel, _)) = self.panel.take() {
            self.view = None;
            tree.remove(panel);
            return;
        }
        let panel = tree.add(
            self.map,
            FrameSpec::new(Rect::default(), Box::new(tooltip::TipBox)),
        );
        tree.set_layer(panel, CONTROL_LAYER);
        // The rows scroll sideways where the panel is cut
        // (`toolbox::fit_in`).
        let view = tree.add(
            panel,
            FrameSpec::new(
                Rect::default(),
                Box::new(crate::game::widgets::scroll_view::ScrollView::horizontal(
                    0.0,
                )),
            ),
        );
        self.view = Some(view);
        let checks = EliteToggle::rows(now)
            .into_iter()
            .map(|toggle| {
                let (label, source) = toggle.label();
                let check = crate::game::widgets::check_box::CheckBox::new(
                    label,
                    source,
                    toggle.is_on(now),
                );
                let id = tree.add(view, FrameSpec::new(Rect::default(), Box::new(check)));
                (id, toggle)
            })
            .collect();
        self.panel = Some((panel, checks));
        self.shown = now;
    }

    /// The open panel made again on `now` when its
    /// rows changed (GWToolbox's panel lays its rows out each frame: "Highlight
    /// locked areas" comes and goes with "Show all areas"). A setting changed
    /// from outside takes its box along; a box just clicked waits for its own.
    pub fn sync(&mut self, tree: &mut Tree, now: PanelSettings) {
        let Some((_, checks)) = self.panel.as_ref() else {
            return;
        };
        if checks.iter().map(|&(_, t)| t).eq(EliteToggle::rows(now)) {
            for &(id, toggle) in checks {
                let on = toggle.is_on(now);
                if on != toggle.is_on(self.shown)
                    && let Some(check) =
                        tree.control_mut::<crate::game::widgets::check_box::CheckBox>(id)
                {
                    check.set_checked(on);
                }
            }
            self.shown = now;
            return;
        }
        self.toggle_panel(tree, now);
        self.toggle_panel(tree, now);
    }

    /// The switch a check notify is, with its new state.
    #[must_use]
    pub fn toggled(&self, n: Notify) -> Option<(EliteToggle, bool)> {
        let (id, on) = match n {
            Notify::CheckedOn(id) => (id, true),
            Notify::CheckedOff(id) => (id, false),
            _ => return None,
        };
        let (_, checks) = self.panel.as_ref()?;
        checks
            .iter()
            .find(|(check, _)| *check == id)
            .map(|&(_, toggle)| (toggle, on))
    }

    /// Places the button at the map's top-left and the open panel under
    /// it: two columns of check rows, each [`CHECK_SIZE`] tall and as wide
    /// as its column's widest label. A part waits at the origin until its
    /// text has landed. Call each frame.
    ///
    /// [`CHECK_SIZE`]: crate::game::widgets::check_box::CHECK_SIZE
    pub fn place(&self, tree: &mut Tree, res: &mut Resources) {
        use crate::game::widgets::check_box::{CHECK_GAP, CHECK_SIZE};
        use crate::game::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
        use crate::game::widgets::scroll_view::ScrollView;
        let scale = *tree.scale();
        let line = Measure::line(u32::MAX);
        let Some(label) = label_size(res, &scale, &Self::button_label(), &[], line) else {
            return;
        };
        let [bw, bh] = button::native_size(label, BUTTON_STYLE, 0.0);
        let [x, y] = ELITE_BUTTON_AT;
        let button = Rect::new(x, y, bw.max(BUTTON_MIN_W), bh);
        set_changed(tree, self.button, button);
        let Some((panel, checks)) = self.panel.as_ref() else {
            return;
        };
        let mut widths: [Unit; 3] = [0.0; 3];
        for &(_, toggle) in checks {
            let Some([w, _]) = label_size(res, &scale, &toggle.label().0, &[], line) else {
                return;
            };
            if let Some(width) = widths.get_mut(toggle.column()) {
                *width = width.max(CHECK_SIZE + CHECK_GAP + w);
            }
        }
        let [left, top, right, bottom] = tooltip::BORDER;
        // Each used column's left; an empty column takes no room.
        let mut lefts: [Unit; 3] = [left; 3];
        let mut edge = left;
        for (i, &w) in widths.iter().enumerate() {
            if let Some(l) = lefts.get_mut(i) {
                *l = edge;
            }
            if w > 0.0 {
                edge += w + ELITE_GAP;
            }
        }
        let inner = (edge - ELITE_GAP).max(left);
        let mut rows: [Unit; 3] = [0.0; 3];
        for &(id, toggle) in checks {
            let c = toggle.column();
            let (cx, cw) = (
                lefts.get(c).copied().unwrap_or(left),
                widths.get(c).copied().unwrap_or(0.0),
            );
            let Some(row) = rows.get_mut(toggle.column()) else {
                continue;
            };
            let rect = Rect::new(cx, top + *row, cw, CHECK_SIZE);
            *row += CHECK_SIZE;
            set_changed(tree, id, rect);
        }
        let tallest = rows.iter().copied().fold(0.0, Unit::max);
        // On the map by the GWToolbox windows' one rule (`ImGui`'s
        // auto-sized window): cut to the map less the safe padding, the
        // rows scrolling sideways; a cut panel grows by the bar's height,
        // as `ImGui` grows the other axis for its scroll bar.
        let map = tree
            .rect(self.map)
            .map_or(Rect::new(0.0, 0.0, Unit::MAX, Unit::MAX), |m| {
                Rect::new(0.0, 0.0, m.w, m.h)
            });
        let mut own = Rect::new(
            x,
            button.bottom() + ELITE_GAP,
            inner + right,
            top + tallest + bottom,
        );
        let mut rect = crate::game::toolbox::fit_in(own, map, &scale);
        if rect.w < own.w {
            own.h += BAR_WIDTH + CONTENT_GAP;
            rect = crate::game::toolbox::fit_in(own, map, &scale);
        }
        // The view takes the whole panel, its rows at their places in it.
        let view = Rect::new(0.0, 0.0, rect.w, rect.h);
        if let Some(id) = self.view {
            let changed = tree.rect(id) != Some(view);
            if let Some(v) = tree.control_mut::<ScrollView>(id) {
                v.set_content_width(inner + right);
                v.fit(view);
            }
            if changed {
                tree.set_rect(id, view);
            }
        }
        set_changed(tree, *panel, rect);
    }

    /// Removes the button and the panel.
    pub fn close(self, tree: &mut Tree) {
        if let Some((panel, _)) = self.panel {
            tree.remove(panel);
        }
        tree.remove(self.button);
    }
}

#[cfg(test)]
mod panel_tests {
    use super::*;

    /// The open panel's boxes follow settings changed outside it: hard mode
    /// from the server. One just clicked stays until its own setting changes.
    /// Fails when the boxes are set at the open alone, or every box at each
    /// sync.
    #[test]
    fn the_open_panels_boxes_follow_the_settings() {
        use crate::game::widgets::check_box::CheckBox;

        let mut tree = crate::game::test_support::tree([1280, 800]);
        let map = tree.root();
        let mut ui = EliteFilters {
            map,
            button: map,
            panel: None,
            view: None,
            shown: PanelSettings::default(),
        };
        let outpost = |hard, quest_path| PanelSettings {
            hard_mode: Some(hard),
            quest_path,
            ..PanelSettings::default()
        };
        ui.toggle_panel(&mut tree, outpost(false, false));
        let (_, checks) = ui.panel.clone().expect("open");
        let id = |s| {
            let of = |&&(_, t): &&(FrameId, EliteToggle)| t == EliteToggle::Map(s);
            checks.iter().find(of).expect("a row").0
        };
        let [hard, quests] = [MapSwitch::HardMode, MapSwitch::QuestPath].map(id);
        let on = |tree: &mut Tree| {
            [hard, quests].map(|id| tree.control_mut::<CheckBox>(id).expect("a box").checked())
        };
        ui.sync(&mut tree, outpost(true, false));
        assert_eq!(on(&mut tree), [true, false], "the server's hard mode");
        // Clicked, not yet answered.
        if let Some(c) = tree.control_mut::<CheckBox>(hard) {
            c.set_checked(false);
        }
        ui.sync(&mut tree, outpost(true, true));
        assert_eq!(on(&mut tree), [false, true]);
        ui.sync(&mut tree, outpost(false, true));
        assert_eq!(on(&mut tree), [false, true], "answered");
    }

    /// The panel's rows follow GWToolbox's panel: the
    /// Cartographer and Show all areas always, Hard mode only in an outpost,
    /// the profession colours and the elite filters only while the markers
    /// show; the map switches sit in the first column, and only the
    /// profession colours write an elite setting.
    /// "Highlight locked areas" only under "Show all areas", "Show toolbox
    /// minimap lines" and the quest
    /// switches after "Hard mode". Fails when Hard mode is listed outside an
    /// outpost, `apply` ignores the colours, or the locked row shows without
    /// "Show all areas".
    #[test]
    fn the_panel_rows_follow_gwtoolbox() {
        let off = PanelSettings::default();
        let quests = [
            EliteToggle::Map(MapSwitch::ToolboxLines),
            EliteToggle::Map(MapSwitch::QuestPath),
            EliteToggle::Map(MapSwitch::AllQuests),
            EliteToggle::Map(MapSwitch::QuestColours),
            EliteToggle::Map(MapSwitch::Playbooks),
        ];
        assert_eq!(
            EliteToggle::rows(off),
            [
                EliteToggle::Map(MapSwitch::Cartographer),
                EliteToggle::Map(MapSwitch::ShowAllAreas),
                quests[0],
                quests[1],
                quests[2],
                quests[3],
                quests[4],
            ]
        );
        let outpost = PanelSettings {
            hard_mode: Some(true),
            show_all: true,
            all_quests: true,
            ..off
        };
        let rows = EliteToggle::rows(outpost);
        assert_eq!(
            rows.get(2..),
            Some(
                &[
                    EliteToggle::Map(MapSwitch::HighlightLocked),
                    EliteToggle::Map(MapSwitch::HardMode),
                    quests[0],
                    quests[1],
                    quests[2],
                    quests[3],
                    quests[4],
                ][..]
            )
        );
        assert!(EliteToggle::Map(MapSwitch::HardMode).is_on(outpost));
        assert!(!quests[1].is_on(outpost) && quests[2].is_on(outpost) && !quests[3].is_on(outpost));
        assert!(!quests[0].is_on(outpost));
        let lines = PanelSettings {
            toolbox_lines: true,
            ..off
        };
        assert!(quests[0].is_on(lines));
        let shown = PanelSettings {
            elites: EliteSettings {
                show: true,
                ..EliteSettings::default()
            },
            ..off
        };
        let rows = EliteToggle::rows(shown);
        assert_eq!(
            rows.get(7),
            Some(&EliteToggle::Map(MapSwitch::ProfessionColours))
        );
        assert_eq!(
            rows.len(),
            8 + 10 + 4 + 1,
            "professions 1-10, four campaigns, hide"
        );
        assert!(
            rows.iter()
                .all(|r| matches!(r, EliteToggle::Map(_)) == (r.column() == 0))
        );
        let now = EliteSettings::default();
        assert!(
            EliteToggle::Map(MapSwitch::ProfessionColours)
                .apply(now, true)
                .profession_colours
        );
        assert_eq!(
            EliteToggle::Map(MapSwitch::Cartographer).apply(now, true),
            now
        );
    }
}

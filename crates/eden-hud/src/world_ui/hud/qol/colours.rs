//! GWToolbox's colour settings (`eden_client::qol::colour`)
//! handed to the features this host draws, every frame: the Distance
//! widget's range colour and the item tip's salvage colour.
//! The skill bar's colours ride `TimerPrefs`, the Pcons window's colour
//! its view, the Title Tracker's colours `super::super::super::title_track`,
//! the Bonds widget's colour `BondPrefs`.
//!
//! Eden-original glue; the rules are `eden_client::qol::colour`'s.

use eden_client::qol::colour::{FeatureColours, distance_band, rgba};
use eden_ui::game::Tree;

use crate::world_ui::WorldUi;

/// The Distance widget's percent line (`DistanceWidget::Draw`: only the
/// percent takes the range colour; the header and the units stay white).
pub(super) const DISTANCE_PERCENT_LINE: usize = 1;

/// The `hud_qol_colour_pick` page: the Options colour control at the Pcons
/// window's enabled background (GWToolbox's `ARGB(102, 0, 255, 0)`), its
/// picker open under it. Returns the control's frame. The
/// shared field ([swatch][hex edit]) at a form row's height.
pub(in crate::world_ui::hud) fn shot_open(tree: &mut Tree) -> eden_ui::game::FrameId {
    use eden_ui::game::widgets::colour_pick::{HexFormat, add_field, route};
    use eden_ui::game::{Notify, Rect};
    let value =
        eden_client::qol::colour::default_of(eden_client::options::EdenPref::PconsEnabledColour);
    let root = tree.root();
    let row_h = eden_ui::game::form::Form::at(tree.scale()).row_h;
    let b = add_field(
        tree,
        root,
        Rect::new(200.0, 120.0, 200.0, row_h),
        value,
        HexFormat::Css,
    );
    let _ = route(tree, Notify::Activated(b));
    b
}

/// Closes [`shot_open`]'s control and its picker.
pub(in crate::world_ui::hud) fn shot_close(tree: &mut Tree, button: eden_ui::game::FrameId) {
    if let Some(p) = tree.popup_of(button) {
        tree.close_popup(p);
    }
    tree.remove(button);
}

impl WorldUi {
    /// The Distance widget's percent line in its range's colour (`None`
    /// past the compass: the text colour), and the item tip's salvage
    /// colour.
    pub(super) fn qol_distance_colour(&mut self, tree: &mut Tree, distance: Option<f32>) {
        let colours = FeatureColours::from_prefs(self.options.prefs());
        self.inventory_host
            .set_salvage_colour(rgba(colours.salvage));
        // The trader price section's.
        self.inventory_host.set_price_colour(rgba(colours.price));
        // The Nicholas line's.
        self.inventory_host
            .set_nicholas_colour(rgba(colours.nicholas));
        let (Some(w), Some(d)) = (self.hud.qol.distance.as_ref(), distance) else {
            return;
        };
        let colour = distance_band(d)
            .and_then(|i| colours.distance.get(i))
            .map(|&c| rgba(c));
        w.set_colour(tree, DISTANCE_PERCENT_LINE, colour);
    }

    /// The Health widget's percent line in the first
    /// matching threshold's colour (`eden_client::qol::health`), the text
    /// colour when none matches. `target`: the selected agent and its
    /// health fraction. The model GWToolbox compares is `player_number`,
    /// the record's model id without its type tag (assumed for a player: its
    /// tag is not an NPC's).
    pub(super) fn qol_health_colour(&mut self, tree: &mut Tree, target: Option<(u32, f32, u32)>) {
        use eden_client::qol::health;
        let Some((agent, hp, _)) = target else {
            return;
        };
        let rows = self
            .options
            .lists()
            .get(eden_client::qol::lists::ListId::HealthThresholds);
        let thresholds = health::thresholds(rows);
        let model = self.name_context.identities.get(&agent).map_or(0, |i| {
            i.model_id & !eden_client::qol::special_npcs::TAG_MASK
        });
        let bar = self
            .party_host
            .controlled()
            .map_or_default(|me| self.skill_host.bar_skill_ids(me));
        let at = health::Target {
            model,
            hp,
            bar: &bar,
            map: self.alcohol.mission(),
        };
        let colour = health::colour(&thresholds, &at).map(rgba);
        if let Some(w) = self.hud.qol.health.as_ref() {
            w.set_colour(tree, HEALTH_PERCENT_LINE, colour);
        }
    }
}

/// The Health widget's percent line (`HealthWidget::Draw` 228: only the
/// percent takes the threshold's colour).
pub(super) const HEALTH_PERCENT_LINE: usize = 1;

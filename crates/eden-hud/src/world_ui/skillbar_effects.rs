//! GWToolbox's skill bar effect monitor in the world
//! (`eden_ui::game::skillbar_effects`): each frame, the controlled bar's slots
//! and the player's effects of their skills, while the skill bar widget
//! (`EdenSkillRecharge`) and `EdenSkillEffectMonitor` are on and the map is not
//! loading. Nothing is sent.
//!
//! Eden-original glue; the rules are `eden_ui::game::skillbar_effects`'.

use eden_client::agent_text::filter::MissionMap;
use eden_client::options::TimerPrefs;
use eden_ui::game::Tree;
use eden_ui::game::skillbar_effects::{
    EffectBox, EffectMonitorPrefs, EffectMonitorView, SkillbarEffects, SlotEffects,
};
use eden_ui::game::widgets::countdown::ms_of;

impl super::WorldUi {
    /// `SkillbarWidget::Update` + `Draw`'s effect monitor.
    pub(super) fn skillbar_effects_frame(&mut self, tree: &mut Tree, timers: &TimerPrefs) {
        let prefs = EffectMonitorPrefs::from_prefs(self.options.prefs());
        let loading = self.name_context.map == Some(MissionMap::Loading);
        let slots = (prefs.shown && !loading)
            .then(|| self.skill_host.slots_for_effects(tree))
            .flatten();
        let Some(slots) = slots else {
            if let Some(m) = self.skillbar_effects.take() {
                m.close(tree);
            }
            return;
        };
        let effects = &self.effect_host;
        let view = EffectMonitorView {
            slots: slots.map(|(slot, skill)| SlotEffects {
                slot,
                effects: skill
                    .and_then(|s| effects.left_and_share(s))
                    .map(|(left, progress)| EffectBox {
                        progress,
                        remaining_ms: ms_of(left),
                    })
                    .into_iter()
                    .collect(),
            }),
            prefs,
            timers: *timers,
        };
        self.skillbar_effects
            .get_or_insert_with(|| SkillbarEffects::open(tree))
            .set(tree, view);
    }
}

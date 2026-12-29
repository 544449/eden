//! The Options rows of GWToolbox's skill bar effect monitor
//! (`SkillbarWidget::DrawSettingsInternal` 468–501, `origin/dev`); the monitor
//! itself is `eden_ui::game::skillbar_effects`.
//!
//! Source: transcribed from GWToolbox++ `SkillbarWidget.{h,cpp}`
//! (`origin/dev`).

/// `effect_monitor_offset`'s row, stored `+ OFFSET_BIAS` (**OURS**: a pref
/// is unsigned; GWToolbox's `DragInt(…, -200, 200)`, default -100).
pub const OFFSET_BIAS: u32 = 200;
/// `effect_monitor_offset`: default, min, max (biased).
pub const OFFSET_ROW: [u32; 3] = [OFFSET_BIAS - 100, 0, 2 * OFFSET_BIAS];
/// `effect_monitor_size`, px (`DragFloat(…, text_size_min,
/// text_size_max)` = 16..48; default 20).
pub const SIZE_PX_ROW: [u32; 3] = [20, 16, 48];
/// `font_effects`, px (clamped 16..48 on load; default 16).
pub const TEXT_PX_ROW: [u32; 3] = [16, 16, 48];

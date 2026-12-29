//! GWToolbox's "Chat Commands for Toolbox Settings"
//! (`ChatCommands.cpp` 1703-1752, `DrawToolboxSettingChatCommandsHelp`): a
//! "Filter settings..." field (`tb_setting_filter`) and, under it, the
//! `/tb_setting` syntax of each Eden switch whose slug or key holds the
//! filter (`eden_client::qol::config_cmd::help_lines`). The row's line (its
//! label) says what the commands do. With no filter, no lines (GWToolbox
//! then shows its sections collapsed; Eden has the one).
//!
//! Source: behaviour from GWToolbox++ `ChatCommands.cpp` (`d67747b9b`).

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::edit_box::EditBox;
use super::super::widgets::label::Label;
use super::super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree, Unit,
};

/// The field's frame name.
pub const FIELD: &str = "EdenTbSettingFilter";

/// The pane's frame: the field, then one label per line.
#[derive(Debug, Default)]
struct Area;

impl Control for Area {
    fn kind(&self) -> &'static str {
        "eden_tb_setting_help"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// The pane's control, added by the page build.
#[must_use]
pub fn area() -> Box<dyn Control> {
    Box::new(Area)
}

/// Whether `id` is a help pane.
pub fn is_area(tree: &mut Tree, id: FrameId) -> bool {
    tree.control_mut::<Area>(id).is_some()
}

/// The field in a new pane `area`.
pub fn build(tree: &mut Tree, area: FrameId) -> FrameId {
    let mut edit = EditBox::new();
    edit.set_prompt(Some(StringKey::Eden {
        text: EdenText::OptionsTbSettingFilterHint,
        num: None,
    }));
    let field = tree.add(area, FrameSpec::new(Rect::default(), Box::new(edit)));
    tree.set_identity(field, None, Some(FIELD));
    field
}

/// The pane holding `field`, when `field` is a pane's field.
pub fn pane_of(tree: &mut Tree, field: FrameId) -> Option<FrameId> {
    let area = tree.parent(field)?;
    is_area(tree, area).then_some(area)
}

/// The field's text changed: the lines under it follow
/// (`config_cmd::help_lines`).
pub fn refilter(tree: &mut Tree, area: FrameId) {
    let Some(&field) = tree.children(area).first() else {
        return;
    };
    let typed = tree
        .control_mut::<EditBox>(field)
        .map_or_default(|e| String::from_utf16_lossy(e.typed_units()));
    let lines = eden_client::qol::config_cmd::help_lines(&typed);
    for old in tree
        .children(area)
        .iter()
        .skip(1)
        .copied()
        .collect::<Vec<_>>()
    {
        tree.remove(old);
    }
    for line in lines {
        let label = Label::new(
            LabelText::Authored(RichText::from_text(&line)),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(LayoutFlags::NO_WRAP),
        );
        let id = tree.add(area, FrameSpec::new(Rect::default(), Box::new(label)));
        tree.set_mouse_enabled(id, false);
    }
}

/// The field and the lines stacked in a pane `width` wide (`row_h` the
/// field's height, `line_h` a line's); the pane's height.
pub fn layout(tree: &mut Tree, area: FrameId, width: Unit, row_h: Unit, line_h: Unit) -> Unit {
    let kids = tree.children(area).to_vec();
    let mut y = 0.0;
    for (i, id) in kids.into_iter().enumerate() {
        let h = if i == 0 { row_h } else { line_h };
        tree.set_rect(id, Rect::new(0.0, y, width, h));
        y += h;
    }
    y
}

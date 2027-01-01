//! A page's rows become frames.

use super::super::list_edit::ListEditor;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{Button, ButtonSkin};
use super::super::widgets::check_box::CheckBox;
use super::super::widgets::drop_list::DropList;
use super::super::widgets::edit_box::{EditBox, EditStyle};
use super::super::widgets::label::Label;
use super::super::{FrameId, FrameSpec, Rect, TextSource, Tree};
use super::element_rows::{toolbox_window_rows, with_breakout_rows};
use super::pages::{Action, HUD_WINDOWS, Row, Text};
use super::sliders::{GAMMA_STEPS, QUALITY_STEPS, stepped};
use super::{
    BOND_BOX, Built, EDIT_DIGITS, HEADER_STYLE, LIST_CONTROL, MODULE_BOX, NUMBER_CHARS, TITLE_BOX,
    pages, registry, setting_help, values,
};
use eden_client::eden_text::EdenText;
use eden_client::options::{EdenPref, OptionsPrefs, PrefId, enum_pref};

/// The desktop's interface size, which the mobile interface has its own for.
pub(super) const INTERFACE_SIZE: PrefId = PrefId::Enum(enum_pref::INTERFACE_SIZE);

/// The boxes (and lines over them) a list row stands for; `None` for any
/// other row.
fn boxes(tree: &Tree, row: Row) -> Option<Vec<Row>> {
    let check = |name, text, pref, enabled_by| Row::Check {
        name,
        text,
        pref,
        inverted: false,
        enabled_by,
    };
    Some(match row {
        // One box per HUD window Eden has a frame for.
        Row::Windows => {
            let root = tree.root();
            HUD_WINDOWS
                .iter()
                .filter(|hud| tree.find_child_by_name(root, hud.name).is_some())
                .map(|hud| {
                    let pref = PrefId::WindowVisible(hud.pref);
                    check(hud.name, Text::Client(hud.title), pref, None)
                })
                .collect()
        }
        // The Bonds widget's line "Skills enabled for bond monitor:" and one
        // box per bond (`BondsWidget.cpp` 481-491), each labelled with its
        // skill's client name, under the widget's switch.
        Row::Bonds => {
            let line = Row::Note(Text::Eden(EdenText::OptionsBondsEnabled));
            let by = Some(PrefId::Eden(EdenPref::Bonds));
            let bonds = (0..=u8::MAX).zip(&eden_client::qol::bonds::NAME_IDS);
            std::iter::once(line)
                .chain(bonds.map(|(b, &name)| {
                    check(BOND_BOX, Text::Client(name), PrefId::BondEnabled(b), by)
                }))
                .collect()
        }
        // One box per tracked title, under the tracker's.
        Row::Titles => {
            let by = Some(PrefId::Eden(EdenPref::TitleTracker));
            (0..=u8::MAX)
                .zip(&eden_client::title_track::NAME_IDS)
                .map(|(t, &name)| check(TITLE_BOX, Text::Client(name), PrefId::TitleShown(t), by))
                .collect()
        }
        // GWToolbox's "Enable the following features:" (`ToolboxSettings.cpp`
        // 357-389): the heading, its line, then one box per
        // [`registry::MODULES`] row over the feature's own switch
        // (`layout_page` sets them in columns).
        Row::Modules => {
            let head = [
                Row::Header(Text::Eden(EdenText::OptionsModulesHeader)),
                Row::Note(Text::Eden(EdenText::OptionsModulesNote)),
            ];
            let modules = registry::MODULES.iter().map(|m| {
                let pref = PrefId::Eden(m.pref);
                check(MODULE_BOX, Text::Eden(m.label), pref, None)
            });
            head.into_iter().chain(modules).collect()
        }
        _ => return None,
    })
}

/// Adds page `index`'s `rows` to `view`.
#[allow(clippy::too_many_lines, reason = "one page build, row by row")]
pub(super) fn build_page(
    tree: &mut Tree,
    view: FrameId,
    index: usize,
    rows: &[Row],
    prefs: &OptionsPrefs,
    out: &mut Vec<Built>,
) {
    for &row in &with_breakout_rows(rows) {
        if let Row::ToolboxWindow { slot } = row {
            build_page(tree, view, index, &toolbox_window_rows(slot), prefs, out);
            continue;
        }
        let row = match row {
            Row::Drop { pref, .. } if tree.is_mobile() && pref == INTERFACE_SIZE => {
                pages::MOBILE_SCALE
            }
            row => row,
        };
        for row in boxes(tree, row).unwrap_or_else(|| vec![row]) {
            build_row(tree, view, index, row, prefs, out);
        }
    }
}

/// One row's frames on `view`.
#[allow(clippy::too_many_lines, reason = "one arm per row kind")]
fn build_row(
    tree: &mut Tree,
    view: FrameId,
    index: usize,
    row: Row,
    prefs: &OptionsPrefs,
    out: &mut Vec<Built>,
) {
    let text_frame = |tree: &mut Tree, text: Text, style: u32| {
        // A control row's label sits centred on its control.
        let flags = if style == HEADER_STYLE || matches!(row, Row::Note(_)) {
            LayoutFlags(0)
        } else {
            LayoutFlags(LayoutFlags::V_CENTRE)
        };
        let label = Label::new(text.label(), text.source(), style, 0, flags);
        let id = tree.add(view, FrameSpec::new(Rect::default(), Box::new(label)));
        tree.set_mouse_enabled(id, false);
        id
    };
    let (label, control) = match row {
        Row::Header(text) => (Some(text_frame(tree, text, HEADER_STYLE)), None),
        Row::Note(text) => (Some(text_frame(tree, text, u32::MAX)), None),
        Row::Check {
            name,
            text,
            pref,
            inverted,
            ..
        } => {
            let cb = CheckBox::new(text.label(), text.source(), prefs.on(pref) != inverted);
            let id = tree.add(view, FrameSpec::new(Rect::default(), Box::new(cb)));
            tree.set_identity(id, None, Some(name));
            (None, Some(id))
        }
        Row::Drop {
            name, text, items, ..
        } => {
            let label = text_frame(tree, text, u32::MAX);
            let rows: Vec<LabelText> = items.iter().map(|&(t, _)| t.label()).collect();
            let d = DropList::new(rows, TextSource::None, 0);
            let id = tree.add(view, FrameSpec::new(Rect::default(), Box::new(d)));
            tree.set_identity(id, None, Some(name));
            (Some(label), Some(id))
        }
        Row::Slider {
            name,
            text,
            min,
            max,
            ..
        } => {
            let label = text_frame(tree, text, u32::MAX);
            let id = tree.add(
                view,
                FrameSpec::new(Rect::default(), Box::new(stepped(max.saturating_sub(min)))),
            );
            tree.set_identity(id, None, Some(name));
            (Some(label), Some(id))
        }
        // A digits-only box (a decimal one takes any text and applies
        // what parses); the value is set by `sync`.
        Row::Number {
            name,
            text,
            decimal,
            ..
        } => {
            let label = text_frame(tree, text, u32::MAX);
            let mut edit = EditBox::new();
            if !decimal {
                edit.set_style(EditStyle::from_bits(EDIT_DIGITS));
            }
            // The count holds the end too, as the client's.
            edit.set_max_char_count(NUMBER_CHARS + 1);
            edit.set_submit_on_enter(true);
            let id = tree.add(view, FrameSpec::new(Rect::default(), Box::new(edit)));
            tree.set_identity(id, None, Some(name));
            (Some(label), Some(id))
        }
        // The value is set by `sync`.
        Row::Colour { name, text, .. } => {
            let label = text_frame(tree, text, u32::MAX);
            // [swatch][hex edit].
            let id = super::super::widgets::colour_pick::add_low_field(
                tree,
                view,
                0,
                super::super::widgets::colour_pick::HexFormat::Css,
            );
            tree.set_identity(id, None, Some(name));
            (Some(label), Some(id))
        }
        Row::Quality => {
            // "Visual quality:" over "Fastest" … "Highest Quality".
            let label = text_frame(tree, Text::Client(0x54d), u32::MAX);
            let id = tree.add(
                view,
                FrameSpec::new(Rect::default(), Box::new(stepped(QUALITY_STEPS))),
            );
            tree.set_identity(id, Some(0xe), Some("SliderQuality"));
            (Some(label), Some(id))
        }
        Row::Gamma => {
            let label = text_frame(tree, Text::Client(0x558), u32::MAX);
            let id = tree.add(
                view,
                FrameSpec::new(Rect::default(), Box::new(stepped(GAMMA_STEPS))),
            );
            tree.set_identity(id, Some(0x1a), Some("SliderGamma"));
            (Some(label), Some(id))
        }
        // Empty and hidden until `OptionsWindow::set_status`.
        Row::Status(_) => {
            let label = Label::new(
                LabelText::Authored(super::super::ui_art::RichText::from_text("")),
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            );
            let id = tree.add(view, FrameSpec::new(Rect::default(), Box::new(label)));
            tree.set_mouse_enabled(id, false);
            tree.set_visible(id, false);
            (Some(id), None)
        }
        Row::Button { name, text, action } => {
            let b = Button::new(text.label(), text.source(), ButtonSkin::Standard);
            let id = tree.add(view, FrameSpec::new(Rect::default(), Box::new(b)));
            tree.set_identity(id, None, Some(name));
            // "Undo Changes" is made disabled.
            tree.set_enabled(id, !matches!(action, Action::Pending | Action::UndoChanges));
            (None, Some(id))
        }
        // The heading, and the editor's frame
        // (`OptionsWindow::set_lists` builds into it).
        Row::List { text, .. } => {
            let label = text_frame(tree, text, u32::MAX);
            let id = tree.add(view, FrameSpec::new(Rect::default(), ListEditor::area()));
            tree.set_identity(id, None, Some(LIST_CONTROL));
            (Some(label), Some(id))
        }
        // The line, then the field and its lines.
        Row::SettingCommands { text } => {
            let label = text_frame(tree, text, u32::MAX);
            let id = tree.add(view, FrameSpec::new(Rect::default(), setting_help::area()));
            let _field = setting_help::build(tree, id);
            (Some(label), Some(id))
        }
        // Built by `KeysPane::build`; the list rows are their boxes ([`boxes`]).
        // Its text is the value label's (`values::ValueUnit::Clear`).
        Row::Keys
        | Row::Windows
        | Row::Titles
        | Row::Remainder { .. }
        | Row::Bonds
        | Row::Modules
        | Row::ToolboxWindow { .. } => (None, None),
    };
    let ends = pages::slider_ends(row).map(|[left, right]| {
        let mut end = |text: Text, side: u32| {
            let flags = LayoutFlags(LayoutFlags::V_CENTRE | side);
            let label = Label::new(text.label(), text.source(), u32::MAX, 0, flags);
            let id = tree.add(view, FrameSpec::new(Rect::default(), Box::new(label)));
            tree.set_mouse_enabled(id, false);
            id
        };
        [end(left, 0), end(right, LayoutFlags::RIGHT)]
    });
    let value = values::unit(row).map(|unit| values::add(tree, view, unit));
    out.push(Built {
        row,
        page: index,
        label,
        control,
        value,
        ends,
    });
}

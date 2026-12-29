//! The window built: its frames in creation order, and its height.

use super::layout::{RowHeights, Shape, border_height, native_heights, window_height};
use super::view::{PartyView, title};
use super::{
    FORM, FORM_DEF_SIZE, FORM_MIN, FORM_RECT, INVITE_EDIT_STYLE, InviteButton, MANAGE_MIN,
    MIN_WIDTH, PartyWindow, Section, SectionFrames, TITLE, WINDOW_KEY, WINDOW_STYLE, hard_mode,
    invite, set_rect, text,
};
use crate::game::skills_window::parts::{BorderBox, GroupHeader, WideGap};
use crate::game::text::{LabelText, LayoutFlags};
use crate::game::widgets::button::{Button, ButtonSkin};
use crate::game::widgets::edit_box::{EditBox, EditStyle, TAB_STOP_STYLE};
use crate::game::widgets::label::Label;
use crate::game::widgets::scroll_view::ScrollView;
use crate::game::widgets::window_frame::{Window, client_border};
use crate::game::{Control, FrameId, FrameSpec, Nonclient, Rect, TextSource, Tree};

/// A frame of `control` under `parent`, at the origin until laid out.
pub(super) fn add(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    tree.add(parent, FrameSpec::new(Rect::default(), control))
}

impl PartyWindow {
    /// Opens the window for `view` at its default rect.
    pub fn open(tree: &mut Tree, view: &PartyView) -> Self {
        Self::open_placed(tree, view, None)
    }

    /// Opens the window for `view`, placed by the forms file's `GmView-Party` when
    /// there is one and keyed preference-window id `0x4c` ([`WINDOW_KEY`]). The
    /// height is the native one ([`native_heights`] and the client border), at least
    /// the form's [`FORM_MIN`]; the size update then sets the minimum and
    /// [`window_height`] as the height. Without the form: [`FORM_RECT`] locked
    /// top-right (`forms.rs`).
    #[allow(clippy::too_many_lines, reason = "one window's parts, in order")]
    pub fn open_placed(
        tree: &mut Tree,
        view: &PartyView,
        forms: Option<&eden_client::ui_forms::UiForms>,
    ) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let [fx, fy, fw, _] = FORM_RECT;
        let rows = RowHeights::on(tree);
        let [formation, _] = native_heights(&Shape::of(view), rows);
        let native = formation + border_height();
        let rect = Rect::new(
            (screen.w + fx - FORM_DEF_SIZE[0]).max(0.0),
            fy,
            fw,
            native.max(FORM_MIN[1]),
        );
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::Client(crate::game::strings::TextSlot::new(title(view))),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            // The drag band is the caption: the style's top client border.
            // No own minimum where parties form: the form's holds.
            Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
            crate::game::window_styles::WindowKind::Style(WINDOW_STYLE),
            [0.0, 0.0],
        ));
        let window = add_window(tree, spec, forms);
        tree.set_identity(window, None, Some("Party"));
        // A restore keeps the height the window size update sets.
        tree.set_native_height(window);
        let button = |tree: &mut Tree, id: u32, skin: ButtonSkin| {
            let button = Button::new(LabelText::client(id), TextSource::Authored(id), skin);
            add(tree, window, Box::new(button))
        };
        // The party buttons: the check skin ([`BUTTON_SIZE`]).
        let buttons = [
            button(tree, text::KICK, ButtonSkin::Check),
            button(tree, text::LEAVE, ButtonSkin::Check),
            button(tree, text::SEARCH, ButtonSkin::Check),
        ];
        // The mission button has the same.
        let mission = button(tree, text::ENTER_MISSION, ButtonSkin::Check);
        let hard_mode = add_hard_mode(tree, window);
        let gap = add(tree, window, Box::new(WideGap));
        // Under the rows and the buttons it goes round.
        let join = add(tree, window, Box::new(BorderBox));
        let invite_button = add(tree, window, Box::new(InviteButton::default()));
        let invite_edit = add(tree, window, Box::new(invite_edit()));
        let view_id = add(tree, window, Box::new(ScrollView::new(0.0)));
        // Lists 3 and 4's group headers, with their expanders, opened, hidden.
        let sections = Section::ALL.map(|s| {
            let group = GroupHeader {
                name: LabelText::client(s.header()),
                open: true,
                fixed: false,
            };
            let header = add(tree, view_id, Box::new(group));
            tree.set_visible(header, false);
            SectionFrames {
                header,
                bars: Vec::new(),
                buttons: Vec::new(),
            }
        });
        // The join panel's buttons (the check skin; disabled at creation).
        let answer = [
            button(tree, invite::ACCEPT, ButtonSkin::Check),
            button(tree, invite::DECLINE, ButtonSkin::Check),
        ];
        let mut out = Self {
            window,
            buttons,
            mission,
            hard_mode,
            gap,
            join,
            invite_button,
            invite_edit,
            invite_target: None,
            invite_followed: false,
            view: view_id,
            rows: Vec::new(),
            picks: None,
            henchmen: Vec::new(),
            sections,
            closed: [false; 2],
            minions: None,
            minions_closed: [false; 2],
            sent: Vec::new(),
            received: Vec::new(),
            answer,
            sent_selected: None,
            sent_parties: Vec::new(),
            target_party: None,
            received_selected: None,
            received_parties: Vec::new(),
            answered: false,
            leader: false,
            shape: Shape::default(),
            count: view.count(),
            laid: None,
            tick_toggle: false,
            members: Vec::new(),
            member_selected: None,
            target: None,
            me: None,
            locked: false,
            outpost: false,
            formation: !Shape::of(view).no_formation,
        };
        out.update(tree, view);
        // The client's window sizes itself as members arrive and can shrink below the
        // form's 240; Eden opens on the built party, so it sizes it here.
        out.update_window_size(tree);
        out
    }

    /// The minimum becomes `{200, formation − manage + 100}` and the height
    /// [`window_height`], the top edge kept (the form's lock `tr`).
    pub(super) fn update_window_size(&self, tree: &mut Tree) {
        let rows = RowHeights::on(tree);
        let [formation, manage] = native_heights(&self.shape, rows);
        tree.set_min_size(self.window, [MIN_WIDTH, formation - manage + MANAGE_MIN]);
        let mut h = window_height(&self.shape, rows, border_height());
        // Not down over the mobile interface's buttons while the window's
        // least height allows it: the roster scrolls.
        if let Some(place) = tree.mobile_place(WINDOW_KEY) {
            let least = formation - manage + MANAGE_MIN;
            h = h.min(place.h.max(least));
        }
        if let Some(r) = tree.rect(self.window) {
            set_rect(tree, self.window, Rect::new(r.x, r.y, r.w, h));
        }
    }
}

/// Adds the window frame `spec` under the root, keyed [`WINDOW_KEY`]: placed
/// by [`FORM`] when `forms` has it, else at `spec.rect` with [`FORM_RECT`]'s
/// lock (`tr`) and [`FORM_MIN`].
pub(super) fn add_window(
    tree: &mut Tree,
    spec: FrameSpec,
    forms: Option<&eden_client::ui_forms::UiForms>,
) -> FrameId {
    let root = tree.root();
    let form = forms.and_then(|f| f.form(FORM.0));
    let placed = match form {
        Some(form) => crate::game::forms::add_form_window(
            tree,
            root,
            spec,
            form,
            FORM.1,
            crate::game::forms::SafeZone::NONE,
        )
        .map(|id| {
            let flags = form
                .control(FORM.1)
                .map_or(0, |ctl| crate::game::forms::anchor_flags(form, ctl));
            (id, flags)
        }),
        None => Err(spec),
    };
    match placed {
        Ok((id, flags)) => {
            tree.anchor_window(id, WINDOW_KEY, flags);
            id
        }
        Err(spec) => {
            let id = tree.add(root, spec);
            tree.set_min_size(id, FORM_MIN);
            tree.anchor_window(
                id,
                WINDOW_KEY,
                crate::game::layout::frame_flags::RIGHT | crate::game::layout::frame_flags::TOP,
            );
            id
        }
    }
}

/// The hard mode row's frames under `window`: the normal button, the
/// hard button and the label (default text style, mouse off).
fn add_hard_mode(tree: &mut Tree, window: FrameId) -> [FrameId; 3] {
    let mut button = |hard: bool| add(tree, window, Box::new(hard_mode::HardModeButton::new(hard)));
    let normal = button(false);
    let hard = button(true);
    let text = Label::new(
        LabelText::client(hard_mode::text::NORMAL),
        TextSource::Authored(hard_mode::text::NORMAL),
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
    );
    let label = add(tree, window, Box::new(text));
    tree.set_mouse_enabled(label, false);
    [normal, hard, label]
}

/// The invite row's edit, the party window's and the Party Search window's.
pub(in crate::game) fn invite_edit() -> EditBox {
    let mut edit = EditBox::new();
    edit.set_style(EditStyle::from_bits(INVITE_EDIT_STYLE));
    // Not a tab stop: a press on the window (its caption, a
    // drag) does not focus the edit, nor does Tab.
    edit.set_tab_stop(INVITE_EDIT_STYLE & TAB_STOP_STYLE != 0);
    // Enter sends the invite, then drops the focus: [`PartyWindow::notify`].
    edit.set_submit_on_enter(true);
    edit
}

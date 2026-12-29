//! The mobile interface's thumb buttons and the action cluster's form: the
//! client's section `GmMobileActionCluster` (skill slots, action button,
//! three select buttons, three gutters), read from the user's forms file.

use eden_client::ui_forms::{UiForm, UiForms};

use super::super::skin::{self, ImageCell};
use super::super::weapon_bar::{self, SlotView};
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    Tree, Unit,
};

/// The cluster's section of the forms file.
const FORM: &str = "GmMobileActionCluster";
/// Its skill slots, by hotkey.
const SKILLS: [&str; 8] = [
    "Skill1", "Skill2", "Skill3", "Skill4", "Skill5", "Skill6", "Skill7", "Skill8",
];
/// Its buttons.
const BUTTONS: [(&str, ThumbButton); 4] = [
    ("ActionButton", ThumbButton::Action),
    ("SelectLeft", ThumbButton::SelectPrevious),
    ("SelectClosest", ThumbButton::SelectNearest),
    ("SelectRight", ThumbButton::SelectNext),
];
/// Its gutters: they take the presses that miss a button, so a near miss
/// does not reach the world.
const GUTTERS: [&str; 3] = ["TapGutter1", "TapGutter2", "TapGutter3"];

/// The select buttons' strip: previous, nearest, next.
const SELECT_ART: u32 = 382_154;
/// Its cell and sheet, texels.
const SELECT_CELLS: ([u32; 2], [u32; 2]) = ([64, 64], [256, 64]);
/// How far a select button's picture reaches past the button on each side.
const SELECT_OVERHANG: Unit = 8.0;
/// The strip of the runner (off, on) and the magnifier (off, on).
const TOGGLE_ART: u32 = 388_717;
/// Its cell and sheet, texels.
const TOGGLE_CELLS: ([u32; 2], [u32; 2]) = ([128, 128], [512, 128]);
/// The menu symbols' strip; cell 0 is the three bars.
const MENU_ART: u32 = 387_041;
/// Its cell and sheet, texels.
const MENU_CELLS: ([u32; 2], [u32; 2]) = ([64, 64], [1024, 64]);

/// A button of the mobile interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbButton {
    /// The default action on the target; shows the active weapon set.
    Action,
    /// Selects the previous agent on the screen.
    SelectPrevious,
    /// Selects the nearest enemy.
    SelectNearest,
    /// Selects the next agent on the screen.
    SelectNext,
    /// Runs on until stopped.
    Autorun,
    /// Shows every name while it is held.
    Labels,
    /// The menu.
    Menu,
}

/// What the pointer did to a [`ThumbButton`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbPress {
    /// Pressed.
    Down,
    /// Let go: over the button (a click) or elsewhere.
    Up {
        /// Over the button.
        inside: bool,
    },
}

/// The cluster's children. Some reach past the form's edges, and a frame's
/// child takes no press outside it, so the frame is the box around them all
/// ([`Self::outer`]) and they are shares of that.
#[derive(Clone, Debug, PartialEq)]
pub struct ClusterForm {
    /// The form's width over its height.
    pub aspect: f32,
    /// The box around the children, shares of the form.
    bounds: Rect,
    skills: [Rect; 8],
    buttons: [Rect; 4],
    gutters: [Rect; 3],
}

impl ClusterForm {
    /// The section in `forms`; `None` when it or one of its children is
    /// missing.
    #[must_use]
    pub fn read(forms: &UiForms) -> Option<Self> {
        let form = forms.form(FORM)?;
        let [w, h] = form.def_size.map(Unit::from);
        (w > 0.0 && h > 0.0).then_some(())?;
        let mut read = Self {
            aspect: w / h,
            bounds: Rect::default(),
            skills: shares(form, SKILLS)?,
            buttons: shares(form, BUTTONS.map(|(name, _)| name))?,
            gutters: shares(form, GUTTERS)?,
        };
        let mut edges = [0.0_f32, 0.0, 1.0, 1.0];
        for r in read.children() {
            let [x0, y0, x1, y1] = edges;
            edges = [
                x0.min(r.x),
                y0.min(r.y),
                x1.max(r.right()),
                y1.max(r.bottom()),
            ];
        }
        let [x0, y0, x1, y1] = edges;
        let b = Rect::new(x0, y0, x1 - x0, y1 - y0);
        for r in read.children() {
            *r = Rect::new((r.x - b.x) / b.w, (r.y - b.y) / b.h, r.w / b.w, r.h / b.h);
        }
        read.bounds = b;
        Some(read)
    }

    fn children(&mut self) -> impl Iterator<Item = &mut Rect> {
        let all = self.skills.iter_mut().chain(&mut self.buttons);
        all.chain(&mut self.gutters)
    }

    /// The frame's rect for the form placed at `form`.
    #[must_use]
    pub fn outer(&self, form: Rect) -> Rect {
        let b = self.bounds;
        Rect::new(
            form.x + b.x * form.w,
            form.y + b.y * form.h,
            b.w * form.w,
            b.h * form.h,
        )
    }
}

/// The controls `names` of `form`, as shares of its size.
fn shares<const N: usize>(form: &UiForm, names: [&'static str; N]) -> Option<[Rect; N]> {
    let [form_w, form_h] = form.def_size.map(Unit::from);
    let mut out = [Rect::default(); N];
    for (share, name) in out.iter_mut().zip(names) {
        let control = form.control(name)?;
        let [x, y] = control.pos.map(Unit::from);
        let [w, h] = control.size.map(Unit::from);
        *share = Rect::new(x / form_w, y / form_h, w / form_w, h / form_h);
    }
    Some(out)
}

/// The action cluster's frames beside its skill slots.
#[derive(Debug)]
pub struct Cluster {
    form: ClusterForm,
    buttons: [FrameId; 4],
    gutters: [FrameId; 3],
}

impl Cluster {
    /// Adds the buttons and the gutters, under them, to the cluster `parent`.
    pub fn open(tree: &mut Tree, parent: FrameId, form: ClusterForm) -> Self {
        let gutters = GUTTERS.map(|_| {
            let id = tree.add(parent, FrameSpec::new(Rect::default(), Box::new(Gutter)));
            tree.set_layer(id, -1);
            id
        });
        let buttons = BUTTONS.map(|(_, b)| open(tree, parent, Rect::default(), b));
        Self {
            form,
            buttons,
            gutters,
        }
    }

    /// Places the cluster's children in its `size`; the skill slots are
    /// `slots`.
    pub fn layout(&self, tree: &mut Tree, size: [Unit; 2], slots: &[FrameId; 8]) {
        let [w, h] = size;
        let f = &self.form;
        let all = slots.iter().zip(&f.skills);
        let all = all.chain(self.buttons.iter().zip(&f.buttons));
        for (&id, r) in all.chain(self.gutters.iter().zip(&f.gutters)) {
            tree.set_rect(id, Rect::new(r.x * w, r.y * h, r.w * w, r.h * h));
        }
    }

    /// Shows the weapon set `slot` on the action button.
    pub fn set_weapon(&self, tree: &mut Tree, slot: SlotView) {
        let [action, ..] = self.buttons;
        if let Some(b) = tree.control_mut::<ThumbFrame>(action) {
            b.weapon = slot;
        }
    }

    /// The frame and kind of each button.
    pub fn buttons(&self) -> impl Iterator<Item = (FrameId, ThumbButton)> + '_ {
        self.buttons.iter().copied().zip(BUTTONS.map(|(_, b)| b))
    }
}

/// Adds `button` to `parent` at `rect`.
pub fn open(tree: &mut Tree, parent: FrameId, rect: Rect, button: ThumbButton) -> FrameId {
    tree.add(
        parent,
        FrameSpec::new(
            rect,
            Box::new(ThumbFrame {
                button,
                on: false,
                weapon: SlotView::default(),
                presses: Vec::new(),
            }),
        ),
    )
}

/// Draws the button `id` as on ([`ThumbButton::Autorun`],
/// [`ThumbButton::Labels`]) or off.
pub fn set_on(tree: &mut Tree, id: FrameId, on: bool) {
    if let Some(b) = tree.control_mut::<ThumbFrame>(id) {
        b.on = on;
    }
}

/// The oldest press or release of the button `id` not taken yet: one frame
/// may bring both, each with its own notify.
pub fn take_press(tree: &mut Tree, id: FrameId) -> Option<(ThumbButton, ThumbPress)> {
    let b = tree.control_mut::<ThumbFrame>(id)?;
    let press = (!b.presses.is_empty()).then(|| b.presses.remove(0))?;
    Some((b.button, press))
}

/// One button.
#[derive(Debug)]
struct ThumbFrame {
    button: ThumbButton,
    on: bool,
    /// The action button's weapon set.
    weapon: SlotView,
    /// Not taken yet, oldest first.
    presses: Vec<ThumbPress>,
}

impl Control for ThumbFrame {
    fn kind(&self) -> &'static str {
        "thumb_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let toggle = u32::from(self.on);
        let (art, (cell, sheet), index, over) = match self.button {
            ThumbButton::Action => {
                let r = view.rect;
                let side = r.w.min(r.h);
                let square = Rect::new(
                    r.x + (r.w - side) * 0.5,
                    r.y + (r.h - side) * 0.5,
                    side,
                    side,
                );
                weapon_bar::draw_model(&self.weapon, square, 1.0, out, res, view.scale);
                return;
            }
            ThumbButton::SelectPrevious => (SELECT_ART, SELECT_CELLS, 0, SELECT_OVERHANG),
            ThumbButton::SelectNearest => (SELECT_ART, SELECT_CELLS, 1, SELECT_OVERHANG),
            ThumbButton::SelectNext => (SELECT_ART, SELECT_CELLS, 2, SELECT_OVERHANG),
            ThumbButton::Autorun => (TOGGLE_ART, TOGGLE_CELLS, toggle, 0.0),
            ThumbButton::Labels => (TOGGLE_ART, TOGGLE_CELLS, toggle.saturating_add(2), 0.0),
            ThumbButton::Menu => (MENU_ART, MENU_CELLS, 0, 0.0),
        };
        let r = view.rect;
        skin::image(
            out,
            res,
            art,
            Some(ImageCell { index, cell, sheet }),
            Rect::new(r.x - over, r.y - over, r.w + 2.0 * over, r.h + 2.0 * over),
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.presses.push(match ev {
            FrameEvent::Press(_) => ThumbPress::Down,
            FrameEvent::Release { inside } => ThumbPress::Up { inside },
            FrameEvent::Enter | FrameEvent::Leave | FrameEvent::Drag(_) => return None,
        });
        Some(Notify::Activated(view.id))
    }
}

/// A gutter: nothing to see, and its presses go nowhere.
#[derive(Debug)]
struct Gutter;

impl Control for Gutter {
    fn kind(&self) -> &'static str {
        "tap_gutter"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

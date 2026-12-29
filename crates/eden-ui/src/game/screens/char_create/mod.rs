//! The character-creation screen: one frame with sixteen children shown and
//! hidden per state.
//!
//! | Here | Client |
//! |---|---|
//! | [`CHILDREN`] | the screen's parts; the child code is the index |
//! | [`CharCreateScreen::update_state`] | show/hide per state, `StateTitle`'s text, the state's form |
//! | [`STATE_FORMS`], [`STATE_TITLES`] | each state's form and title |
//! | [`CharCreateScreen::event`] | the screen's buttons and picks |
//! | the four nav buttons ([`nav`]) | Cancel / Create / Next / Prev: texts `0x1b` / `0x1bf` / `0x1c` / `0x1b` |
//! | [`state_bar`] | the step bar |
//! | [`context`] | the create context |
//!
//! **A screen emits, the shell decides**:
//! Cancel on the first state is [`PregameEvent::CreateCancelled`]; a state
//! change is [`PregameEvent::PreviewCamera`]. No event carries text.
//!
//! Every page is built. The
//! mobile flow is out of scope.

pub mod appearance;
pub mod art;
pub mod body;
pub mod cards;
pub mod context;
pub mod name;
pub mod name_rules;
pub mod pages;
pub mod state_bar;

use eden_client::ui_forms::UiForms;

use super::super::forms::plain::PlainForms;
use super::super::forms::{SafeZone, place_form};
use super::super::layout::frame_flags;
use super::super::skin;
use super::super::text::LabelText;
use super::super::viewport::ViewportFrame;
use super::super::widgets::button::Button;
use super::super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    UiSound, Unit,
};
use super::char_select::{UNDER_CHILDREN, button_skin};
use super::{BACKDROP, PregameEvent, PregameModel};
use context::{CreateContext, CreateState};
use state_bar::{StateBar, TitleFrame, camera_mode};

/// Every creation-screen click.
pub const CLICK_SOUND: UiSound = UiSound { file_id: 175_328 };

/// The first card scene of the creation dolls: the Sex page's two cards and
/// the expanded picker's thumbnails, past any roster's.
pub const CREATE_SCENE_BASE: usize = 0x4000;

/// Creation doll `i`'s scene ([`CharCreateScreen::create_dolls`]'s `i`-th).
pub fn create_scene(i: usize) -> Option<super::super::ViewportId> {
    super::super::viewport::card_scene(CREATE_SCENE_BASE.checked_add(i)?)
}

/// A Sex card's render target, 256 × 512: the card's 0.4 × 0.8 face.
pub const SEX_CARD_TEXELS: [u32; 2] = [256, 512];

/// What a creation doll is drawn as: the shell picks its target size, camera
/// and background by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DollKind {
    /// Sex card `sex`.
    SexCard(u8),
    /// A face of the pick for this property.
    Face(eden_client::ui_creation::AppearanceProperty),
}

/// One creation doll: the look and how it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CreateDoll {
    /// The look it renders.
    pub look: context::PreviewLook,
    /// What it is drawn as.
    pub kind: DollKind,
    /// The pieces it wears instead of the look's starter clothing (a
    /// mercenary slot's face); `None`: the starter clothing.
    pub worn: Option<DollWorn>,
}

/// Up to five worn pieces: `(item id, dye colour, dye material)` each, an
/// item id of 0 for none.
pub type DollWorn = [(u16, u16, u8); 5];

/// The design size of every `CharCreate-*` form.
pub const DESIGN: [Unit; 2] = [1024.0, 768.0];

/// The form per state.
pub const STATE_FORMS: [&str; 6] = [
    "CharCreate-StateChapterSelection",
    "CharCreate-StateProfession",
    "CharCreate-StateSex",
    "CharCreate-StateAppearance",
    "CharCreate-StateBody",
    "CharCreate-StateName",
];

/// `StateTitle`'s text per state.
pub const STATE_TITLES: [u32; 6] = [0x16a, 0x16c, 0x16e, 0x168, 0x169, 0x16d];

/// Child codes: the table index.
pub mod code {
    /// `Appearance`.
    pub const APPEARANCE: u32 = 0;
    /// `BodyScale`.
    pub const BODY_SCALE: u32 = 1;
    /// `CameraHelp`.
    pub const CAMERA_HELP: u32 = 2;
    /// `Chapter`.
    pub const CHAPTER: u32 = 3;
    /// `Doll`.
    pub const DOLL: u32 = 4;
    /// `ItemColor`.
    pub const ITEM_COLOR: u32 = 5;
    /// `Modes`.
    pub const MODES: u32 = 6;
    /// `Name`.
    pub const NAME: u32 = 7;
    /// `Profession`.
    pub const PROFESSION: u32 = 8;
    /// `Sex`.
    pub const SEX: u32 = 9;
    /// `State`, the step bar.
    pub const STATE: u32 = 10;
    /// `StateCancel`.
    pub const STATE_CANCEL: u32 = 11;
    /// `StateCreate`.
    pub const STATE_CREATE: u32 = 12;
    /// `StateNext`.
    pub const STATE_NEXT: u32 = 13;
    /// `StatePrev`.
    pub const STATE_PREV: u32 = 14;
    /// `StateTitle`.
    pub const STATE_TITLE: u32 = 15;
}

/// The nav buttons' texts and styles.
pub mod nav {
    /// `0x1b` "< Back": `StateCancel`, `StatePrev`.
    pub const BACK_TEXT: u32 = 0x1b;
    /// `0x1c` "Next >".
    pub const NEXT_TEXT: u32 = 0x1c;
    /// `0x1bf` "Create".
    pub const CREATE_TEXT: u32 = 0x1bf;
    /// The back buttons' style (Escape).
    pub const BACK_STYLE: u32 = 0x4_2000;
    /// The next buttons' style (Enter, primary skin).
    pub const NEXT_STYLE: u32 = 0x4_4000;
}

/// What a [`ChildDef`] creates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildKind {
    /// A card page ([`pages`]): Campaign, Profession, Sex.
    Cards,
    /// A built page frame whose children are added by its own module
    /// ([`appearance`]).
    Built,
    /// A built page frame over the pregame panel ([`name::PanelFrame`]).
    Panel,
    /// The doll: the preview's placement rect; the model is the scene's.
    Doll,
    /// The step bar.
    State,
    /// A nav button: its text id and style word.
    Button(u32, u32),
    /// `StateTitle`.
    Title,
}

/// One entry of the child table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChildDef {
    /// The frame name the forms bind by.
    pub name: &'static str,
    /// The child code (the table index).
    pub code: u32,
    /// `stateMask`: bit `1 << state` shows it.
    pub states: u8,
    /// The frame's layer (0: not set).
    pub layer: i32,
    /// Key focus when shown.
    pub focus: bool,
    /// What it is.
    pub kind: ChildKind,
}

/// A row; its code is set by [`numbered`].
const fn child(name: &'static str, states: u8, kind: ChildKind) -> ChildDef {
    ChildDef {
        name,
        code: 0,
        states,
        layer: 0,
        focus: false,
        kind,
    }
}

impl ChildDef {
    const fn on_layer(mut self, layer: i32) -> Self {
        self.layer = layer;
        self
    }

    const fn focused(mut self) -> Self {
        self.focus = true;
        self
    }

    /// Whether it shows in `state`.
    pub const fn shown_in(&self, state: CreateState) -> bool {
        self.states & state.bit() != 0
    }
}

/// `rows` with each code its index: the table is sorted by name, so a
/// child's code is its place in name order.
#[expect(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "a const loop over a fixed table of 16"
)]
const fn numbered<const N: usize>(mut rows: [ChildDef; N]) -> [ChildDef; N] {
    let mut i = 0;
    while i < N {
        rows[i].code = i as u32;
        i += 1;
    }
    rows
}

/// Every state (Eden's six).
const ALL_STATES: u8 = 0x3f;

/// The creation screen's sixteen children, in name (code) order.
pub const CHILDREN: [ChildDef; 16] = numbered([
    child("Appearance", 0x08, ChildKind::Built),
    child("BodyScale", 0x10, ChildKind::Built),
    child("CameraHelp", 0x20, ChildKind::Panel),
    child("Chapter", 0x01, ChildKind::Cards),
    child("Doll", 0x38, ChildKind::Doll),
    child("ItemColor", 0x10, ChildKind::Built),
    child("Modes", 0x20, ChildKind::Panel),
    child("Name", 0x20, ChildKind::Panel).focused(),
    child("Profession", 0x02, ChildKind::Cards),
    child("Sex", 0x04, ChildKind::Cards).focused(),
    child("State", 0x3f, ChildKind::State),
    child(
        "StateCancel",
        0x01,
        ChildKind::Button(nav::BACK_TEXT, nav::BACK_STYLE),
    )
    .on_layer(2),
    child(
        "StateCreate",
        0x20,
        ChildKind::Button(nav::CREATE_TEXT, nav::NEXT_STYLE),
    )
    .on_layer(2),
    child(
        "StateNext",
        0x1f,
        ChildKind::Button(nav::NEXT_TEXT, nav::NEXT_STYLE),
    )
    .on_layer(2),
    child(
        "StatePrev",
        0x3e,
        ChildKind::Button(nav::BACK_TEXT, nav::BACK_STYLE),
    )
    .on_layer(2),
    child("StateTitle", ALL_STATES, ChildKind::Title).on_layer(1),
]);

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[CharCreate-StateChapterSelection] 1024 768
34 . StateTitle:300 .
* Chapter
34 State State+StateCancel:120 State+StateNext:120
[CharCreate-StateProfession] 1024 768
34 . StateTitle:300 .
* .:300 Doll .:300
34 State State+StatePrev:120 State+StateNext:120
= Profession
[CharCreate-StateSex] 1024 768
34 . StateTitle:300 .
* .:300 Doll .:300
34 State State+StatePrev:120 State+StateNext:120
= Sex
[CharCreate-StateAppearance] 1024 768
34 . StateTitle:300 .
* .:300 Doll .:300
34 State State+StatePrev:120 State+StateNext:120
= Appearance
[CharCreate-StateBody] 1024 768
34 . StateTitle:300 .
* .:300 Doll .:300
34 State State+StatePrev:120 State+StateNext:120
[CharCreate-StateName] 1024 768
34 . StateTitle:300 .
170 Name~:400 Doll CameraHelp:300
190 Name~:400 Doll .:300
* Modes~:~400 Doll .:300
34 State State+StatePrev:120 State+StateCreate:120",
);

/// The doll: draws nothing; the character is the backdrop scene's own. It takes
/// the scene's camera input: the tree queues its drags and wheel for the shell.
/// Eden's divergence: the tree captures the primary button, where the client
/// turns on the right one.
#[derive(Debug, Default)]
struct DollFrame;

impl Control for DollFrame {
    fn kind(&self) -> &'static str {
        "doll"
    }

    fn camera_viewport(&self) -> Option<super::super::ViewportId> {
        Some(BACKDROP)
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// A creation screen's own frame: full-screen, draws nothing, queues the
/// screen's clicks ([`CLICK_SOUND`]).
#[derive(Debug, Default)]
pub(crate) struct CreateFrame {
    pub(crate) sounds: Vec<UiSound>,
}

impl Control for CreateFrame {
    fn kind(&self) -> &'static str {
        "char_create"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }
}

/// The creation screens' nav bar: a full-screen child under the others, as
/// `char_select.rs`'s. The client draws it under every child; Eden's
/// full-screen first child draws the same, a recorded divergence in structure
/// only.
#[derive(Debug, Default)]
pub(crate) struct NavBar;

impl Control for NavBar {
    fn kind(&self) -> &'static str {
        "nav_bar"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nav_bar(out, res, view.rect, view.scale);
    }
}

/// A creation screen's frame, its backdrop slot and its nav bar under
/// `parent`, full-screen: `(frame, backdrop, nav bar)`.
pub(crate) fn add_screen_frame(
    tree: &mut Tree,
    parent: FrameId,
    name: &'static str,
) -> [FrameId; 3] {
    let all = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
    let size = tree.content_size(parent);
    let full = Rect::new(0.0, 0.0, size[0], size[1]);
    let frame = tree.add_anchored(
        parent,
        FrameSpec::new(full, Box::<CreateFrame>::default()),
        all,
    );
    tree.set_identity(frame, None, Some(name));
    tree.set_mouse_enabled(frame, false);
    let backdrop = tree.add_anchored(
        frame,
        FrameSpec::new(full, Box::new(ViewportFrame::new(BACKDROP, false))),
        all,
    );
    tree.set_mouse_enabled(backdrop, false);
    // A scene is not UI.
    tree.set_ui(backdrop, false);
    let nav_bar = tree.add_anchored(frame, FrameSpec::new(full, Box::new(NavBar)), all);
    tree.set_mouse_enabled(nav_bar, false);
    tree.set_layer(backdrop, UNDER_CHILDREN);
    tree.set_layer(nav_bar, UNDER_CHILDREN);
    [frame, backdrop, nav_bar]
}

/// A nav button labelled `text` in `style`'s skin. The label is plain text
/// (`StringKey::Plain`), as the client's button draws it: `0x1b` "< Back"
/// keeps its `<`, which markup would read as an unclosed tag and drop.
pub(crate) fn nav_button(text: u32, style: u32) -> Box<dyn Control> {
    Box::new(
        Button::new(
            LabelText::Client(super::super::strings::TextSlot::new(
                eden_client::ui_strings::StringKey::Plain(text),
            )),
            TextSource::Authored(text),
            button_skin(style),
        )
        .with_style(style),
    )
}

/// Plays [`CLICK_SOUND`] from `frame`'s queue.
pub(crate) fn click(tree: &mut Tree, frame: FrameId) {
    if let Some(f) = tree.control_mut::<CreateFrame>(frame) {
        f.sounds.push(CLICK_SOUND);
    }
}

/// The frames of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharCreateIds {
    /// The creation screen.
    pub frame: FrameId,
    /// The backdrop slot.
    pub backdrop: FrameId,
    /// The nav bar.
    pub nav_bar: FrameId,
    /// `CHILDREN[i]`'s frame.
    pub children: [FrameId; CHILDREN.len()],
}

impl CharCreateIds {
    /// The child with `code`.
    pub fn child(&self, code: u32) -> Option<FrameId> {
        usize::try_from(code)
            .ok()
            .and_then(|i| self.children.get(i).copied())
    }

    /// The child named `name` (a [`CHILDREN`] name).
    pub fn named(&self, name: &str) -> Option<FrameId> {
        CHILDREN
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
            .and_then(|i| self.children.get(i).copied())
    }
}

/// The creation screen on the tree.
#[derive(Debug)]
pub struct CharCreateScreen {
    /// The creation screen.
    pub frame: FrameId,
    ids: CharCreateIds,
    ctx: CreateContext,
    /// The Appearance page has been seen.
    seen: bool,
    /// The scene camera mode last sent.
    camera: u8,
    /// The card pages' frames ([`pages`]).
    cards: pages::PageCards,
    /// The Profession page's cards, by card index.
    professions: Vec<u8>,
    /// The ring's frame geoset, for every card select built here.
    card_frame: eden_client::ui_card_mesh::CardFrameMesh,
    /// The Appearance page's picks ([`appearance`]).
    picks: appearance::AppearancePicks,
    /// The preview last announced ([`PregameEvent::PreviewAppearance`]).
    preview_sent: Option<context::PreviewLook>,
    /// The Body page's slider and colour slots ([`body`]).
    body: body::BodyFrames,
    /// The Name page's frames ([`name`]).
    name: name::NameFrames,
    /// A [`PregameEvent::CreateRequested`] awaits its outcome (the screen is
    /// disabled).
    pending: bool,
    /// The open rejection dialog.
    error: Option<name::ErrorDialog>,
}

/// Builds the creation screen under `parent` (a full-screen frame): a new create
/// context from `model.creation.seed`, PvM or PvP (`model.creation.pvp`), at
/// state 0, then the state update.
pub fn build_char_create(
    tree: &mut Tree,
    res: &mut Resources,
    parent: FrameId,
    forms: Option<&UiForms>,
    model: &PregameModel,
) -> CharCreateScreen {
    body::stage_swatches(res);
    let [frame, backdrop, nav_bar] = add_screen_frame(tree, parent, "CharCreateScreen");
    let mut children = [FrameId(0); CHILDREN.len()];
    for (slot, d) in children.iter_mut().zip(CHILDREN) {
        let control: Box<dyn Control> = match d.kind {
            ChildKind::Cards | ChildKind::Built => Box::<pages::PageFrame>::default(),
            ChildKind::Panel => Box::<name::PanelFrame>::default(),
            ChildKind::Doll => Box::<DollFrame>::default(),
            ChildKind::State => Box::new(StateBar::new()),
            ChildKind::Button(text, style) => nav_button(text, style),
            ChildKind::Title => Box::new(TitleFrame::new(STATE_TITLES[0])),
        };
        let id = tree.add(
            frame,
            FrameSpec::new(Rect::new(0.0, 0.0, 120.0, 32.0), control),
        );
        tree.set_identity(id, Some(d.code), Some(d.name));
        if d.layer != 0 {
            tree.set_layer(id, d.layer);
        }
        if !matches!(d.kind, ChildKind::Button(..) | ChildKind::Doll) {
            tree.set_mouse_enabled(id, false);
        }
        tree.set_visible(id, false);
        *slot = id;
    }
    let mut ctx = CreateContext::new(model.creation.seed);
    ctx.enter(model.creation.pvp);
    let mut screen = CharCreateScreen {
        frame,
        ids: CharCreateIds {
            frame,
            backdrop,
            nav_bar,
            children,
        },
        ctx,
        seen: false,
        camera: 0,
        cards: pages::PageCards::default(),
        professions: Vec::new(),
        card_frame: model.card_frame.clone(),
        picks: appearance::AppearancePicks::default(),
        preview_sent: None,
        body: body::BodyFrames::default(),
        name: name::NameFrames::default(),
        pending: false,
        error: None,
    };
    screen.build_pages(tree, model);
    if let Some(page) = screen.ids.child(code::APPEARANCE) {
        screen.picks = appearance::AppearancePicks::build(tree, page, &screen.ctx);
    }
    if let (Some(scale), Some(colour)) = (
        screen.ids.child(code::BODY_SCALE),
        screen.ids.child(code::ITEM_COLOR),
    ) {
        screen.body = body::BodyFrames::build(tree, scale, colour);
        screen.body.refresh(tree, &screen.ctx);
    }
    if let (Some(n), Some(m), Some(h)) = (
        screen.ids.child(code::NAME),
        screen.ids.child(code::MODES),
        screen.ids.child(code::CAMERA_HELP),
    ) {
        screen.name = name::NameFrames::build(tree, [n, m, h], model.creation.pvp);
    }
    screen.update_state(tree, forms);
    screen
}

impl CharCreateScreen {
    /// The frames.
    pub fn ids(&self) -> &CharCreateIds {
        &self.ids
    }

    /// The context.
    pub fn context(&self) -> &CreateContext {
        &self.ctx
    }

    /// The current state.
    pub fn state(&self) -> Option<CreateState> {
        self.ctx.state()
    }

    /// The scene camera mode the step bar last sent.
    pub fn camera_mode(&self) -> u8 {
        self.camera
    }

    /// Re-places the current state (after a scale change, a resize or a landed
    /// string). Idempotent.
    pub fn place(&self, tree: &mut Tree, forms: Option<&UiForms>) {
        let Some(name) = self
            .ctx
            .state()
            .and_then(|s| STATE_FORMS.get(s.index()).copied())
        else {
            return;
        };
        // A control that is no child here stays unplaced.
        let _ = place_form(
            tree,
            self.frame,
            PLAIN.or(forms, name),
            name,
            SafeZone::NONE,
        );
        if let Some(page) = self.ids.child(code::APPEARANCE) {
            self.picks.layout(tree, page);
        }
        if let (Some(scale), Some(colour)) = (
            self.ids.child(code::BODY_SCALE),
            self.ids.child(code::ITEM_COLOR),
        ) {
            self.body.layout(tree, self.frame, [scale, colour], forms);
        }
        if let (Some(n), Some(m)) = (self.ids.child(code::NAME), self.ids.child(code::MODES)) {
            self.name.layout(tree, [n, m]);
        }
    }

    /// Measures the text-sized frames' native sizes for the next
    /// [`Self::place`] (the Name page's lines, [`name::NameFrames::measure`]).
    pub fn measure(&self, tree: &mut Tree, res: &mut Resources) {
        self.name.measure(tree, res);
        if let Some(error) = &self.error {
            error.relayout(tree, res);
        }
    }

    /// The scene's answer for the Body page: the projected head tops at the
    /// shortest and the tallest height, lowest first (`[0, 0]`: none). The
    /// shell sends it every frame.
    pub fn set_height_range(&mut self, tree: &mut Tree, ndc: [f32; 2]) {
        if let Some(scale) = self.ids.child(code::BODY_SCALE) {
            self.body.set_height_range(tree, self.frame, scale, ndc);
        }
    }

    /// The Name page's frames.
    pub fn name_frames(&self) -> &name::NameFrames {
        &self.name
    }

    /// Whether a create request awaits its outcome.
    pub fn pending(&self) -> bool {
        self.pending
    }

    /// The open rejection dialog.
    pub fn error_dialog(&self) -> Option<&name::ErrorDialog> {
        self.error.as_ref()
    }

    /// The offline outcome arrived: rejected with `code`: the screen re-enabled
    /// and the error dialog opened.
    pub fn create_rejected(&mut self, tree: &mut Tree, code: u32) {
        self.pending = false;
        tree.set_enabled(self.frame, true);
        if let Some(old) = self.error.take() {
            old.close(tree);
        }
        self.error = Some(name::ErrorDialog::open(tree, code));
        // The dialog sizes to its strings: the next placement measures them.
        let mut at = tree.parent(self.frame);
        while let Some(id) = at {
            if let Some(screen) = tree.control_mut::<super::ScreenFrame>(id) {
                screen.stale = true;
                break;
            }
            at = tree.parent(id);
        }
    }

    /// The typed name for the offline demo's new card
    /// ([`name::NameFrames::created_name`]), after a success.
    pub fn created_name(&self, tree: &mut Tree) -> Option<eden_client::CharacterName> {
        self.name.created_name(tree)
    }

    /// The typed name's units for a session's offline create
    /// ([`name::NameFrames::created_units`]).
    pub fn created_units(&self, tree: &mut Tree) -> Option<Vec<u16>> {
        self.name.created_units(tree)
    }

    /// The Name page's notifies: the edit's change re-checks the name
    /// (its rules, sound 175334, Create's enable), a beta box sets its flag, the
    /// error dialog's OK closes it.
    fn name_event(&mut self, tree: &mut Tree, n: &Notify) -> bool {
        match *n {
            Notify::EditChanged(id) if Some(id) == self.name.edit => {
                let check = self.name.check(tree);
                self.name.update(tree, &check);
                self.ctx.set_create_enabled(check.valid());
                if let Some(create) = self.ids.child(code::STATE_CREATE) {
                    tree.set_enabled(create, check.valid());
                }
                if let Some(f) = tree.control_mut::<CreateFrame>(self.frame) {
                    f.sounds.push(name::NAME_SOUND);
                }
                true
            }
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => {
                let Some(bit) = self.name.mode_flag(id) else {
                    return false;
                };
                self.ctx.set_flags(bit, matches!(n, Notify::CheckedOn(_)));
                true
            }
            Notify::Activated(id) if self.error.as_ref().is_some_and(|e| e.ok == id) => {
                if let Some(e) = self.error.take() {
                    e.close(tree);
                }
                true
            }
            _ => false,
        }
    }

    /// The creation dolls, in [`create_scene`] order: on the Sex page the two
    /// sexes' looks, on the Appearance page the expanded picker's faces
    /// (`Self::pick_dolls`); none elsewhere. The shell renders each into its
    /// scene's target. Positional: a look that does not resolve is a `None` in
    /// its place, never a shift of the rest.
    pub fn create_dolls(&self) -> Vec<Option<CreateDoll>> {
        match self.ctx.state() {
            Some(CreateState::Sex) => (0..2)
                .map(|s| {
                    Some(CreateDoll {
                        look: self.ctx.doll_look(s, None, None)?,
                        kind: DollKind::SexCard(s),
                        worn: None,
                    })
                })
                .collect(),
            Some(CreateState::Appearance) => self
                .picks
                .expanded()
                .map_or_default(|pick| self.pick_dolls(pick)),
            _ => Vec::new(),
        }
    }

    /// The dolls worth building before they show (Eden's: the client builds
    /// a face per 1/32 s as a pick opens): the Sex page's next page's first
    /// pick, the Appearance page's other picks.
    pub fn prefetch_dolls(&self) -> Vec<CreateDoll> {
        use eden_client::ui_creation::AppearanceProperty;
        match self.ctx.state() {
            Some(CreateState::Sex) => self
                .pick_dolls(AppearanceProperty::HairStyle)
                .into_iter()
                .flatten()
                .collect(),
            Some(CreateState::Appearance) => AppearanceProperty::PICKERS
                .into_iter()
                .filter(|&p| Some(p) != self.picks.expanded())
                .flat_map(|p| self.pick_dolls(p))
                .flatten()
                .collect(),
            _ => Vec::new(),
        }
    }

    /// `pick`'s faces by option: the current look with that property varied,
    /// at height −1; `None` where the look does not resolve.
    fn pick_dolls(
        &self,
        pick: eden_client::ui_creation::AppearanceProperty,
    ) -> Vec<Option<CreateDoll>> {
        let sex = self.ctx.sex();
        (0..self.ctx.option_count(pick))
            .map(|i| {
                Some(CreateDoll {
                    look: self.ctx.doll_look(
                        sex,
                        Some((pick, i)),
                        Some(appearance::THUMB_HEIGHT),
                    )?,
                    kind: DollKind::Face(pick),
                    worn: None,
                })
            })
            .collect()
    }

    /// The Body page's frames.
    pub fn body(&self) -> &body::BodyFrames {
        &self.body
    }

    /// The Body page's notifies: the slider sets the height (175332), a
    /// swatch dyes its slot, the head's box ticks "Show".
    fn body_event(&mut self, tree: &mut Tree, n: &Notify) -> bool {
        match *n {
            Notify::Selected { id, index } if Some(id) == self.body.slider => {
                if self.ctx.set_height(body::height_of_index(index))
                    && let Some(f) = tree.control_mut::<CreateFrame>(self.frame)
                {
                    f.sounds.push(body::HEIGHT_SOUND);
                }
                true
            }
            Notify::Selected { id, index } => {
                let Some(slot) = self.body.slot_of(id) else {
                    return false;
                };
                let dye = usize::try_from(index)
                    .ok()
                    .and_then(|i| eden_client::ui_creation::STARTER_DYES.get(i).copied());
                if let Some(dye) = dye {
                    self.ctx.set_slot_dye(slot, dye);
                }
                true
            }
            Notify::CheckedOn(id) | Notify::CheckedOff(id) if self.body.slot_of(id).is_some() => {
                self.ctx.set_show_head(matches!(n, Notify::CheckedOn(_)));
                true
            }
            _ => false,
        }
    }

    /// The Appearance page's picks.
    pub fn picks(&self) -> &appearance::AppearancePicks {
        &self.picks
    }

    /// Whether the shell stands the preview character: while `Doll` shows
    /// (states 3..=5), and on the card pages once the Appearance page has
    /// been seen. The client keeps showing the model after the doll area goes,
    /// and the card pages turn the camera to it once Appearance was seen
    /// ([`Self::camera_mode`]). Not known: whether camera 0 (card pages before
    /// Appearance) frames it; Eden stands none there.
    pub fn shows_doll(&self) -> bool {
        self.seen
            || self.ctx.state().is_some_and(|s| {
                CHILDREN
                    .get(usize::try_from(code::DOLL).unwrap_or(usize::MAX))
                    .is_some_and(|d| d.shown_in(s))
            })
    }

    /// After each input batch: a pick the pointer entered expands, the picks
    /// follow the context (counts and selection after a campaign, profession or
    /// sex change, then a new layout), and a changed look is announced as
    /// [`PregameEvent::PreviewAppearance`].
    pub fn poll(&mut self, tree: &mut Tree) -> Vec<PregameEvent> {
        self.picks.follow_hover(tree);
        self.body.follow_hover(tree);
        self.picks.refresh(tree, &self.ctx);
        self.body.refresh(tree, &self.ctx);
        if let Some(page) = self.ids.child(code::APPEARANCE) {
            self.picks.layout(tree, page);
        }
        let now = self.ctx.preview();
        if now == self.preview_sent {
            return Vec::new();
        }
        self.preview_sent = now;
        now.map(|p| PregameEvent::PreviewAppearance {
            appearance: p.appearance,
            chapter: p.chapter,
            dye: p.dye,
        })
        .into_iter()
        .collect()
    }

    /// A pick's `Notify::Selected`: sets the value and plays the pick sound.
    fn pick_event(&mut self, tree: &mut Tree, n: &Notify) -> bool {
        let Notify::Selected { id, index } = *n else {
            return false;
        };
        let Some(i) = self.picks.index_of(id) else {
            return false;
        };
        let (Some(&property), Ok(index)) = (
            eden_client::ui_creation::AppearanceProperty::PICKERS.get(i),
            u8::try_from(index),
        ) else {
            return true;
        };
        self.ctx.set_appearance_value(property, index);
        if let Some(f) = tree.control_mut::<CreateFrame>(self.frame) {
            f.sounds.push(appearance::PICK_SOUND);
        }
        self.picks.refresh(tree, &self.ctx);
        true
    }

    /// The state update: each child shown iff its mask has the
    /// state (focus to a shown `focus` child), `StateTitle`'s text, the step
    /// bar's state, the default and cancel buttons, whether Create is enabled,
    /// then the state's form.
    pub fn update_state(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        let Some(state) = self.ctx.state() else {
            return;
        };
        let mut focus = None;
        let mut page_shown = false;
        for (d, &id) in CHILDREN.iter().zip(&self.ids.children) {
            let shown = d.shown_in(state);
            page_shown |= shown && !tree.visible(id);
            tree.set_visible(id, shown);
            if shown && d.focus {
                focus = Some(id);
            }
        }
        // A card page's cards flip in again on every show.
        if page_shown
            && let Some(cards) = self
                .cards
                .shown_in(state)
                .and_then(|id| tree.control_mut::<cards::ArtCards>(id))
        {
            cards.select_mut().restart_intro();
        }
        if let Some(id) = self.ids.child(code::STATE_TITLE)
            && let Some(title) = tree.control_mut::<TitleFrame>(id)
            && let Some(&text) = STATE_TITLES.get(state.index())
        {
            title.set_text(text);
        }
        if let Some(id) = self.ids.child(code::STATE)
            && let Some(bar) = tree.control_mut::<StateBar>(id)
        {
            bar.set_state(Some(state));
        }
        // Enter: Next, or Create on the last state; Escape: Cancel on the
        // first, else Prev.
        let default = if state == CreateState::Name {
            code::STATE_CREATE
        } else {
            code::STATE_NEXT
        };
        let cancel = if state == CreateState::Campaign {
            code::STATE_CANCEL
        } else {
            code::STATE_PREV
        };
        tree.set_default_button(self.frame, self.ids.child(default));
        tree.set_cancel_button(self.frame, self.ids.child(cancel));
        // Create is disabled until the Name page reports a valid
        // name.
        if let Some(id) = self.ids.child(code::STATE_CREATE) {
            tree.set_enabled(id, self.ctx.create_enabled());
        }
        // A card page's keys reach its card select only with the focus
        // (Eden's divergence, as the ring's).
        let focus = self.cards.shown_in(state).or(focus);
        // The Name page: its edit takes key focus.
        let focus = if state == CreateState::Name {
            self.name.edit.or(focus)
        } else {
            focus
        };
        if focus.is_some() {
            tree.set_key_focus(focus);
        }
        self.place(tree, forms);
        let (mode, seen) = camera_mode(state, self.seen);
        self.seen = seen;
        self.camera = mode;
    }

    /// Sets the state then, on a change, updates the screen: the camera event when
    /// the mode changed.
    pub fn set_state(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        state: CreateState,
    ) -> Option<PregameEvent> {
        if !self.ctx.set_state(state) {
            return None;
        }
        let before = self.camera;
        self.update_state(tree, forms);
        (self.camera != before).then_some(PregameEvent::PreviewCamera { mode: self.camera })
    }

    /// One notify: the nav buttons step the state, Cancel on the first state
    /// leaves; the card pages pick ([`Self::page_event`]). Every nav click
    /// plays [`CLICK_SOUND`].
    pub fn event(
        &mut self,
        tree: &mut Tree,
        n: &Notify,
        forms: Option<&UiForms>,
    ) -> Option<PregameEvent> {
        if let pages::PageOutcome::Handled(out) = self.page_event(tree, n, forms) {
            return out;
        }
        if self.pick_event(tree, n) || self.body_event(tree, n) || self.name_event(tree, n) {
            return None;
        }
        let Notify::Activated(id) = *n else {
            return None;
        };
        let (d, _) = CHILDREN
            .iter()
            .zip(self.ids.children)
            .find(|&(_, c)| c == id)?;
        let state = self.ctx.state()?;
        match d.code {
            code::STATE_NEXT => {
                click(tree, self.frame);
                state.next().and_then(|s| self.set_state(tree, forms, s))
            }
            code::STATE_PREV => {
                click(tree, self.frame);
                state.prev().and_then(|s| self.set_state(tree, forms, s))
            }
            code::STATE_CANCEL => {
                click(tree, self.frame);
                Some(PregameEvent::CreateCancelled)
            }
            // Create: the click, the screen disabled, the request. `SlotOrder`
            // is not rewritten (an uploaded ACCT pref).
            code::STATE_CREATE if self.ctx.create_enabled() && !self.pending => {
                click(tree, self.frame);
                self.pending = true;
                tree.set_enabled(self.frame, false);
                Some(PregameEvent::CreateRequested {
                    appearance: self.ctx.appearance_word(),
                    flags: self.ctx.create_flags(),
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod pages_tests;
#[cfg(test)]
mod tests;

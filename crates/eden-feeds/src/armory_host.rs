//! The game-UI Armory's host (`eden_ui::game::armory`, **OURS**; Eden's main window →
//! "Armory"): GWToolbox's `ArmoryWindow` behaviour over the labelled pieces
//! and the archive's unnamed ones (`eden_client::armory::Catalog`), and the
//! preview requests the map view runs on the session's world
//! (`SessionWorld::armory_apply` / `armory_clear` / `armory_reset` /
//! `armory_restyle`). Nothing here is sent.
//!
//! GWToolbox's behaviour: per kind, the profession's armour and every
//! weapon, narrowed by the campaign and the search; GWToolbox's guessed
//! weapon kinds under their own closed sub-tree; per-slot dye picks kept
//! across frames, or one set under "Use same colour"; a dye change
//! re-previews the worn piece; a tile previews its piece in the section's
//! dyes; "None" empties the slot; Reset restores the real equipment and
//! forgets the picks; armour trees open, weapon trees open only while
//! searching (until toggled).
//!
//! Source: GWToolbox++ `ArmoryWindow.cpp`.

use eden_client::agent_model::AgentKind;
use eden_client::armory::style::{self, StyleChange};
use eden_client::armory::{
    Campaign, Catalog, CostumeSets, DyeColor, EQUIP_SLOTS, EquipSlot, Piece, PieceKind, Preview,
    caption_text, dye_word, dyes_of_word, piece_color, piece_data,
};
use eden_client::eden_text::EdenText;
use eden_client::inventory::ItemData;
use eden_client::profession_string_id;
use eden_client::ui_art::ItemDye;
use eden_client::ui_creation::AppearanceProperty;
use eden_client::ui_strings::StringKey;
use eden_render::RenderError;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::armory::style::{StyleNotify, StyleRows};
use eden_ui::game::armory::{
    ArmoryNotify, ArmorySection, ArmoryTile, ArmoryView as WindowView, ArmoryWindow, DYE_SLOTS,
    DyeTarget, PieceList, stage_swatches,
};
use eden_ui::game::screens::char_create::appearance::THUMB_HEIGHT;
use eden_ui::game::screens::char_create::context::PreviewLook;
use eden_ui::game::screens::char_create::{CREATE_SCENE_BASE, CreateDoll, DollKind, DollWorn};
use eden_ui::game::viewport::card_index;
use eden_ui::game::{GameSceneTexture, Notify, Resources, Tree};

use eden_figures::create_dolls::CreateDolls;

pub use eden_base::armory_view::with_unnamed;
use eden_session::session_world::ArmoryView;

/// The sections: GWToolbox's `armor_order`, then its `weapon_order`.
pub const CATEGORIES: [PieceKind; 18] = [
    PieceKind::Head,
    PieceKind::Chest,
    PieceKind::Gloves,
    PieceKind::Legs,
    PieceKind::Boots,
    PieceKind::CostumeHead,
    PieceKind::Costume,
    PieceKind::Axe,
    PieceKind::Bow,
    PieceKind::Daggers,
    PieceKind::Hammer,
    PieceKind::Scythe,
    PieceKind::Spear,
    PieceKind::Staff,
    PieceKind::Sword,
    PieceKind::Wand,
    PieceKind::Offhand,
    PieceKind::Shield,
];
/// The campaign filter's choices; `None` is "All".
const CAMPAIGNS: [Option<Campaign>; 6] = [
    None,
    Some(Campaign::Core),
    Some(Campaign::Prophecies),
    Some(Campaign::Factions),
    Some(Campaign::Nightfall),
    Some(Campaign::EyeOfTheNorth),
];
/// The faces' outfit dye: the first starter dye (the item constants' starter colour;
/// a face shows the head only).
const FACE_DYE: u8 = eden_client::ui_creation::STARTER_DYES[0];

/// What the host asks the session's world for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmoryRequest {
    /// Preview this piece (`SessionWorld::armory_apply`).
    Apply(ItemData),
    /// Show this slot empty (`armory_clear`).
    Clear(EquipSlot),
    /// Back to the real equipment (`armory_reset`).
    Reset,
    /// Restyle the character (`SessionWorld::armory_restyle`).
    Restyle(StyleChange),
}

/// A section's pieces: catalog indices, known kinds, guessed ones, unnamed
/// ones.
#[derive(Clone, Debug, Default)]
struct Shown {
    known: Vec<usize>,
    guessed: Vec<usize>,
    unnamed: Vec<usize>,
}

impl Shown {
    /// `list`'s pieces.
    fn list(&self, list: PieceList) -> &[usize] {
        match list {
            PieceList::Known => &self.known,
            PieceList::Guessed => &self.guessed,
            PieceList::Unnamed => &self.unnamed,
        }
    }
}

/// A shot page's state ([`ArmoryHost::open_shot`]).
#[derive(Clone, Copy, Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches of a shot page"
)]
pub struct ArmoryShot {
    /// The Head section's picker open on its second swatch.
    pub picker: bool,
    /// The character's (drawn) appearance word.
    pub appearance: u32,
    /// The expanded appearance pick.
    pub expanded: usize,
    /// The Head section's unnamed sub-tree open.
    pub unnamed: bool,
    /// The Head section's dyes a two-dye mix (Blue, Red), its Result
    /// hovered (its tip shown).
    pub mix: bool,
    /// A Head dye swatch hovered (its tip shown), e.g. beside the picker's
    /// selected one.
    pub hover_dye: Option<usize>,
    /// The match picker open, this palette colour picked (its mixes listed, its
    /// first applied to the Head row).
    pub matching: Option<usize>,
    /// The Head section's first tile's menu open.
    pub menu: bool,
}

/// The appearance picks' faces: the creation screen's dolls.
#[derive(Debug, Default)]
struct Faces {
    /// Made on the first open.
    dolls: Option<CreateDolls>,
    /// A shot: the faces are waited for (a still picture).
    wait: bool,
    /// Dolls are held (dropped when the window closes).
    held: bool,
}

/// The host.
#[derive(Debug, Default)]
pub struct ArmoryHost {
    catalog: Option<Catalog>,
    /// The labelled pieces alone, for the chat's suggestions before the
    /// window's first open.
    labelled: Option<Catalog>,
    /// The catalog would not load (reported once; the status line says so).
    table_failed: bool,
    window: Option<ArmoryWindow>,
    subject: Option<ArmoryView>,
    campaign: usize,
    /// The search, lower-case.
    search: String,
    labels: bool,
    /// Per section, the pieces shown ([`CATEGORIES`] order).
    shown: Vec<Shown>,
    /// Per section, a toggled tree (`None`: the default).
    open: [Option<bool>; CATEGORIES.len()],
    /// Per section, a toggled guessed sub-tree.
    guessed_open: [Option<bool>; CATEGORIES.len()],
    /// Per section, a toggled unnamed sub-tree.
    unnamed_open: [Option<bool>; CATEGORIES.len()],
    /// Each slot's dye picks; `None` = the worn piece's.
    chosen: [Option<[DyeColor; 4]>; EQUIP_SLOTS],
    same_colour: bool,
    global: [DyeColor; 4],
    picker: Option<DyeTarget>,
    /// The expanded appearance pick (`AppearanceProperty::PICKERS` index;
    /// hair style first, as the creation screen opens).
    style_expanded: usize,
    /// The expanded pick's faces.
    faces: Faces,
    /// The hair stylist's previewed word: its four strips' faces, while the
    /// Armory is closed (the same creation dolls).
    hair_faces: Option<u32>,
    /// The mercenary roster's slots' appearance words and armour (their
    /// faces, the same creation dolls), while it is open.
    merc_faces: Vec<Option<(u32, DollWorn)>>,
    requests: Vec<ArmoryRequest>,
    /// The wiki searches of the tile menus' "Guild Wars Wiki".
    wiki_urls: Vec<String>,
}

impl ArmoryHost {
    /// Makes the creation face dolls if not made yet (the Armory's open
    /// makes them; the hair stylist's picks use them too).
    pub fn ensure_face_dolls(&mut self, res: &mut Resources) {
        if self.faces.dolls.is_none() {
            self.faces.dolls = Some(CreateDolls::with_art(res));
        }
    }

    /// The renderer was lost: the faces are built again on the next one.
    pub fn new_renderer(&mut self) {
        if let Some(dolls) = self.faces.dolls.as_mut() {
            dolls.new_renderer();
        }
    }

    /// A shot's still picture: the faces are waited for.
    pub fn wait_for_faces(&mut self) {
        self.faces.wait = true;
    }

    /// The hair stylist's face request, each frame (`None` while closed).
    pub fn set_hair_faces(&mut self, request: Option<u32>) {
        self.hair_faces = request;
    }

    /// The mercenary roster's face request, each frame (empty while closed).
    pub fn set_merc_faces(&mut self, request: Vec<Option<(u32, DollWorn)>>) {
        self.merc_faces = request;
    }

    /// Whether the window is open.
    pub const fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// Opens or closes the window.
    pub fn toggle(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(window) = self.window.take() {
            window.close(tree);
            return;
        }
        if self.catalog.is_none() && !self.table_failed {
            match Catalog::labelled() {
                Ok(catalog) => self.catalog = Some(with_unnamed(catalog)),
                Err(error) => {
                    eden_base::report(&format_args!("armory: the piece table: {error}"));
                    self.table_failed = true;
                }
            }
        }
        stage_swatches(res);
        if self.faces.dolls.is_none() {
            self.faces.dolls = Some(CreateDolls::with_art(res));
        }
        self.filter();
        self.window = Some(ArmoryWindow::open(tree, &self.view()));
    }

    /// Closes the window if open (a shot page's close: the Armory pages
    /// left it up under every page after them).
    pub fn close_shot(&mut self, tree: &mut Tree) {
        if let Some(window) = self.window.take() {
            window.close(tree);
        }
        self.picker = None;
    }

    /// The labels `/armory` takes for the subject, for the chat's suggestions.
    pub fn suggested(&mut self) -> Vec<eden_client::qol::command_list::Value> {
        if self.catalog.is_none() && self.labelled.is_none() {
            self.labelled = Catalog::labelled().ok();
        }
        let catalog = self.catalog.as_ref().or(self.labelled.as_ref());
        let profession = self.subject.map_or(0, |s| s.profession);
        catalog.map_or_default(|c| c.values(profession))
    }

    /// The controlled character this frame (`SessionWorld::armory_view`),
    /// and the hover tip.
    pub fn set_subject(&mut self, tree: &mut Tree, subject: Option<ArmoryView>) {
        if self.subject != subject {
            let profession = |s: &Option<ArmoryView>| s.map(|s| s.profession);
            let refilter = profession(&self.subject) != profession(&subject);
            self.subject = subject;
            if refilter {
                self.filter();
            }
            self.refresh(tree);
        }
        if let Some(w) = self.window.as_ref() {
            w.frame(tree);
        }
        // A press outside the dye picker closed it (the tree's popup rule); the
        // picker state follows.
        if self.picker.is_some() && self.window.as_ref().is_some_and(|w| w.picker_closed(tree)) {
            self.picker = None;
            self.refresh(tree);
        }
    }

    /// The open window measures its wrapping labels.
    pub fn measure(&self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_ref() {
            w.measure(tree, res);
        }
    }

    /// The preview requests since the last call.
    pub fn take_requests(&mut self) -> Vec<ArmoryRequest> {
        std::mem::take(&mut self.requests)
    }

    /// The wiki searches since the last call (`WebCmds::open_wiki`).
    pub fn take_wiki_urls(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wiki_urls)
    }

    /// The window's shot page: a Warrior with nothing worn, the Head
    /// section's dyes Blue / Red / none / Pink, the picker open on its
    /// second swatch when `picker`.
    pub fn open_shot(&mut self, tree: &mut Tree, res: &mut Resources, shot: ArmoryShot) {
        let ArmoryShot {
            picker,
            appearance,
            expanded,
            unnamed,
            mix,
            hover_dye,
            matching,
            menu,
        } = shot;
        if let Some(head) = self.unnamed_open.get_mut(0) {
            *head = unnamed.then_some(true);
        }
        let look = style::style_view(appearance).unwrap_or_default();
        self.subject = Some(ArmoryView {
            profession: look.profession,
            appearance,
            slots: [None; EQUIP_SLOTS],
            previewing: false,
            sex: look.sex,
        });
        self.style_expanded = expanded;
        self.faces.wait = true;
        // The subject's profession picks the lists.
        self.filter();
        let fourth = if mix { DyeColor::None } else { DyeColor::Pink };
        if let Some(head) = self.chosen.get_mut(EquipSlot::Head.index()) {
            *head = Some([DyeColor::Blue, DyeColor::Red, DyeColor::None, fourth]);
        }
        self.picker = picker.then_some(DyeTarget::Section(0, 1));
        if self.is_open() {
            self.refresh(tree);
        } else {
            self.toggle(tree, res);
        }
        if let Some(w) = self.window.as_ref() {
            if mix {
                w.hover_for_shot(tree, 0, None);
            } else if hover_dye.is_some() {
                w.hover_for_shot(tree, 0, hover_dye);
            } else if menu {
                w.menu_for_shot(tree, 0);
            }
        }
        let picked = matching.and_then(|i| self.window.as_ref().map(|w| w.match_for_shot(tree, i)));
        if let Some(ArmoryNotify::Mix { targets, dyes }) = picked {
            for (target, dye) in targets.into_iter().zip(dyes) {
                self.pick_dye(target, dye);
            }
            self.refresh(tree);
        }
    }

    /// A tree notify: `Some` back when it is not the window's.
    pub fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> Option<Notify> {
        let Some(window) = self.window.as_ref() else {
            return Some(n);
        };
        match window.notify(tree, n) {
            ArmoryNotify::Pass(n) => return Some(n),
            ArmoryNotify::Consumed => {}
            ArmoryNotify::Close => {
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
                return None;
            }
            ArmoryNotify::SameColour(on) => {
                self.same_colour = on;
                // The worn pieces take their dyes at once.
                self.redye_worn();
            }
            ArmoryNotify::Reset => {
                // GWToolbox's Reset restores the originals, dyes too.
                self.chosen = Default::default();
                self.requests.push(ArmoryRequest::Reset);
            }
            ArmoryNotify::Campaign(i) => {
                self.campaign = i;
                self.filter();
            }
            ArmoryNotify::Search => {
                self.search = window.search(tree).to_lowercase();
                self.filter();
            }
            ArmoryNotify::Labels(on) => self.labels = on,
            ArmoryNotify::Section(s) => {
                let open = self.section_open(s);
                if let Some(o) = self.open.get_mut(s) {
                    *o = Some(!open);
                }
            }
            ArmoryNotify::Guessed(s) => {
                let open = self.guessed_section_open(s);
                if let Some(o) = self.guessed_open.get_mut(s) {
                    *o = Some(!open);
                }
            }
            ArmoryNotify::Unnamed(s) => {
                let open = self.unnamed_section_open(s);
                if let Some(o) = self.unnamed_open.get_mut(s) {
                    *o = Some(!open);
                }
            }
            ArmoryNotify::Swatch(target) => {
                self.picker = (self.picker != Some(target)).then_some(target);
            }
            ArmoryNotify::Dye { target, dye } => self.pick_dye(target, dye),
            // A match row, each slot picked as by hand.
            ArmoryNotify::Mix { targets, dyes } => {
                for (target, dye) in targets.into_iter().zip(dyes) {
                    self.pick_dye(target, dye);
                }
            }
            ArmoryNotify::Clear(s) => {
                if let Some(kind) = CATEGORIES.get(s) {
                    self.requests.push(ArmoryRequest::Clear(kind.slot()));
                }
            }
            ArmoryNotify::Piece {
                section,
                list,
                index,
            } => self.preview_piece(section, list, index),
            ArmoryNotify::Style(s) => self.restyle(s),
            ArmoryNotify::Copy => {
                if let Some(command) = window.take_pick() {
                    eden_platform::Clipboard::write(
                        &mut eden_platform::SystemClipboard::new(),
                        command,
                    );
                }
            }
            ArmoryNotify::Wiki => {
                let name = window.take_pick();
                self.wiki_urls
                    .extend(name.and_then(|n| eden_client::quest_path::qol::search_url(&n)));
            }
        }
        self.refresh(tree);
        None
    }

    /// An appearance row: the expanded pick, or a restyle of the drawn word
    /// (the creation screen's appearance value set; never sent).
    fn restyle(&mut self, s: StyleNotify) {
        let Some(word) = self.subject.map(|s| s.appearance) else {
            return;
        };
        let change = match s {
            StyleNotify::Expand(i) => {
                self.style_expanded = i;
                return;
            }
            StyleNotify::Pick { pick, index } => AppearanceProperty::PICKERS
                .get(pick)
                .and_then(|&p| style::pick(word, p, index)),
            StyleNotify::Height(h) => Some(StyleChange::Height(h)),
            StyleNotify::Sex(s) => Some(StyleChange::Sex(s)),
            StyleNotify::Profession(p) => Some(StyleChange::Profession(p)),
        };
        if let Some(change) = change {
            self.requests.push(ArmoryRequest::Restyle(change));
        }
    }

    /// The expanded pick's faces, by option (the drawn look with that property
    /// varied, at the thumbnails' height, in its race's starter clothing): the
    /// creation dolls the composition root renders. Empty while closed.
    pub fn face_dolls(&self) -> Vec<Option<CreateDoll>> {
        let (Some(window), Some(subject)) = (self.window.as_ref(), self.subject) else {
            let mut dolls = self.hair_faces.map_or_else(Vec::new, hair_face_dolls);
            merc_face_dolls(&mut dolls, &self.merc_faces);
            return dolls;
        };
        let Some(property) = window.style.expanded() else {
            return Vec::new();
        };
        let word = subject.appearance;
        let Some(view) = style::style_view(word) else {
            return Vec::new();
        };
        let count = AppearanceProperty::PICKERS
            .iter()
            .position(|&p| p == property)
            .and_then(|i| view.picks.get(i))
            .map_or(0, |p| p.count);
        let chapter = view.race.saturating_add(1);
        (0..count)
            .map(|i| {
                let varied = style::restyle(word, style::pick(word, property, i)?)?;
                let thumb = style::restyle(varied, StyleChange::Height(THUMB_HEIGHT))?;
                Some(CreateDoll {
                    look: PreviewLook {
                        appearance: thumb,
                        chapter,
                        dye: FACE_DYE,
                    },
                    kind: DollKind::Face(property),
                    worn: None,
                })
            })
            .collect()
    }

    /// Once per frame, between the draw list and the render: the faces the
    /// expanded pick drew (`scene_textures`' creation scenes) get their
    /// dolls (the creation screen's `CreateDolls`); closed, every doll is
    /// dropped.
    ///
    /// # Errors
    ///
    /// A GPU condition from a stand-in target.
    pub fn feed_faces(
        &mut self,
        viewports: &mut UiViewports,
        scene_textures: &[GameSceneTexture],
    ) -> Result<(), RenderError> {
        let dolls = self.face_dolls();
        let faces = &mut self.faces;
        let Some(built) = faces.dolls.as_mut() else {
            return Ok(());
        };
        if dolls.is_empty() {
            if std::mem::take(&mut faces.held) {
                built.leave(viewports);
            }
            return Ok(());
        }
        faces.held = true;
        let asked: Vec<GameSceneTexture> = scene_textures
            .iter()
            .filter(|r| card_index(r.id).is_some_and(|i| i >= CREATE_SCENE_BASE))
            .copied()
            .collect();
        built.sync(
            viewports,
            &asked,
            &dolls,
            &[],
            &eden_figures::create_look::create_doll_card,
            faces.wait,
        )
    }

    /// Every appearance pick's fade at its end (the shot's still picture).
    pub fn finish_fades(&self, tree: &mut Tree) {
        if let Some(w) = self.window.as_ref() {
            w.style.finish_fades(tree);
        }
    }

    /// Section `s`'s tree: armour open, weapons open only while searching,
    /// unless toggled.
    fn section_open(&self, s: usize) -> bool {
        self.open.get(s).copied().flatten().unwrap_or_else(|| {
            CATEGORIES
                .get(s)
                .is_some_and(|k| !k.is_weapon() || !self.search.is_empty())
        })
    }

    /// Section `s`'s guessed sub-tree: open while searching, unless toggled.
    fn guessed_section_open(&self, s: usize) -> bool {
        self.guessed_open
            .get(s)
            .copied()
            .flatten()
            .unwrap_or(!self.search.is_empty())
    }

    /// Section `s`'s unnamed sub-tree: closed, open while
    /// searching, unless toggled.
    fn unnamed_section_open(&self, s: usize) -> bool {
        self.unnamed_open
            .get(s)
            .copied()
            .flatten()
            .unwrap_or(!self.search.is_empty())
    }

    /// The worn piece in `kind`'s slot.
    fn worn(&self, kind: PieceKind) -> Option<ItemData> {
        self.subject?
            .slots
            .get(kind.slot().index())
            .copied()
            .flatten()
    }

    /// A shot: the Head row's dyes as a colour word (what a live re-dye sends
    /// for a worn head piece, [`Self::redye`]).
    pub fn head_dye_word(&self) -> u16 {
        dye_word(self.dyes(PieceKind::Head))
    }

    fn dyes(&self, kind: PieceKind) -> [DyeColor; 4] {
        if self.same_colour {
            return self.global;
        }
        self.chosen
            .get(kind.slot().index())
            .copied()
            .flatten()
            .unwrap_or_else(|| {
                self.worn(kind)
                    .map_or([DyeColor::None; 4], |d| dyes_of_word(d.color))
            })
    }

    /// `target`'s dye set to `dye` (dye colour); the worn piece re-previewed
    /// in the section's new dyes (GWToolbox's `value_changed` →
    /// the armour item set).
    fn pick_dye(&mut self, target: DyeTarget, dye: u8) {
        let Some(colour) = DyeColor::from_value(dye) else {
            return;
        };
        self.picker = None;
        match target {
            DyeTarget::Global(i) => {
                if let Some(d) = self.global.get_mut(i) {
                    *d = colour;
                }
                // Every worn piece re-previewed, so a dye shows at once.
                if self.same_colour {
                    self.redye_worn();
                }
            }
            DyeTarget::Section(s, i) => {
                let Some(&kind) = CATEGORIES.get(s) else {
                    return;
                };
                let mut dyes = self.dyes(kind);
                let Some(d) = dyes.get_mut(i) else {
                    return;
                };
                *d = colour;
                if self.same_colour {
                    self.global = dyes;
                    self.redye_worn();
                } else {
                    if let Some(c) = self.chosen.get_mut(kind.slot().index()) {
                        *c = Some(dyes);
                    }
                    self.redye(kind);
                }
            }
        }
    }

    /// `kind`'s worn piece (a piece of that kind in its slot) re-previewed
    /// in its dyes ([`Self::dyes`]), when it takes dyes (material 0 does not)
    /// and they changed.
    fn redye(&mut self, kind: PieceKind) {
        let worn = self
            .worn(kind)
            .filter(|d| d.material != 0 && PieceKind::from_item_type(d.item_type) == Some(kind));
        if let Some(worn) = worn {
            let color = piece_color(kind, self.dyes(kind));
            if worn.color != color {
                self.requests
                    .push(ArmoryRequest::Apply(ItemData { color, ..worn }));
            }
        }
    }

    /// [`Self::redye`] for every section (the global dyes or "same colour"
    /// changed).
    fn redye_worn(&mut self) {
        for kind in CATEGORIES {
            self.redye(kind);
        }
    }

    /// A tile: its piece previewed in the section's dyes.
    fn preview_piece(&mut self, section: usize, list: PieceList, index: usize) {
        let Some(&kind) = CATEGORIES.get(section) else {
            return;
        };
        let dyes = self.dyes(kind);
        let piece = self
            .shown
            .get(section)
            .and_then(|s| s.list(list).get(index));
        if let Some(piece) = piece.and_then(|&i| self.piece(i)) {
            self.requests
                .push(ArmoryRequest::Apply(piece_data(piece, dyes)));
        }
    }

    /// Catalog piece `i`.
    fn piece(&self, i: usize) -> Option<&Piece> {
        self.catalog.as_ref()?.pieces().get(i)
    }

    /// Every section's pieces for the subject's profession, the campaign and
    /// the search.
    fn filter(&mut self) {
        let Some(catalog) = self.catalog.as_ref() else {
            self.shown = vec![Shown::default(); CATEGORIES.len()];
            return;
        };
        let profession = self.subject.map_or(0, |s| s.profession);
        let campaign = CAMPAIGNS.get(self.campaign).copied().flatten();
        self.shown = CATEGORIES
            .iter()
            .map(|&kind| {
                let mut shown = Shown::default();
                for (i, p) in catalog.pieces().iter().enumerate() {
                    let matches = p.kind == kind
                        && (p.kind.is_weapon() || p.profession == 0 || p.profession == profession)
                        && campaign.is_none_or(|c| p.campaign == c)
                        && (self.search.is_empty()
                            || p.caption().to_lowercase().contains(&self.search));
                    if matches {
                        if p.label.is_none() {
                            shown.unnamed.push(i);
                        } else if catalog.type_guessed(p) {
                            shown.guessed.push(i);
                        } else {
                            shown.known.push(i);
                        }
                    }
                }
                shown
            })
            .collect();
    }

    /// One tile.
    fn tile(&self, i: usize, dyes: [DyeColor; 4], worn: Option<ItemData>) -> Option<ArmoryTile> {
        let piece = self.piece(i)?;
        let data = piece_data(piece, dyes);
        Some(ArmoryTile {
            name: piece.caption(),
            command: chat_command(piece, dyes),
            icon: (
                piece.model,
                ItemDye {
                    flags: data.flags,
                    color: data.color,
                    material: data.material,
                },
            ),
            worn: worn.is_some_and(|d| d.file_id == piece.model),
        })
    }

    /// The window's view.
    fn view(&self) -> WindowView {
        let sections = CATEGORIES
            .iter()
            .enumerate()
            .map(|(s, &kind)| {
                let dyes = self.dyes(kind);
                let worn = self.worn(kind);
                let shown = self.shown.get(s);
                let tiles = |list: PieceList| {
                    shown
                        .map_or_default(|s| s.list(list))
                        .iter()
                        .filter_map(|&i| self.tile(i, dyes, worn))
                        .collect()
                };
                ArmorySection {
                    caption: kind.caption(),
                    dyes: dyes.map(DyeColor::value),
                    none_command: format!("/armory {}", kind.slot().empty_label()),
                    open: self.section_open(s),
                    guessed_open: self.guessed_section_open(s),
                    tiles: tiles(PieceList::Known),
                    guessed: tiles(PieceList::Guessed),
                    unnamed_open: self.unnamed_section_open(s),
                    unnamed: tiles(PieceList::Unnamed),
                }
            })
            .collect();
        // GWToolbox's "Profession: %s" over the client's profession name.
        let profession = self
            .subject
            .and_then(|s| profession_string_id(s.profession))
            .unwrap_or(caption_text::NO_PROFESSION);
        let status = if self.table_failed {
            Some(EdenText::ArmoryTableError)
        } else {
            self.subject.is_none().then_some(EdenText::ArmoryNoSubject)
        };
        WindowView {
            status: status.map(|text| StringKey::Eden { text, num: None }),
            profession: StringKey::nested(
                caption_text::LABEL_VALUE,
                &[caption_text::PROFESSION, profession],
            ),
            same_colour: self.same_colour,
            global: self.global.map(DyeColor::value),
            previewing: self.subject.is_some_and(|s| s.previewing),
            campaigns: CAMPAIGNS
                .iter()
                .map(|c| {
                    c.map_or(
                        StringKey::Eden {
                            text: EdenText::ArmoryCampaignAll,
                            num: None,
                        },
                        |c| StringKey::Id(c.caption()),
                    )
                })
                .collect(),
            campaign: self.campaign,
            labels: self.labels,
            sections,
            picker: self.picker,
            style: self.subject.and_then(|s| self.style_rows(s.appearance)),
        }
    }

    /// The appearance column for drawn word `word`.
    fn style_rows(&self, word: u32) -> Option<StyleRows> {
        let view = style::style_view(word)?;
        Some(StyleRows {
            picks: view.picks.map(|p| (p.count, p.selected)),
            expanded: self.style_expanded,
            height: view.height,
            sex: view.sex,
            profession: view.profession,
        })
    }

    /// Re-projects the view into the open window.
    fn refresh(&mut self, tree: &mut Tree) {
        let view = self.view();
        if let Some(w) = self.window.as_mut() {
            w.update(tree, &view);
        }
    }
}

/// The `armory_styled` shot page's look: `real` restyled through the
/// appearance rows (hair style option 3, then the Monk): the drawn word and
/// the doll's kind (`style::styled_worn`: the Monk's starter clothing over
/// nothing).
pub fn styled_shot(real: u32) -> (u32, AgentKind) {
    /// The picked hair style option and profession Monk.
    const HAIR_STYLE: u8 = 3;
    const MONK: u8 = 3;
    let styled = style::pick(real, AppearanceProperty::HairStyle, HAIR_STYLE)
        .and_then(|c| style::restyle(real, c))
        .and_then(|w| style::restyle(w, StyleChange::Profession(MONK)))
        .unwrap_or(real);
    let mut preview = Preview::default();
    preview.restyle(styled);
    let (appearance, worn) = style::styled_worn(
        real,
        &[None; EQUIP_SLOTS],
        &preview,
        &CostumeSets::default(),
    );
    (appearance, AgentKind::Player { appearance, worn })
}

/// The `/armory` command for `piece` in `dyes` (GWToolbox `GetChatCommand`).
fn chat_command(piece: &Piece, dyes: [DyeColor; 4]) -> String {
    let [a, b, c, d] = dyes.map(DyeColor::value);
    format!("/armory \"{}\" {a} {b} {c} {d}", piece.command_name())
}

/// `DYE_SLOTS` is the four dye channels of a dye word.
const _: () = assert!(DYE_SLOTS == 4);

#[cfg(test)]
mod tests;

/// The mercenary roster's slot faces into `dolls`: slot `i`'s appearance
/// word at scene `eden_ui::game::mercenary_roster::slot_scene(i)`, as a
/// creation face doll; nothing when no slot is registered.
fn merc_face_dolls(dolls: &mut Vec<Option<CreateDoll>>, words: &[Option<(u32, DollWorn)>]) {
    use eden_ui::game::mercenary_roster::slot_scene;
    if words.iter().all(Option::is_none) {
        return;
    }
    let end = slot_scene(words.len());
    if dolls.len() < end {
        dolls.resize(end, None);
    }
    for (slot, word) in words.iter().enumerate() {
        let doll = word.and_then(|(word, worn)| {
            let view = style::style_view(word)?;
            let thumb = style::restyle(word, StyleChange::Height(THUMB_HEIGHT))?;
            Some(CreateDoll {
                look: PreviewLook {
                    appearance: thumb,
                    chapter: view.race.saturating_add(1),
                    dye: FACE_DYE,
                },
                kind: DollKind::Face(AppearanceProperty::Face),
                // In its hero row's armour, as the `Preview` doll.
                worn: Some(worn),
            })
        });
        if let Some(at) = dolls.get_mut(slot_scene(slot)) {
            *at = doll;
        }
    }
}

/// The hair stylist's face dolls: every strip's options on `word`, strip `s`
/// option `i` at scene `eden_ui::game::hair_stylist::face_scene(s, i)`.
fn hair_face_dolls(word: u32) -> Vec<Option<CreateDoll>> {
    use eden_ui::game::hair_stylist::{MAX_OPTIONS, face_scene};
    let Some(view) = style::style_view(word) else {
        return Vec::new();
    };
    let chapter = view.race.saturating_add(1);
    let mut dolls = vec![None; face_scene(AppearanceProperty::PICKERS.len(), 0)];
    for (s, (&property, options)) in AppearanceProperty::PICKERS
        .iter()
        .zip(view.picks)
        .enumerate()
    {
        for i in 0..options
            .count
            .min(u8::try_from(MAX_OPTIONS).unwrap_or(u8::MAX))
        {
            let doll = style::pick(word, property, i)
                .and_then(|change| style::restyle(word, change))
                .and_then(|varied| style::restyle(varied, StyleChange::Height(THUMB_HEIGHT)))
                .map(|thumb| CreateDoll {
                    look: PreviewLook {
                        appearance: thumb,
                        chapter,
                        dye: FACE_DYE,
                    },
                    kind: DollKind::Face(property),
                    worn: None,
                });
            if let Some(slot) = dolls.get_mut(face_scene(s, usize::from(i))) {
                *slot = doll;
            }
        }
    }
    dolls
}

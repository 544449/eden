//! The Start menu's host (`eden_ui::game::start_menu`, the rules
//! `eden_client::start_menu`): the `Menu` button at the bottom left, its menu
//! (opened, laid out as the strings land, closed), the icons dragged out of
//! it, and the items they run through [`WorldUi::run_start_menu_item`] —
//! each onto the window Eden has for it:
//!
//! | Item | Client | Eden |
//! |---|---|---|
//! | 0 Inventory Bags | shows `InvAggregate` | the Bags window toggle (`0xb8`) |
//! | 1 Hero | shows `Attributes` | the Hero window (`0x8a`) |
//! | 2 Skills | shows `DeckBuilder` | Skills and Attributes (`0x8f`) |
//! | 3 Log Out | logs out | the logout dialog |
//! | 4 Friends | shows `Friends` | the friends window (`0xb9`) |
//! | 5 Guild | shows `Guild` | the guild window (`0xba`) |
//! | 6 Help | shows `HelpGuide` | the Help window (`0xe4`) |
//! | 7 Inventory | shows `Inventory` | the equipment dialog (`0x8b`) |
//! | 8 World Map | the world map | the view's world map toggle (`0x8c`) |
//! | 9 Mission Map | shows `MapWindow` | the view's mission map toggle (`0xb6`) |
//! | 10 Observe | shows `ObserveSelect` | the observer window (`0xc2`) |
//! | 11 (observing) | the leave prompt | the leave prompt (`0xc2` while observing) |
//! | 12 Options | opens Options | the Options window (`0x8d`) |
//! | 13 Party (explorable) | the party toggle | the party window's toggle (`PartyHost::toggle`; observing, the HUD's) |
//! | 14 Party Search (outpost) | shows `PartySearch` | the Party Search window (`0xbf`) |
//! | 15 Quest Log | shows `Quest` | the quest log (`0x8e`) |
//! | 16 Score | shows `ScoreChart` | the Score Chart (`0xbd`); enabled by a score team (the score keeper's) |
//!
//! No item sends anything. The predicates' inputs Eden has no source for are
//! fixed — a party present — and the instance type is the name tags'
//! (`NameContext::map`, explorable without one); the placed icons last the
//! session (module docs of `eden_ui::game::start_menu`).
//!
//! Eden-original glue; the rules are `eden_client::start_menu`'s.

use eden_client::keybinds::names::{KeyLabel, KeyNames};
use eden_client::keybinds::{KeyAction, KeyBinds};
use eden_client::start_menu::{self, Context, Entry, Item, Window};
use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use eden_client::ui_strings::StringKey;
use eden_ui::game::start_menu::{
    MenuRow, StartMenuBar, StartMenuButton, StartMenuIcon, StartMenuPopup, draw_drag_ghost,
    icon_tip_placement, menu_rect, placed_rect,
};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{DrawList, FrameId, FrameSpec, Notify, Resources, Tree};

use super::WorldUi;

/// The button, its menu and the placed icons.
#[derive(Debug, Default)]
pub struct StartMenuHost {
    bar: Option<StartMenuBar>,
    /// The open menu (a popup owned by the button).
    menu: Option<FrameId>,
    /// The placed icons.
    icons: Vec<FrameId>,
    /// The key names, read once from the game executable (`None` not tried yet).
    #[allow(clippy::option_option, reason = "not tried / unreadable / read")]
    names: Option<Option<KeyNames>>,
    /// The predicates' inputs this frame.
    ctx: Context,
}

/// What a notify was to the Start menu.
pub enum MenuNotify {
    /// Not the Start menu's.
    Pass(Notify),
    /// Taken.
    Consumed,
    /// Run this item.
    Run(Item),
}

impl StartMenuHost {
    /// The key names (as the client codes them).
    fn names(&mut self) -> Option<&KeyNames> {
        self.names
            .get_or_insert_with(|| Some(KeyNames::client()))
            .as_ref()
    }

    /// A start menu item's key: the first key bound to `item`'s action, named.
    fn key_label(&mut self, binds: Option<&KeyBinds>, item: Item) -> Option<LabelText> {
        let slot = binds?.keys_for(KeyAction(item.key_action())).next()?;
        match self.names()?.key_name(slot)? {
            KeyLabel::Char(c) => Some(LabelText::Authored(RichText {
                runs: vec![TextRun {
                    content: RunContent::Text(vec![c]),
                    style: RunStyle::default(),
                    break_before: Break::None,
                    indent: 0,
                    bullet: false,
                }],
                anchors: Vec::new(),
            })),
            KeyLabel::Text(key) => Some(LabelText::Client(TextSlot::new(key))),
        }
    }

    /// The menu's rows for this frame's context.
    fn rows(&mut self, binds: Option<&KeyBinds>) -> Vec<MenuRow> {
        let ctx = self.ctx;
        start_menu::rows(&ctx)
            .collect::<Vec<_>>()
            .into_iter()
            .map(|entry| match entry {
                Entry::Item(item) => MenuRow::new(
                    entry,
                    Some(LabelText::client(item.description(ctx.costume_mission))),
                    self.key_label(binds, item),
                    start_menu::can_enable(item, &ctx),
                ),
                Entry::Separator => MenuRow::new(entry, None, None, true),
            })
            .collect()
    }

    /// The menu opens over the button, or closes (also the pad's Start,
    /// `0x12f`, `world_ui::gamepad`).
    pub(super) fn toggle(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        binds: Option<&KeyBinds>,
        dragging: bool,
    ) {
        if let Some(menu) = self.menu.take() {
            tree.close_popup(menu);
            return;
        }
        let Some(bar) = self.bar.as_ref() else {
            return;
        };
        let button = bar.button;
        let rows = self.rows(binds);
        let mut popup = StartMenuPopup::new(rows, dragging);
        let scale = *tree.scale();
        popup.set_button(tree.abs_rect(button).unwrap_or_default(), scale.screen);
        let size = popup.layout(res, &scale);
        if let Some(menu) = tree.open_popup(button, size, Box::new(popup)) {
            self.menu = Some(menu);
            self.place_menu(tree, size);
        }
    }

    /// The menu at `size` where the client puts it.
    fn place_menu(&self, tree: &mut Tree, size: [f32; 2]) {
        let (Some(menu), Some(bar)) = (self.menu, self.bar.as_ref()) else {
            return;
        };
        let Some(button) = tree.abs_rect(bar.button) else {
            return;
        };
        let rect = menu_rect(button, size, tree.scale().screen);
        if tree.abs_rect(menu) != Some(rect) {
            tree.set_rect(menu, rect);
        }
    }

    /// A shot page's menu, open beside Eden's main
    /// window (no key names: a still has no binds).
    pub(super) fn open_shot(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.close_menu(tree);
        self.toggle(tree, res, None, false);
    }

    /// The shot's menu goes before the next page.
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        self.close_menu(tree);
    }

    /// The menu opens from `button` (the mobile interface's).
    pub(super) fn set_button(&mut self, tree: &mut Tree, button: FrameId) {
        self.close(tree);
        self.bar = Some(StartMenuBar { button });
    }

    /// The button and its menu go (the mobile interface has neither).
    pub(super) fn close(&mut self, tree: &mut Tree) {
        self.close_menu(tree);
        if let Some(bar) = self.bar.take() {
            tree.remove(bar.button);
        }
    }

    /// Closes the menu.
    fn close_menu(&mut self, tree: &mut Tree) {
        if let Some(menu) = self.menu.take() {
            tree.close_popup(menu);
        }
    }

    /// One frame: the button exists, the menu follows its strings and the
    /// button's slide, pref `0x69` (`dragging`) gates the drag out and, off,
    /// removes every placed icon.
    pub fn frame(&mut self, tree: &mut Tree, res: &mut Resources, ctx: Context, dragging: bool) {
        self.ctx = ctx;
        let Some(button) = self.bar.as_ref().map(|b| b.button) else {
            let bar = StartMenuBar::open(tree);
            // Observer mode's own row.
            if ctx.observer {
                tree.set_hud_key(
                    bar.button,
                    eden_ui::game::layout::hud::observer::START_MENU_BAR,
                );
            }
            self.bar = Some(bar);
            return;
        };
        if !dragging {
            for icon in self.icons.drain(..) {
                tree.remove(icon);
            }
        }
        // The tree closes a popup on an outside press, Esc, or its owner
        // moving.
        if self.menu.is_some_and(|m| tree.popup_of(button) != Some(m)) {
            self.menu = None;
        }
        let Some(menu) = self.menu else {
            return;
        };
        let slide = tree
            .control_mut::<StartMenuButton>(button)
            .and_then(|b| b.slide());
        let frame = tree.abs_rect(menu).unwrap_or_default();
        let owner = tree.abs_rect(button).unwrap_or_default();
        let scale = *tree.scale();
        let size = tree.control_mut::<StartMenuPopup>(menu).map(|p| {
            p.set_dragging(dragging);
            p.set_slide(frame, slide);
            p.set_button(owner, scale.screen);
            p.layout(res, &scale)
        });
        if let Some(size) = size {
            self.place_menu(tree, size);
        }
    }

    /// A notify: the button's press (the menu toggles) or slid release (the
    /// row under it runs), a row's click or drop, an icon's click or drop.
    pub fn on_notify(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        n: Notify,
        binds: Option<&KeyBinds>,
        dragging: bool,
    ) -> MenuNotify {
        let Notify::Activated(id) = n else {
            return MenuNotify::Pass(n);
        };
        if self.bar.as_ref().is_some_and(|b| b.button == id) {
            let released = tree
                .control_mut::<StartMenuButton>(id)
                .and_then(StartMenuButton::take_released);
            let Some(p) = released else {
                self.toggle(tree, res, binds, dragging);
                return MenuNotify::Consumed;
            };
            // The row under the release, if enabled.
            let picked = self.menu.and_then(|m| {
                let frame = tree.abs_rect(m)?;
                tree.control_mut::<StartMenuPopup>(m)?.item_at(frame, p)
            });
            return match picked {
                Some((item, true)) => {
                    self.close_menu(tree);
                    MenuNotify::Run(item)
                }
                _ => MenuNotify::Consumed,
            };
        }
        if self.menu == Some(id) {
            let (dropped, picked) = tree
                .control_mut::<StartMenuPopup>(id)
                .map_or_default(|p| (p.take_dropped(), p.take_picked()));
            if let Some((item, p)) = dropped {
                // Only the game view takes it.
                if !tree.frame_under(p) {
                    self.place(tree, item, p);
                    self.close_menu(tree);
                }
                return MenuNotify::Consumed;
            }
            // A click runs an enabled row and closes the menu.
            return match picked {
                Some(item) if start_menu::can_enable(item, &self.ctx) => {
                    self.close_menu(tree);
                    MenuNotify::Run(item)
                }
                _ => MenuNotify::Consumed,
            };
        }
        if self.icons.contains(&id) {
            return self.icon_notify(tree, id);
        }
        MenuNotify::Pass(n)
    }

    /// A placed icon's click or drop: on the menu or its button it goes, on the
    /// game view it moves.
    fn icon_notify(&mut self, tree: &mut Tree, id: FrameId) -> MenuNotify {
        let Some((item, clicked, dropped)) = tree
            .control_mut::<StartMenuIcon>(id)
            .map(|i| (i.item(), i.take_clicked(), i.take_dropped()))
        else {
            return MenuNotify::Consumed;
        };
        if let Some(p) = dropped {
            let on_menu = [self.bar.as_ref().map(|b| b.button), self.menu]
                .into_iter()
                .flatten()
                .filter_map(|f| tree.abs_rect(f))
                .any(|r| r.hit(p));
            if on_menu {
                self.remove_icon(tree, id);
            } else if !tree.frame_under(p) {
                self.remove_icon(tree, id);
                self.place(tree, item, p);
            }
            return MenuNotify::Consumed;
        }
        if clicked {
            return MenuNotify::Run(item);
        }
        MenuNotify::Consumed
    }

    /// Places a start menu item: `item`'s icon centred on `p`, anchored to its
    /// nearest edges; an icon of the item already placed is replaced.
    fn place(&mut self, tree: &mut Tree, item: Item, p: [f32; 2]) {
        let same: Vec<FrameId> = self
            .icons
            .iter()
            .copied()
            .filter(|&f| {
                tree.control_mut::<StartMenuIcon>(f)
                    .is_some_and(|i| i.item() == item)
            })
            .collect();
        for f in same {
            self.remove_icon(tree, f);
        }
        let (rect, flags) = placed_rect(p, tree.scale().screen);
        let root = tree.root();
        let icon = tree.add_anchored(
            root,
            FrameSpec::new(rect, Box::new(StartMenuIcon::new(item))),
            flags,
        );
        tree.set_identity(icon, None, Some("StartMenuIcon"));
        self.icons.push(icon);
    }

    fn remove_icon(&mut self, tree: &mut Tree, id: FrameId) {
        self.icons.retain(|&f| f != id);
        tree.remove(id);
    }

    /// The drag ghost (a row or an icon on the move) and the hovered placed
    /// icon, for [`Overlay::paint`]: read with the tree mutable, after input.
    pub fn track(&mut self, tree: &mut Tree) -> Overlay {
        let mut overlay = Overlay::default();
        if let Some(menu) = self.menu {
            overlay.ghost = tree
                .control_mut::<StartMenuPopup>(menu)
                .and_then(|p| p.dragging_item());
        }
        for &icon in &self.icons {
            if let Some((item, Some(p))) = tree
                .control_mut::<StartMenuIcon>(icon)
                .map(|i| (i.item(), i.dragging()))
            {
                overlay.ghost = Some((item, p));
            }
        }
        let hovered = tree.hovered().filter(|h| self.icons.contains(h));
        overlay.tip = hovered.and_then(|h| {
            let item = tree.control_mut::<StartMenuIcon>(h)?.item();
            Some((item, h))
        });
        overlay
    }

    /// The button's rect (absolute), once it exists.
    pub fn button_rect(&self, tree: &Tree) -> Option<eden_ui::game::Rect> {
        tree.abs_rect(self.bar.as_ref()?.button)
    }

    /// The open menu's rect (absolute).
    pub fn menu_rect(&self, tree: &Tree) -> Option<eden_ui::game::Rect> {
        tree.abs_rect(self.menu?)
    }

    /// The predicates' inputs last set.
    pub const fn context(&self) -> &Context {
        &self.ctx
    }
}

/// What [`StartMenuHost::track`] found for the paint.
#[derive(Clone, Copy, Debug, Default)]
pub struct Overlay {
    /// A dragged item and the pointer.
    pub ghost: Option<(Item, [f32; 2])>,
    /// The hovered placed icon.
    pub tip: Option<(Item, FrameId)>,
}

impl Overlay {
    /// Draws the ghost and the hovered icon's tip.
    pub fn paint(&self, tree: &Tree, out: &mut DrawList, res: &mut Resources, costume: bool) {
        let scale = *tree.scale();
        if let Some((item, p)) = self.ghost {
            draw_drag_ghost(out, res, &scale, item, p);
            return;
        }
        if let Some((item, icon)) = self.tip
            && let Some(rect) = tree.abs_rect(icon)
        {
            let placement = icon_tip_placement(rect, scale.screen);
            eden_ui::game::widgets::tooltip::draw_line_tip_placed(
                out,
                res,
                &scale,
                rect,
                &placement,
                &[StringKey::Id(item.description(costume))],
            );
        }
    }
}

/// The instance type while loading (`MissionMap::Loading`).
const LOADING_MAP: u32 = 2;

impl WorldUi {
    /// The predicates' inputs (module docs: the fixed ones are Eden's).
    pub fn start_menu_context(&self) -> Context {
        use eden_client::agent_text::filter::MissionMap;
        let map = match self.name_context.map.unwrap_or(super::VIEWER_MAP) {
            MissionMap::Outpost => eden_client::instance::OUTPOST,
            MissionMap::Explorable => eden_client::instance::EXPLORABLE,
            MissionMap::Loading => LOADING_MAP,
        };
        let (mission_type, mission_flags) = self.party_host.mission_row().unwrap_or_default();
        Context {
            map,
            mission_type,
            mission_flags,
            observer: self.observer(),
            costume_mission: self.skill_place.costume,
            score_team: self.hud.score_team(),
            party: true,
        }
    }

    /// Runs a start menu item (module docs' table): its can-execute test
    /// first, then the item's window.
    pub fn run_start_menu_item(&mut self, tree: &mut Tree, res: &mut Resources, item: Item) {
        if !start_menu::can_execute(item, self.start_menu.context()) {
            return;
        }
        let action = item.key_action();
        if self.menu_closes(tree, action) {
            return;
        }
        match item.window() {
            Window::LogoutDialog => self.open_logout(tree, res, true),
            Window::WorldMap | Window::MapWindow => self.view_actions.push(KeyAction(action)),
            Window::Options => {
                let _ = self.options.action(
                    tree,
                    self.forms.as_ref(),
                    eden_ui::game::options::ACTION_OPEN,
                    false,
                );
            }
            Window::InvAggregate => self.inventory_host.toggle_bags(tree, self.forms.as_ref()),
            Window::Inventory => self
                .inventory_host
                .toggle_equipment(tree, self.forms.as_ref()),
            Window::Attributes | Window::DeckBuilder => {
                self.skills_key(tree, action, self.party_host.controlled());
            }
            // `0xc2` is both items' action: the observer host opens the
            // window or, observing, the leave prompt.
            Window::Friends
            | Window::Guild
            | Window::Quest
            | Window::ObserveSelect
            | Window::LeaveObserve
            | Window::ScoreChart => {
                let pinning = self
                    .options
                    .prefs()
                    .flag(eden_client::options::flag::DIALOG_PINNING);
                let _ = self.hud.key(tree, action, false, pinning);
            }
            // The start menu item's action calls the party toggle (the
            // same arms as `OpenParty`).
            Window::Party if self.observer() => {
                let _ = self.hud.key(tree, action, false, false);
            }
            Window::Party => self.party_host.toggle(tree),
            Window::HelpGuide => self.help_toggle(tree),
            Window::PartySearch => self.party_list_toggle(tree),
        }
    }

    /// The window the Options search activated, if any
    /// (`OptionsHost::search_windows`): a Start menu item runs as the menu
    /// runs it; the Armory opens (an open one stays).
    pub fn open_search_window(&mut self, tree: &mut Tree, res: &mut Resources) {
        let Some(id) = self.options.take_window_request() else {
            return;
        };
        if id == eden_feeds::options::ARMORY_WINDOW {
            if !self.armory.is_open() {
                self.toggle_armory(tree, res);
            }
        } else if let Some(item) = u8::try_from(id).ok().and_then(Item::new) {
            self.run_start_menu_item(tree, res, item);
        }
    }

    /// The bound actions a Start menu item asked of the view (the world and
    /// mission maps), oldest first.
    pub fn take_view_actions(&mut self) -> Vec<KeyAction> {
        std::mem::take(&mut self.view_actions)
    }
}

#[cfg(test)]
mod tests {
    use eden_ui::game::test_support::resources;
    use eden_ui::game::{
        FaceHeights, GameInput, KeyEvent, Modifiers, Rect, ScaleInputs, UiKey, UiScale,
        UiScaleLevel,
    };

    use super::*;

    /// The menu of a button on a 1920 x 1080 desktop.
    struct Rig {
        tree: Tree,
        res: Resources,
        host: StartMenuHost,
        button: Rect,
        px: f32,
    }

    impl Rig {
        /// The button in the corner on the `right`, at the top (`upper`).
        fn new(level: UiScaleLevel, right: bool, upper: bool) -> Self {
            let heights = FaceHeights {
                per_step: vec![12, 13, 15, 17, 19],
                base: 12,
            };
            let scale = UiScale::new(ScaleInputs::desktop(level), &heights, [1920, 1080]);
            let mut tree = Tree::new(scale);
            let [w, h] = eden_ui::game::start_menu::BUTTON_SIZE;
            let [sw, sh] = scale.screen;
            let x = if right { sw - w } else { 0.0 };
            let y = if upper { 0.0 } else { sh - h };
            let button = Rect::new(x, y, w, h);
            let root = tree.root();
            let spec = FrameSpec::new(button, Box::new(StartMenuButton::default()));
            let id = tree.add(root, spec);
            let mut host = StartMenuHost::default();
            host.set_button(&mut tree, id);
            Self {
                tree,
                res: resources(),
                host,
                button,
                px: scale.px_per_unit,
            }
        }

        /// A pointer input at `p` (frame units) and a frame; the item run.
        fn input(&mut self, p: [f32; 2], pressed: Option<bool>) -> Option<Item> {
            let pos = p.map(|v| v * self.px);
            let ev = match pressed {
                Some(pressed) => GameInput::PointerButton {
                    pos,
                    primary: true,
                    pressed,
                },
                None => GameInput::PointerMoved(pos),
            };
            let mut run = None;
            for n in self.tree.input(ev) {
                let (tree, res) = (&mut self.tree, &mut self.res);
                if let MenuNotify::Run(item) = self.host.on_notify(tree, res, n, None, false) {
                    run = Some(item);
                }
            }
            let ctx = Context::default();
            self.host.frame(&mut self.tree, &mut self.res, ctx, false);
            run
        }

        fn click(&mut self, p: [f32; 2]) -> Option<Item> {
            self.input(p, None);
            let pressed = self.input(p, Some(true));
            self.input(p, Some(false)).or(pressed)
        }

        fn open(&self) -> bool {
            self.host.menu.is_some()
        }

        /// The middle of the row nearest the button.
        fn near_row(&self) -> [f32; 2] {
            let m = self.host.menu_rect(&self.tree).expect("open");
            let y = if m.y < self.button.y {
                m.bottom() - 24.0 - 12.0
            } else {
                m.y + 24.0 + 12.0
            };
            [m.x + m.w * 0.5, y]
        }
    }

    /// Every rig: all interface sizes, the button in each corner.
    fn rigs() -> impl Iterator<Item = (String, Rig)> {
        UiScaleLevel::ALL.into_iter().flat_map(|level| {
            [(false, false), (true, false), (false, true), (true, true)].map(|(right, upper)| {
                let at = format!("{level:?} right {right} upper {upper}");
                (at, Rig::new(level, right, upper))
            })
        })
    }

    /// A second click anywhere on the button closes its menu, though the
    /// menu's margin lies over most of it; the next one opens it again.
    ///
    /// Fails when the menu's margin takes the mouse (the click on it does
    /// nothing).
    #[test]
    fn a_second_click_on_the_button_closes_the_menu() {
        for (at, mut rig) in rigs() {
            let b = rig.button;
            for part in [0.03, 0.25, 0.5, 0.75, 0.97] {
                let p = [b.x + b.w * 0.5, b.y + b.h * part];
                rig.click(p);
                assert!(rig.open(), "{at} {part}: opens");
                rig.click(p);
                assert!(!rig.open(), "{at} {part}: closes");
            }
        }
    }

    /// Each row runs its item to its edges, by a click and by a press on the
    /// button slid to it; Escape and a click beside the menu close it.
    ///
    /// Fails when the border is not swapped for a button above the middle (the
    /// nearest row is not where the client has it).
    #[test]
    fn rows_slide_escape_and_a_click_beside_work() {
        for (at, mut rig) in rigs() {
            let b = rig.button;
            let on = [b.x + b.w * 0.5, b.y + b.h * 0.5];
            for dy in [-11.0, 0.0, 11.0] {
                rig.click(on);
                let row = rig.near_row();
                let picked = rig.click([row[0], row[1] + dy]);
                assert!(picked.is_some(), "{at} {dy}: a click on the row");
                assert!(!rig.open(), "{at}");
            }
            // Between the row and the button is the menu's margin.
            rig.click(on);
            let row = rig.near_row();
            let away = if b.y < row[1] { -14.0 } else { 14.0 };
            let picked = rig.click([row[0], row[1] + away]);
            assert!(picked.is_none() && !rig.open(), "{at}: beside the row");
            rig.input(on, Some(true));
            let row = rig.near_row();
            rig.input(row, None);
            assert!(rig.input(row, Some(false)).is_some(), "{at}: slid");
            assert!(!rig.open(), "{at}");
            rig.click(on);
            rig.tree.key(KeyEvent {
                key: UiKey::Escape,
                pressed: true,
                mods: Modifiers::default(),
                repeat: false,
            });
            rig.input(on, None);
            assert!(!rig.open(), "{at}: Escape");
            rig.click(on);
            let [sw, sh] = rig.tree.scale().screen;
            rig.click([sw * 0.5, sh * 0.5]);
            assert!(!rig.open(), "{at}: a click beside");
        }
    }
}

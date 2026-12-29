//! The mobile interface ("Use Mobile Interface", pref flag `MOBILE_HUD`):
//! read once per map load, so a change of the option shows on the next map.
//! While it is on the HUD stands where `eden_ui::game::mobile_hud` puts it,
//! placements are neither read nor saved, the skill bar is the action
//! cluster, the District window is not made, and the Start menu opens from
//! the menu button. [`WorldUi::mobile_notify`] has what each button does.

use eden_client::agent_text::filter::MissionMap;
use eden_client::maps::compass::flags::ButtonHit;
use eden_client::options::flag;
use eden_ui::game::chat;
use eden_ui::game::hero_flags::{Align, HeroFlagRow, TileState};
use eden_ui::game::layout::hud;
use eden_ui::game::mobile_hud::flags::{FLAG_ROW, place_flags};
use eden_ui::game::mobile_hud::stick::STICK_RADIUS_INCHES;
use eden_ui::game::mobile_hud::stick_frame;
use eden_ui::game::mobile_hud::thumbs::{self, ClusterForm, ThumbButton, ThumbPress};
use eden_ui::game::mobile_hud::{MARGIN, MobileInput, place};
use eden_ui::game::party::WINDOW_KEY as PARTY;
use eden_ui::game::quest_log::TRACKER_SIZE;
use eden_ui::game::{FrameId, Notify, Rect, Resources, Tree, WindowKey};

use super::WorldUi;
use super::gamepad::{PAD_NEXT_ON_SCREEN, PAD_PREV_ON_SCREEN};
use eden_maps::maps_hud::mission::menu_shot::MenuShot;
use eden_world::agent_view::input::TouchInput;
use fingers::{Fingers, Window};

/// The action that targets the nearest enemy.
const TARGET_NEAREST_ENEMY: u16 = 0x93;

/// What a thumb button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Every name shown, or as the options say.
    Names(bool),
    /// The Start menu opens or closes.
    Menu,
    /// Autorun turned over.
    Autorun,
    /// A key action.
    Key(u16),
    /// A gamepad-only action.
    Pad(u16),
}

/// What `press` on `button` does: the menu and the names act on the press,
/// and the names go with the release wherever it is; the others act on a
/// release over the button.
fn act(button: ThumbButton, press: ThumbPress) -> Option<Act> {
    let down = press == ThumbPress::Down;
    let click = press == ThumbPress::Up { inside: true };
    match button {
        ThumbButton::Labels => Some(Act::Names(down)),
        ThumbButton::Menu => down.then_some(Act::Menu),
        ThumbButton::Autorun => click.then_some(Act::Autorun),
        ThumbButton::Action => click.then_some(Act::Key(super::calls::INTERACT)),
        ThumbButton::SelectNearest => click.then_some(Act::Key(TARGET_NEAREST_ENEMY)),
        ThumbButton::SelectPrevious => click.then_some(Act::Pad(PAD_PREV_ON_SCREEN)),
        ThumbButton::SelectNext => click.then_some(Act::Pad(PAD_NEXT_ON_SCREEN)),
    }
}

/// The HUD shot pages: an explorable area, an outpost, and the first with
/// seven heroes' flag row.
pub(super) const SHOT_PAGES: [&str; 3] = ["hud_mobile", "hud_mobile_outpost", FLAGS_PAGE];
/// The page with the flag row.
const FLAGS_PAGE: &str = "hud_mobile_flags";
/// The mission score panel's frame name (`eden_ui::game::mission::Panel::Status`).
const STATUS_NAME: &str = "MissionStatus";

/// The display's logical pixels in one inch.
pub const PIXELS_PER_INCH: f32 = 96.0;

/// A closed chat's share of its height, from the bottom.
const CHAT_CLOSED: f32 = 0.45;
/// The gap between the two buttons in the corner and the chat.
const CHAT_GAP: f32 = 5.0;

/// What the mission progress' name and two bars take of the height: more than
/// its place has.
const PROGRESS_DRAWN: f32 = 54.0;

/// The chat's window for its place `at`: the lower part while it is closed
/// (the log alone), and right of the corner's `buttons`, which would lie over
/// the button that opens it.
fn chat_rect(at: Rect, buttons: Rect, closed: bool) -> Rect {
    let x = at.x.max(buttons.right() + CHAT_GAP);
    let h = if closed { at.h * CHAT_CLOSED } else { at.h };
    Rect::new(x, at.bottom() - h, (at.right() - x).max(0.0), h)
}

/// The mobile interface of one world.
#[derive(Debug, Default)]
pub(crate) struct MobileHost {
    /// The action cluster's form; `None` while the interface is off or the
    /// forms file has none.
    form: Option<ClusterForm>,
    /// Device pixels per logical pixel; `None` before the first frame.
    pixels_per_point: Option<f32>,
    /// What the HUD was last placed for.
    placed: Option<MobileInput>,
    /// The chat was closed then.
    chat_closed: bool,
    /// The mission score panel's rect then.
    status: Option<Rect>,
    /// The buttons outside the cluster: autorun, names, menu.
    buttons: Option<[FrameId; 3]>,
    /// The autorun button was clicked ([`WorldUi::take_autorun_press`]).
    autorun: bool,
    /// The fingers on the stick and the swipe zone.
    fingers: Fingers,
    /// The stick's picture while it is held.
    stick: Option<FrameId>,
    /// The menu's open page.
    menu: menu::MenuHost,
    /// A shot page's flag row.
    shot_flags: Option<HeroFlagRow>,
    /// A shot page's mission map.
    shot_mission: Option<MenuShot>,
}

impl WorldUi {
    /// Turns the mobile interface on when its option is set: called once
    /// when the world opens, after the account's prefs are in.
    pub fn latch_mobile(&mut self, tree: &mut Tree) {
        if self.options.prefs().flag(flag::MOBILE_HUD) {
            self.loading.mobile = true;
            self.options.use_mobile_scale();
            self.start_mobile(tree);
        }
    }

    /// What the view knows, each frame: the display's scale, for sizes in
    /// inches, and whether the player runs on.
    pub fn set_mobile_view(&mut self, tree: &mut Tree, ppp: f32, autorun: bool) {
        self.mobile.pixels_per_point = Some(ppp);
        if let Some([run, ..]) = self.mobile.buttons {
            thumbs::set_on(tree, run, autorun);
        }
    }

    /// A frame's fingers, before anything else reads `events`: the stick's
    /// and the swipe zone's are taken out ([`Fingers::feed`]). `placing`: the
    /// world's next click places a flag.
    pub fn mobile_fingers(
        &mut self,
        tree: &mut Tree,
        events: &mut Vec<egui::Event>,
        now_ms: f64,
        placing: bool,
    ) -> TouchInput {
        let ppp = self.mobile.pixels_per_point.unwrap_or(1.0);
        let scale = *tree.scale();
        let unit = scale.px_per_unit / ppp;
        let moves = {
            let free = |[x, y]: [f32; 2]| !tree.wants_pointer([x * ppp, y * ppp]);
            let window = Window {
                size: scale.screen.map(|side| side * unit),
                inch: PIXELS_PER_INCH,
                unit,
                radius: STICK_RADIUS_INCHES * PIXELS_PER_INCH,
                free: &free,
                placing,
                swiping: tree.swiping(),
                now_ms,
            };
            self.mobile.fingers.feed(events, &window)
        };
        let stick = self.mobile.fingers.stick();
        let shown = stick
            .shown()
            .map(|(at, radius, tilt)| (at.map(|v| v / unit), radius / unit, tilt));
        stick_frame::show(tree, &mut self.mobile.stick, shown);
        let [x, y] = stick.walk();
        let long = x.hypot(y);
        TouchInput {
            walk: if long > 0.0 {
                [x / long, y / long]
            } else {
                [0.0; 2]
            },
            look: moves.look,
            autorun: moves.autorun,
            stop: stick.cancels_autorun(),
        }
    }

    /// The autorun button was clicked since the last call: the view turns
    /// the walk's autorun over.
    pub fn take_autorun_press(&mut self) -> bool {
        std::mem::take(&mut self.mobile.autorun)
    }

    /// A thumb button's notify ([`act`]); `false` when `n` is none's.
    pub(super) fn mobile_notify(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        n: Notify,
    ) -> bool {
        let Notify::Activated(id) = n else {
            return false;
        };
        let Some((button, press)) = thumbs::take_press(tree, id) else {
            return false;
        };
        match act(button, press) {
            Some(Act::Names(on)) => {
                self.filter.show_all(on);
                thumbs::set_on(tree, id, on);
            }
            Some(Act::Menu) => {
                let dragging = self.options.prefs().flag(flag::START_MENU_DRAGGING);
                self.start_menu
                    .toggle(tree, res, self.binds.as_ref(), dragging);
            }
            Some(Act::Autorun) => self.mobile.autorun = true,
            Some(Act::Key(action)) => {
                self.key_action(tree, action, false, false);
            }
            Some(Act::Pad(code)) => {
                self.pad_only(tree, res, code);
            }
            None => {}
        }
        true
    }

    fn start_mobile(&mut self, tree: &mut Tree) {
        self.mobile.form = self.forms.as_ref().and_then(ClusterForm::read);
        self.mobile.placed = None;
        tree.set_mobile_places(&[]);
        let root = tree.root();
        let buttons = [ThumbButton::Autorun, ThumbButton::Labels, ThumbButton::Menu]
            .map(|b| thumbs::open(tree, root, Rect::default(), b));
        self.mobile.buttons = Some(buttons);
        let [_, _, menu] = buttons;
        tree.set_layer(menu, eden_ui::game::mobile_hud::menu::BUTTON_LAYER);
        self.start_menu.set_button(tree, menu);
        if let Some(form) = self.mobile.form.clone() {
            self.skill_host.set_cluster(tree, form);
        }
        self.mobile_frame(tree);
    }

    /// One frame: the HUD placed again when the window, the map or the party
    /// list changed.
    pub(super) fn mobile_frame(&mut self, tree: &mut Tree) {
        if !tree.is_mobile() {
            return;
        }
        self.skill_host
            .set_action_weapon(tree, self.hud.active_weapons());
        let scale = tree.scale();
        let ppp = self.mobile.pixels_per_point.unwrap_or(1.0);
        let input = MobileInput {
            size: scale.screen,
            units_per_inch: PIXELS_PER_INCH * ppp / scale.px_per_unit,
            outpost: self.name_context.map != Some(MissionMap::Explorable),
            party: !tree.windows_keyed(PARTY.0..=PARTY.0).is_empty(),
            cluster_aspect: self.mobile.form.as_ref().map(|f| f.aspect),
            compass_aspect: 1.0 / eden_ui::game::compass::ASPECT,
            tracker: TRACKER_SIZE,
            mission_height: eden_ui::game::widgets::button::native_height(scale),
        };
        let chat_closed = self.chat.is_closed();
        // The mission score panel (`MissionStatus`) keeps its desktop row on
        // the mobile interface, as the client's does; the flag row stands
        // clear of it.
        let status = tree
            .find_child_by_name(tree.root(), STATUS_NAME)
            .and_then(|id| tree.rect(id));
        if self.mobile.placed == Some(input)
            && self.mobile.chat_closed == chat_closed
            && self.mobile.status == status
        {
            return;
        }
        self.mobile.placed = Some(input);
        self.mobile.chat_closed = chat_closed;
        self.mobile.status = status;
        let places = place(&input);
        let mut keyed: Vec<(WindowKey, Rect)> = places.keyed;
        let mut chat_place = Rect::default();
        for (key, at) in &mut keyed {
            if *key == chat::PREF_WINDOW {
                chat_place = *at;
                *at = chat_rect(*at, places.labels, chat_closed);
            }
        }
        keyed.push((hud::WEAPON_BAR, places.weapons));
        if let (Some(form), Some(at)) = (self.mobile.form.as_ref(), places.cluster) {
            keyed.push((hud::SKILL_BAR, form.outer(at)));
        }
        let rects = [places.autorun, places.labels, places.menu];
        // The flag row, where nothing else stands. A hint goes by itself, and
        // an open chat covers the left side for as long as it is open.
        let chat = chat_rect(chat_place, places.labels, true);
        let (soft, taken): (Vec<(WindowKey, Rect)>, Vec<_>) = keyed
            .iter()
            .filter(|(key, _)| ![hud::HINT, chat::PREF_WINDOW].contains(key))
            .partition(|(key, _)| *key == hud::SKILL_UPKEEP);
        let drawn = |&(key, at): &(WindowKey, Rect)| {
            let least = if key == hud::MISSION_PROGRESS {
                PROGRESS_DRAWN
            } else {
                0.0
            };
            Rect::new(at.x, at.y, at.w, at.h.max(least))
        };
        let taken: Vec<Rect> = taken.iter().map(drawn).chain(rects).collect();
        // The score panel as the upkeep: covered only when no place clear
        // of it is left.
        let soft: Vec<Rect> = soft
            .iter()
            .map(|(_, at)| *at)
            .chain([chat])
            .chain(status)
            .collect();
        let margin = input.size[0] * MARGIN;
        let flags = place_flags(input.size, input.units_per_inch, margin, &taken, &soft);
        keyed.push((FLAG_ROW, flags));
        tree.set_mobile_places(&keyed);
        for (id, r) in self.mobile.buttons.into_iter().flatten().zip(rects) {
            tree.set_rect(id, r);
        }
        self.skill_host.relayout(tree);
        if let Some(demo) = self.skillbar.as_mut() {
            demo.ui.relayout(tree);
        }
    }

    /// The interface on for a shot page, with no window left of the last one.
    pub(super) fn start_mobile_shot(&mut self, tree: &mut Tree) {
        self.inventory_host.close_all(tree);
        self.start_mobile(tree);
    }

    /// Opens shot page `name` (one of [`SHOT_PAGES`]).
    pub(super) fn open_mobile_shot(&mut self, tree: &mut Tree, name: &str) {
        let outpost = name == "hud_mobile_outpost";
        self.name_context.map = Some(if outpost {
            MissionMap::Outpost
        } else {
            MissionMap::Explorable
        });
        self.start_mobile_shot(tree);
        let view = if outpost {
            eden_ui::game::party::demo_view()
        } else {
            eden_ui::game::party::demo_allies_view()
        };
        let party =
            eden_ui::game::party::PartyWindow::open_placed(tree, &view, self.forms.as_ref());
        party.layout(tree);
        self.party = Some(party);
        let timers = self.options.prefs().timers();
        self.effect_host
            .open_shot(tree, self.skill_host.table(), &timers);
        self.hud.shot.mobile(tree, self.forms.as_ref(), outpost);
        if !outpost {
            let scale = *tree.scale();
            let [w, h] = scale.screen;
            let radius = STICK_RADIUS_INCHES * PIXELS_PER_INCH / scale.px_per_unit;
            let stick = ([w * 0.13, h * 0.62], radius, [0.5, 0.7]);
            stick_frame::show(tree, &mut self.mobile.stick, Some(stick));
        }
        if outpost {
            self.agent_dialogue.want_shot();
        }
        if let Some(data) = self.skill_host.data() {
            let form = self.mobile.form.clone();
            let demo = eden_ui::game::skillbar::demo::SkillbarDemo::open_real(tree, data, form);
            if let Some(cluster) = demo.ui.cluster() {
                cluster.set_weapon(tree, super::hud::shot::active_weapons());
            }
            self.skillbar = Some(demo);
        }
        self.mobile_frame(tree);
        if name == FLAGS_PAGE
            && let Some(at) = tree.mobile_place(FLAG_ROW)
        {
            let root = tree.root();
            let mut row = HeroFlagRow::open(tree, root, [0.0; 2], None, Align::Centre);
            row.place_in(tree, at);
            // Hero 2's flag is placed, hero 1's is being placed.
            row.set(tree, 7, |b| TileState {
                placed: matches!(b, ButtonHit::Flag(2) | ButtonHit::Cancel),
                placing: b == ButtonHit::Flag(1),
                disabled: false,
            });
            self.mobile.shot_flags = Some(row);
        }
    }

    /// The shot page's placement off again.
    pub(super) fn close_mobile_shot(&mut self, tree: &mut Tree) {
        if tree.is_mobile() {
            let old = std::mem::take(&mut self.mobile);
            self.start_menu.close(tree);
            self.hud.shot.close(tree);
            self.inventory_host.close_all(tree);
            let buttons = old.buttons.into_iter().flatten();
            let flags = old.shot_flags.map(|row| row.frame);
            if let Some(mission) = old.shot_mission {
                mission.close(tree);
            }
            for id in buttons.chain(old.stick).chain(flags) {
                tree.remove(id);
            }
            self.name_context.map = None;
            tree.end_mobile_places();
        }
    }
}

pub(crate) mod fingers;
pub(super) mod menu;

#[cfg(test)]
mod tests;

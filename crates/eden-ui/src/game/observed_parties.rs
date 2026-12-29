//! The observer's parties HUD (`ObservedPartiesHud`): one panel per observed party, the most
//! interesting teams first, as many as fit.
//!
//! | Here | What |
//! |---|---|
//! | [`ObservedPartiesHud::open`] | made when observing starts: `ObservedPartiesHud`, title `0x2e8`, layer −4; `[GmView] ObservedPartiesHud = 605,600 400x150 rb` |
//! | the HUD frame | hidden until it has teams |
//! | [`ObservedPartiesHud::sync`] | the teams' first parties, shown when there are any; the first `ceil(w / 220)` parties get a panel, the rest hide; the shown ones split the width, `4` apart |
//! | the border (`HudFrame`) | the chat box tinted `0x80ffffff`, client border `[6, 4, 6, 4]` |
//! | a panel | the party roster (the party window's): the header (at `0.7`), then the players, their heroes and the henchmen, each a party bar |
//! | a panel's pets / allies | the roster's pet and ally lists ([`super::party::allies`]): each under its group header ("Pets" / "Allies"), hidden while empty, after the henchmen |
//! | [`ObservedPartiesHud::hovered`] | while the pointer is over the HUD, team updates are ignored |
//!
//! The `0.7` is the header's opacity, not a scale. Eden's divergence: the panels
//! sit at the HUD's top (Assumed: the corner placement is kept only for the HUD
//! as a whole).

use eden_client::observed_parties::{PANEL_GAP, panel_count};
use eden_client::ui_strings::StringKey;

use super::party::allies::Section;
use super::party::bar::BAR_HEIGHT;
use super::party::{BarView, MemberBar};
use super::skills_window::parts::{GroupHeader, header_h};
use super::strings::{Shown, TextSlot, shown, slot_values};
use super::text::{self, LayoutFlags, TextRequest, effect};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, Tree, Unit,
};

/// The frame name (`[GmView]` key).
pub const FRAME_NAME: &str = "ObservedPartiesHud";
/// Its window code.
pub const CHILD_CODE: u32 = 0x65;
/// The panel header's opacity.
pub const HEADER_OPACITY: f32 = 0.7;
/// Its title (`0x2e8`).
pub const TITLE: u32 = 0x2e8;
/// Its layer.
pub const LAYER: i32 = -4;
/// `[GmView] ObservedPartiesHud = 605,600 400x150 rb` at 1024 × 768.
pub const DEFAULT_RECT: Rect = Rect::new(605.0, 600.0, 400.0, 150.0);
/// The layout's reference size.
const REFERENCE: [Unit; 2] = [1024.0, 768.0];
/// A panel's child code: the party id plus this.
pub const PANEL_CODE_BASE: u32 = 0x0100_0000;
/// The header's line (the party window's default line).
const HEADER_H: Unit = super::party::DEFAULT_LINE;
/// The header's colour (the party name's, white).
const HEADER_COLOUR: [u8; 4] = [0xff, 0xff, 0xff, 0xff];

/// One observed party as the host sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelView {
    /// The party id.
    pub party: u32,
    /// The header (the team-party table's name), if known.
    pub header: Option<StringKey>,
    /// The party's colour id (0 none), the bars' team colour. Assumed: the
    /// agent's team colour id equals its team's party colour.
    pub colour: u32,
    /// The roster's bars: players with their heroes, then henchmen.
    pub bars: Vec<BarView>,
    /// The team agents' bars by [`Section`] (pets, then
    /// allies), each under its header after [`Self::bars`].
    pub sections: [Vec<BarView>; 2],
}

/// The HUD frame's box: the chat box ([`super::chat::BORDER_ART`]) over the
/// frame, tinted `0x80ffffff`. Its client border is
/// [`super::chat::CLIENT_BORDER`].
const BORDER_TINT: [u8; 4] = [0xff, 0xff, 0xff, 0x80];

/// The HUD frame: the border box behind its panels.
#[derive(Debug)]
struct HudFrame;

impl Control for HudFrame {
    fn kind(&self) -> &'static str {
        "observed_parties"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        super::skin::nine_slice(
            out,
            res,
            super::chat::BORDER_ART,
            view.rect,
            view.scale,
            BORDER_TINT,
            super::Blend::Alpha,
        );
    }
}

/// A frame that draws nothing (a panel).
#[derive(Debug)]
struct Plain(&'static str);

impl Control for Plain {
    fn kind(&self) -> &'static str {
        self.0
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// The panel's header: one line, a coded name's wire runs filling its
/// slots.
#[derive(Debug)]
struct Header {
    text: Option<TextSlot>,
}

impl Control for Header {
    fn kind(&self) -> &'static str {
        "observed_party_header"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((text, generation)) = self.text.as_ref().and_then(|t| shown(t, res.strings()))
        else {
            return;
        };
        let slots = match &text {
            Shown::Text(resolved) => slot_values(resolved),
            Shown::Digits(_) => Vec::new(),
        };
        let req = TextRequest {
            text: text.rich(),
            rect: view.rect,
            style: u32::MAX,
            extra_effects: effect::SHADOW,
            colour: Some(HEADER_COLOUR),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        text::frame_text(out, res, &req, view);
    }
}

/// One panel's frames.
#[derive(Debug)]
struct Panel {
    party: u32,
    frame: FrameId,
    header: FrameId,
    bars: Vec<FrameId>,
    /// The pet and ally lists, each `(header, bars)`.
    sections: [(FrameId, Vec<FrameId>); 2],
    /// The sections collapsed by their header's press.
    closed: [bool; 2],
}

/// The open HUD.
#[derive(Debug)]
pub struct ObservedPartiesHud {
    /// The window (`ObservedPartiesHud`).
    pub frame: FrameId,
    panels: Vec<Panel>,
}

impl ObservedPartiesHud {
    /// Creates the HUD at its default rect, hidden (no teams yet).
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let rect = Rect::new(
            (screen.w - (REFERENCE[0] - DEFAULT_RECT.x)).max(0.0),
            (screen.h - (REFERENCE[1] - DEFAULT_RECT.y)).max(0.0),
            DEFAULT_RECT.w,
            DEFAULT_RECT.h,
        );
        // Locks `rb`: the right and bottom distances kept on a resize.
        let flags = super::layout::frame_flags::RIGHT | super::layout::frame_flags::BOTTOM;
        let frame = tree.add_anchored(root, FrameSpec::new(rect, Box::new(HudFrame)), flags);
        tree.set_identity(frame, Some(CHILD_CODE), Some(FRAME_NAME));
        // Its saved row, observer preference-window id `0x14`.
        tree.set_hud_key(frame, super::layout::hud::observer::OBSERVED_PARTIES);
        tree.set_layer(frame, LAYER);
        tree.set_mouse_enabled(frame, false);
        tree.set_visible(frame, false);
        Self {
            frame,
            panels: Vec::new(),
        }
    }

    /// The parties' panels, in the HUD's order: the first that fit are
    /// shown, side by side; none hides the HUD.
    pub fn sync(&mut self, tree: &mut Tree, parties: &[PanelView]) {
        tree.set_visible(self.frame, !parties.is_empty());
        let rect = tree.rect(self.frame).unwrap_or_default();
        let n = panel_count(rect.w, parties.len());
        let shown = parties.get(..n).unwrap_or(parties);
        // Panels for parties no longer shown go; the rest are reused.
        let (keep, gone): (Vec<Panel>, Vec<Panel>) = std::mem::take(&mut self.panels)
            .into_iter()
            .partition(|p| shown.iter().any(|v| v.party == p.party));
        for p in gone {
            tree.remove(p.frame);
        }
        let mut keep = keep;
        let mut panels = Vec::with_capacity(shown.len());
        for view in shown {
            let panel = match keep.iter().position(|p| p.party == view.party) {
                Some(i) => keep.swap_remove(i),
                None => Self::open_panel(tree, self.frame, view.party),
            };
            panels.push(Self::fill(tree, panel, view));
        }
        self.panels = panels;
        self.layout(tree);
    }

    fn open_panel(tree: &mut Tree, hud: FrameId, party: u32) -> Panel {
        let frame = tree.add(
            hud,
            FrameSpec::new(Rect::default(), Box::new(Plain("observed_party"))),
        );
        tree.set_identity(frame, party.checked_add(PANEL_CODE_BASE), None);
        tree.set_mouse_enabled(frame, false);
        let header = tree.add(
            frame,
            FrameSpec::new(Rect::default(), Box::new(Header { text: None })),
        );
        tree.set_mouse_enabled(header, false);
        tree.set_opacity(header, HEADER_OPACITY);
        // The pet and ally lists: the group header, opened, hidden until its
        // list has a row; a press shows or hides the list ([`Self::on_notify`]).
        let sections = Section::ALL.map(|s| {
            let id = tree.add(
                frame,
                FrameSpec::new(
                    Rect::default(),
                    Box::new(GroupHeader {
                        name: super::text::LabelText::client(s.header()),
                        open: true,
                        fixed: false,
                    }),
                ),
            );
            tree.set_visible(id, false);
            (id, Vec::new())
        });
        Panel {
            party,
            frame,
            header,
            bars: Vec::new(),
            sections,
            closed: [false; 2],
        }
    }

    /// A section header's press shows or hides its list by its open state (as
    /// in the party window), and the HUD re-sizes; `true` when `notify` was
    /// one.
    pub fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let Notify::Activated(id) = notify else {
            return false;
        };
        let pressed = self.panels.iter_mut().find_map(|p| {
            let s = Section::ALL
                .into_iter()
                .find(|s| s.of(&p.sections).0 == id)?;
            Some((p, s))
        });
        let Some((panel, s)) = pressed else {
            return false;
        };
        let closed = s.of_mut(&mut panel.closed);
        *closed = !*closed;
        let open = !*closed;
        let (header, bars) = s.of(&panel.sections);
        if let Some(h) = tree.control_mut::<GroupHeader>(*header) {
            h.open = open;
        }
        for &bar in bars {
            tree.set_visible(bar, open);
        }
        self.layout(tree);
        true
    }

    /// One list's bars follow `views` (reused in place, extra ones go).
    fn fill_bars(
        tree: &mut Tree,
        parent: FrameId,
        ids: &mut Vec<FrameId>,
        (views, colour): (&[BarView], u32),
    ) {
        while ids.len() > views.len() {
            if let Some(id) = ids.pop() {
                tree.remove(id);
            }
        }
        for (i, b) in views.iter().enumerate() {
            if let Some(&id) = ids.get(i) {
                if let Some(bar) = tree.control_mut::<MemberBar>(id) {
                    bar.show(b);
                    bar.set_team_colour(colour);
                }
                tree.set_mouse_enabled(id, b.agent.is_some());
            } else {
                // A panel's bars are compact (no dots), faint and
                // team-coloured.
                let bar = MemberBar::of(b).compact().faint().team_coloured(colour);
                let id = tree.add(parent, FrameSpec::new(Rect::default(), Box::new(bar)));
                // A bar with an agent takes its press (the roster's).
                tree.set_mouse_enabled(id, b.agent.is_some());
                ids.push(id);
            }
        }
    }

    /// The panel's header and bars follow `view`.
    fn fill(tree: &mut Tree, mut panel: Panel, view: &PanelView) -> Panel {
        if let Some(h) = tree.control_mut::<Header>(panel.header) {
            match (&mut h.text, view.header) {
                (Some(slot), Some(key)) if slot.key() != key => slot.set_key(key),
                (slot @ None, Some(key)) => *slot = Some(TextSlot::new(key)),
                (slot, None) => *slot = None,
                _ => {}
            }
        }
        Self::fill_bars(
            tree,
            panel.frame,
            &mut panel.bars,
            (&view.bars, view.colour),
        );
        let sections = panel.sections.iter_mut().zip(&view.sections);
        for ((section, views), closed) in sections.zip(panel.closed) {
            Self::fill_bars(tree, panel.frame, &mut section.1, (views, view.colour));
            tree.set_visible(section.0, !views.is_empty());
            for &bar in &section.1 {
                tree.set_visible(bar, !closed);
            }
        }
        panel
    }

    /// The layout: the shown panels split the width, [`PANEL_GAP`] apart; each
    /// stacks its header and bars.
    pub fn layout(&self, tree: &mut Tree) {
        let rect = tree.rect(self.frame).unwrap_or_default();
        let Some(n) = u16::try_from(self.panels.len()).ok().filter(|&n| n > 0) else {
            return;
        };
        let n = Unit::from(n);
        // Inside the border's client rect.
        let [left, top, right, _] = super::chat::CLIENT_BORDER;
        let w = ((rect.w - left - right - PANEL_GAP * (n - 1.0)) / n).max(0.0);
        let mut x = left;
        let mut tallest: Unit = 0.0;
        for p in &self.panels {
            let mut y = 0.0;
            tree.set_rect(p.header, Rect::new(0.0, y, w, HEADER_H));
            y += HEADER_H;
            for &bar in &p.bars {
                tree.set_rect(bar, Rect::new(0.0, y, w, BAR_HEIGHT));
                y += BAR_HEIGHT;
            }
            // Pets and allies after the henchmen, each list's header first; an
            // empty list takes no room.
            let lists = [p.sections[0].1.clone(), p.sections[1].1.clone()];
            for (section, bars) in super::party::allies::shown_sections(&lists) {
                let header = section.of(&p.sections).0;
                tree.set_rect(header, Rect::new(0.0, y, w, header_h(tree)));
                y += header_h(tree);
                // A collapsed list keeps its header alone.
                let open = !*section.of(&p.closed);
                for &bar in bars.iter().filter(|_| open) {
                    tree.set_rect(bar, Rect::new(0.0, y, w, BAR_HEIGHT));
                    y += BAR_HEIGHT;
                }
            }
            tree.set_rect(p.frame, Rect::new(x, top, w, y));
            x += w + PANEL_GAP;
            tallest = tallest.max(y);
        }
        let [_, top, _, bottom] = super::chat::CLIENT_BORDER;
        self.fit_height(tree, rect, top + tallest + bottom);
    }

    /// The HUD frame takes the tallest shown panel's height, in the corner of the screen
    /// quadrant it sits in: the rows never run past the box. The width stays the placed one
    /// (the panels split it).
    fn fit_height(&self, tree: &mut Tree, rect: Rect, height: Unit) {
        use super::layout::{FramePosition, frame_flags as f};
        if (rect.h - height).abs() <= 0.5 {
            return;
        }
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let lower = rect.y + rect.h / 2.0 >= screen.h / 2.0;
        let right = rect.x + rect.w / 2.0 >= screen.w / 2.0;
        let y = if lower {
            rect.y + rect.h - height
        } else {
            rect.y
        };
        let flags =
            (if lower { f::BOTTOM } else { f::TOP }) | if right { f::RIGHT } else { f::LEFT };
        let at = Rect::new(rect.x, y, rect.w, height);
        tree.set_position(
            self.frame,
            FramePosition::from_rect(at, [screen.w, screen.h], flags),
        );
    }

    /// The manual target: each bar showing `agent` draws selected: the gold
    /// name and the selected ring.
    pub fn set_selected(&self, tree: &mut Tree, agent: Option<u32>) {
        for &id in self.panels.iter().flat_map(|p| {
            p.bars
                .iter()
                .chain(p.sections.iter().flat_map(|s| s.1.iter()))
        }) {
            if let Some(bar) = tree.control_mut::<MemberBar>(id) {
                bar.set_selected(agent);
            }
        }
    }

    /// The pointer is over the HUD (or a frame in it).
    pub fn hovered(&self, tree: &Tree) -> bool {
        std::iter::successors(tree.hovered(), |&f| tree.parent(f)).any(|f| f == self.frame)
    }

    /// The parties with a panel, left to right.
    pub fn parties(&self) -> Vec<u32> {
        self.panels.iter().map(|p| p.party).collect()
    }

    /// Removes the HUD.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests {
    use super::super::GameInput;
    use super::super::party::BarFill;
    use super::*;
    use crate::game::skills_window::parts::HEADER_H as GROUP_HEADER_H;

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1024, 768])
    }

    fn panel(party: u32, bars: usize) -> PanelView {
        PanelView {
            party,
            header: None,
            colour: 0,
            bars: (0..bars)
                .map(|i| BarView {
                    fill: BarFill::Placeholder,
                    tag: None,
                    name: StringKey::Id(0),
                    agent: u32::try_from(i).ok(),
                    absent: false,
                })
                .collect(),
            sections: [Vec::new(), Vec::new()],
        }
    }

    /// Hidden with no teams; 400 wide holds two panels (`ceil(400 / 220)`),
    /// side by side 4 apart; a party that drops out loses its panel.
    #[test]
    fn the_first_parties_that_fit_get_panels() {
        let mut tree = tree();
        let mut hud = ObservedPartiesHud::open(&mut tree);
        let root = tree.root();
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), Some(hud.frame));
        assert!(!tree.visible(hud.frame));
        hud.sync(&mut tree, &[panel(5, 2), panel(7, 3), panel(9, 1)]);
        assert!(tree.visible(hud.frame));
        assert_eq!(hud.parties(), [5, 7]);
        let first = tree.rect(hud.panels[0].frame).expect("placed");
        let second = tree.rect(hud.panels[1].frame).expect("placed");
        // Inside the border's client rect, `[6, 4, 6, 4]`.
        assert!((first.w - 192.0).abs() < 0.01, "{first:?}");
        assert_eq!((first.x, first.y), (6.0, 4.0));
        assert!((second.x - 202.0).abs() < 0.01, "{second:?}");
        assert!((second.h - (HEADER_H + 3.0 * BAR_HEIGHT)).abs() < 0.01);
        hud.sync(&mut tree, &[panel(9, 1), panel(7, 1)]);
        assert_eq!(hud.parties(), [9, 7], "the new order");
        assert_eq!(hud.panels[1].bars.len(), 1, "7's bars follow it");
        hud.sync(&mut tree, &[]);
        assert!(!tree.visible(hud.frame));
        assert_eq!(hud.parties(), Vec::<u32>::new());
    }

    /// A `GvG` team's ten rows fit
    /// the box: its height is the tallest panel's plus the border's top and
    /// bottom, grown upward from its bottom edge (the default sits in the
    /// lower right quadrant). **Fails if** the box keeps its 150.
    #[test]
    fn the_box_takes_its_tallest_panels_height() {
        let mut tree = tree();
        let mut hud = ObservedPartiesHud::open(&mut tree);
        let before = tree.rect(hud.frame).expect("placed");
        hud.sync(&mut tree, &[panel(5, 10), panel(7, 3)]);
        let after = tree.rect(hud.frame).expect("placed");
        let [_, top, _, bottom] = super::super::chat::CLIENT_BORDER;
        let want = top + HEADER_H + 10.0 * BAR_HEIGHT + bottom;
        assert!((after.h - want).abs() < 0.01, "{after:?}");
        assert!(
            ((after.y + after.h) - (before.y + before.h)).abs() < 0.01,
            "bottom kept"
        );
        assert!((after.w - before.w).abs() < 0.01, "width kept");
        let panel = tree.rect(hud.panels[0].frame).expect("placed");
        assert!(
            panel.y + panel.h <= after.h - bottom + 0.01,
            "inside the box"
        );
    }

    /// A `GvG` team's Guild Lord and
    /// bodyguard stand under its "Allies" header after its players, as in the
    /// party window (header `0xdcef`); the Pets header stays hidden with no
    /// pet, and the panel grows by the header. **Fails if** the allies are
    /// drawn among the players (no header).
    #[test]
    fn a_panels_allies_stand_under_their_header() {
        let mut tree = tree();
        let mut hud = ObservedPartiesHud::open(&mut tree);
        let mut view = panel(5, 8);
        view.sections[Section::Allies.index()] = panel(0, 2).bars;
        hud.sync(&mut tree, &[view]);
        let p = &hud.panels[0];
        assert_eq!(p.bars.len(), 8);
        let (pets, _) = &p.sections[Section::Pets.index()];
        let (allies, ally_bars) = &p.sections[Section::Allies.index()];
        assert!(!tree.visible(*pets));
        assert!(tree.visible(*allies));
        let header = tree.control_mut::<GroupHeader>(*allies).expect("a header");
        assert!(matches!(
            &header.name,
            super::super::text::LabelText::Client(slot)
                if slot.key() == StringKey::Id(super::super::party::allies::text::ALLIES)
        ));
        let last_player = tree.rect(p.bars[7]).expect("placed");
        let at = tree.rect(*allies).expect("placed");
        assert!(
            (at.y - (last_player.y + BAR_HEIGHT)).abs() < 0.01,
            "after the players"
        );
        let first_ally = tree.rect(ally_bars[0]).expect("placed");
        assert!((first_ally.y - (at.y + GROUP_HEADER_H)).abs() < 0.01);
        let frame = tree.rect(p.frame).expect("placed");
        let want = HEADER_H + 10.0 * BAR_HEIGHT + GROUP_HEADER_H;
        assert!((frame.h - want).abs() < 0.01, "{frame:?}");
    }

    /// A press on the "Allies" header hides its bars and gives their room
    /// back, the next team update keeps it so, and a second press brings them
    /// back; another panel's list stays. Catches a header that takes no mouse,
    /// a collapse undone by the next update, or one shared by the panels.
    #[test]
    fn a_press_on_a_panels_header_collapses_its_list() {
        let mut tree = tree();
        let mut hud = ObservedPartiesHud::open(&mut tree);
        let views = [5, 6].map(|party| {
            let mut view = panel(party, 2);
            view.sections[Section::Allies.index()] = panel(0, 2).bars;
            view
        });
        hud.sync(&mut tree, &views);
        let allies = |hud: &ObservedPartiesHud, i: usize| {
            hud.panels[i].sections[Section::Allies.index()].clone()
        };
        let (header, bars) = allies(&hud, 0);
        let full = tree.rect(hud.panels[0].frame).expect("placed").h;
        let at = tree.abs_rect(header).expect("placed");
        let k = tree.scale().px_per_unit;
        let pos = [(at.x + 4.0) * k, (at.y + at.h * 0.5) * k];
        let press = |hud: &mut ObservedPartiesHud, tree: &mut Tree| {
            let mut taken = 0;
            for pressed in [true, false] {
                for n in tree.input(GameInput::PointerButton {
                    pos,
                    primary: true,
                    pressed,
                }) {
                    taken += u32::from(hud.on_notify(tree, n));
                }
            }
            assert_eq!(taken, 1);
        };
        press(&mut hud, &mut tree);
        hud.sync(&mut tree, &views);
        assert!(tree.visible(header) && !bars.iter().any(|&b| tree.visible(b)));
        let h = tree.rect(hud.panels[0].frame).expect("placed").h;
        assert!((full - h - 2.0 * BAR_HEIGHT).abs() < 0.01, "{full} {h}");
        let (_, others) = allies(&hud, 1);
        assert!(others.iter().all(|&b| tree.visible(b)), "the other panel");
        assert!(hud.on_notify(&mut tree, Notify::Activated(header)));
        assert!(bars.iter().all(|&b| tree.visible(b)), "open again");
        let h = tree.rect(hud.panels[0].frame).expect("placed").h;
        assert!((full - h).abs() < 0.01);
    }

    /// The HUD frame draws its box ([`super::super::chat::BORDER_ART`], tinted
    /// alpha `0x80`) over its whole rect. **Fails if** the frame draws nothing.
    #[test]
    fn the_hud_draws_the_border_box() {
        let mut tree = tree();
        let mut hud = ObservedPartiesHud::open(&mut tree);
        hud.sync(&mut tree, &[panel(5, 2)]);
        let mut res = crate::game::test_support::resources();
        res.insert_image(eden_client::ui_art::UiImage {
            file_id: super::super::chat::BORDER_ART,
            width: 32,
            height: 32,
            rgba: vec![0xff; 32 * 32 * 4].into(),
        });
        let (tex, _) = res.image(super::super::chat::BORDER_ART).expect("staged");
        let frame = tree.frame(&mut res);
        let border = frame
            .draws
            .iter()
            .find(|d| d.mesh.texture_id == tex.texture_id())
            .expect("the border box");
        let alpha = border.mesh.vertices.first().map(|v| v.color.a());
        assert_eq!(alpha, Some(0x80));
    }

    /// The panels' bars are the compact variant (no status dots); a party
    /// window bar is not. Fails when the panel bars are built as the party
    /// window's.
    #[test]
    fn the_panel_bars_are_compact() {
        let mut tree = tree();
        let mut hud = ObservedPartiesHud::open(&mut tree);
        hud.sync(&mut tree, &[panel(5, 2)]);
        for &id in &hud.panels[0].bars {
            let bar = tree.control_mut::<MemberBar>(id).expect("a bar");
            assert!(bar.is_compact());
            assert!(bar.is_faint());
        }
        let plain = MemberBar::new(BarFill::Placeholder, None, StringKey::Id(0));
        assert!(!plain.is_compact());
        assert!(!plain.is_faint(), "a party window bar is opaque");
    }

    /// The manual target's bar draws selected in a panel, and
    /// only that one; no target, none. Fails when `set_selected` is a no-op.
    #[test]
    fn the_manual_target_selects_its_panel_bar() {
        let mut tree = tree();
        let mut hud = ObservedPartiesHud::open(&mut tree);
        hud.sync(&mut tree, &[panel(5, 3)]);
        let selected = |tree: &mut Tree, hud: &ObservedPartiesHud| -> Vec<bool> {
            hud.panels[0]
                .bars
                .iter()
                .map(|&id| tree.control_mut::<MemberBar>(id).expect("a bar").selected())
                .collect()
        };
        hud.set_selected(&mut tree, Some(1));
        assert_eq!(selected(&mut tree, &hud), [false, true, false]);
        hud.set_selected(&mut tree, None);
        assert_eq!(selected(&mut tree, &hud), [false, false, false]);
    }
}

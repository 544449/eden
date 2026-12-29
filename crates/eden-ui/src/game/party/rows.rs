//! The roster's frames: the player rows, the pet and ally sections and the
//! minion lists.

use super::layout::minions_shown;
use super::open::add;
use super::view::{BarView, PartyView, PlayerRow};
use super::{
    HERO_LIST_MAX_HEIGHT, MemberBar, PartyWindow, ReadyButton, RowFrames, Section, SectionFrames,
    commander, text,
};
use crate::game::party_minions::Section as MinionSection;
use crate::game::skills_window::parts::GroupHeader;
use crate::game::text::LabelText;
use crate::game::widgets::drop_list::DropList;
use crate::game::{FrameId, TextSource, Tree};

impl PartyWindow {
    /// One member bar in the roster view.
    pub(super) fn bar_frame(&self, tree: &mut Tree, b: &BarView) -> FrameId {
        let bar = Box::new(MemberBar::of(b));
        let id = add(tree, self.view, bar);
        // A bar with an agent takes its press.
        tree.set_mouse_enabled(id, b.agent.is_some());
        id
    }

    /// Lists 3 and 4 rebuilt for `view`: each section's bars, shown while
    /// open; its header shown while it has a row.
    pub(super) fn rebuild_sections(&mut self, tree: &mut Tree, view: &PartyView) {
        for s in Section::ALL {
            let frames = s.of_mut(&mut self.sections);
            let old: Vec<FrameId> = frames.rows().collect();
            for id in old {
                tree.remove(id);
            }
            let bars: Vec<FrameId> = s
                .of(&view.sections)
                .iter()
                .map(|b| self.bar_frame(tree, b))
                .collect();
            // The pet's button, for an agent with pet data.
            let buttons: Vec<Option<FrameId>> = (0..bars.len())
                .map(|i| {
                    let number = (s == Section::Pets)
                        .then(|| view.pet_numbers.get(i).copied().flatten())
                        .flatten()?;
                    let mut button = commander::CommanderButton::default();
                    button.set_slot(number.saturating_sub(1));
                    button.agent = s.of(&view.sections).get(i).and_then(|b| b.agent);
                    Some(add(tree, self.view, Box::new(button)))
                })
                .collect();
            let shown = !*s.of(&self.closed);
            for &id in bars.iter().chain(buttons.iter().flatten()) {
                tree.set_visible(id, shown);
            }
            let frames = s.of_mut(&mut self.sections);
            tree.set_visible(frames.header, !bars.is_empty());
            frames.bars = bars;
            frames.buttons = buttons;
        }
        self.rebuild_minions(tree, view);
    }

    /// The minion frame rebuilt for `view`: created or destroyed with the
    /// show-minions gate ([`minions_shown`]), as the minion list window's lists
    /// (`party_minions`): a header shown while its list has a row, opened at
    /// creation, the bars shown while open.
    pub(super) fn rebuild_minions(&mut self, tree: &mut Tree, view: &PartyView) {
        for frames in self.minions.take().into_iter().flatten() {
            for id in std::iter::once(frames.header).chain(frames.bars) {
                tree.remove(id);
            }
        }
        if !minions_shown(tree.is_mobile(), view.explorable) {
            self.minions_closed = [false; 2];
            return;
        }
        let built = MinionSection::ALL.map(|s| {
            let open = !*s.of(&self.minions_closed);
            let name = LabelText::client(s.header());
            let fixed = false;
            let header = add(tree, self.view, Box::new(GroupHeader { name, open, fixed }));
            let bars: Vec<FrameId> = s
                .of(&view.minions)
                .iter()
                .map(|b| self.bar_frame(tree, b))
                .collect();
            for &id in &bars {
                tree.set_visible(id, open);
            }
            tree.set_visible(header, !bars.is_empty());
            SectionFrames {
                header,
                bars,
                buttons: Vec::new(),
            }
        });
        self.minions = Some(built);
    }

    /// A minion list's header press: as [`Self::toggle_section`], but the
    /// window keeps its size.
    pub(super) fn toggle_minions(&mut self, tree: &mut Tree, s: MinionSection) {
        let closed = s.of_mut(&mut self.minions_closed);
        *closed = !*closed;
        let open = !*closed;
        if let Some(frames) = self.minions.as_ref().map(|m| s.of(m)) {
            if let Some(h) = tree.control_mut::<GroupHeader>(frames.header) {
                h.open = open;
            }
            for &id in &frames.bars {
                tree.set_visible(id, open);
            }
        }
        self.shape.minions_closed = self.minions_closed;
        self.layout(tree);
    }

    /// A header's press shows or hides its list by the header's open state, and
    /// the window is sized.
    pub(super) fn toggle_section(&mut self, tree: &mut Tree, s: Section) {
        let closed = s.of_mut(&mut self.closed);
        *closed = !*closed;
        let open = !*closed;
        let frames = s.of(&self.sections);
        if let Some(h) = tree.control_mut::<GroupHeader>(frames.header) {
            h.open = open;
        }
        for &id in frames.bars.iter().chain(frames.buttons.iter().flatten()) {
            tree.set_visible(id, open);
        }
        self.shape.closed = self.closed;
        self.update_window_size(tree);
        self.layout(tree);
    }

    pub(super) fn build_row(&self, tree: &mut Tree, p: &PlayerRow, view: &PartyView) -> RowFrames {
        let parent = self.view;
        let ready = view
            .has_ready_button(p)
            .then(|| add(tree, parent, Box::new(ReadyButton::new(p.ready))));
        let bar = self.bar_frame(tree, &p.bar);
        let heroes = p.heroes.iter().map(|h| self.bar_frame(tree, h)).collect();
        // Commander buttons are only for the local player's heroes.
        let commanders = if p.me {
            p.heroes
                .iter()
                .map(|_| {
                    add(
                        tree,
                        parent,
                        Box::new(commander::CommanderButton::default()),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let picker = (p.me && view.can_add_heroes).then(|| {
            let list = DropList::new(
                vec![LabelText::client(text::ADD_HERO)],
                TextSource::Authored(text::ADD_HERO),
                0,
            )
            .with_max_height(HERO_LIST_MAX_HEIGHT);
            add(tree, parent, Box::new(list))
        });
        RowFrames {
            player: p.player,
            me: p.me,
            ready,
            bar,
            heroes,
            commanders,
            picker,
        }
    }
}

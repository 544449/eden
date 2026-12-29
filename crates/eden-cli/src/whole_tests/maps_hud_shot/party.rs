//! The party window shot's pages: [`PartyShot`].

use eden_client::ui_forms::UiForms;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::{Notify, Resources, Tree};

use crate::ui_demo::Content;

/// The party window alone in an outpost: page 0 as it opens,
/// page 1 after its grip was dragged far up and left, so it sits at its
/// minimum, page 2 opened before the hero picker arrived (the server's order:
/// the heroes come after the party), then given it, page 3 the minimum with
/// the hero list open over sixteen heroes.
pub(super) struct PartyShot {
    forms: Option<UiForms>,
    window: Option<eden_ui::game::party::PartyWindow>,
}

impl PartyShot {
    pub(super) fn build(
        _tree: &mut Tree,
        _res: &mut Resources,
        forms: Option<UiForms>,
    ) -> Box<dyn Content> {
        Box::new(Self {
            forms,
            window: None,
        })
    }
}

/// The party pages, as file stems.
pub(super) const PARTY_PAGES: [&str; 4] = [
    "party_solo",
    "party_solo_min",
    "party_solo_late",
    "party_solo_heroes",
];
/// The hero list page.
const HEROES_PAGE: usize = 3;

impl Content for PartyShot {
    fn on_notify(&mut self, _tree: &mut Tree, _res: &mut Resources, _notify: Notify) {}

    /// The window and its open hero list their size, as the world's host does
    /// every frame (`PartyHost::relayout`, `PartyHost::select_measure`).
    fn after_input(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(window) = self.window.as_mut() {
            window.relayout_if_resized(tree);
            window.widen_hero_list(tree, res);
        }
    }

    fn reset(&mut self, _tree: &mut Tree, _res: &mut Resources) {}

    fn load_viewports(&mut self, _viewports: Option<&mut UiViewports>) {}

    fn shot_pages(&self) -> &'static [&'static str] {
        &PARTY_PAGES
    }

    fn shot_page(&mut self, tree: &mut Tree, _res: &mut Resources, page: usize) {
        use eden_ui::game::GameInput;
        use eden_ui::game::party::{PartyWindow, demo_view};
        /// Inside the client's one grip, from the window's bottom-right.
        const GRIP_INSET: f32 = 2.0;
        /// The drag: far past any minimum.
        const DRAG: f32 = 1000.0;
        if let Some(old) = self.window.take() {
            old.close(tree);
        }
        let mut view = demo_view();
        view.players.truncate(1);
        for p in &mut view.players {
            p.heroes.clear();
        }
        view.invites.sent.clear();
        view.invites.received.clear();
        if page == HEROES_PAGE {
            // Heroes named as their professions, enough for a scroll bar.
            view.hero_picks = (1..)
                .zip((1..=10).chain(1..=6))
                .filter_map(|(id, p)| {
                    let name = eden_client::profession_string_id(p)?;
                    let second = p % 10 + 1;
                    let label = eden_ui::game::party::hero_pick_label(p, second, 20, name)?;
                    Some((id, label))
                })
                .collect();
        }
        let mut window = if page == 2 {
            // An outpost with no mission button and no hard mode row.
            view.mission = None;
            view.hard_mode = None;
            let early = eden_ui::game::party::PartyView {
                can_add_heroes: false,
                ..view.clone()
            };
            let mut w = PartyWindow::open_placed(tree, &early, self.forms.as_ref());
            w.update(tree, &view);
            w
        } else {
            PartyWindow::open_placed(tree, &view, self.forms.as_ref())
        };
        window.layout(tree);
        if matches!(page, 1 | HEROES_PAGE)
            && let Some(r) = tree.abs_rect(window.window)
        {
            let grip = [r.right() - GRIP_INSET, r.bottom() - GRIP_INSET];
            let to = [grip[0] - DRAG, grip[1] - DRAG];
            tree.input(GameInput::PointerMoved(grip));
            tree.input(GameInput::PointerButton {
                pos: grip,
                primary: true,
                pressed: true,
            });
            tree.input(GameInput::PointerMoved(to));
            tree.input(GameInput::PointerButton {
                pos: to,
                primary: true,
                pressed: false,
            });
            window.layout(tree);
        }
        if page == HEROES_PAGE {
            window.open_hero_list(tree);
        }
        println!("party page {page}: window {:?}", tree.rect(window.window));
        self.window = Some(window);
    }
}

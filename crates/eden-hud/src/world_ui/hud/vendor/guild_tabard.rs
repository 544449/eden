//! The guild emblemer's tabard designer (`eden_client::vendor::guild_tabard`,
//! `eden_ui::game::vendor::guild_tabard`): `195 ServiceBasic {9, price}`
//! opens it; Accept sends `CtoS 56 OrderGuildSetTabard {price, tabard}` (a
//! **real send**, one tracing line, as the merchant's); `204` / `198` for
//! service 9 answer it. The guild facts (the guild id,
//! the client's guild rank, the guild tabard) come from the session's
//! guild table (`set_guild`), the gold from the inventory.
//!
//! Eden-original glue; the rules are `eden_client::vendor::guild_tabard`'s.

use eden_client::footprints::Rand;
use eden_client::game_order::GameOrder;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_client::vendor::guild_tabard::{self as gt, GuildFacts, TabardPage};
use eden_ui::game::vendor::guild_tabard::{TabardNotify, TabardView, TabardWindow};
use eden_ui::game::{Notify, Resources, Tree};

/// The page and its window.
#[derive(Debug, Default)]
pub(super) struct TabardHost {
    page: Option<TabardPage>,
    window: Option<TabardWindow>,
    guild: GuildFacts,
    gold: u32,
    /// The client's random generator, for Random.
    rand: Rand,
    pending_error: Option<u32>,
    dirty: bool,
    /// The emblem strip scrolls to its selection at the next frame.
    scroll_emblem: bool,
    /// The doll's zoom preset not yet taken ([`Self::take_doll_zoom`]).
    doll_zoom: Option<u32>,
    /// A new page came while the window was up: the next frame closes the
    /// window and builds the page's own.
    replace_window: bool,
    orders: Vec<GameOrder>,
}

impl TabardHost {
    /// `195 ServiceBasic {9, price}`: the page; a window still up for the old
    /// one is replaced, so its widgets (the slider's drag) start fresh.
    pub(super) fn open(&mut self, price: u32) {
        tracing::info!(price, "guild tabard page (StoC 195, service 9)");
        let rand = &mut self.rand;
        self.page = Some(TabardPage::new(price, &self.guild, || rand.next()));
        self.pending_error = None;
        self.dirty = true;
        self.scroll_emblem = true;
        self.doll_zoom = Some(gt::DOLL_ZOOM_CREATE);
        self.replace_window = self.window.is_some();
    }

    /// The doll's design while the full page is up.
    pub(super) fn doll_design(&self) -> Option<eden_client::tabard::GuildTabard> {
        self.page
            .as_ref()
            .filter(|p| p.full())
            .map(TabardPage::design)
    }

    /// The doll's zoom preset since the last call: the full page's first, then
    /// each zoom press's.
    pub(super) fn take_doll_zoom(&mut self) -> Option<u32> {
        self.doll_zoom.take()
    }

    /// Whether the page is up (tests).
    #[cfg(test)]
    pub(super) const fn is_open(&self) -> bool {
        self.page.is_some()
    }

    /// The page goes (a merchant session, world input, a new instance).
    pub(super) fn drop_page(&mut self) {
        self.page = None;
        self.dirty = true;
    }

    /// The guild facts; a guild assigned while the empty page is up builds the
    /// full one, any change re-reads Accept.
    pub(super) fn set_guild(&mut self, guild: GuildFacts) {
        if guild == self.guild {
            return;
        }
        self.guild = guild;
        let rand = &mut self.rand;
        if let Some(page) = self.page.as_mut() {
            let was_full = page.full();
            page.on_guild_assigned(&self.guild, || rand.next());
            if page.full() && !was_full {
                self.doll_zoom = Some(gt::DOLL_ZOOM_CREATE);
            }
        }
        self.dirty = true;
        self.scroll_emblem = true;
    }

    /// `204` for service 9 while Accept waits: the page closes.
    pub(super) fn on_success(&mut self) {
        if self
            .page
            .as_mut()
            .is_some_and(|p| p.on_success(gt::SERVICE))
        {
            tracing::info!("guild tabard: StoC 204 ServiceSuccess");
            self.page = None;
            self.dirty = true;
        }
    }

    /// `198` for service 9 while Accept waits: the box.
    pub(super) fn on_error(&mut self, error: u32) {
        if let Some(text) = self
            .page
            .as_mut()
            .and_then(|p| p.on_error(gt::SERVICE, error))
        {
            tracing::warn!(error, "guild tabard: StoC 198 ServiceError");
            self.pending_error = Some(text);
            self.dirty = true;
        }
    }

    /// The window follows the page; `title` is the NPC's name, `gold` the
    /// character's (a change re-reads Accept).
    pub(super) fn frame(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        title: StringKey,
        gold: u32,
    ) {
        if gold != self.gold {
            self.gold = gold;
            self.dirty = true;
        }
        let Some(page) = self.page.as_ref() else {
            if let Some(w) = self.window.take() {
                w.close(tree);
            }
            return;
        };
        if std::mem::take(&mut self.replace_window)
            && let Some(w) = self.window.take()
        {
            w.close(tree);
        }
        if !std::mem::take(&mut self.dirty) && self.window.is_some() {
            return;
        }
        let view = TabardView {
            title,
            full: page.full(),
            design: page.design(),
            price: page.price(),
            accept_enabled: page.accept_enabled(self.gold, &self.guild),
            emblem: page.emblem().selected,
            colour: page.colour(),
        };
        match self.window.as_mut() {
            Some(w) => w.update(tree, forms, &view),
            None => self.window = Some(TabardWindow::open(tree, forms, &view)),
        }
        if std::mem::take(&mut self.scroll_emblem)
            && let Some(w) = self.window.as_ref()
        {
            w.scroll_to_emblem(tree);
        }
        if let (Some(w), Some(text)) = (self.window.as_mut(), self.pending_error.take()) {
            w.show_error(tree, text);
        }
    }

    /// The preview's composite (each frame; once per design).
    pub(super) fn stage(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.stage(tree, res);
        }
    }

    /// A notify for the window; `true` when taken.
    pub(super) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        let note = w.notify(tree, n);
        let guild = self.guild;
        let rand = &mut self.rand;
        match note {
            TabardNotify::Pass(_) => return false,
            TabardNotify::Consumed => {}
            TabardNotify::Accept => {
                if let Some((price, tabard)) =
                    self.page.as_mut().and_then(|p| p.accept(self.gold, &guild))
                {
                    tracing::info!(price, "guild tabard: CtoS 56 OrderGuildSetTabard sent");
                    self.orders.push(eden_client::game_order::guild_set_tabard(
                        price,
                        gt::wire(&tabard),
                    ));
                }
            }
            TabardNotify::Random => {
                if let Some(p) = self.page.as_mut() {
                    p.random(&guild, || rand.next());
                }
                self.scroll_emblem = true;
            }
            TabardNotify::Emblem(index) => {
                if let Some(p) = self.page.as_mut() {
                    let _ = p.click_emblem(index);
                }
            }
            TabardNotify::ColourTarget(target) => {
                if let Some(p) = self.page.as_mut() {
                    p.select_colour(target);
                }
            }
            TabardNotify::Colour(colour) => {
                if let Some(p) = self.page.as_mut() {
                    let _ = p.pick_colour(colour);
                }
            }
            TabardNotify::Brightness(brightness) => {
                if let Some(p) = self.page.as_mut() {
                    let _ = p.set_brightness(brightness);
                }
            }
            TabardNotify::Arrow(kind) => {
                if let Some(p) = self.page.as_mut() {
                    p.step_pattern(kind, &guild);
                }
            }
            // The doll's zoom (`ui_viewport_scene::Doll::zoom`).
            TabardNotify::Zoom => {
                if let Some(p) = self.page.as_mut() {
                    self.doll_zoom = Some(p.toggle_zoom());
                }
            }
            // Cancel closes the page; nothing is sent.
            TabardNotify::Exit => {
                self.page = None;
                if let Some(w) = self.window.take() {
                    w.close(tree);
                }
            }
        }
        self.dirty = true;
        true
    }

    /// The orders since the last call.
    pub(super) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }
}

#[cfg(test)]
mod tests {
    use eden_client::tabard::GuildTabard;
    use eden_ui::game::Tree;

    use super::*;
    use crate::world_ui::test_support::plain_1280x800 as tree;

    /// The page's parts: the children of the up-and-down view inside the
    /// body's sideways view (the page scrolls when it does not fit).
    fn parts(tree: &mut Tree, window: eden_ui::game::FrameId) -> Vec<eden_ui::game::FrameId> {
        use eden_ui::game::widgets::scroll_view::ScrollView;
        let view_in = |tree: &mut Tree, of| {
            tree.children(of)
                .to_vec()
                .into_iter()
                .find(|&c| tree.control_mut::<ScrollView>(c).is_some())
        };
        let outer = view_in(tree, window).expect("the body's view");
        let inner = view_in(tree, outer).expect("the page's view");
        tree.children(inner).to_vec()
    }

    /// `195 {9, 1000}` with an officer's guild: a pattern click makes the
    /// design differ, Accept sends `CtoS 56 {1000, the design}` once, `204`
    /// closes the page; Cancel sends nothing.
    /// Fails when `on_notify` drops the `GuildSetTabard` push.
    #[test]
    fn accept_sends_the_design_and_success_closes() {
        let mut tree = tree();
        let mut host = TabardHost::default();
        let current = GuildTabard {
            pattern: 3,
            ..GuildTabard::default()
        };
        host.set_guild(GuildFacts {
            in_guild: true,
            rank: 5,
            tabard: Some(current),
        });
        host.open(1_000);
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        let w = host.window.as_ref().expect("open");
        let accept = w.accept_button().expect("full page");
        let window = w.window;
        let arrow = parts(&mut tree, window)
            .into_iter()
            .find(|&c| {
                tree.control_mut::<eden_ui::game::vendor::guild_tabard::ArtButton>(c)
                    .is_some()
            })
            .expect("an art button");
        // The first art button is the zoom; it sends nothing.
        assert!(host.on_notify(&mut tree, Notify::Activated(arrow)));
        assert_eq!(host.take_orders().len(), 0);
        let right = host
            .window
            .as_ref()
            .and_then(|w| w.arrow_button(eden_client::vendor::guild_tabard::ArrowKind::Right))
            .expect("full page");
        assert!(host.on_notify(&mut tree, Notify::Activated(right)));
        assert_eq!(host.take_orders().len(), 0);
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        assert!(host.on_notify(&mut tree, Notify::Activated(accept)));
        let design = GuildTabard {
            pattern: 4,
            ..GuildTabard::default()
        };
        assert_eq!(
            host.take_orders(),
            [eden_client::game_order::guild_set_tabard(
                1_000,
                gt::wire(&design)
            )]
        );
        host.on_success();
        assert!(!host.is_open());
        host.open(1_000);
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        let window = host.window.as_ref().map(|w| w.window).expect("open");
        assert!(host.on_notify(&mut tree, Notify::CloseClicked(window)));
        assert_eq!(host.take_orders().len(), 0);
    }

    /// The pattern's radio, then the brightness slider to 0: the design's
    /// pattern colour keeps its id at brightness 0, the others unchanged;
    /// Accept sends it. Fails when the `Brightness` arm does nothing.
    #[test]
    fn the_brightness_slider_edits_the_chosen_part() {
        use eden_ui::game::widgets::check_box::CheckBox;
        use eden_ui::game::widgets::slider::Slider;
        let mut tree = tree();
        let mut host = TabardHost::default();
        let current = GuildTabard {
            background_colour: 0x3a,
            pattern_colour: 0x8f,
            emblem_colour: 0xc5,
            ..GuildTabard::default()
        };
        host.set_guild(GuildFacts {
            in_guild: true,
            rank: 5,
            tabard: Some(current),
        });
        host.open(1_000);
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        let w = host.window.as_ref().expect("open");
        let accept = w.accept_button().expect("full page");
        let window = w.window;
        let children = parts(&mut tree, window);
        let radios: Vec<_> = children
            .iter()
            .copied()
            .filter(|&c| tree.control_mut::<CheckBox>(c).is_some())
            .collect();
        let slider = children
            .iter()
            .copied()
            .find(|&c| tree.control_mut::<Slider>(c).is_some())
            .expect("the slider");
        // Child-id order: background, emblem, pattern.
        assert!(host.on_notify(&mut tree, Notify::CheckedOn(radios[2])));
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        tree.control_mut::<Slider>(slider)
            .expect("slider")
            .set_value(0.0);
        assert!(host.on_notify(&mut tree, Notify::Activated(slider)));
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        assert!(host.on_notify(&mut tree, Notify::Activated(accept)));
        let design = GuildTabard {
            pattern_colour: 0x80,
            ..current
        };
        assert_eq!(
            host.take_orders(),
            [eden_client::game_order::guild_set_tabard(
                1_000,
                gt::wire(&design)
            )]
        );
    }

    /// The doll: zoom preset 1 when the full page is made, then 6 and 1 on the
    /// zoom presses; it wears the design while the full page is up, and nothing
    /// on the empty page. Fails when the `Zoom` arm drops the preset.
    #[test]
    fn the_doll_zooms_and_wears_the_design() {
        let mut tree = tree();
        let mut host = TabardHost::default();
        host.open(1_000);
        assert_eq!(host.doll_design(), None, "the empty page has no doll");
        let design = GuildTabard {
            emblem: 9,
            ..GuildTabard::default()
        };
        host.set_guild(GuildFacts {
            in_guild: true,
            rank: 5,
            tabard: Some(design),
        });
        assert_eq!(host.take_doll_zoom(), Some(gt::DOLL_ZOOM_CREATE));
        assert_eq!(host.take_doll_zoom(), None, "taken once");
        assert_eq!(host.doll_design(), Some(design));
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        let window = host.window.as_ref().map(|w| w.window).expect("open");
        let zoom = parts(&mut tree, window)
            .into_iter()
            .find(|&c| {
                tree.control_mut::<eden_ui::game::vendor::guild_tabard::ArtButton>(c)
                    .is_some()
            })
            .expect("the zoom button");
        assert!(host.on_notify(&mut tree, Notify::Activated(zoom)));
        assert_eq!(host.take_doll_zoom(), Some(gt::DOLL_ZOOM_TOGGLED));
        assert!(host.on_notify(&mut tree, Notify::Activated(zoom)));
        assert_eq!(host.take_doll_zoom(), Some(gt::DOLL_ZOOM_CREATE));
    }

    /// A second `195 {9}` while the window is up is a new page, and
    /// its slider shows the new page's brightness, not the dragged one.
    /// **Fails if** the window outlives the page it was built for (the new
    /// page's first slider send matches the old window's count).
    #[test]
    fn a_second_open_shows_the_new_pages_brightness() {
        use eden_ui::game::widgets::slider::Slider;
        let mut tree = tree();
        let mut host = TabardHost::default();
        host.set_guild(GuildFacts {
            in_guild: true,
            rank: 5,
            // The emblem's radio is checked at create.
            tabard: Some(GuildTabard {
                emblem_colour: 0x3a,
                ..GuildTabard::default()
            }),
        });
        let slider_of = |tree: &mut Tree, host: &TabardHost| {
            let window = host.window.as_ref().map(|w| w.window).expect("open");
            parts(tree, window)
                .into_iter()
                .find(|&c| tree.control_mut::<Slider>(c).is_some())
                .expect("the slider")
        };
        host.open(1_000);
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        let slider = slider_of(&mut tree, &host);
        let fresh = tree.control_mut::<Slider>(slider).expect("slider").value();
        assert!(
            fresh > 0.0,
            "the design's brightness is not the slider's floor"
        );
        tree.control_mut::<Slider>(slider)
            .expect("slider")
            .set_value(0.0);
        assert!(host.on_notify(&mut tree, Notify::Activated(slider)));
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        host.open(1_000);
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        let slider = slider_of(&mut tree, &host);
        let shown = tree.control_mut::<Slider>(slider).expect("slider").value();
        assert!((shown - fresh).abs() < f32::EPSILON, "{shown} vs {fresh}");
    }

    /// A press on emblem slot 3 makes it the design's emblem; Accept sends
    /// it as the wire's word. Fails when the `Emblem` arm does nothing.
    #[test]
    fn an_emblem_click_goes_into_the_design() {
        /// A made-up emblem table (no exe here).
        static EMBLEMS: [u32; 64] = [1; 64];
        eden_client::tabard::set_test_emblems(&EMBLEMS);
        let mut tree = tree();
        let mut host = TabardHost::default();
        let current = GuildTabard {
            emblem: 40,
            ..GuildTabard::default()
        };
        host.set_guild(GuildFacts {
            in_guild: true,
            rank: 5,
            tabard: Some(current),
        });
        host.open(1_000);
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        let w = host.window.as_ref().expect("open");
        let accept = w.accept_button().expect("full page");
        let window = w.window;
        let view = parts(&mut tree, window)
            .into_iter()
            .find(|&c| {
                tree.control_mut::<eden_ui::game::widgets::scroll_view::ScrollView>(c)
                    .is_some()
            })
            .expect("the emblem view");
        let slot = tree.children(view)[3];
        assert!(host.on_notify(&mut tree, Notify::Activated(slot)));
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        assert!(host.on_notify(&mut tree, Notify::Activated(accept)));
        let design = GuildTabard {
            emblem: 3,
            ..GuildTabard::default()
        };
        assert_eq!(
            host.take_orders(),
            [eden_client::game_order::guild_set_tabard(
                1_000,
                gt::wire(&design)
            )]
        );
    }

    /// On the mobile interface (the `…Mobile` forms) a press on any of the
    /// page's frames but Accept sends nothing; Accept's press sends the design.
    /// Fails when a pattern step sends the design.
    #[test]
    fn the_mobile_page_sends_nothing_but_accept() {
        let mut tree = tree();
        tree.set_mobile_places(&[]);
        let mut host = TabardHost::default();
        host.set_guild(GuildFacts {
            in_guild: true,
            rank: 5,
            tabard: Some(GuildTabard::default()),
        });
        host.open(1_000);
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        let w = host.window.as_ref().expect("open");
        let accept = w.accept_button().expect("full page");
        let mut frames = vec![w.window];
        let mut at = 0;
        while let Some(&f) = frames.get(at) {
            frames.extend(tree.children(f).iter().copied());
            at += 1;
        }
        for f in frames.into_iter().filter(|&f| f != accept) {
            if !host.is_open() {
                host.open(1_000);
            }
            host.frame(&mut tree, None, StringKey::Id(3), 5_000);
            let _ = host.on_notify(&mut tree, Notify::Activated(f));
            assert_eq!(host.take_orders().len(), 0, "{f:?}");
        }
        if !host.is_open() {
            host.open(1_000);
            host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        }
        let w = host.window.as_ref().expect("open");
        let right = w
            .arrow_button(eden_client::vendor::guild_tabard::ArrowKind::Right)
            .expect("full page");
        let accept = w.accept_button().expect("full page");
        assert!(host.on_notify(&mut tree, Notify::Activated(right)));
        host.frame(&mut tree, None, StringKey::Id(3), 5_000);
        assert!(host.on_notify(&mut tree, Notify::Activated(accept)));
        assert_eq!(host.take_orders().len(), 1, "Accept's press sends");
    }
}

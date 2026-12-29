//! The dolls: the Inventory doll and its scene, the Armory and its preview
//! doll, and the posse dolls' subjects.

use eden_client::agent_model::AgentKind;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::{Notify, Resources, Tree};

use super::WorldUi;
use eden_figures::ui_viewport_scene::Doll;
use eden_figures::ui_viewport_scene::doll_worker::DollBuilt;

use eden_figures::ui_viewport_scene::doll_worker::DollFraming;

use eden_figures::ui_viewport_scene::doll_worker::DollWorker;

/// The Inventory doll's subject and its scene (the game view's doll in the
/// Inventory dialog, viewport `INVENTORY_DOLL`).
#[derive(Debug, Default)]
pub struct DollHost {
    /// What the composition root asked for this frame (`None`: the dialog
    /// is closed or the controlled agent is not drawn).
    pub wanted: Option<eden_client::agent_model::ModelKey>,
    /// What the scene holds, or is being built (`doll_worker`).
    shown: Option<eden_client::agent_model::ModelKey>,
    /// The items in its hands (its agent's links), asked and shown.
    pub(super) wanted_links: eden_client::agent_model::link::Links,
    shown_links: eden_client::agent_model::link::Links,
    pub doll: Option<eden_figures::ui_viewport_scene::Doll>,
    /// The camera of a doll lost with its renderer, for the one built next.
    kept_camera: Option<eden_figures::ui_viewport_scene::DollCamera>,
    /// Camera input a shot page stands in for a drag with (taken once).
    pub(super) injected: Vec<eden_ui::game::ViewportEvent>,
    /// A shot page (each level): the camera's turn and zoom back to the
    /// first ones before its input (taken once).
    pub(super) reset_camera: bool,
    /// The last `(dialog open, subject)` the log named.
    reported: Option<(bool, bool)>,
    /// A zoom preset for the doll (`Doll::zoom`), held until the doll is shown
    /// (the zoom step without a model keeps it).
    pub(super) zoom: Option<u32>,
    /// An input preset's zoom-in (`Doll::zoom_in`) asked by the open,
    /// held until the doll is shown; and whether a subject was wanted on
    /// the last frame (an open is the first wanted frame).
    zoom_in: Option<u32>,
    was_wanted: bool,
    /// The part of its frame its window's buttons leave free
    /// ([`Doll::set_room`]); `None` for a doll no button covers.
    pub room: Option<[f32; 2]>,
    /// The subject whose build last failed, and how many times in a row.
    failed: Option<eden_client::agent_model::ModelKey>,
    retries: u8,
}

impl DollHost {
    /// The renderer was lost with the doll's scene: the subject is asked for
    /// again on the next frame, its build tries counted anew, and the new
    /// doll keeps this one's turn and zoom.
    fn new_renderer(&mut self) {
        self.shown = None;
        self.failed = None;
        self.retries = 0;
        if let Some(doll) = self.doll.take() {
            self.kept_camera = Some(doll.camera());
        }
    }
}

/// A doll's scene `id`: a new subject is decoded and built on the dolls'
/// worker (an open or an equipment change), the old doll shown until it
/// arrives; then the tree's drag and wheel turn its camera. `label` names
/// it in the log. A doll with an `input` preset opens zoomed in on it
/// (`Doll::zoom_in`), at each open as its frame is created anew.
pub(super) fn feed_doll(
    host: &mut DollHost,
    worker: &mut DollWorker,
    viewports: &mut UiViewports,
    (id, input): (eden_ui::game::ViewportId, Option<u32>),
    frame: &eden_feeds::ui_content::ViewportFrameInput<'_>,
    label: &str,
) -> Result<(), eden_render::RenderError> {
    // The slot's aspect: the doll's fov is across its frame's diagonal.
    let aspect = frame
        .viewports
        .iter()
        .find(|slot| slot.id == id)
        .map(|slot| slot.rect.w / slot.rect.h)
        .filter(|a| a.is_finite() && *a > 0.0);
    let wanted = host.wanted.is_some();
    if wanted && !host.was_wanted {
        host.zoom_in = input;
    }
    host.was_wanted = wanted;
    if let Some(wanted) = host.wanted.as_ref()
        && (host.shown.as_ref() != Some(wanted) || host.shown_links != host.wanted_links)
    {
        // A height change rescales the doll, no rebuild.
        let rescale = host.shown_links == host.wanted_links
            && host
                .shown
                .as_ref()
                .is_some_and(|shown| eden_figures::ui_viewport_scene::rescales_only(shown, wanted));
        host.shown = Some(wanted.clone());
        host.shown_links = host.wanted_links;
        if !rescale {
            worker.request_holding(
                viewports,
                id,
                wanted.clone(),
                DollFraming::Doll,
                host.wanted_links,
            );
        }
    }
    if std::mem::take(&mut host.reset_camera)
        && let Some(doll) = host.doll.as_mut()
    {
        // The turn and zoom back to the first ones; the open's presets stay.
        let first = eden_figures::ui_viewport_scene::DollCamera::default();
        let camera = eden_figures::ui_viewport_scene::DollCamera {
            yaw: first.yaw,
            zoom: first.zoom,
            ..doll.camera()
        };
        doll.set_camera(viewports, camera)?;
    }
    if let Some(arrival) = worker.take(id) {
        let began = std::time::Instant::now();
        if let Some(built) = arrived(host, arrival.built, label) {
            let kept = host.kept_camera.take();
            let camera = host.doll.as_ref().map(Doll::camera).or(kept);
            let camera = camera.unwrap_or_default();
            host.doll = Some(Doll::show(viewports, id, built, camera)?);
        }
        eden_base::report::ui_demo_report(&format_args!(
            "{label}: viewport {id:?} shows {}, {} item(s) in hand, {} placed \
             (worker: decode {:.1} ms, build {:.1} ms; frame: {:.2} ms)",
            if arrival.decoded {
                "the character"
            } else {
                "the placeholder"
            },
            host.shown_links.iter().flatten().count(),
            host.doll.as_ref().map_or(0, Doll::placed_links),
            arrival.decode.as_secs_f64() * 1000.0,
            arrival.build.as_secs_f64() * 1000.0,
            began.elapsed().as_secs_f64() * 1000.0
        ));
    }
    if let Some(doll) = host.doll.as_mut() {
        if let Some(shown) = host.shown.as_ref() {
            doll.set_scale(viewports, eden_figures::ui_viewport_scene::key_scale(shown))?;
        }
        if let Some(aspect) = aspect {
            doll.set_aspect(viewports, aspect)?;
        }
        doll.set_room(viewports, host.room)?;
        if let Some(preset) = host.zoom.take() {
            doll.zoom(viewports, preset)?;
        }
        if let Some(preset) = host.zoom_in.take() {
            doll.zoom_in(viewports, preset)?;
        }
        let mut events = std::mem::take(&mut host.injected);
        events.extend_from_slice(frame.events);
        doll.update(viewports, &events)?;
        // The doll render's model animate, every frame its window is up.
        doll.animate(viewports, aspect.is_some());
    }
    Ok(())
}

/// How many times a failed doll build is asked again for one subject.
const MAX_DOLL_RETRIES: u8 = 3;

/// A finished build for `host`: the doll to show, if one. A failed build is
/// logged, the old subject's doll goes, and the subject is asked again on
/// the next frame, at most [`MAX_DOLL_RETRIES`] times; the other dolls of
/// the frame are fed either way.
fn arrived(
    host: &mut DollHost,
    built: Result<DollBuilt, eden_render::RenderError>,
    label: &str,
) -> Option<eden_figures::ui_viewport_scene::BuiltDoll> {
    match built {
        Ok(DollBuilt::Doll(built)) => Some(built),
        Ok(_) => None,
        Err(error) => {
            host.doll = None;
            host.retries = if host.failed == host.shown {
                host.retries.saturating_add(1)
            } else {
                1
            };
            host.failed.clone_from(&host.shown);
            let again = host.retries <= MAX_DOLL_RETRIES;
            if again {
                host.shown = None;
            }
            tracing::warn!(
                "{label}: the doll build failed ({error}); {}",
                if again { "asked again" } else { "given up" }
            );
            None
        }
    }
}

impl WorldUi {
    /// The renderer was lost and another takes this same UI: every 3D doll
    /// and model is built again on it. The scenes went with the old one, and
    /// the workers hold its device.
    pub fn new_renderer(&mut self) {
        self.doll_worker.new_renderer();
        for host in [
            &mut self.doll,
            &mut self.armory_doll,
            &mut self.tabard_doll,
            &mut self.hair_doll,
            &mut self.dye_doll,
            &mut self.merc_doll,
        ] {
            host.new_renderer();
        }
        // Its subjects are set again each frame.
        self.posse_dolls = eden_feeds::skills_feed::PosseDolls::default();
        self.armory.new_renderer();
        self.hud.new_renderer();
    }

    /// The Inventory dialog's doll this frame (`eden_ui::game::inventory::
    /// equipment::DollRequest`): the composition root draws the controlled
    /// character into its viewport; `None` while the dialog is closed.
    pub fn doll_request(
        &self,
        tree: &mut Tree,
    ) -> Option<eden_ui::game::inventory::equipment::DollRequest> {
        self.inventory_host
            .doll_request(tree, self.party_host.controlled())
    }

    /// The controlled character's sex index (the session's `89`): the
    /// silhouettes' sheet and the composite item icons (their texture load
    /// reads the controlled character's sex).
    pub fn set_controlled_sex(&mut self, res: &mut Resources, sex: u8) {
        self.controlled_sex = sex;
        self.inventory_host.set_female(sex != 0);
        res.set_icon_sex(sex);
    }

    /// The items in the Inventory doll's hands this frame (its agent's
    /// links: the doll's item apply of the equipped lead and offhand); set
    /// before [`Self::set_doll_subject`].
    pub fn set_doll_links(&mut self, links: eden_client::agent_model::link::Links) {
        self.doll.wanted_links = links;
    }

    /// The Inventory doll's subject this frame: the controlled agent's kind
    /// while the dialog is open ([`Self::doll_request`]), loaded into the
    /// doll's viewport on the next `feed_viewports`.
    pub fn set_doll_subject(&mut self, key: Option<eden_client::agent_model::ModelKey>) {
        let controlled = self.party_host.controlled();
        // A hero's doll wears no cape; the player's its own (`shown_cape`).
        let key = self
            .inventory_host
            .doll_agent(controlled)
            .and_then(|agent| self.hero_doll(agent))
            .map(eden_client::agent_model::ModelKey::from)
            .or(key);
        let kind = key.as_ref().map(|k| &k.kind);
        // The player's appearance picks the empty slots' silhouettes.
        if let Some(AgentKind::Player { appearance, .. }) = kind {
            let female = eden_client::ui_creation::appearance_sex(*appearance) != 0;
            self.inventory_host.set_female(female);
        }
        // The local `demo.log` names each change of (dialog open, subject).
        let open = self.inventory_host.equipment_open();
        let state = (open, kind.is_some());
        if self.doll.reported != Some(state) {
            self.doll.reported = Some(state);
            let agent = self.party_host.controlled();
            eden_base::report::ui_demo_report(&format_args!(
                "inventory doll: dialog open {open}, subject {}, controlled agent {agent:?}",
                if kind.is_some() { "set" } else { "none" }
            ));
        }
        self.doll.wanted = key;
    }

    /// The Armory's preview doll's agent: the controlled one while open; the
    /// guild emblemer's doll's too (its full page up).
    pub fn armory_agent(&self) -> Option<u32> {
        self.party_host
            .controlled()
            .filter(|_| self.armory.is_open() || self.hud.tabard_design().is_some())
    }

    /// Opens or closes the Armory (the main window's switch, `follow_switch`).
    pub fn toggle_armory(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.armory.toggle(tree, res);
    }

    /// Whether the Armory is open.
    pub const fn armory_open(&self) -> bool {
        self.armory.is_open()
    }

    /// A window the HUD's hosts do not own (the Armory)
    /// against its main-window switch `pref`. `open` is the
    /// window now and `last` the switch as last seen here. A change of the
    /// switch wins (the button, Options); else a window that opened or
    /// closed by itself (its close box) moves the switch. Returns whether
    /// the window should be open.
    pub fn follow_switch(
        &mut self,
        pref: eden_client::options::EdenPref,
        last: &mut bool,
        open: bool,
    ) -> bool {
        let id = eden_client::options::PrefId::Eden(pref);
        let want = self.options.prefs().get(id) != 0;
        if want != *last {
            *last = want;
            return want;
        }
        if open != want {
            self.options.set_pref(id, u32::from(open));
            *last = open;
        }
        open
    }

    /// A resized Armory (a grip drag, a re-scale) re-lays its columns out,
    /// as the party's and the inventory's do: its `Resized`, once per size.
    pub(super) fn relayout_armory(&mut self, tree: &mut Tree) {
        let window = self
            .armory
            .is_open()
            .then(|| tree.find_child_by_name(tree.root(), eden_ui::game::armory::FRAME_NAME))
            .flatten();
        let size = window.and_then(|w| tree.rect(w)).map(|r| [r.w, r.h]);
        if size == self.armory_size {
            return;
        }
        self.armory_size = size;
        if let Some(w) = window {
            // The window consumes its own `Resized`.
            let _ = self.armory.on_notify(tree, Notify::Resized(w));
        }
    }

    /// The Armory's frame: the controlled character (`SessionWorld::
    /// armory_view`) and its drawn kind (the preview doll's subject, while
    /// open); the previews the window asked for since the last frame, for
    /// the session's world to run (nothing is sent).
    pub fn armory_frame(
        &mut self,
        tree: &mut Tree,
        subject: Option<eden_session::session_world::ArmoryView>,
        (key, links): (
            Option<eden_client::agent_model::ModelKey>,
            eden_client::agent_model::link::Links,
        ),
    ) -> Vec<eden_feeds::armory_host::ArmoryRequest> {
        // The guild emblemer's doll: the controlled player wearing the design
        // (`ui_viewport_scene::tabard_doll_key`).
        self.tabard_doll.wanted = self.hud.tabard_design().and_then(|design| {
            eden_figures::ui_viewport_scene::tabard_doll_key(subject.as_ref(), key.clone(), design)
        });
        if let Some(preset) = self.hud.take_tabard_zoom() {
            self.tabard_doll.zoom = Some(preset);
        }
        // The hair stylist's doll: the controlled player as previewed.
        if let Some(s) = subject.as_ref() {
            self.hud.hair.set_worn(Some(s.appearance));
        }
        self.hair_doll.wanted = self.hud.hair.preview().map(|word| {
            eden_figures::ui_viewport_scene::hair_doll_key(
                subject.as_ref(),
                word,
                self.hud.hair.helm(),
            )
        });
        // The Dye dialog's doll: the controlled player wearing the piece as
        // dyed (the shot page sets its own).
        if self.inventory_host.dye_open() {
            let piece = self.inventory_host.dye_preview();
            if let Some(s) = subject.as_ref() {
                self.dye_doll.wanted =
                    Some(eden_figures::ui_viewport_scene::dye_doll_key(s, piece));
            }
        } else {
            self.dye_doll.wanted = None;
        }
        // The mercenary roster's doll: the selected slot's mercenary, or the
        // controlled player as it would register.
        let player = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.player_of(a));
        self.hud
            .set_merc_own(subject.as_ref().map(|s| s.appearance), player);
        self.merc_doll.wanted = self.hud.merc.preview().and_then(|merc| match merc {
            Some((word, pieces)) => {
                Some(eden_figures::ui_viewport_scene::worn_doll_key(word, pieces))
            }
            None => subject.as_ref().map(|s| {
                eden_figures::ui_viewport_scene::hair_doll_key(Some(s), s.appearance, true)
            }),
        });
        self.armory.set_subject(tree, subject);
        for url in self.armory.take_wiki_urls() {
            self.web.open_wiki(url);
        }
        self.armory_doll.wanted = key.filter(|_| self.armory.is_open());
        // The items in its hands, previews included, as the Inventory doll's.
        self.armory_doll.wanted_links = links;
        self.armory.take_requests()
    }

    /// The posse dolls this frame: (scene, agent), the Skills window's and
    /// the Inventory roster's; each empty while its window is closed.
    pub fn posse_doll_request(&self) -> Vec<(eden_ui::game::ViewportId, u32)> {
        let mut dolls = self.skills.posse_dolls();
        dolls.extend(self.inventory_host.posse_dolls());
        dolls.extend(self.hud.hero_dolls());
        // The dialogue portraits.
        dolls.extend(self.agent_dialogue.dolls());
        // The current unlock blurb's hero.
        dolls.extend(self.unlock_blurb.dolls());
        dolls
    }

    /// A shot page's posse subjects (every roster open): the player's doll
    /// as `appearance` with nothing worn, the heroes as the mock world's NPC
    /// classes (no world on a shot page).
    pub(super) fn shot_posse_subjects(&mut self, player: u32, appearance: u32) {
        let subjects = self
            .posse_doll_request()
            .into_iter()
            .map(|(id, agent)| {
                let kind = if agent == player {
                    Some(AgentKind::Player {
                        appearance,
                        worn: Vec::new(),
                    })
                } else if agent == super::hud::shot::PET_AGENT {
                    Some(AgentKind::Npc {
                        model_file_id: super::hud::shot::PET_MODEL_FILE,
                    })
                } else {
                    eden_client::session::flow::mock::mock_hero_kind(agent)
                };
                (id, kind)
            })
            .collect();
        self.posse_dolls.set_subjects(subjects);
    }

    /// The posse dolls' subjects (each agent's kind), loaded on the next
    /// `feed_viewports`.
    pub fn set_posse_subjects(
        &mut self,
        subjects: Vec<(eden_ui::game::ViewportId, Option<AgentKind>)>,
    ) {
        let agents = self.posse_doll_request();
        let subjects = subjects
            .into_iter()
            .map(|(id, kind)| {
                let hero = agents
                    .iter()
                    .find(|&&(at, _)| at == id)
                    .and_then(|&(_, agent)| self.hero_doll(agent));
                // The unlock blurb's hero (`115`'s model words).
                let unlocked = self.unlock_blurb.doll_kind(id);
                // The Priest's hero card (`120`'s model words).
                let card = self.hud.unlock_hero_doll_kind(id);
                (id, unlocked.or(card).or(hero).or(kind))
            })
            .collect();
        self.posse_dolls.set_subjects(subjects);
    }

    /// A doll's subject when `agent` is one of the player's active heroes:
    /// the agent doll frame's composite update draws the
    /// controlled agent and an agent with an appearance word as a player,
    /// then a hero (the hero lookup) as its `115` row's model —
    /// before, and instead of, the world agent's (the character's model creation), so
    /// a hero not in the world still has a doll.
    fn hero_doll(&self, agent: u32) -> Option<AgentKind> {
        if self.party_host.controlled() == Some(agent) {
            return None;
        }
        let hero = self.inventory_host.hero_of(agent)?;
        self.party_host.hero_doll_kind(u32::from(hero))
    }
}

#[cfg(test)]
mod tests {
    use super::{DollHost, arrived};

    use eden_client::agent_model::{AgentKind, ModelKey};
    use eden_render::RenderError;

    /// A failed build is asked again, three times for one subject, then
    /// left: the subject is not stuck on the first failure. **Fails if** a
    /// failed build is never asked again.
    #[test]
    fn a_failed_doll_build_is_asked_again_three_times() {
        /// The retries one subject gets.
        const RETRIES: usize = 3;
        let key: ModelKey = AgentKind::Npc { model_file_id: 7 }.into();
        let mut host = DollHost {
            wanted: Some(key.clone()),
            ..DollHost::default()
        };
        let mut asks = 0;
        for _ in 0..10 {
            // `feed_doll` asks while what it shows is not what is wanted.
            if host.shown.as_ref() != host.wanted.as_ref() {
                asks += 1;
                host.shown.clone_from(&host.wanted);
            }
            let _ = arrived(&mut host, Err(RenderError::NoPhysicalDevice), "test");
        }
        assert_eq!(asks, 1 + RETRIES);
    }
}

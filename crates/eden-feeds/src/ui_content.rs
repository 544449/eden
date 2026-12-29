//! What a game window host shows: the interface a screen or the world's UI
//! gives its host (`crate::ui_demo`).

use eden_client::ui_strings::Language;
use eden_render::RenderError;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::widgets::tooltip::TipLayer;
use eden_ui::game::{
    DrawList, GameSceneTexture, KeyEvent, Notify, Resources, Tree, UiScaleLevel, ViewportEvent,
    ViewportId,
};

/// The window's opening size, in logical pixels.
pub const DEMO_SIZE: [u32; 2] = [1280, 800];
/// The flat dark clear both the window and the shot draw over.
pub const CLEAR: [f32; 4] = [0.08, 0.08, 0.09, 1.0];

/// What the phone's Back did ([`Content::back`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhoneBack {
    /// It goes on as an `Esc`.
    Escape,
    /// It asked for a second press, and that is all.
    Asked,
    /// Eden ends.
    Exit,
}

/// What a game scene (`crate::ui_demo::GameScene`) shows: everything that differs between the game demo and
/// the pregame screens. The host owns the tree, the art, the strings, the
/// scale and the keyboard; the content owns its frame ids and its 3D scenes.
pub trait Content {
    /// A notify the tree raised, in order. It runs inside input and inside
    /// broadcasts, so it changes controls and records requests; frames are
    /// added and removed in [`Content::after_input`].
    fn on_notify(&mut self, tree: &mut Tree, res: &mut Resources, notify: Notify);

    /// An `Esc` the tree did not use; `true` when the content took it, so
    /// the window does not quit.
    fn escape(&mut self) -> bool {
        false
    }

    /// The phone's Back, before the tree.
    fn back(&mut self, _tree: &mut Tree, _res: &mut Resources) -> PhoneBack {
        PhoneBack::Escape
    }

    /// A press or another key came: a Back that asked for a second one is
    /// taken back.
    fn back_undone(&mut self, _tree: &mut Tree) {}

    /// After a frame's input and before its draw: where a screen switch
    /// rebuilds the tree.
    fn after_input(&mut self, _tree: &mut Tree, _res: &mut Resources) {}

    /// `F5`.
    fn reset(&mut self, tree: &mut Tree, res: &mut Resources);

    /// The tree's resize mode changed or a layout was applied.
    fn sync(&mut self, _tree: &mut Tree) {}

    /// The UI scale level the content asks for (the Options window's
    /// Interface size, `crate::options`); `None` leaves the host's.
    fn ui_scale_request(&mut self) -> Option<UiScaleLevel> {
        None
    }

    /// The player picked a scale level outside the Options window (a
    /// mobile pinch): the content keeps it as its Interface size.
    fn ui_scale_chosen(&mut self, _level: UiScaleLevel) {}

    /// The text language the content asks for (the Options window's list),
    /// once per change.
    fn language_request(&mut self) -> Option<Language> {
        None
    }

    /// The player picked a language outside the Options window (F8): the
    /// content saves it.
    fn language_chosen(&mut self, _language: Language) {}

    /// The tree took a new scale (a level, a device size, a language): the
    /// place to re-place frames by their forms.
    fn rescaled(&mut self, _tree: &mut Tree, _res: &mut Resources) {}

    /// The borderless window's caption buttons began or
    /// stopped showing (`eden_ui::game::widgets::caption_buttons::shown`).
    fn caption_buttons(&mut self, _tree: &mut Tree, _shown: bool) {}

    /// The tooltips painted over the tree, if the content has any.
    fn tips(&mut self) -> Option<&mut TipLayer> {
        None
    }

    /// Painted after the tips, over everything: a content's own tip (the
    /// skill tip), which is not a text tip.
    fn paint_over(&mut self, _tree: &Tree, _out: &mut DrawList, _res: &mut Resources) {}

    /// A key before the tree sees it: the content's own key rules (the
    /// chat's). `ui_key` is its key code, for the binds.
    /// `true` when the content used it; the tree then never sees it, and
    /// the character it would type is dropped.
    fn key_first(
        &mut self,
        _tree: &mut Tree,
        _res: &mut Resources,
        _key: &KeyEvent,
        _ui_key: Option<u8>,
    ) -> bool {
        false
    }

    /// Loads the scenes the content's viewports show. `None`: the renderer
    /// has no viewport pass, so nothing 3D draws.
    fn load_viewports(&mut self, viewports: Option<&mut UiViewports>);

    /// The renderer was lost with every scene and target the content built
    /// on it: what holds its device goes. [`Content::load_viewports`] follows
    /// on the next one. (The world's content is told by the map view.)
    fn new_renderer(&mut self) {}

    /// Once per frame, after its draw list and before its render: the camera
    /// input the tree routed to viewport frames, the render targets the
    /// frame asked for (mechanism B), and any scene change the content asked
    /// for (a character to load).
    ///
    /// # Errors
    ///
    /// A GPU condition from an upload or from re-posing a scene.
    fn feed_viewports(
        &mut self,
        _viewports: &mut UiViewports,
        _frame: &ViewportFrameInput<'_>,
    ) -> Result<(), RenderError> {
        Ok(())
    }

    /// Whether the content's scenes move on their own (a camera orbit or a
    /// spring), so the window keeps drawing without input.
    fn animating(&self) -> bool {
        false
    }

    /// A scene drawn over the whole target before every UI draw: the
    /// pregame backdrop.
    fn backdrop(&self) -> Option<ViewportId> {
        None
    }

    /// The clear under everything.
    fn clear(&self) -> [f32; 4] {
        CLEAR
    }

    /// The shot's pages, as file stems: one PNG per page per scale level.
    fn shot_pages(&self) -> &'static [&'static str];

    /// Puts the tree into page `page` for the shot, after its level is set.
    fn shot_page(&mut self, tree: &mut Tree, res: &mut Resources, page: usize);

    /// The shot's strings have landed: re-lays anything sized by a string
    /// that was still pending when the page was built. `true` when the tree
    /// changed (the shot settles again).
    fn shot_strings_landed(&mut self, _tree: &mut Tree, _res: &mut Resources) -> bool {
        false
    }

    /// The files a Play button asked to hear since the last frame (the
    /// Options' favor sound), played as previews
    /// (`crate::audio::Audio::preview`).
    fn take_previews(&mut self) -> Vec<u32> {
        Vec::new()
    }

    /// Whether the content wants the next presented frame's picture
    /// ([`Content::screenshot`]), once.
    fn take_screenshot_request(&mut self) -> bool {
        false
    }

    /// Whether the window's demo keys (F5 to F8, Page Up/Down) act: the demo's
    /// only, never the game's screens.
    fn demo_keys(&self) -> bool {
        false
    }

    /// The picture asked for, or why there is none. The tree is still the
    /// one it shows.
    fn screenshot(
        &mut self,
        _tree: &mut Tree,
        _res: &mut Resources,
        _shot: Result<eden_render::Screenshot, String>,
    ) {
    }

    /// The content as `Any`, for a host that knows its type
    /// (`crate::ui_demo::overlay::GameOverlay::with_content`); `None` when it offers none.
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        None
    }
}

/// What one frame hands [`Content::feed_viewports`].
pub struct ViewportFrameInput<'a> {
    /// Camera input the tree routed to viewport frames since the last frame.
    pub events: &'a [ViewportEvent],
    /// The render targets this frame's draw list samples (mechanism B).
    pub scene_textures: &'a [GameSceneTexture],
    /// The 3D slots this frame draws, with their device rects (a
    /// projection whose fov is horizontal needs its slot's aspect).
    pub viewports: &'a [eden_ui::game::GameViewport],
    /// Seconds since the previous frame (the tree's tick); `0` in the shot,
    /// which poses every scene at rest.
    pub dt: f32,
}

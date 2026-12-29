//! The game scene (`ui_demo`): the tree, its resources, the
//! client strings and the [`Content`] built into it, which both the window
//! and the shot drive.

use std::collections::HashSet;
use std::path::Path;

use eden_client::skill::SkillData;
use eden_client::ui_art::UiArt;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{Landed, Language, StringError, StringService};
use eden_platform::Clipboard;
use eden_render::RenderError;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::strings::{LanguageChanged, TextLanded};
use eden_ui::game::widgets::caption_buttons::CaptionButtons;
use eden_ui::game::{
    CursorImages, CursorKind, DeviceRect, GameFrame, GameInput, GameViewport, KeyEvent, LayoutFile,
    Notify, ResizeMode, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel, ViewportId, work,
};

use super::input::{ImeTrack, ime_at, serve_clipboard, swipe_distance};
use super::phone_keyboard::PhoneKeyboard;
use super::{Build, Content, DemoError, PhoneBack, ViewportFrameInput, report};
#[cfg(test)]
use super::{GAME_DAT_ENV, game_exe};

/// The game scene both entry points drive: the tree, its resources, the client
/// strings, and the [`Content`] built into it.
pub(crate) struct GameScene {
    pub(super) tree: Tree,
    pub(super) res: Resources,
    pub(super) content: Box<dyn Content>,
    /// The forms file the content was built from, kept for the next scene
    /// ([`Self::into_cache`]; the content holds its own copy).
    forms: Option<UiForms>,
    level: UiScaleLevel,
    device: [u32; 2],
    /// One cache for the scene's life: egui-winit dedupes OS cursors by the
    /// image's `Arc`, so a fresh cache would rebuild the cursor every frame.
    cursors: CursorImages,
    /// Whose IME composition is open.
    ime: ImeTrack,
    /// Interrupt the OS composition at the next IME hand-off.
    ime_interrupt: bool,
    /// The phone's on-screen keyboard; `None` on the PC.
    pub(super) phone_keyboard: Option<PhoneKeyboard>,
    /// The client-string service: the labels'
    /// text, resolved off the frame thread and landed in `res` each frame.
    pub(super) strings: StringService,
    /// The language the strings and the font heights follow (the Options'
    /// text language; F8 cycles it).
    language: Language,
    /// Ids already reported as failed, so each warns once.
    failed_ids: HashSet<u32>,
    /// The last tick's `dt`, seconds: what the content's scenes animate by.
    last_dt: f32,
    /// The content used the last key: its character is not typed.
    swallow: SwallowText,
    /// The borderless window's caption buttons, drawn over everything, or
    /// `None` (`crate::window_chrome`).
    chrome: Option<CaptionButtons>,
    /// Every frame's uploads since `Self::record_uploads`
    /// (an offscreen shot's renderer gets them all, under the ids the
    /// content holds).
    upload_log: Option<crate::epaint_adapter::UiTextures>,
}

/// The character of a key the content used ([`Content::key_first`]): the
/// client registers the key and its character is never typed. The character follows its key at once, so the next key or the
/// frame's end drops the claim.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SwallowText(bool);

impl SwallowText {
    /// A key went down; `used`: the content took it.
    const fn key(&mut self, used: bool) {
        self.0 = used;
    }

    /// `text`'s characters, less the used key's.
    fn text<'a>(&mut self, text: &'a str) -> std::iter::Skip<std::str::Chars<'a>> {
        text.chars().skip(usize::from(std::mem::take(&mut self.0)))
    }

    /// The frame is over.
    const fn frame(&mut self) {
        self.0 = false;
    }
}

/// What a scene keeps when its host is rebuilt (the shell's world and back):
/// the engine caches the client keeps across a frame rebuild — the UI art
/// with its decoded images and glyph faces, the resolved client strings and
/// their service, the forms file — so the next scene reads none of them
/// again (about 0.2–0.45 s per switch).
pub(crate) struct SceneCache {
    res: Resources,
    strings: StringService,
    forms: Option<UiForms>,
    language: Language,
}

impl SceneCache {
    /// Opens the art, the forms file and the client strings the environment
    /// names.
    ///
    /// # Errors
    ///
    /// [`DemoError`]: no archive, or the art will not open.
    pub(crate) fn open() -> Result<Self, DemoError> {
        Self::open_in(crate::options::start_language())
    }

    /// [`Self::open`] in `language`.
    fn open_in(language: Language) -> Result<Self, DemoError> {
        // Eden's container first, the archive behind it,
        // either alone (`game_source`); the exe through the one resolver.
        let dat = crate::launcher::profile::game_dat();
        let source = eden_client::setup::profile::game_source(None, dat.as_deref())
            .map_err(|error| DemoError::source(dat.as_deref(), &error))?;
        crate::start_clock::lap("archive index");
        let exe = crate::game_exe::resolve(dat.as_deref()).ok_or(if dat.is_some() {
            DemoError::NoExe
        } else {
            DemoError::NoArchive
        })?;
        Self::open_over(&source, dat.as_deref(), &exe, language)
    }

    /// The art's resources alone (the real faces), for a test that lays out
    /// one window without a scene.
    #[cfg(test)]
    pub(crate) fn into_resources(self) -> Resources {
        self.res
    }

    /// [`Self::open`] over `source` (a `game_source`), `dat` its archive
    /// if any, `exe` the client, in `language`.
    ///
    /// # Errors
    ///
    /// As [`Self::open`].
    pub(crate) fn open_over(
        source: &std::sync::Arc<dyn eden_client::setup::profile::AssetSource>,
        dat: Option<&Path>,
        exe: &Path,
        language: Language,
    ) -> Result<Self, DemoError> {
        // The art also reads the server's form of an item model from
        // the archive behind the container (`UiArt::open_game`).
        let art = UiArt::open_game_source(std::sync::Arc::clone(source), dat)
            .map_err(|error| DemoError::Art { error })?;
        // The forms file places the windows the client places (96337); the
        // demo falls back to hand placement without it. Only the archive
        // error reaches the log, never form content.
        let forms = UiForms::open_source(&**source)
            .inspect_err(|error| {
                tracing::warn!(%error, "forms file 96337 unavailable; hand placement");
            })
            .ok();
        crate::start_clock::lap("interface art");
        let strings = open_strings(source, exe, language);
        crate::start_clock::lap("texts and skill tables");
        let language = strings.language();
        let mut res = Resources::new(art);
        res.strings().set_language(language);
        // The store lands only the service's epoch, which `set_skills` moved
        // on: else every client string is dropped.
        res.strings().invalidate_all(strings.epoch());
        Ok(Self {
            res,
            strings,
            forms,
            language,
        })
    }
}

/// The client-string service over `source` and `exe` in `language` (English
/// when that one's text will not open), with the same exe's skill
/// tables for [`eden_client::ui_strings::StringKey::Description`] keys (a
/// skill tooltip's body). Without the service every
/// client string draws as its id; without the tables every description is
/// `NoSkill` and draws its template's id. Each error's Display names the
/// file or the step, never game text.
fn open_strings(
    source: &std::sync::Arc<dyn eden_client::setup::profile::AssetSource>,
    exe: &Path,
    language: Language,
) -> StringService {
    let open = |language| StringService::open_source(std::sync::Arc::clone(source), exe, language);
    let mut strings = open(language)
        .or_else(|error| {
            if language == Language::ENGLISH {
                return Err(error);
            }
            report(&format_args!(
                "language {} unavailable ({error}); English",
                language.0
            ));
            open(Language::ENGLISH)
        })
        .unwrap_or_else(|error| {
            report(&format_args!(
                "client strings unavailable ({error}); labels draw as ids"
            ));
            StringService::unavailable()
        });
    match SkillData::from_exe(exe) {
        Ok(skills) => strings.set_skills(skills),
        Err(error) => report(&format_args!(
            "skill tables unavailable ({error}); skill descriptions draw as ids"
        )),
    }
    // The same exe's formula table (the crafter's recipes).
    if let Err(error) = eden_client::vendor::craft::load_formulas(exe) {
        tracing::warn!(%error, "formula table not read; the crafter shows no costs");
    }
    strings
}

/// What a landed failure warns under: a table key's id and the error kind. A
/// success, and a failed `Wire` key (a chat line: no id, draws nothing),
/// warn nothing — so a Wire failure can neither
/// warn as id 0 nor use up a real id 0's one warning.
fn warned_failure(landed: &Landed) -> Option<(u32, &StringError)> {
    match (&landed.result, landed.key.table_id()) {
        (Err(error), Some(id)) => Some((id, error)),
        _ => None,
    }
}

impl GameScene {
    /// Opens the art named by the environment and builds `build`'s content
    /// for a device of `device` pixels at `level`.
    pub(crate) fn open(
        device: [u32; 2],
        level: UiScaleLevel,
        build: Build,
    ) -> Result<Self, DemoError> {
        Ok(Self::open_with(SceneCache::open()?, device, level, build))
    }

    /// [`Self::open`] on caches an earlier scene kept ([`Self::into_cache`]).
    pub(crate) fn open_with(
        cache: SceneCache,
        device: [u32; 2],
        level: UiScaleLevel,
        build: Build,
    ) -> Self {
        let SceneCache {
            mut res,
            strings,
            forms,
            language,
        } = cache;
        let mut inputs = ScaleInputs::desktop(level);
        inputs.language = u32::from(language.0);
        let scale = UiScale::new(inputs, &res.heights(inputs.language), device);
        let mut tree = Tree::new(scale);
        let content = build(&mut tree, &mut res, forms.clone());
        Self {
            tree,
            res,
            content,
            forms,
            level,
            device,
            cursors: CursorImages::default(),
            ime: ImeTrack::default(),
            ime_interrupt: false,
            phone_keyboard: cfg!(target_os = "android").then(PhoneKeyboard::default),
            strings,
            language,
            failed_ids: HashSet::new(),
            last_dt: 0.0,
            swallow: SwallowText::default(),
            chrome: None,
            upload_log: None,
        }
    }

    /// The caption buttons the next [`Self::frame`] draws over everything,
    /// in their press state; `None` draws none.
    pub(crate) fn set_chrome(&mut self, chrome: Option<CaptionButtons>) {
        // The content keeps its top-right frames clear.
        if self.chrome.is_some() != chrome.is_some() {
            self.content
                .caption_buttons(&mut self.tree, chrome.is_some());
        }
        self.chrome = chrome;
    }

    /// The interface toggle (`Tree::set_interface_hidden`): the UI frames,
    /// tooltips and caption buttons go, the scene stays; uploads and ticks
    /// go on.
    pub(crate) fn set_interface_hidden(&mut self, hidden: bool) {
        self.tree.set_interface_hidden(hidden);
    }

    /// Whether the interface toggle hides the UI.
    pub(crate) fn interface_hidden(&self) -> bool {
        self.tree.interface_hidden()
    }

    /// The scene's caches, for the next scene on a new renderer: the tree
    /// and the content go, every texture registers again there
    /// (`Resources::new_renderer`).
    pub(crate) fn into_cache(self) -> SceneCache {
        let Self {
            mut res,
            strings,
            forms,
            language,
            ..
        } = self;
        res.new_renderer();
        SceneCache {
            res,
            strings,
            forms,
            language,
        }
    }

    /// The scale for the current level, device and language.
    fn scale(&self) -> UiScale {
        let language = u32::from(self.language.0);
        let mut inputs = ScaleInputs::desktop(self.level);
        inputs.language = language;
        UiScale::new(inputs, &self.res.heights(language), self.device)
    }

    /// Lands the strings the service resolved since the last frame. Call
    /// before the frame's input, so sized controls re-lay out first. A
    /// failed id warns once with its id and error kind, never text,
    /// and then draws as its id. A failed `Wire` key (a chat
    /// line) never warns: it has no id, and draws nothing.
    pub(crate) fn land_strings(&mut self) {
        for landed in self.strings.poll() {
            let key = landed.key;
            if let Some((id, error)) = warned_failure(&landed)
                && self.failed_ids.insert(id)
            {
                tracing::warn!(id, kind = %error, "client string failed; drawn as its id");
            }
            self.res.strings().land(landed);
            let (content, res) = (&mut *self.content, &mut self.res);
            self.tree.broadcast(&TextLanded { key }, |tree, notify| {
                content.on_notify(tree, res, notify);
            });
        }
    }

    /// Whether every string asked for has landed (the shot waits for this).
    pub(crate) fn strings_settled(&self) -> bool {
        self.strings.in_flight() == 0
    }

    /// F8: the next populated language, or `None`
    /// when the service has none. Every string is fetched again and the
    /// font heights follow the language.
    pub(super) fn cycle_language(&mut self) -> Option<Language> {
        if self.strings.languages().is_empty() {
            return None;
        }
        let language = self.strings.next_language();
        self.set_language(language);
        Some(language)
    }

    /// The populated languages, in slot order (empty without strings).
    pub(crate) fn languages(&self) -> Vec<Language> {
        self.strings.languages().to_vec()
    }

    /// Switches to `language` as F8 does: every string is fetched again, the
    /// font heights follow, and the content hears `LanguageChanged`.
    pub(crate) fn set_language(&mut self, language: Language) {
        self.strings.set_language(language);
        self.res.strings().set_language(language);
        self.res.strings().invalidate_all(self.strings.epoch());
        self.failed_ids.clear();
        self.language = language;
        self.rescale();
        let (content, res) = (&mut *self.content, &mut self.res);
        self.tree.broadcast(&LanguageChanged, |tree, notify| {
            content.on_notify(tree, res, notify);
        });
    }

    /// Applies the current level, device and language to the tree, then lets
    /// the content re-place its frames.
    fn rescale(&mut self) {
        self.tree.set_scale(self.scale());
        self.content.rescaled(&mut self.tree, &mut self.res);
    }

    /// The scale as applied (`UiScale::new`'s fit to the device).
    pub(crate) fn applied(&self) -> UiScale {
        *self.tree.scale()
    }

    pub(crate) const fn tree(&self) -> &Tree {
        &self.tree
    }

    pub(crate) const fn level(&self) -> UiScaleLevel {
        self.level
    }

    /// Re-resolves every placement for a new level.
    pub(crate) fn set_level(&mut self, level: UiScaleLevel) {
        self.level = level;
        self.rescale();
    }

    /// Re-resolves every placement for a new device size. An empty size (a
    /// minimised window) is ignored: the scale would divide by it.
    pub(crate) fn set_device(&mut self, device: [u32; 2]) {
        if device[0] == 0 || device[1] == 0 || device == self.device {
            return;
        }
        self.device = device;
        self.rescale();
    }

    /// Feeds one device-pixel input and returns what bubbled out.
    pub(crate) fn input(&mut self, event: GameInput) -> Vec<Notify> {
        let notifies = self.tree.input(event);
        self.notify(&notifies);
        notifies
    }

    fn notify(&mut self, notifies: &[Notify]) {
        for notify in notifies {
            // Read first: what it does may close the window.
            let window = self.tree.notify_window(*notify);
            self.content
                .on_notify(&mut self.tree, &mut self.res, *notify);
            work::part(window.unwrap_or("a click"));
        }
    }

    pub(super) fn demo_keys(&self) -> bool {
        self.content.demo_keys()
    }

    /// An `Esc` the tree did not use: the content's (the pregame's Play
    /// screen goes back), else `false` and the window quits.
    pub(super) fn content_escape(&mut self) -> bool {
        self.content.escape()
    }

    /// The phone's Back ([`Content::back`]).
    pub(super) fn content_back(&mut self) -> PhoneBack {
        self.content.back(&mut self.tree, &mut self.res)
    }

    /// A press or another key ([`Content::back_undone`]).
    pub(super) fn content_back_undone(&mut self) {
        self.content.back_undone(&mut self.tree);
    }

    /// The content's frame changes after a frame's input (a screen switch).
    pub(crate) fn after_input(&mut self) {
        self.swallow.frame();
        self.content.after_input(&mut self.tree, &mut self.res);
        // The Options window's Interface size (`crate::options`).
        if let Some(level) = self.content.ui_scale_request()
            && level != self.level
        {
            self.set_level(level);
            work::part("interface size");
        }
        // Its text language, as F8 switches it.
        if let Some(language) = self.content.language_request()
            && language != self.language
        {
            self.set_language(language);
            work::part("text language");
        }
    }

    /// A key in the tree's keyboard order; `false` when the UI did not use it
    /// and it goes on to the demo's own keys. A copy, cut or paste the
    /// focused edit asked for is carried out at once.
    pub(super) fn key(&mut self, event: KeyEvent, clipboard: &mut dyn Clipboard) -> bool {
        self.key_with(event, None, clipboard)
    }

    /// [`Self::key`] with the key's key code, offered to the content first
    /// ([`Content::key_first`]): a key it uses never reaches the tree, and
    /// the character it would type this frame is dropped (as the client does).
    pub(super) fn key_with(
        &mut self,
        event: KeyEvent,
        ui_key: Option<u8>,
        clipboard: &mut dyn Clipboard,
    ) -> bool {
        if event.pressed {
            let used = self
                .content
                .key_first(&mut self.tree, &mut self.res, &event, ui_key);
            work::part("a game key");
            self.swallow.key(used);
            if used {
                return true;
            }
        }
        let result = self.tree.key(event);
        self.notify(&result.notifies);
        let pasted = serve_clipboard(&mut self.tree, clipboard);
        self.notify(&pasted);
        result.consumed
    }

    /// What a pointer press asked of the clipboard (a right-click copy, the
    /// Armory's tile), served as [`Self::key_with`] serves a key's.
    pub(super) fn serve_pointer_clipboard(&mut self, clipboard: &mut dyn Clipboard) {
        let pasted = serve_clipboard(&mut self.tree, clipboard);
        self.notify(&pasted);
    }

    /// Typed text or an IME commit, for the focused control. Runtime text: it
    /// goes into the tree and nowhere else.
    pub(super) fn type_text(&mut self, text: &str) {
        for ch in self.swallow.text(text) {
            let result = self.tree.text(ch);
            self.notify(&result.notifies);
        }
    }

    /// Presses are a finger's on the phone, held back on a scrolling view
    /// until it is known what the finger does (`Tree::set_touch_slop`).
    pub(super) fn set_touch(&mut self, ppp: f32) {
        if cfg!(target_os = "android") {
            let px = swipe_distance(self.tree.scale().device, ppp);
            self.tree.set_touch_slop(Some(px));
        }
    }

    /// The window lost the OS focus: every game capture (a drag, a held
    /// button) gets its release, outside, as the client does on focus loss.
    pub(super) fn cancel_pointer(&mut self) {
        let notifies = self.tree.cancel_pointer();
        self.notify(&notifies);
    }

    /// The IME composition in progress (empty: it ended).
    pub(super) fn ime_preedit(&mut self, text: &str) {
        self.ime.preedit(self.tree.key_focus(), text);
        self.tree.ime_preedit(text);
    }

    /// An IME commit: typed text for the focused control, or dropped when
    /// its composition began in a control that has since lost the focus.
    pub(super) fn ime_commit(&mut self, text: &str) {
        // Also dropped when the focus allows no IME (a credential field):
        // the IME is off there, so a commit is a stray.
        if self.ime.commit(self.tree.key_focus()) && self.tree.key_focus_ime_allowed() {
            self.type_text(text);
        }
    }

    /// After a frame's input: whether the composing control lost the focus,
    /// so the next IME hand-off interrupts the OS composition.
    pub(super) fn check_ime(&mut self) {
        self.ime_interrupt |= self.ime.orphaned_by(self.tree.key_focus());
    }

    /// Whether a game control holds the keyboard.
    pub(crate) fn keyboard_captured(&self) -> bool {
        self.tree.keyboard_captured()
    }

    /// Seconds until the tree next needs a tick; `None` when nothing is timed.
    pub(super) fn next_tick(&self) -> Option<f32> {
        self.tree.next_tick()
    }

    /// The OS IME placement while the control holding the keyboard allows the
    /// IME (an edit that takes text, and on the PC never a credential field,
    /// whose candidate window would be an exit from `eden-ui`), interrupting a
    /// composition its control no longer owns. On the phone this is the
    /// on-screen keyboard: only while [`PhoneKeyboard`] wants it, and a tap on
    /// a box interrupts, which shows a keyboard again that Back has hidden.
    /// Once a frame.
    pub(super) fn ime_output(&mut self, ppp: f32) -> Option<egui::output::IMEOutput> {
        if let Some(keyboard) = self.phone_keyboard.as_mut() {
            let tapped = self.tree.take_text_tap();
            if !keyboard.frame(self.tree.text_focus(), tapped) {
                return None;
            }
            self.ime_interrupt |= tapped;
        }
        if !self.tree.key_focus_ime_allowed() {
            return None;
        }
        let rect = self.tree.key_focus_rect()?;
        Some(ime_at(rect, ppp, std::mem::take(&mut self.ime_interrupt)))
    }

    /// Ticks the tree's clock (scroll repeat, tooltips, the caret).
    pub(crate) fn tick(&mut self, dt: f32) {
        self.last_dt = dt;
        self.res.set_frame_time(dt);
        let notifies = self.tree.advance(dt);
        self.notify(&notifies);
    }

    /// Whether the content moves on its own (a camera), or an image waits
    /// for the decode budget, so the window keeps drawing without input.
    pub(super) fn animating(&self) -> bool {
        self.content.animating() || self.res.images_waiting()
    }

    /// A window's scene: images and item icons decode a few per frame
    /// (`Resources::set_decode_budget`), a blank slot until theirs comes. A
    /// still picture keeps no budget.
    pub(crate) fn budget_decodes(&mut self) {
        self.res
            .set_decode_budget(Some(eden_ui::game::DECODES_PER_FRAME));
    }

    /// The OS caps-lock state, for a masked edit's warning.
    pub(super) fn set_caps_lock(&mut self, on: bool) {
        self.tree.set_caps_lock(on);
    }

    /// GWToolbox's "Guild Wars cursor size" for the cursors from now on
    /// (`CursorImages::set_side`).
    pub(crate) fn set_cursor_side(&mut self, side: u16) {
        self.cursors.set_side(side);
    }

    /// Writes the game layer's cursor into the frame's platform output: the
    /// client's own art, 32x32 at every scale (or the cursor size), or
    /// egui's icon without it.
    pub(crate) fn apply_cursor(&mut self, kind: CursorKind, out: &mut egui::PlatformOutput) {
        let res = &mut self.res;
        self.cursors.apply(kind, out, |file_id| res.pixels(file_id));
    }

    /// The renderer was lost and another takes this same scene, its tree and
    /// what was typed kept: every texture is sent again, and the content
    /// drops what it built on the old device ([`Content::new_renderer`]).
    pub(crate) fn new_renderer(&mut self) {
        self.res.new_renderer();
        self.content.new_renderer();
    }

    /// Loads the content's 3D scenes into a renderer's viewports.
    pub(crate) fn load_viewports(&mut self, viewports: Option<&mut UiViewports>) {
        self.content.load_viewports(viewports);
    }

    /// Hands the content's scenes what `gw` (this frame) needs of them: the
    /// camera input the tree routed since the last call, and the render
    /// targets `gw` samples.
    ///
    /// # Errors
    ///
    /// A GPU condition from an upload or from re-posing a scene.
    pub(crate) fn feed_viewports(
        &mut self,
        viewports: Option<&mut UiViewports>,
        gw: &GameFrame,
    ) -> Result<(), RenderError> {
        let events = self.tree.take_viewport_events();
        match viewports {
            Some(viewports) => self.content.feed_viewports(
                viewports,
                &ViewportFrameInput {
                    events: &events,
                    scene_textures: &gw.scene_textures,
                    viewports: &gw.viewports,
                    dt: self.last_dt,
                },
            ),
            None => Ok(()),
        }
    }

    /// The clear under everything.
    pub(crate) fn clear(&self) -> [f32; 4] {
        self.content.clear()
    }

    /// The shot's pages (file stems).
    pub(crate) fn shot_pages(&self) -> &'static [&'static str] {
        self.content.shot_pages()
    }

    /// F7: flips the resize mode and returns the new one.
    pub(crate) fn toggle_resize_mode(&mut self) -> ResizeMode {
        let next = match self.tree.resize_mode() {
            ResizeMode::Client => ResizeMode::Edges,
            ResizeMode::Edges => ResizeMode::Client,
        };
        self.tree.set_resize_mode(next);
        // The demo's Options box shows the mode; F7 must not leave it stale.
        self.content.sync(&mut self.tree);
        next
    }

    /// Esc: closes the newest popup; `false` when there was none to close.
    pub(crate) fn escape(&mut self) -> bool {
        self.tree.escape()
    }

    /// `F5`: the content's reset (the demo: the dialog shown again at its
    /// default placement).
    pub(crate) fn reset(&mut self) {
        self.content.reset(&mut self.tree, &mut self.res);
    }

    /// `f` on the content as `T`, with the tree, the resources and the
    /// client-string service (`crate::ingame_shot`); `None` when the content
    /// is not a `T`.
    pub(crate) fn with_content_strings<T: 'static, R>(
        &mut self,
        f: impl FnOnce(&mut T, &mut Tree, &mut Resources, &mut StringService) -> R,
    ) -> Option<R> {
        let content = self.content.as_any_mut()?.downcast_mut::<T>()?;
        Some(f(content, &mut self.tree, &mut self.res, &mut self.strings))
    }

    /// Puts the tree into shot page `page`: states the pointer alone cannot
    /// hold at once, or a screen, set by the content's own hook.
    pub(crate) fn shot_page(&mut self, page: usize) {
        self.content.shot_page(&mut self.tree, &mut self.res, page);
    }

    /// [`Content::shot_strings_landed`]: `true` when the page re-laid.
    pub(crate) fn shot_strings_landed(&mut self) -> bool {
        self.content
            .shot_strings_landed(&mut self.tree, &mut self.res)
    }

    /// One frame of draws, uploads and frees, the tooltip layer last. The
    /// tips follow the tree here, once per frame, which covers every input
    /// batch, `apply`, `reset`, a re-scale and the shot's scripted hover.
    /// A content backdrop becomes the first viewport slot, under every draw.
    pub(crate) fn frame(&mut self) -> GameFrame {
        // After every window placed its frames: a button whose label would
        // cut a word grows to its native width.
        eden_ui::game::widgets::button::grow_split_labels(&mut self.tree, &mut self.res);
        work::part("button labels");
        let backdrop = self.content.backdrop();
        if let Some(tips) = self.content.tips() {
            tips.update(&self.tree);
        }
        let content = &mut self.content;
        let chrome = self.chrome;
        let mut gw = self.tree.frame_with(&mut self.res, |tree, out, res| {
            // Tooltips, carried icons and the caption buttons are UI: the
            // interface toggle hides them with the frames.
            if tree.interface_hidden() {
                return;
            }
            if let Some(tips) = content.tips() {
                tips.paint(tree, out, res);
            }
            content.paint_over(tree, out, res);
            // The root's own children, over every content frame.
            if let Some(chrome) = chrome {
                chrome.draw(tree.scale(), out, res);
            }
        });
        // Unless the tree already placed it (a screen's full-screen
        // `ViewportFrame`): a scene twice in one frame is refused.
        if let Some(id) = backdrop
            && !gw.viewports.iter().any(|slot| slot.id == id)
        {
            gw.viewports.insert(0, backdrop_slot(id, self.device));
        }
        // The strings this frame drew and does not have: resolved off the
        // frame thread, landed by `land_strings` in a later frame.
        for key in gw.string_requests.drain(..) {
            self.strings.request(key);
        }
        if let Some(log) = self.upload_log.as_mut() {
            log.append(crate::epaint_adapter::UiTextures::from_game_ui(&gw));
        }
        gw
    }

    /// From now on, [`Self::frame`] keeps every upload for
    /// [`Self::take_upload_log`].
    #[cfg(test)]
    pub(crate) fn record_uploads(&mut self) {
        self.upload_log = Some(crate::epaint_adapter::UiTextures::default());
    }

    /// The uploads since [`Self::record_uploads`], oldest first.
    #[cfg(test)]
    pub(crate) fn take_upload_log(&mut self) -> crate::epaint_adapter::UiTextures {
        self.upload_log.take().unwrap_or_default()
    }

    /// Applies a saved layout, unclamped.
    pub(crate) fn apply(&mut self, file: &LayoutFile) {
        self.tree.apply_placements(file);
        // The file carries the resize mode; the demo's Options box follows it.
        self.content.sync(&mut self.tree);
    }

    /// The layout as the file stores it.
    pub(crate) fn placements(&self) -> &LayoutFile {
        self.tree.placements()
    }
}

/// A backdrop scene's slot: the whole device, before the first draw.
fn backdrop_slot(id: ViewportId, device: [u32; 2]) -> GameViewport {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a window side is far below 2^24, exact in f32"
    )]
    let rect = DeviceRect {
        x: 0.0,
        y: 0.0,
        w: device[0] as f32,
        h: device[1] as f32,
    };
    GameViewport {
        id,
        at: 0,
        rect,
        clip: rect,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use eden_ui::game::UiScaleLevel;

    use eden_client::ui_strings::Language;
    use eden_render::ui_viewport::UiViewports;
    use eden_ui::game::{Notify, Resources, Tree};

    use super::{Content, GameScene, SwallowText};
    use crate::ui_demo::{DEMO_SIZE, DemoContent};

    /// A content that asks for a language and is nothing else.
    struct Asks(Option<Language>);

    impl Content for Asks {
        fn on_notify(&mut self, _: &mut Tree, _: &mut Resources, _: Notify) {}
        fn reset(&mut self, _: &mut Tree, _: &mut Resources) {}
        fn load_viewports(&mut self, _: Option<&mut UiViewports>) {}
        fn shot_pages(&self) -> &'static [&'static str] {
            &[]
        }
        fn shot_page(&mut self, _: &mut Tree, _: &mut Resources, _: usize) {}
        fn language_request(&mut self) -> Option<Language> {
            self.0.take()
        }
    }

    /// The `/` that opened the chat with `"/"` in it, and the `!` of
    /// a Shift+1 that switched its tab, are not typed again; the next key's
    /// character is, and so is any character after the first.
    #[test]
    fn a_used_keys_character_is_not_typed() {
        let typed = |s: &mut SwallowText, text| s.text(text).collect::<String>();
        let mut swallow = SwallowText::default();
        swallow.key(true);
        assert_eq!(typed(&mut swallow, "/"), "");
        assert_eq!(typed(&mut swallow, "h"), "h", "once");
        swallow.key(true);
        assert_eq!(typed(&mut swallow, "!x"), "x", "its one character");
        swallow.key(true);
        swallow.key(false);
        assert_eq!(typed(&mut swallow, "h"), "h", "the next key's");
        swallow.key(true);
        swallow.frame();
        assert_eq!(typed(&mut swallow, "h"), "h", "the frame is over");
    }

    /// Only the demo's content has the demo keys: any other (the game's
    /// screens) gets nothing from them but the Esc.
    ///
    /// Fails when `command_in` passes every key (the game's F8 changes the
    /// language).
    #[test]
    fn the_demo_keys_are_the_demos_alone() {
        use crate::ui_demo::{Command, command_in};
        assert!(!Asks(None).demo_keys(), "a content has none by default");
        for key in [
            egui::Key::PageUp,
            egui::Key::PageDown,
            egui::Key::F5,
            egui::Key::F6,
            egui::Key::F7,
            egui::Key::F8,
        ] {
            assert_eq!(command_in(false, key), None, "{key:?}");
            assert!(command_in(true, key).is_some(), "{key:?}");
        }
        assert_eq!(command_in(false, egui::Key::Escape), Some(Command::Quit));
    }

    /// A failed table key warns under its id; a failed
    /// `Wire` key (a chat line) and any success warn nothing.
    #[test]
    fn only_a_failed_table_key_warns() {
        use std::sync::Arc;

        use eden_client::ui_art::RichText;
        use eden_client::ui_strings::{Landed, StringError, StringKey, UiText, WireHandle};

        /// A table id; 0 is the id a Wire key's `id()` stands in with.
        const ID: u32 = 0;
        let landed = |key, result| Landed {
            key,
            epoch: 0,
            result,
        };
        let failed = || Err(StringError::NoTable);
        assert_eq!(
            super::warned_failure(&landed(StringKey::Id(ID), failed())),
            Some((ID, &StringError::NoTable))
        );
        assert_eq!(
            super::warned_failure(&landed(StringKey::Wire(WireHandle(1)), failed())),
            None,
            "a chat line has no id"
        );
        let ok = Ok(Arc::new(UiText::from_rich(RichText::plain("x"))));
        assert_eq!(super::warned_failure(&landed(StringKey::Id(ID), ok)), None);
    }

    /// The scene's string service describes skills: `set_skills` ran with
    /// the exe's tables, so a description key resolves (`NoSkill` without).
    /// Over the real archive and the game executable beside it.
    #[test]
    fn the_scenes_strings_describe_skills() {
        use std::time::{Duration, Instant};

        use eden_client::skill::{DescribeContext, DescriptionKey, DescriptionKind, SkillId};
        use eden_client::ui_strings::StringKey;

        /// The worker's budget for one key.
        const LAND_WAIT: Duration = Duration::from_secs(10);
        /// The table's first skill.
        const FIRST: SkillId = SkillId(1);
        let Some(dat) = std::env::var_os(super::GAME_DAT_ENV).map(std::path::PathBuf::from) else {
            assert!(
                std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
                "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
            );
            println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
            return;
        };
        // The archive alone: a root with no container in it.
        let none = std::env::temp_dir().join("eden-no-container");
        let source =
            eden_client::setup::profile::game_source(Some(&none), Some(&dat)).expect("the archive");
        let mut strings = super::open_strings(&source, &super::game_exe(&dat), Language::ENGLISH);
        let key = StringKey::Description(DescriptionKey {
            skill: FIRST,
            kind: DescriptionKind::Range,
            ctx: DescribeContext::default(),
        });
        strings.request(key);
        let deadline = Instant::now() + LAND_WAIT;
        loop {
            if let Some(landed) = strings.poll().into_iter().find(|l| l.key == key) {
                assert!(
                    landed.result.is_ok(),
                    "the description failed: {:?}",
                    landed.result.err()
                );
                return;
            }
            assert!(Instant::now() < deadline, "the description never landed");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The login screen's first frame is in the language the scene opened in
    /// (its faces and Eden's strings; the client's strings land in it), and a
    /// change of the Options' text language switches it at the next input.
    ///
    /// Fails when `open_over` is in English, or `after_input` is without the
    /// request.
    #[test]
    fn the_first_login_frame_is_in_the_saved_language() {
        use std::time::{Duration, Instant};

        use eden_client::ui_strings::StringKey;
        use eden_ui::game::strings::StringState;

        /// The worker's budget for one key.
        const LAND_WAIT: Duration = Duration::from_secs(10);
        /// "Text Language:".
        const LABEL: StringKey = StringKey::Id(0x561);
        const GERMAN: Language = Language(3);
        if !crate::ui_demo::real_data::present() {
            return;
        }
        let label = |scene: &mut GameScene| {
            let _ = scene.res.strings().get(LABEL);
            scene.strings.request(LABEL);
            let deadline = Instant::now() + LAND_WAIT;
            loop {
                scene.land_strings();
                if let StringState::Ready(text) = scene.res.strings().get(LABEL) {
                    return text.rich().clone();
                }
                assert!(Instant::now() < deadline, "the label never landed");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let cache = super::SceneCache::open_in(GERMAN).expect("the scene opens");
        let build = crate::ui_pregame::PregameContent::build;
        let mut scene = GameScene::open_with(cache, DEMO_SIZE, UiScaleLevel::Normal, build);
        assert!(!scene.frame().draws.is_empty(), "the login screen draws");
        assert_eq!(scene.res.strings().language(), GERMAN);
        assert_eq!(scene.applied().inputs.language, u32::from(GERMAN.0));
        let german = label(&mut scene);
        scene.after_input();
        assert_eq!(scene.language, GERMAN, "nothing changed");
        scene.content = Box::new(Asks(Some(Language::ENGLISH)));
        scene.after_input();
        assert_eq!(scene.language, Language::ENGLISH);
        assert_eq!(scene.res.strings().language(), Language::ENGLISH);
        assert_eq!(scene.applied().inputs.language, 0);
        assert!(label(&mut scene) != german, "the client's own text too");
    }

    /// A scene rebuilt from an earlier scene's caches draws on a new
    /// renderer, which holds none of the old textures: its first frame
    /// uploads every texture its draws sample, the white texel first.
    #[test]
    #[ignore = "requires the real Gw.dat (the UI art), not present in CI"]
    fn a_scene_rebuilt_from_kept_caches_uploads_every_texture_it_draws() {
        if !crate::ui_demo::real_data::archive_named() {
            return;
        }
        let mut first = GameScene::open(DEMO_SIZE, UiScaleLevel::Normal, DemoContent::build)
            .expect("the scene opens");
        assert!(!first.frame().draws.is_empty(), "the first scene draws");
        let cache = first.into_cache();
        let mut again =
            GameScene::open_with(cache, DEMO_SIZE, UiScaleLevel::Normal, DemoContent::build);
        let frame = again.frame();
        assert!(!frame.draws.is_empty(), "the rebuilt scene draws");
        assert_eq!(
            frame.uploads.first().map(|u| u.tex),
            Some(eden_ui::game::WHITE),
            "white first"
        );
        let uploaded: BTreeSet<_> = frame.uploads.iter().map(|u| u.tex.texture_id()).collect();
        for draw in &frame.draws {
            assert!(
                uploaded.contains(&draw.mesh.texture_id),
                "{:?} is drawn and was never uploaded to this renderer",
                draw.mesh.texture_id
            );
        }
    }
}

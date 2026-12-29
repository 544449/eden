//! The cinematic's host: the `254`–`261` messages
//! into `eden_client::cinematic`, its effects onto the screen
//! (`eden_ui::game::cinematic`), its camera out to the viewer, and the skip
//! button's `CtoS 99`.
//!
//! | Message | Here |
//! |---|---|
//! | `260 Script` | chunks reassembled; the zero chunk builds the script (a running one is torn down first) |
//! | `259 Play` | the script starts, the effects open |
//! | `257 AlreadyPlaying` | an empty script starts, the effects open faded to black at once |
//! | `256 ActivateChain` | chain `n` activated |
//! | `258 LabelCharacter` | the token's agent and name |
//! | `261 Terminate` / `254 Abort` | `0x10` / the script's abort |
//! | the end | the generic list drained after `0x10`: the tear-down, the camera handed back |
//! | the skip button | `CtoS 99 AbortRequest`, once per press; nothing ends locally |
//!
//! **Eden skips on its own only behind GWToolbox's `auto_skip_cinematic`**
//! (`EdenAutoSkipCinematic`, off): the non-zero `256` of a
//! running script asks for one `99`. Otherwise only the player's press sends
//! `99`, and only `254` / `261` (or a new script) end a cinematic.
//!
//! Statements 40 / 41 show the speaker's name and line (string `0x2f2`) for 10 s
//! (nothing for an unlabelled token), 41 keeps its caption, and each `caption`
//! sound trigger ([`CinematicHost::caption_trigger`]) shows it for 10 s; every
//! subtitle replaces the last.
//!
//! Not built: the skip count's string (`255`'s text; the count is logged), the
//! `AlreadyPlaying` banner (`0xb8ec`/`0xb8ed`, 5 s), sounds, character
//! animation, the HUD and name tag hiding, the download suspend, the loading
//! screen's close on a cinematic's start.

use eden_feeds::wire_release::release_all;
use std::time::Instant;

use eden_client::cinematic::{Chunks, Cinematic, Effect, LookWorld, OverrideView, Pose, Script};

pub use eden_base::world_types::CineAudio;

pub use eden_base::world_types::ShakeOrder;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::CinematicMessage;
use eden_ui::game::cinematic::{CinematicOverlay, CinematicView, FADE_DEFAULT, fade_colour};
use eden_ui::game::{Blend, Notify, Tree};

/// A fade in flight: from a colour to another over a time.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    from: [u8; 4],
    to: [u8; 4],
    blend: Blend,
    start: f32,
    seconds: f32,
}

impl Fade {
    fn at(&self, clock: f32) -> [u8; 4] {
        let t = if self.seconds > 0.0 {
            ((clock - self.start) / self.seconds).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let mix = |a: u8, b: u8| {
            let v = f32::from(a) + (f32::from(b) - f32::from(a)) * t;
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "0..=255"
            )]
            let v = v.round().clamp(0.0, 255.0) as u8;
            v
        };
        [
            mix(self.from[0], self.to[0]),
            mix(self.from[1], self.to[1]),
            mix(self.from[2], self.to[2]),
            mix(self.from[3], self.to[3]),
        ]
    }
}

/// A subtitle on screen.
#[derive(Debug)]
struct Subtitle {
    units: Vec<u16>,
    until: f32,
    key: Option<WireHandle>,
}

/// The host.
#[derive(Debug, Default)]
pub struct CinematicHost {
    chunks: Chunks,
    live: Option<Cinematic>,
    overlay: Option<CinematicOverlay>,
    gameplay: Option<Pose>,
    fade: Option<Fade>,
    subtitle: Option<Subtitle>,
    /// Statement 41's caption buffer, shown by each `caption` sound trigger;
    /// freed with the script.
    caption: Option<Vec<u16>>,
    /// The sound orders waiting for the audio frame.
    audio: Vec<CineAudio>,
    /// The character animations waiting for the agent view.
    casts: Vec<eden_client::casting::CastView>,
    /// Wires to release once the service is in reach.
    stale: Vec<WireHandle>,
    last: Option<Instant>,
    /// The skip was pressed for this cinematic.
    skipped: bool,
    /// GWToolbox's `auto_skip_cinematic` switch.
    auto: eden_client::qol::auto_sends::AutoSendPrefs,
    /// A `256` asked for `SkipCinematic()` (`CtoS 99`).
    auto_skip_due: bool,
    /// A `256` with a non-zero chain since the last take
    /// (GWToolbox's `OnCinematic`, `play` non-zero: the pcons' switch).
    play_started: bool,
    /// The world as the last drawn frame's probes answered it
    /// ([`CinematicHost::world_frame`]), for the positions of sounds.
    seen: WorldSeen,
    /// The camera's override state, from the gameplay view at the first drawn
    /// frame of a cinematic.
    view: Option<OverrideView>,
    /// … and the view it drew last.
    drawn: Option<([f32; 3], [f32; 3], f32)>,
    /// The last [`CinematicHost::world_frame`], for its `dt`.
    view_last: Option<Instant>,
    /// Statements 21 / 22 waiting for the one camera shake (`FollowCamera`'s,
    /// through `agent_view::input::camera_shakes`), which every camera reads.
    shakes: Vec<ShakeOrder>,
    /// Statement 76's labels waiting for the Game
    /// view's label host.
    banners: Vec<eden_client::qol::game_label::LabelSpec>,
    /// Statements 82–86's calls waiting for the map
    /// clock's override (`eden_world::death_tint::DeathTint::call`).
    post: Vec<eden_client::post_override::PostOverrideCall>,
    /// Statement 20's `(a, b)` waiting for the map view.
    env_fades: Vec<(u16, u16)>,
}

/// The labelled agents' points and the statement-9 tokens'
/// terrain heights at the last [`CinematicHost::world_frame`]. A sound takes
/// them at its play (**Eden**: up to a frame old; the client reads
/// the agent's position at the play).
#[derive(Debug, Default)]
struct WorldSeen {
    agents: Vec<(u16, [f32; 3])>,
    /// The agent's height of the labelled agents (statement 27).
    heights: Vec<(u16, f32)>,
    terrain: Vec<([f32; 2], f32)>,
}

impl WorldSeen {
    fn agent(&self, id: u16) -> Option<[f32; 3]> {
        self.agents.iter().find(|a| a.0 == id).map(|a| a.1)
    }

    fn height(&self, id: u16) -> Option<f32> {
        self.heights.iter().find(|a| a.0 == id).map(|a| a.1)
    }

    #[allow(clippy::float_cmp, reason = "the same token's own coordinates")]
    fn terrain(&self, xy: [f32; 2]) -> Option<f32> {
        self.terrain.iter().find(|t| t.0 == xy).map(|t| t.1)
    }
}

/// The shot page's default row in `EDEN_CINEMATIC_FILE`.
pub const SHOT_ROW: &str = "1";
/// The shot page plays this far past the first subtitle.
const SHOT_AFTER_SUBTITLE: f32 = 0.5;
/// The shot page's time without a subtitle.
const SHOT_DEFAULT_T: f32 = 1.0;
/// The shot page's advance step (a 60 Hz frame).
const SHOT_STEP: f32 = 1.0 / 60.0;

/// `EDEN_CINEMATIC_FILE`'s `260` payload at `EDEN_CINEMATIC_ROW`: the
/// row's hex (column 9 of a tab-separated file), `u16 opcode, u16 count, bytes`.
#[allow(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "hex digit pairs of a row"
)]
fn shot_script_file() -> Option<Vec<u8>> {
    let path = std::env::var_os("EDEN_CINEMATIC_FILE")?;
    let wanted = std::env::var("EDEN_CINEMATIC_ROW").unwrap_or_else(|_| SHOT_ROW.to_owned());
    let text = std::fs::read_to_string(path).ok()?;
    let row = text
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|c| c.first() == Some(&wanted.as_str()))?;
    let hex = row.get(8)?;
    let raw: Vec<u8> = (0..hex.len() / 2)
        .filter_map(|i| u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect();
    let count = usize::from(u16::from_le_bytes([*raw.get(2)?, *raw.get(3)?]));
    raw.get(4..4 + count).map(<[u8]>::to_vec)
}

/// `s` in the chat's literal wrapper (`0x108 0x107 <text> 0x1`).
fn shot_literal(s: &str) -> Vec<u16> {
    [0x108, 0x107]
        .into_iter()
        .chain(s.encode_utf16())
        .chain([0x1])
        .collect()
}

/// The invented script's speaker (token [`SHOT_TOKEN`], `258`'s name).
const SHOT_SPEAKER: &str = "Eden Speaker";
/// The invented script's character token.
const SHOT_TOKEN: u32 = 0;

/// An invented script: a fade to palette 2; at 0.5 s a statement 41 of token
/// [`SHOT_TOKEN`] (a line and a caption); at 12 s a statement-34 subtitle for 4
/// s. All text in the chat's literal wrapper. **OURS**.
pub(super) fn shot_invented() -> Vec<u8> {
    let wstr = |out: &mut Vec<u8>, s: &str| {
        let units = shot_literal(s);
        out.extend(units.iter().chain(&[0]).flat_map(|u| u.to_le_bytes()));
    };
    let mut out = vec![0u8];
    // 12 {u16 ms, u8 colour}: chain 1, 1 ms.
    out.extend([12, 1]);
    out.extend(1u32.to_le_bytes());
    out.extend(2000u16.to_le_bytes());
    out.push(2);
    // 41 {u32 token, str text, str caption}: chain 1, 500 ms.
    out.extend([41, 1]);
    out.extend(500u32.to_le_bytes());
    out.extend(SHOT_TOKEN.to_le_bytes());
    wstr(&mut out, "Eden: an invented speaker line");
    wstr(&mut out, "Eden: an invented caption");
    // 34 {str, u8 seconds}: chain 1, 12 000 ms.
    out.extend([34, 1]);
    out.extend(12_000u32.to_le_bytes());
    wstr(&mut out, "Eden: an invented subtitle");
    out.push(4);
    out
}

/// The pose before the viewer told us one: at the origin, 75°.
const NO_POSE: Pose = Pose {
    angle: eden_client::cinematic::Angle {
        distance: 1.0,
        yaw: 0.0,
        pitch: 0.0,
        flags: 0,
    },
    fov: eden_client::cinematic::START_FOV,
    look_at: [0.0; 3],
};

impl CinematicHost {
    /// The viewer's gameplay camera this frame.
    pub fn set_gameplay(&mut self, pose: Pose) {
        self.gameplay = Some(pose);
    }

    fn pose(&self) -> Pose {
        self.gameplay.unwrap_or(NO_POSE)
    }

    /// The link's messages, in order.
    pub fn pump(&mut self, tree: &mut Tree, messages: Vec<CinematicMessage>) {
        for m in messages {
            self.message(tree, m);
        }
    }

    #[allow(
        clippy::collapsible_match,
        reason = "one arm per message; the state test is its body"
    )]
    fn message(&mut self, tree: &mut Tree, m: CinematicMessage) {
        let pose = self.pose();
        match m {
            CinematicMessage::Script { bytes } => {
                if self.live.is_some() {
                    eden_base::report::ui_demo_report(&format_args!(
                        "cinematic: a script while one runs: torn down"
                    ));
                    if let Some(live) = self.live.as_mut() {
                        live.abort();
                    }
                    self.tear_down(tree);
                }
                match self.chunks.push(&bytes) {
                    Some(Ok(script)) => self.build(&script, pose),
                    Some(Err(len)) => eden_base::report::ui_demo_report(&format_args!(
                        "cinematic: a {len}-byte script past Eden's cap: refused"
                    )),
                    None => {}
                }
            }
            CinematicMessage::Play => {
                if let Some(live) = self.live.as_mut() {
                    live.start(pose);
                    self.open(tree, false);
                }
            }
            CinematicMessage::AlreadyPlaying { flag } => {
                self.tear_down(tree);
                let mut live = Cinematic::new(Script::default(), pose);
                live.start(pose);
                self.live = Some(live);
                self.open(tree, true);
                eden_base::report::ui_demo_report(&format_args!(
                    "cinematic: already playing (flag {flag}): faded to black"
                ));
            }
            CinematicMessage::ActivateChain { chain } => {
                // GWToolbox's `OnCinematic` (`play` non-zero): the skip, when a
                // script exists.
                let has_script = self.live.is_some();
                if eden_client::qol::auto_sends::skips_cinematic(self.auto, chain, has_script) {
                    self.auto_skip_due = true;
                }
                // `PconsWindow::OnCinematic` reads the same message.
                if chain != 0 {
                    self.play_started = true;
                }
                if let Some(live) = self.live.as_mut() {
                    live.activate_chain(chain, pose);
                }
            }
            CinematicMessage::LabelCharacter { token, agent, name } => {
                if let Some(live) = self.live.as_mut() {
                    live.label(token, agent, name.0);
                }
            }
            CinematicMessage::Terminate => {
                if let Some(live) = self.live.as_mut() {
                    live.terminate();
                }
            }
            CinematicMessage::Abort => {
                if let Some(live) = self.live.as_mut() {
                    live.abort();
                }
            }
            CinematicMessage::AbortStatus { skips, members } => {
                // Shown only once started.
                if self
                    .live
                    .as_ref()
                    .is_some_and(|l| l.flags() & eden_client::cinematic::FLAG_STARTED != 0)
                {
                    eden_base::report::ui_demo_report(&format_args!(
                        "cinematic: skip count {skips}/{members} (its string is Pending)"
                    ));
                }
            }
            _ => {}
        }
    }

    fn build(&mut self, bytes: &[u8], pose: Pose) {
        match Script::decode(bytes) {
            Ok(script) => {
                eden_base::report::ui_demo_report(&format_args!(
                    "cinematic: script {} bytes, {} commands, {} positions, {} chains{}",
                    bytes.len(),
                    script.commands.len(),
                    script.positions.len(),
                    script.chains.len(),
                    if script.truncated {
                        " (the script is cut short: kept what decoded)"
                    } else {
                        ""
                    }
                ));
                self.live = Some(Cinematic::new(script, pose));
                self.view = None;
                self.drawn = None;
                self.skipped = false;
            }
            Err(error) => eden_base::report::ui_demo_report(&format_args!("cinematic: {error}")),
        }
    }

    fn open(&mut self, tree: &mut Tree, black: bool) {
        if self.overlay.is_none() {
            self.overlay = Some(CinematicOverlay::open(tree));
        }
        self.last = None;
        self.fade = black.then_some(Fade {
            from: FADE_DEFAULT.0,
            to: FADE_DEFAULT.0,
            blend: FADE_DEFAULT.1,
            start: 0.0,
            seconds: 0.0,
        });
    }

    /// The tear-down: the effects close.
    fn tear_down(&mut self, tree: &mut Tree) {
        if let Some(overlay) = self.overlay.take() {
            overlay.close(tree);
        }
        if let Some(s) = self.subtitle.take()
            && let Some(key) = s.key
        {
            self.stale.push(key);
        }
        // The script's end: the caption buffer freed, its trigger unregistered.
        self.caption = None;
        // The script's sound teardown.
        if self.live.is_some() {
            self.audio.push(CineAudio::End);
        }
        self.live = None;
        self.view = None;
        self.drawn = None;
        self.fade = None;
        self.skipped = false;
        eden_base::report::ui_demo_report(&format_args!("cinematic: ended"));
    }

    /// The switches, read before the next messages.
    pub const fn set_auto_sends(&mut self, auto: eden_client::qol::auto_sends::AutoSendPrefs) {
        self.auto = auto;
    }

    /// A skip the switch asked for since the last
    /// call (send `CtoS 99`; the button stays live, as GWToolbox's direct
    /// call leaves it).
    pub const fn take_auto_skip(&mut self) -> bool {
        core::mem::replace(&mut self.auto_skip_due, false)
    }

    /// A cinematic started (`256` with a non-zero chain) since the
    /// last call (the pcons' `disable_cons_on_cinematic`).
    pub const fn take_play_started(&mut self) -> bool {
        core::mem::replace(&mut self.play_started, false)
    }

    /// The skip button: `true` when it was pressed (send `CtoS 99`).
    pub fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(overlay) = self.overlay.as_ref() else {
            return false;
        };
        if !overlay.notify(tree, n) || self.skipped {
            return false;
        }
        self.skipped = true;
        eden_base::report::ui_demo_report(&format_args!(
            "cinematic: skip pressed: CtoS 99 AbortRequest sent (the server decides)"
        ));
        true
    }

    /// One frame: the clock, the effects, the end.
    pub fn frame(&mut self, tree: &mut Tree, height: &dyn Fn(u16) -> Option<f32>) {
        let now = Instant::now();
        let dt = self
            .last
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.last = Some(now);
        let Some(live) = self.live.as_mut() else {
            return;
        };
        // Statement 27's agent's height, the caller's or the last
        // drawn frame's.
        let seen = &self.seen;
        let effects = live.advance(dt, &|agent| height(agent).or_else(|| seen.height(agent)));
        let clock = live.clock();
        let finished = live.finished();
        for e in effects {
            self.effect(e, clock);
        }
        if finished {
            self.tear_down(tree);
            return;
        }
        if self.subtitle.as_ref().is_some_and(|s| clock >= s.until)
            && let Some(s) = self.subtitle.take()
            && let Some(key) = s.key
        {
            self.stale.push(key);
        }
        let view = CinematicView {
            fade: self.fade.map(|f| (f.at(clock), f.blend)),
            subtitle: self
                .subtitle
                .as_ref()
                .and_then(|s| s.key)
                .map(StringKey::Wire),
            skip_count: None,
        };
        if let Some(overlay) = self.overlay.as_ref() {
            overlay.update(tree, &view);
        }
    }

    /// Statements 21 / 22 since the last call, for the
    /// camera manager's shake.
    pub fn take_shakes(&mut self) -> Vec<ShakeOrder> {
        std::mem::take(&mut self.shakes)
    }

    /// Statement 76's banners since the last call, for
    /// the Game view's label (`GameLabelHost::ask`).
    pub fn take_banners(&mut self) -> Vec<eden_client::qol::game_label::LabelSpec> {
        std::mem::take(&mut self.banners)
    }

    /// The cinematic's character animations since the last call,
    /// for the agent view (`eden_world::agent_view::effects::cast`).
    pub fn take_casts(&mut self) -> Vec<eden_client::casting::CastView> {
        std::mem::take(&mut self.casts)
    }

    /// The speakers' lip sync orders from the audio engine
    /// (`crate::audio::Audio::take_lip_sync`), to the agent view with the
    /// next frame's casts.
    pub fn lip_sync(&mut self, views: Vec<eden_client::casting::CastView>) {
        self.casts.extend(views);
    }

    /// The cinematic's sound orders since the last call, for the
    /// audio engine (`crate::audio::Audio::cinematic`).
    pub fn take_audio(&mut self) -> Vec<CineAudio> {
        std::mem::take(&mut self.audio)
    }

    /// The `PostProcOverride*` calls since the last call.
    pub fn take_post(&mut self) -> Vec<eden_client::post_override::PostOverrideCall> {
        std::mem::take(&mut self.post)
    }

    /// Statement 20's `EnvFade(a, b)` calls since the last
    /// call.
    pub fn take_env_fades(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.env_fades)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one dispatch over every cinematic effect"
    )]
    fn effect(&mut self, e: Effect, clock: f32) {
        match e {
            // A sound and its volume scale (`eden_client::cinematic`).
            Effect::Sound {
                statement,
                file,
                ty,
                volume,
                character,
                position,
                speaker,
            } => {
                if file != 0 {
                    // The sound's position, from the last frame's world.
                    let seen = &self.seen;
                    let at = self.live.as_ref().and_then(|live| {
                        live.sound_position(
                            character,
                            position,
                            &LookWorld {
                                agent: &|id| seen.agent(id),
                                height: &|_| None,
                                terrain: &|xy| seen.terrain(xy),
                            },
                        )
                    });
                    eden_base::report::ui_demo_report(&format_args!(
                        "cinematic: statement {statement} plays file {file} (type {ty}) at {clock:.3} s, positioned {at:?}"
                    ));
                    self.audio.push(CineAudio::Play {
                        file,
                        flags: eden_client::cinematic::sound_flags(ty, character.is_some()),
                        volume: (volume < 100).then(|| f32::from(volume) * 0.01),
                        speaker,
                        at,
                    });
                }
            }
            Effect::Duck { ty, scale, ms } => self.audio.push(CineAudio::Duck { ty, scale, ms }),
            // Statement 21, `CameraShake(m, s)` (a new
            // shake replaces the old one).
            Effect::CameraShake { magnitude, seconds } => {
                eden_base::report::ui_demo_report(&format_args!(
                    "cinematic: camera shake {magnitude} for {seconds} s at {clock:.3} s"
                ));
                self.shakes.push(ShakeOrder::Shake { magnitude, seconds });
            }
            // Statements 37 and 44, to the agent view.
            Effect::CharacterFade { agent, target, ms } => {
                eden_base::report::ui_demo_report(&format_args!(
                    "cinematic: agent {agent} fades to {target} over {ms} ms at {clock:.3} s"
                ));
                self.casts.push(eden_client::casting::CastView::FadeTarget {
                    agent: u32::from(agent),
                    target,
                    ms,
                });
            }
            Effect::WeaponsHide { agent, hide } => {
                eden_base::report::ui_demo_report(&format_args!(
                    "cinematic: agent {agent} weapons hidden {hide} at {clock:.3} s"
                ));
                self.casts
                    .push(eden_client::casting::CastView::WeaponsHide {
                        agent: u32::from(agent),
                        hide,
                    });
            }
            // Statement 76, the banner label.
            Effect::Banner { texts, value } => {
                eden_base::report::ui_demo_report(&format_args!(
                    "cinematic: banner for {value} ms at {clock:.3} s"
                ));
                self.banners
                    .push(eden_client::qol::game_label::cinematic_banner(
                        &texts[0], &texts[1], value,
                    ));
            }
            // Statement 22, the shaky camera `(a, b, s)`.
            Effect::ShakyCam { a, value, seconds } => {
                eden_base::report::ui_demo_report(&format_args!(
                    "cinematic: shaky cam {a} / {value} for {seconds} s at {clock:.3} s"
                ));
                self.shakes.push(ShakeOrder::Shaky {
                    a: f32::from(a),
                    b: value,
                    seconds,
                });
            }
            // Starts / stops the character's cinematic sequence on the token's
            // agent, through the world's animation path (`CastView`).
            Effect::CharacterSequence {
                agent,
                anim,
                looped,
                offset,
            } => {
                eden_base::report::ui_demo_report(&format_args!(
                    "cinematic: agent {agent} plays animation {anim:#x} (loop {looped}, offset {offset}) at {clock:.3} s"
                ));
                self.casts
                    .push(eden_client::casting::CastView::CinematicSequence {
                        agent: u32::from(agent),
                        anim,
                        looped,
                        offset,
                    });
            }
            // Statements 55-58, the token's model deformer
            // (`eden_client::agent_model::deformer`).
            Effect::Deformer { agent, id, op } => {
                eden_base::report::ui_demo_report(&format_args!(
                    "cinematic: agent {agent} deformer {id:#x} {op:?} at {clock:.3} s"
                ));
                self.casts.push(eden_client::casting::CastView::Deformer {
                    agent: u32::from(agent),
                    id,
                    op,
                });
            }
            Effect::CharacterSequenceStop { agent } => {
                self.casts
                    .push(eden_client::casting::CastView::CinematicSequenceStop {
                        agent: u32::from(agent),
                    });
            }
            // Fade out: the overlay takes the colour and op, its opacity from 0
            // to 1 over `seconds` Linear.
            Effect::Fade { seconds, colour } => {
                let (to, blend) = colour.and_then(fade_colour).unwrap_or(FADE_DEFAULT);
                let mut from = to;
                from[3] = 0;
                self.fade = Some(Fade {
                    from,
                    to,
                    blend,
                    start: clock,
                    seconds,
                });
            }
            // The fade back: the overlay's colour from full opacity to clear.
            Effect::FadeBack { seconds } => {
                let Some(last) = self.fade else {
                    return;
                };
                let mut clear = last.to;
                clear[3] = 0;
                self.fade = Some(Fade {
                    from: last.to,
                    to: clear,
                    blend: last.blend,
                    start: clock,
                    seconds,
                });
            }
            Effect::Subtitle { text, ms } => {
                #[allow(clippy::cast_precision_loss, reason = "a ms span")]
                let until = clock + ms as f32 / 1000.0;
                self.show_subtitle(text, until);
            }
            // 40 / 41: the composed line for 10 s, replacing; 41 also replaces
            // the caption buffer.
            Effect::SpeakerSubtitle { text, caption, .. } => {
                #[allow(clippy::cast_precision_loss, reason = "a ms span")]
                let until = clock + eden_client::cinematic::SPEAKER_SUBTITLE_MS as f32 / 1000.0;
                self.show_subtitle(text, until);
                if let Some(c) = caption {
                    self.caption = Some(c);
                }
            }
            // 82–86 to the override, in order.
            Effect::PostOverride(call) => self.post.push(call),
            // 20, the environment switch (its time is not used).
            Effect::EnvFade { a, b, .. } => self.env_fades.push((a, b)),
            other @ Effect::Pending { .. } => eden_base::report::ui_demo_report(&format_args!(
                "cinematic: {other:?} at {clock:.3} s (not played: Pending)"
            )),
        }
    }

    /// The `caption` sound trigger: while a script lives and the caption buffer
    /// is not empty, the caption shows as a subtitle for 10 s, replacing. The
    /// buffer stays (each trigger shows it again).
    pub fn caption_trigger(&mut self) {
        let Some(clock) = self.live.as_ref().map(Cinematic::clock) else {
            return;
        };
        let Some(caption) = self.caption.clone().filter(|c| !c.is_empty()) else {
            return;
        };
        eden_base::report::ui_demo_report(&format_args!(
            "cinematic: the caption trigger at {clock:.3} s"
        ));
        #[allow(clippy::cast_precision_loss, reason = "a ms span")]
        let until = clock + eden_client::cinematic::SPEAKER_SUBTITLE_MS as f32 / 1000.0;
        self.show_subtitle(caption, until);
    }

    fn show_subtitle(&mut self, units: Vec<u16>, until: f32) {
        if units.is_empty() {
            eden_base::report::ui_demo_report(&format_args!(
                "cinematic: a speaker line that does not validate: not shown"
            ));
        }
        eden_base::report::ui_demo_report(&format_args!(
            "cinematic: subtitle ({} units) until {until:.3} s",
            units.len()
        ));
        if let Some(old) = self.subtitle.take()
            && let Some(key) = old.key
        {
            self.stale.push(key);
        }
        self.subtitle = Some(Subtitle {
            units,
            until,
            key: None,
        });
    }

    /// The skip button at its measured native size (`CinematicOverlay::measure`).
    pub fn measure(&self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(overlay) = &self.overlay {
            overlay.measure(tree, res);
        }
    }

    /// Submits a new subtitle's string and releases old ones.
    #[allow(clippy::single_match_else, reason = "valid or reported, as one match")]
    pub fn strings(&mut self, service: &mut StringService) {
        release_all(service, self.stale.drain(..));
        if let Some(s) = self.subtitle.as_mut()
            && s.key.is_none()
            && !s.units.is_empty()
        {
            // The script's string, validated and terminated as a wire name is.
            match eden_client::agent_text::names::wire_name(&s.units) {
                Some(text) => s.key = Some(service.submit_wire(text)),
                None => {
                    eden_base::report::ui_demo_report(&format_args!(
                        "cinematic: a subtitle that does not validate ({} units)",
                        s.units.len()
                    ));
                    s.units.clear();
                }
            }
        }
    }

    /// The `cinematic` shot page: a script played to its first subtitle (or
    /// `EDEN_CINEMATIC_T` seconds). The script is the `260` in
    /// `EDEN_CINEMATIC_FILE` at `EDEN_CINEMATIC_ROW` (default [`SHOT_ROW`]), else
    /// an invented one.
    pub fn open_shot(&mut self, tree: &mut Tree) {
        let bytes = shot_script_file().unwrap_or_else(shot_invented);
        for m in [
            CinematicMessage::Script { bytes },
            CinematicMessage::Script { bytes: Vec::new() },
            // The invented script's speaker; a logged script's `258`s are not
            // in its `260` row: its 40 / 41 show nothing here.
            CinematicMessage::LabelCharacter {
                token: SHOT_TOKEN,
                agent: 0,
                name: eden_link::kinds::EncodedText(shot_literal(SHOT_SPEAKER)),
            },
            CinematicMessage::Play,
            CinematicMessage::ActivateChain { chain: 0 },
            CinematicMessage::ActivateChain { chain: 1 },
        ] {
            self.message(tree, m);
        }
        let first_subtitle = self.live.as_ref().and_then(|l| {
            l.script()
                .commands
                .iter()
                .find(|c| matches!(c.statement, 34 | 40 | 41))
                .map(|c| c.time)
        });
        let t = std::env::var("EDEN_CINEMATIC_T")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .or(first_subtitle.map(|t| t + SHOT_AFTER_SUBTITLE))
            .unwrap_or(SHOT_DEFAULT_T);
        // Stepped, so each effect starts at its own frame's clock.
        let mut fired = 0_usize;
        while let Some(live) = self.live.as_mut()
            && live.clock() < t
            && !live.finished()
        {
            let effects = live.advance(SHOT_STEP.min(t - live.clock()), &|_| None);
            let clock = live.clock();
            fired = fired.saturating_add(effects.len());
            for e in effects {
                self.effect(e, clock);
            }
        }
        // `EDEN_CINEMATIC_CAPTION` stands in for the voice's
        // `caption` trigger at the shot's time.
        if std::env::var_os("EDEN_CINEMATIC_CAPTION").is_some() {
            self.caption_trigger();
        }
        let clock = self.live.as_ref().map_or(0.0, Cinematic::clock);
        eden_base::report::ui_demo_report(&format_args!(
            "cinematic: shot at {clock:.3} s: {fired} effects"
        ));
        // The frame clock starts now: the shot's frames add only their own dt.
        self.last = Some(Instant::now());
    }

    /// A shot page's switch: whatever plays is torn down.
    pub fn close_shot(&mut self, tree: &mut Tree) {
        if self.live.is_some() || self.overlay.is_some() {
            self.tear_down(tree);
        }
    }

    /// The drawn view `(eye, look_at, fov)` while a cinematic runs (after
    /// chain 1): the override camera from the last [`Self::world_frame`], or the
    /// script's camera itself before the first one.
    pub fn camera(&self) -> Option<([f32; 3], [f32; 3], f32)> {
        let live = self.live.as_ref()?;
        if live.flags() & eden_client::cinematic::FLAG_CHAIN1 == 0 {
            return None;
        }
        Some(self.drawn.unwrap_or_else(|| live.camera()))
    }

    /// The world's probes, once per drawn frame before
    /// [`Self::camera`]: a character token's agent (`agent_point`), its height
    /// (`height`, scaled), and a statement-9 token's terrain `z` (`terrain`).
    /// It advances the look-at, then the override camera over the script's
    /// camera ([`OverrideView`], from the gameplay view). It keeps what the
    /// probes answered for the sounds' positions and statement 27's height
    /// ([`WorldSeen`]).
    #[allow(clippy::cast_precision_loss, reason = "world units")]
    pub fn world_frame(
        &mut self,
        agent_point: &dyn Fn(u16) -> Option<[f32; 3]>,
        height: &dyn Fn(u16) -> Option<f32>,
        terrain: &dyn Fn([f32; 2]) -> Option<f32>,
    ) {
        let now = Instant::now();
        let dt = self
            .view_last
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        self.view_last = Some(now);
        let gameplay = self.pose();
        let Some(live) = self.live.as_mut() else {
            self.seen = WorldSeen::default();
            self.view = None;
            self.drawn = None;
            return;
        };
        self.seen = WorldSeen {
            agents: live
                .labelled_agents()
                .filter_map(|id| agent_point(id).map(|p| (id, p)))
                .collect(),
            heights: live
                .labelled_agents()
                .filter_map(|id| height(id).map(|h| (id, h)))
                .collect(),
            terrain: live
                .script()
                .positions
                .iter()
                .filter(|p| p.z.is_none())
                .filter_map(|p| {
                    let xy = [p.xy[0] as f32, p.xy[1] as f32];
                    terrain(xy).map(|z| (xy, z))
                })
                .collect(),
        };
        live.advance_look_at(&LookWorld {
            agent: agent_point,
            height,
            terrain,
        });
        if live.flags() & eden_client::cinematic::FLAG_CHAIN1 == 0 {
            return;
        }
        let view = self.view.get_or_insert_with(|| {
            OverrideView::new(gameplay.eye(), gameplay.look_at, gameplay.fov)
        });
        // The shake is added by the composition root (`map_view::camera`,
        // `FollowCamera::shake_offset`).
        let (eye, look, fov) = view.advance(dt, live.camera(), live.look_lerps());
        self.drawn = Some((eye, look, fov));
    }
}

#[cfg(test)]
mod tests;

//! GWToolbox's Favor overlay (`eden_client::favor`) in the world. The favor is
//! read from the `/favor` answers in the chat feed. **Sends**: with "Enable
//! Favor Tracking" (on), `/favor` every 30 s once a map is loaded, its answer
//! hidden within 3 s (`eden_client::favor::Poll`); the Options' "Check Now"
//! sends it at once. "Play sound on favor activation" plays the "Sound File ID"
//! when favor starts (`WorldUi::favor_sound`). The Options show whether that
//! file is a sound file and the favor message (`WorldUi::favor_lines`).
//!
//! Inputs: the session's instance type; the chat feed's coded lines.
//!
//! Eden-original glue; the rules are the module's.

use std::task;
use std::time::Instant;

use eden_client::agent_text::filter::MissionMap;
use eden_client::chat::{ChatTab, compose};
use eden_client::eden_text::EdenText;
use eden_client::favor::{COMMAND, FAVOR_SKILL, Favor, Poll, Shown, TIME_TEMPLATE};
use eden_client::options::{EdenPref, PrefId};
use eden_client::skill::SkillId;
use eden_client::ui_strings::StringKey;
use eden_ui::game::Tree;
use eden_ui::game::favor::{FavorValue, FavorView, FavorWidget};
use eden_ui::game::options::pages::{Action, Status};

use super::WorldRequest;
use eden_feeds::chat_feed::ChatFeedItem;

/// The shot page's favor: 45 minutes left.
const SHOT_MINUTES: u32 = 45;
/// The Options shot's "Sound File ID" (not the default, so "Reset" is on).
pub(super) const SHOT_SOUND_FILE: u32 = 111_074;

/// The Favor overlay's state.
#[derive(Debug)]
pub(crate) struct FavorHost {
    favor: Favor,
    widget: Option<FavorWidget>,
    /// The shot page's favor (no session).
    shot: Option<Favor>,
    /// The automatic `/favor`.
    poll: Poll,
    /// The poll's clock.
    epoch: Instant,
    /// A sound file to play (`AudioSettings::PlaySoundFileId`).
    sound: Option<u32>,
    /// The "Sound File ID" last checked and whether it reads as an MP3
    /// (`readFromDat` once per id).
    checked: Option<(u32, bool)>,
}

impl Default for FavorHost {
    fn default() -> Self {
        Self {
            favor: Favor::default(),
            widget: None,
            shot: None,
            poll: Poll::default(),
            epoch: Instant::now(),
            sound: None,
            checked: None,
        }
    }
}

/// "File ID %d is a valid sound file"'s colour (`ImVec4(0, 255, 0, 255)`).
const VALID_COLOUR: [u8; 4] = [0, 255, 0, 255];
/// …"is not"'s (`ImVec4(255, 255, 0, 255)`).
const INVALID_COLOUR: [u8; 4] = [255, 255, 0, 255];

/// The sound file check's line: `file`, valid or not.
fn sound_file_line(file: u32, valid: bool) -> (StringKey, Option<[u8; 4]>) {
    let (text, colour) = if valid {
        (EdenText::OptionsFavorSoundFileValid, VALID_COLOUR)
    } else {
        (EdenText::OptionsFavorSoundFileInvalid, INVALID_COLOUR)
    };
    (
        StringKey::Eden {
            text,
            num: Some(file),
        },
        Some(colour),
    )
}

impl FavorHost {
    /// Ms on the poll's clock.
    fn now(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// The value line of `shown`.
fn value(shown: Shown) -> FavorValue {
    match shown {
        Shown::Time { count, unit } => StringKey::nested_numbered(TIME_TEMPLATE, &[unit], count)
            .map_or_else(|| FavorValue::Plain(count.to_string()), FavorValue::Key),
        Shown::Achievements { done } => {
            FavorValue::Plain(format!("{done}/{}", eden_client::favor::MAX_ACHIEVEMENTS))
        }
    }
}

impl super::WorldUi {
    /// The chat feed's lines: the `/favor` answers; the ones the poll asked
    /// for are taken out (`OnPreUIMessage`).
    pub(super) fn favor_chat(&mut self, items: &mut Vec<ChatFeedItem>) {
        let prefs = self.options.prefs();
        let sound_on = prefs.get(PrefId::Eden(EdenPref::FavorSound)) != 0;
        let file = prefs.get(PrefId::Eden(EdenPref::FavorSoundFile));
        let host = &mut self.favor;
        let now = host.now();
        items.retain(|item| {
            let ChatFeedItem::Message(m) = item else {
                return true;
            };
            let (parsed, started) = host.favor.parse_started(&m.text.0);
            if !parsed {
                return true;
            }
            // `SetFavorActive`'s sound.
            if started && sound_on && file != 0 && host.poll.sound_allowed(now) {
                host.sound = Some(file);
            }
            !host.poll.hides(&m.text.0, now)
        });
    }

    /// `CheckFavor`: `/favor` as typed.
    fn favor_send(&mut self) {
        let now = self.favor.now();
        self.favor.poll.sent(now);
        let typed: Vec<u16> = COMMAND.encode_utf16().collect();
        if let Ok(compose::Outgoing::Send { agent, text }) =
            compose::compose(ChatTab::All, &typed, &[], self.selected)
        {
            tracing::info!("favor: /favor (CtoS 100) sent");
            self.requests.push(WorldRequest::Chat { agent, text });
        }
    }

    /// The sound to play once (`audio_frame` plays it).
    pub(super) const fn favor_sound(&mut self) -> Option<u32> {
        self.favor.sound.take()
    }

    /// `FavorTracker::Update`: the automatic `/favor` while a map is loaded;
    /// the Options' "Check Now" and "Play".
    fn favor_poll(&mut self) {
        for action in self.options.take_pressed() {
            match action {
                Action::FavorCheckNow => self.favor_send(),
                Action::FavorSoundPlay => {
                    let file = self
                        .options
                        .prefs()
                        .get(PrefId::Eden(EdenPref::FavorSoundFile));
                    self.favor.sound = (file != 0).then_some(file);
                }
                // `TextToSpeechModule`'s sign-up link (1901–1906).
                Action::TtsSignup => self.tts_signup(),
                // `BackupModule`'s buttons (`WorldUi::backup_frame`).
                a @ (Action::BackupCreate | Action::BackupBrowse) => self.backup_pressed(a),
                // The Teamspeak modules' status buttons (`WorldUi::ts_frame`).
                a @ (Action::Teamspeak3Status | Action::Teamspeak5Status) => self.ts_pressed(a),
                a @ (Action::TwitchStatus | Action::TwitchGetToken) => self.twitch_pressed(a),
                // The settings share's export picker (`eden_feeds::share_host`).
                Action::ShareExport => self.share.press(),
                Action::ShareImport => self.share.press_import(),
                Action::ShareImportToolbox => self.share.press_toolbox(),
                Action::ShareUndo => self.share.press_undo(),
                // Eden's test notification (the shell sends it).
                Action::ToastTest => self.toast_test = true,
                _ => {}
            }
        }
        let on = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::FavorAutoCheck))
            != 0;
        let loaded = self
            .name_context
            .map
            .is_some_and(|m| m != MissionMap::Loading);
        if on && loaded && self.favor.shot.is_none() {
            let now = self.favor.now();
            if self.favor.poll.due(now) {
                // `due` counted it sent.
                self.favor_send();
            }
        }
    }

    /// Each frame: the poll, then the Favor overlay.
    pub(super) fn favor_frame(&mut self, tree: &mut Tree) {
        self.favor_poll();
        let prefs = self.options.prefs();
        let on = |p| prefs.get(PrefId::Eden(p)) != 0;
        let favor_on = on(EdenPref::FavorWidget);
        let hide_none = on(EdenPref::FavorHideNone);
        let text_px = prefs.get(PrefId::Eden(EdenPref::FavorTextSize));
        let colour =
            eden_client::qol::colour::rgba(prefs.get(PrefId::Eden(EdenPref::FavorTextColour)));
        let instance = self.name_context.map.unwrap_or(super::VIEWER_MAP);
        // `FavorTracker::Draw`: hidden while loading, and with "hide" and no
        // favor.
        let favor = self.favor.shot.unwrap_or(self.favor.favor);
        let shown = self.favor.shot.is_some()
            || (favor_on
                && instance != MissionMap::Loading
                && !(hide_none && favor.minutes() == 0));
        let label = self
            .skill_host
            .data()
            .and_then(|d| d.get(SkillId(FAVOR_SKILL)).map(|r| r.name_id))
            .map(StringKey::Id);
        let view = FavorView {
            label,
            value: value(favor.shown()),
            // "Text size".
            text_px,
            // "Text color".
            colour,
        };
        match (shown, self.favor.widget.as_ref()) {
            (true, Some(w)) => w.update(tree, &view),
            (true, None) => self.favor.widget = Some(FavorWidget::open(tree, &view)),
            (false, Some(_)) => {
                if let Some(w) = self.favor.widget.take() {
                    w.close(tree);
                }
            }
            (false, None) => {}
        }
    }

    /// The Options' two favor lines (`DrawSettingsInternal`): with "Play
    /// sound on favor activation" and a file, whether the file reads as an
    /// MP3 (`:263`-`:279`, read once per id through `read`; no line
    /// without a sound engine, `None`, or while the file is on its way,
    /// `Pending`); the favor message beside "Check
    /// Now" (`:289`).
    pub(super) fn favor_lines(
        &mut self,
        tree: &mut Tree,
        read: Option<impl FnOnce(u32) -> task::Poll<Option<std::sync::Arc<[u8]>>>>,
    ) {
        let prefs = self.options.prefs();
        let sound_on = prefs.get(PrefId::Eden(EdenPref::FavorSound)) != 0;
        let file = prefs.get(PrefId::Eden(EdenPref::FavorSoundFile));
        let line = if sound_on && file != 0 {
            let valid = match self.favor.checked {
                Some((id, valid)) if id == file => Some(valid),
                // A file not in the archive is not a sound file.
                _ => match read.map(|read| read(file)) {
                    Some(task::Poll::Ready(bytes)) => {
                        let valid = bytes.is_some_and(|b| eden_client::favor::is_mp3(&b));
                        self.favor.checked = Some((file, valid));
                        Some(valid)
                    }
                    Some(task::Poll::Pending) | None => None,
                },
            };
            valid.map(|v| sound_file_line(file, v))
        } else {
            None
        };
        self.options.set_status(tree, Status::FavorSoundFile, line);
        let message = self.favor.favor.message().map(|key| (key, None));
        self.options.set_status(tree, Status::FavorMessage, message);
    }

    /// The Options shot's lines: [`SHOT_SOUND_FILE`] taken as a sound
    /// file (no archive in a shot) and [`SHOT_MINUTES`] of favor.
    pub(super) fn favor_shot_lines(&mut self, tree: &mut Tree) {
        self.favor.checked = Some((SHOT_SOUND_FILE, true));
        self.favor.favor = Favor::active(SHOT_MINUTES);
        self.favor_lines(
            tree,
            None::<fn(u32) -> task::Poll<Option<std::sync::Arc<[u8]>>>>,
        );
    }

    /// The shot page: the overlay with [`SHOT_MINUTES`] of favor.
    pub(super) fn favor_shot(&mut self, tree: &mut Tree) {
        self.favor.shot = Some(Favor::active(SHOT_MINUTES));
        self.favor_frame(tree);
        // Where the HUD's placement puts it.
        if let Some(f) = tree.find_child_by_name(tree.root(), eden_ui::game::favor::FRAME_NAME) {
            eden_ui::game::widget_place::place_default(tree, f);
        }
    }

    /// Closes the overlay (a shot page's reset).
    pub(super) fn favor_close(&mut self, tree: &mut Tree) {
        self.favor.shot = None;
        if let Some(w) = self.favor.widget.take() {
            w.close(tree);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use eden_client::agent_text::filter::MissionMap;
    use eden_client::favor::line;
    use eden_client::options::{EdenPref, PrefId};
    use eden_ui::game::favor::{FRAME_NAME, FavorValue};

    use super::super::WorldUi;
    use eden_feeds::chat_feed::ChatFeedItem;

    use crate::world_ui::test_support::plain_1280x800 as tree;
    use eden_feeds::chat_feed::link_message;

    /// `/favor`'s answer with `n` minutes (`0x101` then the one-word value).
    fn answer(n: u16) -> ChatFeedItem {
        let mut units = line::REPLY_MINUTES.to_vec();
        units.extend([0x101, 0x100_u16.saturating_add(n), 1]);
        ChatFeedItem::Message(link_message(0, &units))
    }

    /// The overlay is hidden by default; on, it shows; the chat's `/favor`
    /// answer sets its minutes. Catches the answer not reaching the tracker, or
    /// the overlay ignoring its option.
    #[test]
    fn the_favor_answer_reaches_the_overlay() {
        let mut tree = tree();
        let mut ui = WorldUi::default();
        ui.favor_frame(&mut tree);
        let root = tree.root();
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
        ui.options.set_pref(PrefId::Eden(EdenPref::FavorWidget), 1);
        ui.favor_chat(&mut vec![answer(45)]);
        ui.favor_frame(&mut tree);
        assert!(tree.find_child_by_name(root, FRAME_NAME).is_some());
        assert_eq!(ui.favor.favor.minutes(), 45);
        let view = ui.favor.widget.as_ref().unwrap().view(&mut tree).unwrap();
        assert!(matches!(view.value, FavorValue::Key(_)), "{view:?}");
        // "Hide when the world has no favor" with none.
        ui.favor.favor = eden_client::favor::Favor::default();
        ui.options
            .set_pref(PrefId::Eden(EdenPref::FavorHideNone), 1);
        ui.favor_frame(&mut tree);
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
    }

    /// The sound file is checked only with its box on, once per id, an MP3
    /// valid and anything else (or no file) not; no engine checks nothing.
    /// A file on its way is asked for again and says nothing yet.
    /// Catches a read every frame, a check with the box off, a missing file
    /// read as valid, or a file on its way called no sound file.
    #[test]
    fn the_sound_file_is_checked_once_per_id() {
        use std::cell::Cell;
        use std::sync::Arc;
        use std::task::Poll;
        let mut tree = tree();
        let mut ui = WorldUi::default();
        let reads = Cell::new(0);
        let read = |bytes: Option<&'static [u8]>| {
            let reads = &reads;
            Some(move |_| {
                reads.set(reads.get() + 1);
                Poll::Ready(bytes.map(Arc::<[u8]>::from))
            })
        };
        let mp3: &'static [u8] = &[0xFF, 0xFB, 0x90, 0];
        ui.favor_lines(&mut tree, read(Some(mp3)));
        assert_eq!((reads.get(), ui.favor.checked), (0, None), "box off");
        ui.options.set_pref(PrefId::Eden(EdenPref::FavorSound), 1);
        ui.favor_lines(&mut tree, None::<fn(u32) -> Poll<Option<Arc<[u8]>>>>);
        assert_eq!(ui.favor.checked, None, "no engine");
        ui.favor_lines(&mut tree, Some(|_| Poll::Pending));
        assert_eq!(ui.favor.checked, None, "on its way");
        ui.favor_lines(&mut tree, read(Some(mp3)));
        ui.favor_lines(&mut tree, read(Some(mp3)));
        let file = eden_client::favor::DEFAULT_SOUND_FILE;
        assert_eq!((reads.get(), ui.favor.checked), (1, Some((file, true))));
        ui.options
            .set_pref(PrefId::Eden(EdenPref::FavorSoundFile), 7);
        ui.favor_lines(&mut tree, read(None));
        assert_eq!((reads.get(), ui.favor.checked), (2, Some((7, false))));
        ui.options
            .set_pref(PrefId::Eden(EdenPref::FavorSoundFile), 8);
        ui.favor_lines(&mut tree, read(Some(b"ffna")));
        assert_eq!(ui.favor.checked, Some((8, false)));
    }

    fn chats(ui: &mut WorldUi) -> usize {
        ui.take_requests()
            .into_iter()
            .filter(|r| matches!(r, eden_feeds::world_request::WorldRequest::Chat { .. }))
            .count()
    }

    /// "Enable Favor Tracking" (on by default) sends `/favor` once a map is
    /// loaded, not again within 30 s; its answer is taken out of the chat;
    /// favor starting queues the sound with its box on. Catches a send offline
    /// or every frame, the answer left in the chat, or no sound.
    #[test]
    fn tracking_sends_favor_and_hides_the_answer() {
        let mut tree = tree();
        let mut ui = WorldUi::default();
        ui.favor_frame(&mut tree);
        assert_eq!(chats(&mut ui), 0, "no map: nothing sent");
        ui.name_context.map = Some(MissionMap::Outpost);
        ui.favor_frame(&mut tree);
        assert_eq!(chats(&mut ui), 1);
        ui.favor_frame(&mut tree);
        assert_eq!(chats(&mut ui), 0);
        ui.options.set_pref(PrefId::Eden(EdenPref::FavorSound), 1);
        // The sound waits 3 s after the first loaded frame: a poll with
        // only a send pending.
        ui.favor.poll = eden_client::favor::Poll::default();
        let now = ui.favor.now();
        ui.favor.poll.sent(now);
        let mut lines = vec![answer(45)];
        ui.favor_chat(&mut lines);
        assert!(lines.is_empty(), "the requested answer is hidden");
        assert_eq!(ui.favor.favor.minutes(), 45);
        assert_eq!(
            ui.favor_sound(),
            Some(eden_client::favor::DEFAULT_SOUND_FILE)
        );
        // A typed `/favor`'s answer (no send pending) stays.
        let mut lines = vec![answer(44)];
        ui.favor_chat(&mut lines);
        assert_eq!(lines.len(), 1);
        assert_eq!(ui.favor_sound(), None, "favor already ran");
        // Off: nothing sent.
        ui.options
            .set_pref(PrefId::Eden(EdenPref::FavorAutoCheck), 0);
        ui.favor.poll = eden_client::favor::Poll::default();
        ui.favor_frame(&mut tree);
        assert_eq!(chats(&mut ui), 0);
    }
}

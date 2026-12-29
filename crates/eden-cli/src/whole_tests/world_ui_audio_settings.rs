//! From `world_ui/audio_settings.rs`.

#![allow(clippy::expect_used, reason = "a test")]

use eden_client::options::{EdenPref, PrefId};
use eden_ui::game::audio_window::AudioAction;
use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};

use crate::world_ui::WorldUi;

fn tree() -> Tree {
    let res = eden_ui::game::test_support::resources();
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [1280, 800],
    ))
}

/// A device that plays nothing and counts the voices it was asked for.
struct Voices(std::rc::Rc<std::cell::Cell<u64>>);

impl eden_audio::SoundDevice for Voices {
    fn name(&self) -> &'static str {
        "voices"
    }
    fn is_null(&self) -> bool {
        false
    }
    fn play(
        &mut self,
        _: &eden_audio::SoundData,
        _: &eden_audio::VoiceStart,
    ) -> Option<eden_audio::VoiceId> {
        self.0.set(self.0.get().saturating_add(1));
        Some(eden_audio::VoiceId(self.0.get()))
    }
    fn is_playing(&self, _: eden_audio::VoiceId) -> bool {
        true
    }
    fn stop(&mut self, _: eden_audio::VoiceId) {}
    fn update_volume(&mut self, _: eden_audio::VoiceId, _: i32) {}
    fn update_frequency(&mut self, _: eden_audio::VoiceId, _: f32) {}
    fn update_panning(&mut self, _: eden_audio::VoiceId, _: f32) {}
    fn update(&mut self) {}
}

/// The test's blocked file.
const BLOCKED: u32 = 5;

/// An archive of [`BLOCKED`] only: twenty silent MPEG-1 Layer III frames.
struct OneFile;

impl eden_audio::SoundFiles for OneFile {
    fn read(&mut self, file_id: u32) -> std::task::Poll<Option<std::sync::Arc<[u8]>>> {
        std::task::Poll::Ready((file_id == BLOCKED).then(|| {
            let mut bytes = Vec::new();
            for _ in 0..20 {
                bytes.extend_from_slice(&[0xFF, 0xFB, 0x90, 0xC0]);
                bytes.extend_from_slice(&[0; 413]);
            }
            std::sync::Arc::from(bytes)
        }))
    }
}

/// A real press and release on the Blocked list's Play of a blocked file
/// goes through the world's notifies to the engine's preview and starts a
/// voice (the blocked list does not refuse it); the row shows Stop.
/// Fails when the blocked list refuses the preview.
#[test]
fn the_blocked_lists_play_starts_a_voice() {
    use crate::ui_demo::Content;
    let started = std::rc::Rc::new(std::cell::Cell::new(0));
    let engine = eden_audio::SoundEngine::new(
        Box::new(Voices(std::rc::Rc::clone(&started))),
        Box::new(OneFile),
    );
    let audio = crate::audio::Audio::over(engine);
    let mut res = eden_ui::game::test_support::resources();
    let mut tree = tree();
    let mut ui = WorldUi::default();
    ui.audio_settings.blocked = Some([BLOCKED].into());
    ui.audio_settings.push = true;
    ui.options.set_pref(PrefId::Eden(EdenPref::AudioWindow), 1);
    ui.audio_frame(&mut tree, Some(&*audio));
    let w = ui.audio_settings.window.as_ref().expect("open");
    let play = w.play_of(BLOCKED).expect("the blocked row");
    let r = tree.scale().to_device(tree.abs_rect(play).expect("placed"));
    let at = [r.x + r.w * 0.5, r.y + r.h * 0.5];
    for pressed in [true, false] {
        for n in tree.input(eden_ui::game::GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed,
        }) {
            ui.on_notify(&mut tree, &mut res, n);
        }
    }
    assert_eq!(
        ui.audio_settings.actions,
        [AudioAction::Play(BLOCKED)],
        "clicked"
    );
    ui.audio_frame(&mut tree, Some(&*audio));
    // The frames' sound updates while its decode finishes.
    for _ in 0..200 {
        audio.borrow_mut().update(true);
        if started.get() > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(started.get(), 1, "a voice started");
    assert_eq!(ui.audio_settings.view().playing, Some(BLOCKED));
}

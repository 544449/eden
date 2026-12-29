//! The map-load globals, offline (no device, no files).

use std::sync::Arc;
use std::task::Poll;

use eden_assets::sound::category::token_hash;

use super::{EVENT_BATTLE, EVENT_DANCE, EVENT_EXPLORE, MUSIC_CUE_COUNT, MusicDirector};
use crate::{NullDevice, SoundEngine, SoundFiles};

/// An empty archive.
struct NoFiles;

impl SoundFiles for NoFiles {
    fn read(&mut self, _file_id: u32) -> Poll<Option<Arc<[u8]>>> {
        Poll::Ready(None)
    }
}

/// **A MAP LOAD SETS THE MISSION AND THE EVENT THE DIRECTOR SCRIPTS READ**:
/// `mission` = the mission id; `eventid` 1 on a mission map kind 0 instance (an
/// outpost), else 0, whatever it was before (a battle's 2); `evtparm` 0.
/// Catches the event inverted, the parameter kept, or the mission not written.
#[test]
fn a_map_load_sets_the_mission_and_the_instance_event() {
    let mut engine = SoundEngine::new(Box::new(NullDevice), Box::new(NoFiles));
    let (mission, event, param) = (
        token_hash("mission"),
        token_hash("eventid"),
        token_hash("evtparm"),
    );
    engine.set_event(EVENT_BATTLE, 77);
    MusicDirector::map_load(&mut engine, 248, 0);
    assert_eq!(engine.global(mission), 248);
    assert_eq!(engine.global(event).cast_unsigned(), EVENT_DANCE);
    assert_eq!(engine.global(param), 0);
    MusicDirector::map_load(&mut engine, 72, 1);
    assert_eq!(engine.global(mission), 72);
    assert_eq!(engine.global(event).cast_unsigned(), EVENT_EXPLORE);
}

/// **A cue at or past the bound is ignored even when the table has the row**;
/// the last cue below it sets its row's event.
#[test]
fn a_music_cue_at_or_past_the_bound_is_ignored() {
    let mut engine = SoundEngine::new(Box::new(NullDevice), Box::new(NoFiles));
    let event = token_hash("eventid");
    let mut director = MusicDirector::default();
    let rows = MUSIC_CUE_COUNT + 2;
    director.set_cues(
        (0..rows)
            .map(|i| (u32::try_from(i).unwrap_or(0) + 10, 0))
            .collect(),
    );
    let last = i32::try_from(MUSIC_CUE_COUNT).unwrap_or(0) - 1;
    director.music_cue(&mut engine, last);
    assert_eq!(engine.global(event), last + 10);
    director.music_cue(&mut engine, last + 1);
    assert_eq!(engine.global(event), last + 10, "past the bound: unchanged");
    assert_eq!(MUSIC_CUE_COUNT, 23);
}

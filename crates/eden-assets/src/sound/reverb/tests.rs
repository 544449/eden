//! The reverb preset file's rules, on made-up INI text.

#![allow(clippy::float_cmp, reason = "values parsed from literals")]

use super::{Reverb, ReverbTable};

/// **A PRESET'S INDEX IS ITS SECTION'S PLACE; AN ABSENT KEY KEEPS THE CLIENT'S
/// DEFAULT** -- sections in file order (comments, blank lines, CRLF and a key
/// before the first section skipped), millibel keys as integers, pans as three
/// comma-separated floats, a malformed value and an unknown key ignored. Fails
/// on: Presets keyed by name or sorted, a default other than the client's, or a
/// pan read as one value.
#[test]
fn a_presets_index_is_its_sections_place_and_absent_keys_keep_the_default() {
    let text = b"; header\r\nRoomEffect=5\r\n[Quiet]\r\nRoomEffect=-10000\r\n\
        RoomEffectHF=-10000\r\nDecayTime=nope\r\nShininess=3\r\n\r\n; Index = 1\r\n\
        [Hall]\r\nRoomEffect=-700\r\nDecayTime=3.25\r\nReflectionsPan=0.5, -0.25,1\r\n\
        ReverbPan=0.0,0.0\r\nEnvironmentDiffusion=0.810\r\n[Last";
    let table = ReverbTable::parse(text);
    assert_eq!(table.len(), 2, "the unterminated section line is not one");
    assert_eq!(
        (table.name(0), table.name(1)),
        (Some("Quiet"), Some("Hall"))
    );
    let quiet = table.get(0).expect("preset 0");
    assert_eq!((quiet.room, quiet.room_hf), (-10_000, -10_000));
    assert_eq!(
        quiet.decay_time, 1.49,
        "a malformed value keeps the default"
    );
    assert_eq!(
        Reverb {
            room: -10_000,
            room_hf: -10_000,
            ..Reverb::DEFAULT
        },
        *quiet
    );
    let hall = table.get(1).expect("preset 1");
    assert_eq!((hall.room, hall.decay_time), (-700, 3.25));
    assert_eq!(hall.reflections_pan, [0.5, -0.25, 1.0]);
    assert_eq!(
        hall.reverb_pan,
        [0.0, 0.0, 0.0],
        "the third keeps its default"
    );
    assert_eq!(hall.diffusion, 0.81);
    assert_eq!(hall.reverb, 200);
    assert!(table.get(2).is_none());
    assert!(ReverbTable::parse(b"").is_empty());
}

/// **THE LISTENER CLAMP** -- every field into the client's range: mB to
/// `-10000..=0` (reflections to 1000, reverb to 2000), decay to `0.1..=20.1`,
/// echo time to `0.075..=0.25`, modulation time to `0.04..=4`, air absorption
/// to `-100..=0`. Fails on: EAX's documented ranges in place of the client's
/// (decay 20.0, reverb delay 0.1).
#[test]
fn the_listener_clamp_is_the_clients() {
    let wild = Reverb {
        room: 50,
        room_hf: -20_000,
        reflections: 5000,
        reverb: 5000,
        decay_time: 99.0,
        echo_time: 0.0,
        modulation_time: 9.0,
        reverb_delay: 0.5,
        reverb_pan: [2.0, -2.0, 0.5],
        air_absorption_hf: -500.0,
        ..Reverb::DEFAULT
    }
    .clamped();
    assert_eq!((wild.room, wild.room_hf), (0, -10_000));
    assert_eq!((wild.reflections, wild.reverb), (1000, 2000));
    assert_eq!(wild.decay_time, 20.1);
    assert_eq!((wild.echo_time, wild.modulation_time), (0.075, 4.0));
    assert_eq!(wild.reverb_delay, 0.5);
    assert_eq!(wild.reverb_pan, [1.0, -1.0, 0.5]);
    assert_eq!(wild.air_absorption_hf, -100.0);
    assert_eq!(Reverb::DEFAULT.clamped(), Reverb::DEFAULT);
}

//! The listener reverb presets: `EAXSettings.ini`, the table a sound script's
//! `SET_EAX_PRESET` indexes.
//!
//! - **The file** is `.dat` file id [`REVERB_FILE_ID`] (175191), a plain ASCII
//!   INI the download-complete hook hands the reverb init (the file next to
//!   `CategorySettings.ini`). Each `[section]` is one preset; **its index is
//!   its position in the file** (the retail file numbers them in comments,
//!   `; Index = 0` = `[No Effect]`). Read with the profile reader and the keys
//!   below, each with the client's default when absent.
//! - **The keys** (the client's read order and defaults): `RoomEffect`
//!   -1000, `RoomEffectHF` -100, `RoomEffectLF` 0, `RoomRolloffFactor` 0.0,
//!   `DecayTime` 1.49, `DecayHFRatio` 0.83, `DecayLFRatio` 1.0, `Reflections`
//!   -2602, `ReflectionsDelay` 0.007, `ReflectionsPan` (0, 0, 0), `EchoTime`
//!   0.25, `EchoDepth` 0, `ModulationTime` 0.25, `ModulationDepth` 0,
//!   `Reverb` 200, `ReverbDelay` 0.011, `ReverbPan` (1, 0, 0),
//!   `EnvironmentDiffusion` 0.0, `AirAbsorptionHF` -5.0. The millibel keys
//!   are integers, the rest floats; a pan's three values are comma separated.
//!   These defaults are also the listener the sound system installs with EAX
//!   on ([`Reverb::DEFAULT`]).
//!
//! # The three parser questions
//!
//! - **Minimum valid input**: zero bytes, a table with no presets.
//! - **Maximum allocation**: one preset per `[section]` line, at most
//!   `len / 3` (`[a]` plus a line break); a section name is a copy of its line.
//! - **Truncation / unknown version / invalid offset**: no version or offset.
//!   A truncated file is read up to its last complete line; a line that is
//!   not a section, a comment or `key=value`, a key before the first section
//!   and a value that does not parse are skipped (the key keeps its default:
//!   assumed to be the profile reader's fallback on a malformed value).

/// The `.dat` file id of `EAXSettings.ini` (the download-complete hook
/// passes it to the reverb init).
pub const REVERB_FILE_ID: u32 = 175_191;

/// One listener reverb: a preset, or the blend in force. The fields in the
/// client's order (a pan is three floats).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reverb {
    /// `RoomEffect`, mB.
    pub room: i32,
    /// `RoomEffectHF`, mB.
    pub room_hf: i32,
    /// `RoomEffectLF`, mB.
    pub room_lf: i32,
    /// `RoomRolloffFactor`.
    pub room_rolloff: f32,
    /// `DecayTime`, s.
    pub decay_time: f32,
    /// `DecayHFRatio`.
    pub decay_hf_ratio: f32,
    /// `DecayLFRatio`.
    pub decay_lf_ratio: f32,
    /// `Reflections`, mB.
    pub reflections: i32,
    /// `ReflectionsDelay`, s.
    pub reflections_delay: f32,
    /// `ReflectionsPan`.
    pub reflections_pan: [f32; 3],
    /// `EchoTime`, s.
    pub echo_time: f32,
    /// `EchoDepth`.
    pub echo_depth: f32,
    /// `ModulationTime`, s.
    pub modulation_time: f32,
    /// `ModulationDepth`.
    pub modulation_depth: f32,
    /// `Reverb`, mB.
    pub reverb: i32,
    /// `ReverbDelay`, s.
    pub reverb_delay: f32,
    /// `ReverbPan`.
    pub reverb_pan: [f32; 3],
    /// `EnvironmentDiffusion`.
    pub diffusion: f32,
    /// `AirAbsorptionHF`, mB per metre.
    pub air_absorption_hf: f32,
}

impl Reverb {
    /// Every key at its default: a key the file leaves out, and the listener
    /// installed with EAX on before any script sets a preset.
    pub const DEFAULT: Self = Self {
        room: -1000,
        room_hf: -100,
        room_lf: 0,
        room_rolloff: 0.0,
        decay_time: 1.49,
        decay_hf_ratio: 0.83,
        decay_lf_ratio: 1.0,
        reflections: -2602,
        reflections_delay: 0.007,
        reflections_pan: [0.0; 3],
        echo_time: 0.25,
        echo_depth: 0.0,
        modulation_time: 0.25,
        modulation_depth: 0.0,
        reverb: 200,
        reverb_delay: 0.011,
        reverb_pan: [1.0, 0.0, 0.0],
        diffusion: 0.0,
        air_absorption_hf: -5.0,
    };

    /// The listener with EAX off: [`Self::DEFAULT`] with the room at -10000
    /// mB (silent) and its LF at 0.
    pub const OFF: Self = Self {
        room: -10_000,
        room_lf: 0,
        ..Self::DEFAULT
    };

    /// Every field into the client's range (the listener clamp): mB fields
    /// `-10000..=0` (`Reflections` to 1000, `Reverb` to 2000), the rolloff
    /// `0..=10`, decay `0.1..=20.1`, its ratios `0.1..=2`, reflections delay
    /// `0..=0.3`, pans `-1..=1`, echo time `0.075..=0.25`, modulation time
    /// `0.04..=4`, depths and diffusion `0..=1`, reverb delay `0..=1`, air
    /// absorption `-100..=0`. A NaN float stays NaN.
    #[must_use]
    pub fn clamped(mut self) -> Self {
        let mb = |v: i32, max: i32| v.clamp(-10_000, max);
        self.room = mb(self.room, 0);
        self.room_hf = mb(self.room_hf, 0);
        self.room_lf = mb(self.room_lf, 0);
        self.reflections = mb(self.reflections, 1000);
        self.reverb = mb(self.reverb, 2000);
        let f = |v: f32, lo: f32, hi: f32| v.clamp(lo, hi);
        self.room_rolloff = f(self.room_rolloff, 0.0, 10.0);
        self.decay_time = f(self.decay_time, 0.1, 20.1);
        self.decay_hf_ratio = f(self.decay_hf_ratio, 0.1, 2.0);
        self.decay_lf_ratio = f(self.decay_lf_ratio, 0.1, 2.0);
        self.reflections_delay = f(self.reflections_delay, 0.0, 0.3);
        self.reflections_pan = self.reflections_pan.map(|v| f(v, -1.0, 1.0));
        self.echo_time = f(self.echo_time, 0.075, 0.25);
        self.echo_depth = f(self.echo_depth, 0.0, 1.0);
        self.modulation_time = f(self.modulation_time, 0.04, 4.0);
        self.modulation_depth = f(self.modulation_depth, 0.0, 1.0);
        self.reverb_delay = f(self.reverb_delay, 0.0, 1.0);
        self.reverb_pan = self.reverb_pan.map(|v| f(v, -1.0, 1.0));
        self.diffusion = f(self.diffusion, 0.0, 1.0);
        self.air_absorption_hf = f(self.air_absorption_hf, -100.0, 0.0);
        self
    }
}

impl Default for Reverb {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The parsed file: presets in file order, a preset's index its position.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ReverbTable {
    presets: Vec<(String, Reverb)>,
}

impl ReverbTable {
    /// Reads `EAXSettings.ini`. Infallible: see the module docs.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        let mut presets: Vec<(String, Reverb)> = Vec::new();
        for raw in bytes.split(|&b| b == b'\n') {
            let line = raw.trim_ascii();
            if line.is_empty() || line.first() == Some(&b';') {
                continue;
            }
            if let Some(name) = line.strip_prefix(b"[").and_then(|l| l.strip_suffix(b"]")) {
                let name = String::from_utf8_lossy(name.trim_ascii()).into_owned();
                presets.push((name, Reverb::DEFAULT));
                continue;
            }
            let (Some((_, preset)), Some(eq)) =
                (presets.last_mut(), line.iter().position(|&b| b == b'='))
            else {
                continue;
            };
            let key = line.get(..eq).unwrap_or_default().trim_ascii();
            let value = std::str::from_utf8(line.get(eq.saturating_add(1)..).unwrap_or_default())
                .unwrap_or_default()
                .trim();
            set_key(preset, key, value);
        }
        Self { presets }
    }

    /// Preset `index` (the operand of `SET_EAX_PRESET`).
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&Reverb> {
        self.presets.get(index).map(|(_, r)| r)
    }

    /// Preset `index`'s section name.
    #[must_use]
    pub fn name(&self, index: usize) -> Option<&str> {
        self.presets.get(index).map(|(n, _)| n.as_str())
    }

    /// How many presets were read.
    #[must_use]
    pub fn len(&self) -> usize {
        self.presets.len()
    }

    /// Whether no preset was read.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.presets.is_empty()
    }
}

/// One `key=value` onto `preset`; an unknown key or a value that does not
/// parse leaves it as it is.
fn set_key(preset: &mut Reverb, key: &[u8], value: &str) {
    let int = |slot: &mut i32| {
        if let Ok(v) = value.parse::<i32>() {
            *slot = v;
        }
    };
    let float = |slot: &mut f32| {
        if let Ok(v) = value.parse::<f32>() {
            *slot = v;
        }
    };
    let pan = |slot: &mut [f32; 3]| {
        for (v, part) in slot.iter_mut().zip(value.split(',')) {
            if let Ok(p) = part.trim().parse::<f32>() {
                *v = p;
            }
        }
    };
    match key {
        b"RoomEffect" => int(&mut preset.room),
        b"RoomEffectHF" => int(&mut preset.room_hf),
        b"RoomEffectLF" => int(&mut preset.room_lf),
        b"RoomRolloffFactor" => float(&mut preset.room_rolloff),
        b"DecayTime" => float(&mut preset.decay_time),
        b"DecayHFRatio" => float(&mut preset.decay_hf_ratio),
        b"DecayLFRatio" => float(&mut preset.decay_lf_ratio),
        b"Reflections" => int(&mut preset.reflections),
        b"ReflectionsDelay" => float(&mut preset.reflections_delay),
        b"ReflectionsPan" => pan(&mut preset.reflections_pan),
        b"EchoTime" => float(&mut preset.echo_time),
        b"EchoDepth" => float(&mut preset.echo_depth),
        b"ModulationTime" => float(&mut preset.modulation_time),
        b"ModulationDepth" => float(&mut preset.modulation_depth),
        b"Reverb" => int(&mut preset.reverb),
        b"ReverbDelay" => float(&mut preset.reverb_delay),
        b"ReverbPan" => pan(&mut preset.reverb_pan),
        b"EnvironmentDiffusion" => float(&mut preset.diffusion),
        b"AirAbsorptionHF" => float(&mut preset.air_absorption_hf),
        _ => {}
    }
}

#[cfg(test)]
mod tests;

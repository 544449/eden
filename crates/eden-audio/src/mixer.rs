//! The mixer: five buses, a master scale with ducking, focus mute, and the
//! millibel arithmetic every voice's volume goes through.
//! The buses, the arithmetic, the defaults, the focus rule and the curve are the
//! client's.
//!
//! - **Everything is millibels and additive** (the client's volume
//!   computation): per-sound volume + the second term + the bus +
//!   the bus's master/duck scale + the category's INI `Volume`, capped at 0
//!   and floored at −10000.
//! - **The curve** is `int(2000·log10(v))`, −10000 below 0.01,
//!   truncated toward zero.
//! - **The master** is not a bus: it scales all five bus volume scales, each
//!   of which ramps toward a duck target that a scale-volume call `(type, scale,
//!   ms)` sets. Eden ramps the factor linearly over `ms` (assumed: the client's
//!   ramp curve is not known).
//! - **Focus**: unfocused and "play in background" off → every voice is
//!   −10000.
//!
//! Eden-original code over the client's rules.

/// The quietest volume: −100 dB, the `DirectSound` floor.
pub const MIN_MILLIBELS: i32 = -10_000;

/// The sound-type count.
pub const SOUND_TYPES: usize = 5;

/// The sound type. The low nibble of a voice's flags.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SoundType {
    /// 0: ambience (`VolBackground`).
    Background = 0,
    /// 1: effects (`VolEffect`).
    Effects = 1,
    /// 2: interface (`VolUi`).
    Ui = 2,
    /// 3: music (`VolMusic`).
    Music = 3,
    /// 4: dialog (`VolDialog`).
    Dialog = 4,
}

impl SoundType {
    /// All five, in sound-type order.
    pub const ALL: [Self; SOUND_TYPES] = [
        Self::Background,
        Self::Effects,
        Self::Ui,
        Self::Music,
        Self::Dialog,
    ];

    /// The type a flag word's low nibble names; an out-of-range nibble reads
    /// as `Background` (Eden's; the client indexes its volume table unchecked).
    #[must_use]
    pub const fn from_flags(flags: u32) -> Self {
        match flags & 0xF {
            1 => Self::Effects,
            2 => Self::Ui,
            3 => Self::Music,
            4 => Self::Dialog,
            _ => Self::Background,
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// The client's volume-range-to-millibels curve: `v` clamped to
/// `0..=1`, −10000 below 0.01, else `int(2000·log10(v))` truncated toward
/// zero.
#[must_use]
pub fn range_to_millibels(v: f32) -> i32 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    if v < 0.01 {
        return MIN_MILLIBELS;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "2000·log10 of 0.01..=1 is -4000..=0"
    )]
    let mb = (2000.0 * f64::from(v).log10()).trunc() as i32;
    mb.clamp(MIN_MILLIBELS, 0)
}

/// The client's millibels-to-volume conversion `(mB)`: the inverse, `10^(mB/2000)`.
#[must_use]
pub fn millibels_to_range(millibels: i32) -> f32 {
    crate::device::millibels_to_gain(millibels)
}

/// `[MIN_MILLIBELS, 0]`.
#[must_use]
pub const fn clamp_millibels(millibels: i32) -> i32 {
    if millibels > 0 {
        0
    } else if millibels <= MIN_MILLIBELS {
        MIN_MILLIBELS
    } else {
        millibels
    }
}

/// One bus's volume scale: master × duck factor, as millibels. The reverb's
/// global occlusion cap is one too (`crate::reverb`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct VolumeScale {
    master: f32,
    from: f32,
    target: f32,
    start_ms: u32,
    duration_ms: u32,
    factor: f32,
}

impl VolumeScale {
    pub(crate) const fn new() -> Self {
        Self {
            master: 1.0,
            from: 1.0,
            target: 1.0,
            start_ms: 0,
            duration_ms: 0,
            factor: 1.0,
        }
    }

    pub(crate) fn scale_to(&mut self, target: f32, ms: u32, now: u32) {
        self.from = self.factor;
        self.target = target.clamp(0.0, 1.0);
        self.start_ms = now;
        self.duration_ms = ms;
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "a ramp time in ms is far below 2^24"
    )]
    pub(crate) fn update(&mut self, now: u32) {
        let elapsed = now.wrapping_sub(self.start_ms);
        self.factor = if self.duration_ms == 0 || elapsed >= self.duration_ms {
            self.target
        } else {
            let t = elapsed as f32 / self.duration_ms as f32;
            self.from + (self.target - self.from) * t
        };
    }

    pub(crate) fn millibels(&self) -> i32 {
        range_to_millibels(self.factor * self.master)
    }
}

/// The five buses, their scales, and focus. See the module docs.
#[derive(Clone, Debug)]
pub struct Mixer {
    /// The volume per sound type, millibels.
    volume: [i32; SOUND_TYPES],
    scales: [VolumeScale; SOUND_TYPES],
    foreground: bool,
    global_focus: bool,
}

/// The client's default type volume, 0.8.
pub const DEFAULT_TYPE_VOLUME: f32 = 0.8;

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

impl Mixer {
    /// The client's defaults: every bus at 0.8, master 1, global focus off,
    /// foreground.
    #[must_use]
    pub fn new() -> Self {
        Self {
            volume: [range_to_millibels(DEFAULT_TYPE_VOLUME); SOUND_TYPES],
            scales: [VolumeScale::new(); SOUND_TYPES],
            foreground: true,
            global_focus: false,
        }
    }

    /// Sets a type's volume: `v` clamped to `0..=1` and stored as mB.
    pub fn set_volume(&mut self, ty: SoundType, v: f32) {
        if let Some(slot) = self.volume.get_mut(ty.index()) {
            *slot = range_to_millibels(v);
        }
    }

    /// Sets the master of all five scales.
    pub fn set_master(&mut self, v: f32) {
        let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        for scale in &mut self.scales {
            scale.master = v;
        }
    }

    /// Ramps the bus's duck factor to `scale` over `ms`.
    pub fn scale_volume(&mut self, ty: SoundType, scale: f32, ms: u32, now: u32) {
        if let Some(s) = self.scales.get_mut(ty.index()) {
            s.scale_to(scale, ms, now);
        }
    }

    /// Every bus's volume-scale update (sound update step 10).
    pub fn update(&mut self, now: u32) {
        for scale in &mut self.scales {
            scale.update(now);
        }
    }

    /// The window came to the foreground.
    pub const fn set_foreground(&mut self, foreground: bool) {
        self.foreground = foreground;
    }

    /// The stored global-focus pref, "play while in
    /// the background".
    pub const fn set_global_focus(&mut self, on: bool) {
        self.global_focus = on;
    }

    /// Whether every voice is muted for focus.
    #[must_use]
    pub const fn muted(&self) -> bool {
        !self.foreground && !self.global_focus
    }

    /// A type's volume: its bus volume plus its scale.
    #[must_use]
    pub fn type_volume(&self, ty: SoundType) -> i32 {
        let base = self
            .volume
            .get(ty.index())
            .copied()
            .unwrap_or(MIN_MILLIBELS);
        let scale = self
            .scales
            .get(ty.index())
            .map_or(MIN_MILLIBELS, VolumeScale::millibels);
        base.saturating_add(scale)
    }

    /// The client's volume computation from a play info:
    /// `volume + extra + bus`, plus the category's volume when the flags carry
    /// `0x40000`; capped at 0, floored at −10000; −10000 when muted for focus.
    #[must_use]
    pub fn compute(&self, flags: u32, volume: i32, extra: i32, category: Option<i32>) -> i32 {
        if self.muted() {
            return MIN_MILLIBELS;
        }
        let mut v = volume
            .saturating_add(extra)
            .saturating_add(self.type_volume(SoundType::from_flags(flags)));
        if flags & crate::flags::CATEGORY_VALID != 0
            && let Some(c) = category
        {
            v = v.saturating_add(c);
        }
        clamp_millibels(v)
    }
}

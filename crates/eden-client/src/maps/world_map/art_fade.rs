//! The tags' art cross-fade. **OURS**: when a tag's
//! drawn art changes while the map is open and no zoom runs (a hard-mode
//! toggle, a completion or medal, any other change of its layer list), the
//! old layers fade out while the new ones fade in over the zoom's short fade
//! (`FADE_SHORT`, 0.08 s). The client swaps the art at once; a zoom's own style
//! switch stays the client's tag fade (`super::zoom`). Hover frames never fade:
//! the compared art is [`TagDraw::art`]. The client swaps at once; Eden always
//! fades.

use std::collections::BTreeMap;

use super::draw::TagDraw;
use super::icons::ImageToken;
use super::zoom::FADE_SHORT;

/// One tag's running cross-fade.
#[derive(Clone, Debug, PartialEq)]
struct Running {
    /// The art before the change, drawn fading out.
    old: Vec<ImageToken>,
    elapsed: f32,
}

/// Every tag's last seen art and its running cross-fade, by mission.
#[derive(Clone, Debug, Default)]
pub struct ArtFades {
    seen: BTreeMap<u32, Vec<ImageToken>>,
    running: BTreeMap<u32, Running>,
}

impl ArtFades {
    /// The cross-fade's length, seconds.
    pub const SECONDS: f32 = FADE_SHORT;

    /// One frame: the running fades advance `dt`, finished ones end; then
    /// each tag's art is compared with the last seen. A changed art starts
    /// a fade from the old, unless `zooming` (the zoom fades the tags
    /// itself) or the tag is new. A tag that is gone is forgotten.
    pub fn update(&mut self, tags: &[TagDraw], zooming: bool, dt: f32) {
        self.running.retain(|_, r| {
            r.elapsed += dt;
            r.elapsed < Self::SECONDS
        });
        self.seen
            .retain(|m, _| tags.iter().any(|t| t.mission == *m));
        self.running
            .retain(|m, _| tags.iter().any(|t| t.mission == *m));
        for tag in tags {
            match self.seen.get_mut(&tag.mission) {
                Some(seen) if *seen != tag.art => {
                    let old = std::mem::replace(seen, tag.art.clone());
                    if zooming {
                        self.running.remove(&tag.mission);
                    } else {
                        self.running
                            .insert(tag.mission, Running { old, elapsed: 0.0 });
                    }
                }
                Some(_) => {}
                None => {
                    self.seen.insert(tag.mission, tag.art.clone());
                }
            }
        }
    }

    /// `mission`'s new layers' opacity factor: `t / 0.08` while it fades,
    /// else 1.
    #[must_use]
    pub fn new_factor(&self, mission: u32) -> f32 {
        self.running
            .get(&mission)
            .map_or(1.0, |r| (r.elapsed / Self::SECONDS).clamp(0.0, 1.0))
    }

    /// `mission`'s old layers and their opacity factor `1 − t / 0.08`,
    /// while it fades.
    #[must_use]
    pub fn old_layers(&self, mission: u32) -> Option<(&[ImageToken], f32)> {
        let r = self.running.get(&mission)?;
        Some((&r.old, 1.0 - (r.elapsed / Self::SECONDS).clamp(0.0, 1.0)))
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exact fractions of the fade")]
mod tests {
    use super::*;

    fn token(list: u32) -> ImageToken {
        ImageToken {
            list,
            frame: 0,
            blink: false,
            tint: None,
        }
    }

    fn tag(mission: u32, art: &[u32], hover: bool) -> TagDraw {
        let art: Vec<ImageToken> = art.iter().map(|&l| token(l)).collect();
        TagDraw {
            mission,
            frame: [0.0; 4],
            layers: art
                .iter()
                .map(|t| ImageToken {
                    frame: u32::from(hover),
                    ..*t
                })
                .collect(),
            art,
            enabled: true,
            hittable: true,
            label: None,
            tip: None,
        }
    }

    /// A tag whose layer list changes (a hard-mode toggle: shield 7 →
    /// helmet 50) cross-fades over 0.08 s: the old at `1 − t`, the new at
    /// `t`. Fails when no fade starts.
    #[test]
    fn a_layer_list_change_starts_a_cross_fade() {
        let mut f = ArtFades::default();
        f.update(&[tag(3, &[7], false)], false, 0.0);
        assert_eq!(f.new_factor(3), 1.0);
        f.update(&[tag(3, &[50], false)], false, 0.0);
        let (old, k) = f.old_layers(3).expect("fading");
        assert_eq!((old, k), (&[token(7)][..], 1.0));
        assert_eq!(f.new_factor(3), 0.0);
        f.update(&[tag(3, &[50], false)], false, 0.04);
        assert!((f.new_factor(3) - 0.5).abs() < 1e-6);
        f.update(&[tag(3, &[50], false)], false, 0.04);
        assert!(f.old_layers(3).is_none(), "ended at 0.08 s");
        assert_eq!(f.new_factor(3), 1.0);
    }

    /// An unchanged tag never fades, nor does a hover (frame) change or a
    /// new tag. Fails when `layers` are compared instead of `art`.
    #[test]
    fn an_unchanged_tag_never_fades() {
        let mut f = ArtFades::default();
        f.update(&[tag(3, &[7, 8], false)], false, 0.0);
        f.update(&[tag(3, &[7, 8], true), tag(4, &[11], false)], false, 0.0);
        f.update(&[tag(3, &[7, 8], false), tag(4, &[11], false)], false, 0.0);
        assert!(f.old_layers(3).is_none() && f.old_layers(4).is_none());
        assert_eq!((f.new_factor(3), f.new_factor(4)), (1.0, 1.0));
    }

    /// A change during a zoom (detail art → overview pin) is the zoom's
    /// fade, not a cross-fade, and a zoom cancels one that runs. Fails when
    /// `zooming` is ignored.
    #[test]
    fn the_zoom_keeps_its_own_fade() {
        let mut f = ArtFades::default();
        f.update(&[tag(3, &[7], false)], false, 0.0);
        f.update(&[tag(3, &[1], false)], true, 0.0);
        assert!(f.old_layers(3).is_none());
        f.update(&[tag(3, &[50], false)], false, 0.0);
        assert!(f.old_layers(3).is_some());
        f.update(&[tag(3, &[1], false)], true, 0.01);
        assert!(f.old_layers(3).is_none(), "the zoom cancels it");
        assert_eq!(f.new_factor(3), 1.0);
    }
}

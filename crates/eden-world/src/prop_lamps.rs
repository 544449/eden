//! Eden's own, for the explorer: the map's lamps (its `LITE` omnis) switched
//! off for one prop, or for every prop.
//!
//! One prop: each of its scene parts takes an empty per-draw lamp word
//! (`Scene::set_part_lamps`) on the stage and translated paths. Every prop:
//! the scene's lamp list emptied (`Scene::set_map_lights`), which every path
//! reads; back from the map's own list.

use std::collections::BTreeMap;

use eden_render::PartId;

/// The props whose lamps are off.
#[derive(Debug, Default)]
pub struct PropLamps {
    /// Map prop index -> its parts switched off.
    off: BTreeMap<usize, Vec<PartId>>,
}

impl PropLamps {
    /// Whether the map's lamps light map prop `prop_index` (the default).
    pub fn lamps_on(&self, prop_index: usize) -> bool {
        !self.off.contains_key(&prop_index)
    }

    /// The map's lamps light map prop `prop_index` (`on`) or not, on
    /// `content`'s props whose scene parts `clock` names. Returns the parts
    /// set.
    pub fn set(
        &mut self,
        scene: &mut eden_render::Scene,
        (content, clock): (
            &crate::map_load::content::MapContent,
            &crate::prop_clock::PropClock,
        ),
        prop_index: usize,
        on: bool,
    ) -> usize {
        if on {
            let parts = self.off.remove(&prop_index).unwrap_or_default();
            for &id in &parts {
                let _live = scene.set_part_lamps(id, true);
            }
            return parts.len();
        }
        if self.off.contains_key(&prop_index) {
            return 0;
        }
        let parts: Vec<PartId> = crate::prop_hover::prop_parts(&content.props, clock, prop_index)
            .into_iter()
            .map(|(_, id)| id)
            .collect();
        for &id in &parts {
            let _live = scene.set_part_lamps(id, false);
        }
        let count = parts.len();
        self.off.insert(prop_index, parts);
        count
    }

    /// The shown map's props are about to be uploaded again (a Texture or
    /// Terrain quality change): every prop lit again here (their parts go
    /// with the upload), and what to switch off again on the new parts:
    /// the props whose lamps were off and whether the map's were (`map_on`).
    pub fn keep(&mut self, map_on: bool) -> KeptLamps {
        KeptLamps {
            props_off: std::mem::take(&mut self.off).into_keys().collect(),
            map_on,
        }
    }
}

/// [`PropLamps::keep`]'s lamp states, for the map uploaded again.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct KeptLamps {
    /// The props whose lamps were off.
    pub props_off: Vec<usize>,
    /// Whether the map's lamps lit its props ([`set_map_lamps`]).
    pub map_on: bool,
}

impl KeptLamps {
    /// The lamps switched as they were, on `content`'s new parts that
    /// `clock` names; `lamps` takes the props again.
    ///
    /// # Errors
    ///
    /// As [`set_map_lamps`] (the props are switched first).
    pub fn restore(
        self,
        lamps: &mut PropLamps,
        scene: &mut eden_render::Scene,
        (content, clock): (
            &crate::map_load::content::MapContent,
            &crate::prop_clock::PropClock,
        ),
    ) -> Result<(), eden_render::RenderError> {
        for prop in self.props_off {
            let _parts = lamps.set(scene, (content, clock), prop, false);
        }
        if self.map_on {
            Ok(())
        } else {
            set_map_lamps(scene, content, false)
        }
    }
}

/// Eden's own: the map's lamps light every prop (`on`, the map's own list) or
/// none (an empty list).
///
/// # Errors
///
/// As `Scene::set_map_lights`.
pub fn set_map_lamps(
    scene: &mut eden_render::Scene,
    content: &crate::map_load::content::MapContent,
    on: bool,
) -> Result<(), eden_render::RenderError> {
    if on {
        scene.set_map_lights(&content.lighting.points)
    } else {
        scene.set_map_lights(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::{KeptLamps, PropLamps};

    /// A re-upload keeps which props were off and the map's switch, and
    /// leaves every prop lit until they are restored on the new parts.
    #[test]
    fn a_reupload_keeps_the_lamp_states() {
        let mut lamps = PropLamps::default();
        lamps.off.insert(7, Vec::new());
        lamps.off.insert(2, Vec::new());
        assert_eq!(
            lamps.keep(false),
            KeptLamps {
                props_off: vec![2, 7],
                map_on: false
            }
        );
        assert!(lamps.lamps_on(7), "the old parts went with the upload");
        assert_eq!(
            lamps.keep(true),
            KeptLamps {
                props_off: Vec::new(),
                map_on: true
            }
        );
    }
}

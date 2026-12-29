//! `EDEN_MODEL=<id>:<path>` (a developer switch, OURS): the map viewer's props
//! are replaced by two instances of model `id` side by side -- the current
//! revision on the left, read through the chain like any model, and the old
//! revision on the right, read from `path` (a model file as the service served
//! it, e.g. extracted from an old container). Unset, nothing changes.
//!
//! The map (`EDEN_MAP`) is the stage: the pair stands where the map's first
//! prop stands, with its orientation (upright at the map origin when the map
//! has none). The props are placed as authored props are, so they bake and
//! draw through the same path; they do not turn (a baked prop is static).

use std::path::PathBuf;

use eden_assets::map::PropInstance;
use eden_core::AssetId;
use eden_store::Asset;

/// The switch. See the module docs.
pub const MODEL_ENV: &str = "EDEN_MODEL";

/// The old revision's stand-in file id: model `id` with this bit set. A file
/// id never has it (the client masks versions `& 0x7fffffff`), so the stand-in cannot name a real
/// file.
pub const OLD_REVISION_BIT: u32 = 0x8000_0000;

/// World units (gwinches) between the two instances.
const GAP: f32 = 800.0;

/// [`MODEL_ENV`] parsed: the model id and the old revision's file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelView {
    /// The model's file id.
    pub id: u32,
    /// The old revision's bytes, as served.
    pub old: PathBuf,
}

impl ModelView {
    /// [`MODEL_ENV`], or `None` when unset or malformed.
    #[must_use]
    pub fn requested() -> Option<Self> {
        Self::parse(&std::env::var(MODEL_ENV).ok()?)
    }

    fn parse(value: &str) -> Option<Self> {
        let (id, path) = value.split_once(':')?;
        let id: u32 = id.trim().parse().ok()?;
        (id & OLD_REVISION_BIT == 0 && !path.is_empty()).then(|| Self {
            id,
            old: PathBuf::from(path),
        })
    }

    /// The old revision's stand-in id.
    #[must_use]
    pub const fn old_id(&self) -> u32 {
        self.id | OLD_REVISION_BIT
    }

    /// The stage: `props` becomes the two instances, `table` their two
    /// models (current, old).
    pub(super) fn stage(&self, props: &mut Vec<PropInstance>, table: &mut Vec<Option<u32>>) {
        let mut left = props.first().cloned().unwrap_or(PropInstance {
            filename_index: 0,
            position: [0.0; 3],
            basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            scale: 1.0,
            unknown_2a: 0.0,
            flags_2e: 0,
            footprint: Vec::new(),
        });
        left.filename_index = 0;
        left.scale = 1.0;
        left.flags_2e = 0;
        left.footprint.clear();
        let mut right = left.clone();
        right.filename_index = 1;
        right.position[0] += GAP;
        *props = vec![left, right];
        *table = vec![Some(self.id), Some(self.old_id())];
    }
}

/// The old revision for the stand-in `id`, read from [`MODEL_ENV`]'s file;
/// `None` for any other id or without the switch.
pub(crate) fn old_revision(id: AssetId) -> Option<Asset> {
    // Read once: this runs on every non-map fetch of a map load.
    static VIEW: std::sync::OnceLock<Option<ModelView>> = std::sync::OnceLock::new();
    let view = VIEW.get_or_init(ModelView::requested).as_ref()?;
    if id != AssetId::from_raw(u64::from(view.old_id())) {
        return None;
    }
    let bytes = std::fs::read(&view.old).ok()?;
    Some(Asset {
        id,
        bytes: bytes.into(),
        provenance: eden_store::Provenance::Fixture,
        verification: eden_store::Verification::Unchecked,
    })
}

#[cfg(test)]
mod tests {
    use super::{ModelView, OLD_REVISION_BIT};

    /// The switch parses an id and a path (a Windows one too); the stage is
    /// two instances naming the current model and the stand-in, a gap apart.
    #[test]
    fn the_stage_is_two_instances_current_then_old() {
        assert_eq!(ModelView::parse("12"), None);
        assert_eq!(ModelView::parse("x:p"), None);
        let view = ModelView::parse(r"35512:C:\old\35512.model").expect("parses");
        assert_eq!(view.old.to_str(), Some(r"C:\old\35512.model"));
        let mut props = Vec::new();
        let mut table = vec![Some(7); 4];
        view.stage(&mut props, &mut table);
        assert_eq!(view.old_id(), 0x8000_8AB8);
        assert_eq!(view.old_id() & OLD_REVISION_BIT, OLD_REVISION_BIT);
        assert_eq!(table, vec![Some(35512), Some(view.old_id())]);
        let [a, b] = props.as_slice() else {
            panic!("two instances");
        };
        assert_eq!((a.filename_index, b.filename_index), (0, 1));
        assert!(b.position[0] > a.position[0] && a.is_orthonormal(1e-6));
    }
}

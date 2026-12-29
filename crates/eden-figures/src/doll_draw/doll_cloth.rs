//! A doll's part palettes at rest, its cloth hung.

/// `ClothSim`'s fixed step (`cloth::STEP`): 30 a second.
pub(crate) const CLOTH_STEP: f32 = 1.0 / 30.0;

/// The steps a doll's cloth runs before it is drawn: 7 s at [`CLOTH_STEP`],
/// a world agent's cape after it has stood that long. **Eden's**: the pose a
/// doll loads with, at rest; from its first frame `ui_viewport_scene::doll_motion` animates
/// it and runs its cloth, as the doll's model does. Measured on the demo player's cape
/// (`a_doll_cape_hangs_on_its_shoulders_as_the_worlds`): its largest
/// motion per second falls 4.9, 2.1, 0.78, 0.14, 0.10, 0.077, 0.026, then
/// under 0.004 from the 7th. The same cape on the newer archive
/// falls 5.38, 1.77, 0.94, 0.37, 0.099, 0.025, 0.016, 0.0125,
/// then under 0.004 from the 10th: invisible at 7 s, so the constant stands.
pub(crate) const CLOTH_SETTLE_STEPS: u32 = 210;

/// A doll's part palettes, `model` at rest under `placement`: each
/// cloth piece (a cape) placed vertex by vertex by its simulation, as the
/// world's `AgentScene::pose` places it (`ClothSim::part_palette`). A cloth
/// part's vertex `i` is in group `i` (`geometry::cloth_part`), so its
/// group-table palette alone put every vertex past the table's length on
/// its last bone. The piece hangs [`CLOTH_SETTLE_STEPS`] in no wind (the
/// doll has no map), its obstacles on the rest pose's bones.
pub fn doll_palettes(
    model: &eden_client::agent_model::AgentModel,
    placement: &eden_client::agent_model::Placement,
) -> Vec<Vec<eden_client::props::animation::PaletteRows>> {
    use eden_client::agent_model::cloth::ClothSim;
    let root = placement.root();
    let mut palettes = model.palettes_at_root(None, root);
    let ids: Vec<u32> = model
        .cloths()
        .iter()
        .flat_map(|(_, record)| record.obstacles.iter().map(|o| o.bone))
        .collect();
    let bones = if ids.is_empty() {
        Vec::new()
    } else {
        model.bone_matrices_at(i32::MIN, root, &ids)
    };
    let bone = |id: u32| bones.iter().find(|(b, _)| *b == id).map(|(_, m)| *m);
    for (part, record) in model.cloths() {
        let Some(palette) = palettes.get_mut(*part) else {
            continue;
        };
        let mut sim = ClothSim::new(record);
        for _ in 0..CLOTH_SETTLE_STEPS {
            sim.advance(record, (CLOTH_STEP, [0.0; 3]), palette, &bone);
        }
        *palette = sim.part_palette(record, palette);
    }
    palettes
}

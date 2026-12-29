//! [`SHOT_PLAYBOOK_ENV`]: a playbook file's drawings for the headless shots
//! (the map shots' here, the overlay shot's in `map_shot::overlay_shot`).
//!
//! Eden-original wiring.

/// `EDEN_SHOT_PLAYBOOK` (shots only): a playbook file (GWToolbox's format)
/// whose drawings the map shots put round their centre and the overlay shot on
/// the ground round its focus, the file's coordinates taken as offsets
/// ([`shot_playbook`]).
pub const SHOT_PLAYBOOK_ENV: &str = "EDEN_SHOT_PLAYBOOK";

/// [`SHOT_PLAYBOOK_ENV`]'s drawings round `at` (`eden_client::qol::playbook::drawings`,
/// as wide as their cards say); none without the switch or a file that loads (reported).
pub fn shot_playbook(at: [f32; 2]) -> Vec<eden_client::maps::overlay::OverlayPrim> {
    use eden_client::maps::overlay::OverlayPrim;
    use eden_client::qol::playbook;
    let Some(path) = eden_render::switches::var(SHOT_PLAYBOOK_ENV) else {
        return Vec::new();
    };
    let path = std::path::PathBuf::from(path.trim());
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else {
        return Vec::new();
    };
    let entry = match playbook::load(dir, name) {
        Ok(p) => playbook::Entry {
            file_name: name.to_owned(),
            playbook: p,
        },
        Err(e) => {
            eden_base::report(&format_args!("{SHOT_PLAYBOOK_ENV}: {name}: {e:?}"));
            return Vec::new();
        }
    };
    let mut drawings = playbook::drawings(&[&entry]);
    let shift = |p: &mut [f32; 2]| *p = [p[0] + at[0], p[1] + at[1]];
    for d in &mut drawings {
        match d {
            OverlayPrim::Polyline(l) => l.points.iter_mut().for_each(shift),
            OverlayPrim::Ring(r) => shift(&mut r.centre),
            OverlayPrim::Polygon(g) => g.points.iter_mut().for_each(shift),
        }
    }
    eden_base::report(&format_args!(
        "{SHOT_PLAYBOOK_ENV}: {name}: {} drawings round {at:?}",
        drawings.len()
    ));
    drawings
}

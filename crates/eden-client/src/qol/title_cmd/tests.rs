//! `/title`'s map rule and plan.

use super::*;

/// `GetTitleForMap`: the map list first (The Deep is Luxon though Cantha), then the region
/// (Tarnished Coast Asuran, Kurzick/Luxon the first, Kurzick), then the continent (Elona
/// Sunspear), else none. **Fails if** the order is reversed or a row is crossed.
#[test]
fn the_map_title_follows_gwtoolbox_order() {
    assert_eq!(
        title_for_map(307, Some((region::LUXON, 2))),
        Some(title::LUXON)
    );
    assert_eq!(
        title_for_map(435, Some((12, continent::ELONA))),
        Some(title::LIGHTBRINGER)
    );
    assert_eq!(
        title_for_map(1, Some((region::TARNISHED_COAST, 0))),
        Some(title::ASURAN)
    );
    assert_eq!(
        title_for_map(1, Some((region::LUXON, 2))),
        Some(title::KURZICK)
    );
    assert_eq!(
        title_for_map(1, Some((12, continent::ELONA))),
        Some(title::SUNSPEAR)
    );
    assert_eq!(title_for_map(1, Some((0, 0))), None, "Kryta");
    assert_eq!(title_for_map(1, None), None, "no map info");
}

/// `CmdReapplyTitle`: a typed title replaces the active one; no argument takes the map's, else
/// the default; keep-current keeps it; remove only removes; past Codex is invalid; a map not
/// ready sends nothing. **Fails if** a branch is crossed or the remove is skipped.
#[test]
fn the_title_plan_matches_cmd_reapply_title() {
    let ready = (true, None);
    assert_eq!(
        plan(Some(17), title::LIGHTBRINGER, ready, Some(5)),
        Some(Plan {
            remove: true,
            set: Some(17),
            invalid: None
        })
    );
    assert_eq!(
        plan(None, title::LIGHTBRINGER, (true, Some(title::NORN)), None),
        Some(Plan {
            remove: false,
            set: Some(title::NORN),
            invalid: None
        })
    );
    assert_eq!(
        plan(None, title::LIGHTBRINGER, ready, None),
        Some(Plan {
            remove: false,
            set: Some(title::LIGHTBRINGER),
            invalid: None
        })
    );
    assert_eq!(
        plan(None, KEEP_CURRENT, ready, Some(9)),
        Some(Plan {
            remove: true,
            set: Some(9),
            invalid: None
        })
    );
    assert_eq!(
        plan(None, KEEP_CURRENT, ready, None),
        Some(Plan {
            remove: false,
            set: None,
            invalid: Some(KEEP_CURRENT)
        })
    );
    assert_eq!(
        plan(Some(REMOVE_CURRENT), 0, ready, Some(9)),
        Some(Plan {
            remove: true,
            set: None,
            invalid: None
        })
    );
    assert_eq!(plan(None, 0, (false, None), Some(9)), None, "map not ready");
    assert_eq!(parse(&[]), None);
    assert_eq!(parse(&["x".to_owned()]), Some(None));
    assert_eq!(parse(&["41".to_owned()]), Some(Some(41)));
}

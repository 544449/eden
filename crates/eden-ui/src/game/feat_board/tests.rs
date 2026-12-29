use eden_client::ui_strings::StringKey;

use super::*;
use crate::game::Notify;

fn rows(n: u8) -> Vec<FeatRowView> {
    (0..n)
        .map(|i| FeatRowView {
            index: i,
            score: 1000u32.saturating_sub(u32::from(i)),
            name: StringKey::Id(0x100),
            tip: None,
        })
        .collect()
}

/// Ranks 1..3 are medals (no rank text), rank 4 on a text; each row is its
/// border, the rank column, 4, the 90 score column, 4, then the name; rank
/// 1's row is at least its 32 medal plus the border.
///
/// Fails if the score column is at the rank column's x (no `RANK_W + 4`).
#[test]
fn a_feat_row_lays_rank_score_and_name_in_the_clients_columns() {
    let mut tree = crate::game::test_support::tree([1024, 768]);
    let mut w = FeatBoardWindow::open(&mut tree, Some(StringKey::Id(0x200)), 0x7ed9);
    w.set_rows(&mut tree, 0, &rows(4));
    let frames = w.row_frames(0);
    assert_eq!(frames.len(), 4);
    assert!(
        frames[..3].iter().all(|f| f[1].is_none()),
        "medals, no rank text"
    );
    let [row, rank, score, name] = frames[3];
    assert!(rank.is_some(), "rank 4 is a text");
    let row = tree.rect(row.expect("row")).expect("rect");
    let score = tree.rect(score.expect("score")).expect("rect");
    let name = tree.rect(name.expect("name")).expect("rect");
    assert!(
        (score.x - (ROW_BORDER[0] + RANK_W + COLUMN_GAP)).abs() < 1e-3,
        "{score:?}"
    );
    assert!((score.w - SCORE_W).abs() < 1e-3);
    assert!(
        (name.x - (score.x + SCORE_W + COLUMN_GAP)).abs() < 1e-3,
        "{name:?}"
    );
    assert!((name.x + name.w - (row.w - ROW_BORDER[2])).abs() < 1e-3);
    let first = tree.rect(frames[0][0].expect("row")).expect("rect");
    assert!(
        first.h >= 32.0 + ROW_BORDER[1] + ROW_BORDER[3] - 1e-3,
        "{first:?}"
    );
    w.close(&mut tree);
}

/// A tab press makes its cycle active and shows its page alone; the close
/// box closes.
#[test]
fn a_feat_tab_press_selects_its_cycle() {
    let mut tree = crate::game::test_support::tree([1024, 768]);
    let mut w = FeatBoardWindow::open(&mut tree, None, 0x7ed9);
    assert_eq!(w.cycle(), 0);
    let tab = w.pages[2].tab;
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(tab)),
        FeatBoardNotify::Cycle(2)
    );
    assert_eq!(w.cycle(), 2);
    assert!(tree.visible(w.pages[2].item) && !tree.visible(w.pages[0].item));
    assert_eq!(
        w.notify(&mut tree, Notify::CloseClicked(w.window)),
        FeatBoardNotify::Closed
    );
    w.close(&mut tree);
}

/// The member tip's flow: names left to right, a 7 × 7 bullet with 2 on each
/// side between two on a line; a name that does not fit with its bullet starts
/// the next line, with no bullet. At least 224 + 68 wide and 96 tall.
///
/// Fails without the wrap (the `x + w + 9 > right` test): the third name runs
/// past the right edge.
#[test]
fn a_feat_tip_flows_its_names_with_bullets_and_wraps() {
    let names = [[100.0, 20.0], [100.0, 20.0], [100.0, 20.0]];
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    let lay = tip_layout(Some([50.0, 16.0]), [80.0, 14.0], &names, 12.0);
    assert!(near(lay.size[0], 224.0 + 68.0));
    let [a, b, c] = [lay.names[0], lay.names[1], lay.names[2]];
    assert!(near(a.x, 36.0), "after the 32 medal and 4");
    assert!(
        near(a.y, 16.0 + 2.0 + 14.0 + 12.0),
        "under the mission, 2, the summary, a line"
    );
    assert!(
        near(b.x, a.x + 100.0 + 2.0 + 7.0 + 2.0) && near(b.y, a.y),
        "{b:?}"
    );
    assert_eq!(lay.bullets.len(), 1, "the third name wraps with no bullet");
    assert!(near(lay.bullets[0].x, a.x + 102.0));
    assert!(c.x + c.w <= lay.size[0], "{c:?}");
    assert!(near(c.x, 36.0) && near(c.y, a.y + 20.0), "{c:?}");
    assert!(tip_layout(None, [10.0, 10.0], &[], 12.0).size[1] >= 96.0);
}

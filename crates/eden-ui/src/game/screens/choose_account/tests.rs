use super::*;

fn tree() -> (Tree, Resources) {
    let res = crate::game::test_support::stepped_resources();
    let t = crate::game::test_support::stepped_tree([1280, 800]);
    (t, res)
}

fn names() -> Vec<String> {
    ["Eden Account 2", "Eden Account 1", "Eden Account 3"]
        .map(str::to_owned)
        .to_vec()
}

/// The layout: the header across the top, one text height under it the
/// list, which fills down to OK's height; Cancel at the bottom right, OK
/// left of it, each at least 100 wide and on the bottom edge at its own
/// height. Fails when the list's bottom is not raised to OK's height (it runs
/// to the client's bottom) or OK sits right of Cancel.
#[test]
fn the_dialog_lays_out_as_the_client() {
    let r = layout([472.0, 470.0], 30.0, 14.0, [60.0, 24.0], [70.0, 26.0]);
    assert_eq!(r.header, Rect::new(0.0, 0.0, 472.0, 30.0));
    assert_eq!(r.cancel, Rect::new(372.0, 444.0, 100.0, 26.0));
    assert_eq!(r.ok, Rect::new(272.0, 446.0, 100.0, 24.0));
    assert_eq!(r.list, Rect::new(0.0, 44.0, 472.0, 446.0 - 44.0));
}

/// `[ActFrLogin] ChooseAccount = 262,184,500,500,tb`: at the design size the
/// spec itself; on a larger screen still 500 wide and centred (no x lock),
/// at 184, taller by the extra height (`tb`). Fails when `x` is taken as the
/// left edge on the larger screen.
#[test]
fn the_dialog_is_placed_by_its_form_row() {
    assert_eq!(
        form_rect([1024.0, 768.0]),
        Rect::new(262.0, 184.0, 500.0, 500.0)
    );
    assert_eq!(
        form_rect([1280.0, 800.0]),
        Rect::new(390.0, 184.0, 500.0, 532.0)
    );
}

/// Opening: one row per alias, in the name order, the
/// first selected and OK enabled; a press selects another
/// row; OK names the selected alias by its portal index, once (it disables
/// itself); Cancel leaves. The aliases are runtime text: no dump shows them.
/// Fails when OK is not disabled after the pick (the second OK answers) or the
/// rows are in arrival order.
#[test]
fn ok_sends_the_selected_alias_once() {
    let (mut t, mut res) = tree();
    let root = t.root();
    let mut d = ChooseAccountDialog::open(&mut t, root, &names());
    d.relayout(&mut t, &mut res);
    let indices: Vec<usize> = d
        .rows
        .iter()
        .map(|&r| t.control_mut::<AccountRow>(r).expect("a row").index())
        .collect();
    assert_eq!(indices, [1, 0, 2], "sorted: Account 1, 2, 3");
    assert_eq!(d.selected(&mut t), Some(1), "the first row");
    assert!(t.is_enabled(d.ok));
    assert_eq!(t.name(d.window), Some(NAME));
    assert_eq!(t.code(d.window), Some(CODE));

    let third = d.rows[2];
    assert_eq!(d.notify(&mut t, Notify::Activated(third)), None);
    assert_eq!(d.selected(&mut t), Some(2));
    let dump = format!("{:?}", crate::game::inspect::snapshot(&t));
    assert!(!dump.contains("Eden Account"), "runtime text stays out");

    let ok = d.ok;
    assert_eq!(
        d.notify(&mut t, Notify::Activated(ok)),
        Some(ChooseAccountEvent::Chosen(2))
    );
    assert!(!t.is_enabled(d.ok), "OK disables itself");
    assert_eq!(d.notify(&mut t, Notify::Activated(ok)), None, "once");
    let cancel = d.cancel;
    assert_eq!(
        d.notify(&mut t, Notify::Activated(cancel)),
        Some(ChooseAccountEvent::Cancel)
    );
}

/// A row's double click clicks OK. Fails when the double click only selects.
#[test]
fn a_double_click_on_a_row_chooses_it() {
    let (mut t, _res) = tree();
    let root = t.root();
    let mut d = ChooseAccountDialog::open(&mut t, root, &names());
    let second = d.rows[1];
    assert_eq!(
        d.notify(
            &mut t,
            Notify::Selected {
                id: second,
                index: DOUBLE
            }
        ),
        Some(ChooseAccountEvent::Chosen(0))
    );
}

/// Opening with no accounts: no row, OK disabled. Fails when OK is
/// left enabled.
#[test]
fn no_accounts_leave_ok_disabled() {
    let (mut t, _res) = tree();
    let root = t.root();
    let mut d = ChooseAccountDialog::open(&mut t, root, &[]);
    assert_eq!(d.rows, []);
    assert!(!t.is_enabled(d.ok));
    let ok = d.ok;
    assert_eq!(d.notify(&mut t, Notify::Activated(ok)), None);
}

/// The rows stack at the client's 32-unit pitch inside the box.
/// Fails with a 14-unit row.
#[test]
fn rows_are_thirty_two_high() {
    let (mut t, mut res) = tree();
    let root = t.root();
    let d = ChooseAccountDialog::open(&mut t, root, &names());
    d.relayout(&mut t, &mut res);
    let a = t.rect(d.rows[0]).expect("row 0");
    let b = t.rect(d.rows[1]).expect("row 1");
    assert_eq!(a.h, 32.0);
    assert_eq!(b.y - a.y, 32.0);
    assert_eq!(selected_art(), SELECTION[1]);
}

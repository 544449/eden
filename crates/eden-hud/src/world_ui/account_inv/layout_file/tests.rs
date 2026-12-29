use eden_ui::game::{FrameSpec, LayoutFile, Rect, Tree, WindowKey, WindowPlacement};

use super::LayoutHost;
use crate::world_ui::test_support::plain_1280x800 as tree;

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("eden-acct-layout-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(name);
    let _ = std::fs::remove_file(&path);
    path
}

fn window(tree: &mut Tree, key: WindowKey) -> eden_ui::game::FrameId {
    let root = tree.root();
    let mut spec = FrameSpec::new(
        Rect::new(10.0, 10.0, 200.0, 100.0),
        Box::new(eden_ui::game::widgets::panel::Panel::new(0, None)),
    );
    spec.window = Some(key);
    tree.add(root, spec)
}

fn read_file(path: &std::path::Path) -> LayoutFile {
    LayoutFile::decode(&std::fs::read_to_string(path).expect("written")).expect("a layout")
}

/// A keyed window moved (the drop) writes the account's file with its
/// row; a file present is adopted, and the window opens at its row; no
/// file and no move write nothing (no account layout: every row stays in
/// the file). Fails when the frame does not write.
#[test]
fn a_moved_window_is_written_and_read_back() {
    const KEY: WindowKey = WindowKey(0x4c);
    let path = scratch("moved.txt");
    let mut first = tree();
    let id = window(&mut first, KEY);
    let mut host = LayoutHost::default();
    host.set_path(Some(path.clone()));
    host.frame(&mut first);
    assert!(!path.exists(), "nothing moved, nothing written");
    first.set_window_rect(id, Rect::new(300.0, 200.0, 200.0, 100.0));
    host.frame(&mut first);
    let row: WindowPlacement = *read_file(&path).rows.get(&KEY).expect("the row");
    assert!(!row.at_default);
    let mut next = tree();
    let mut host = LayoutHost::default();
    host.set_path(Some(path.clone()));
    host.frame(&mut next);
    let id = window(&mut next, KEY);
    let r = next.rect(id).expect("placed");
    assert_eq!([r.x, r.y], [300.0, 200.0]);
    let _ = std::fs::remove_file(&path);
}

/// Catches a layout file of another version, or a damaged one, replaced by the
/// few windows moved since.
///
/// It fails if the frame's write does not ask `Held`.
#[test]
fn a_malformed_layout_is_not_saved_over() {
    let path = scratch("held.txt");
    let bytes = b"not a layout\n";
    std::fs::write(&path, bytes).expect("write");
    let mut tree = tree();
    let id = window(&mut tree, WindowKey(0x4c));
    let mut host = LayoutHost::default();
    host.set_path(Some(path.clone()));
    host.frame(&mut tree);
    tree.set_window_rect(id, Rect::new(300.0, 200.0, 200.0, 100.0));
    host.frame(&mut tree);
    assert_eq!(std::fs::read(&path).expect("read"), bytes);
    let _ = std::fs::remove_file(&path);
}

/// The account blob (version 8) with one `'w'` record: serial 68 (window
/// preference 0x37 in the client's window table), left/top, `visible`, edges
/// `[100, 20, 400, 220]`.
fn blob(visible: bool) -> Vec<u8> {
    let mut body = vec![12u8, 0, 0, 0, 0, 0, 0, 0, 0, 0b1_0000, 0, 0, 0];
    body.push(0b0000_0110 | u8::from(visible));
    body.extend(100i16.to_le_bytes());
    body.extend(300u16.to_le_bytes());
    body.extend(20i16.to_le_bytes());
    body.extend(200u16.to_le_bytes());
    let mut out = 8u16.to_le_bytes().to_vec();
    out.push(b'w');
    out.extend(u16::try_from(body.len()).expect("small").to_le_bytes());
    out.extend(body);
    out
}

const ACCOUNT_KEY: WindowKey = WindowKey(0x37);
const EDEN_KEY: WindowKey = WindowKey(0xE001);

/// Catches the account's window records ignored once a local file exists —
/// including a file the first frame wrote before the login's blob arrived — or
/// the account windows' rows kept in (and re-read from) the file.
#[test]
fn the_account_blob_wins_at_every_login_even_after_the_file_was_written() {
    let path = scratch("account.txt");
    let mut t = tree();
    let account = window(&mut t, ACCOUNT_KEY);
    let eden = window(&mut t, EDEN_KEY);
    let mut host = LayoutHost::default();
    host.set_path(Some(path.clone()));
    // Before the blob: both moved and written, as a first run did.
    t.set_window_rect(account, Rect::new(500.0, 500.0, 200.0, 100.0));
    t.set_window_rect(eden, Rect::new(40.0, 50.0, 200.0, 100.0));
    host.frame(&mut t);
    assert!(read_file(&path).rows.contains_key(&ACCOUNT_KEY));
    // The login's blob: the account row is the blob's.
    host.set_account_layout(&blob(true), None);
    host.frame(&mut t);
    assert_eq!(t.placements().rows[&ACCOUNT_KEY].edges, [100, 20, 400, 220]);
    let r = t.rect(account).expect("placed");
    assert_eq!([r.x, r.y], [100.0, 20.0]);
    host.frame(&mut t);
    let file = read_file(&path);
    assert!(
        !file.rows.contains_key(&ACCOUNT_KEY),
        "the account keeps it"
    );
    assert!(file.rows.contains_key(&EDEN_KEY), "Eden's own stays local");
    assert!(
        host.take_account_change().is_none(),
        "the blob's rows are no change"
    );
    // The next login: the file has no account row; the blob applies again.
    let mut next = tree();
    let account = window(&mut next, ACCOUNT_KEY);
    let mut host = LayoutHost::default();
    host.set_path(Some(path.clone()));
    host.frame(&mut next);
    host.set_account_layout(&blob(true), None);
    host.frame(&mut next);
    let r = next.rect(account).expect("placed");
    assert_eq!([r.x, r.y], [100.0, 20.0]);
    let _ = std::fs::remove_file(&path);
}

/// Catches a moved account window not handed to the account save, the upload
/// authoring the visible bit (the blob's hidden bit must stay), or the next
/// map's world reverting to the login blob over the session's move.
#[test]
fn a_moved_account_window_goes_to_the_account_and_to_the_next_map() {
    let mut t = tree();
    let account = window(&mut t, ACCOUNT_KEY);
    let mut host = LayoutHost::default();
    host.set_account_layout(&blob(false), None);
    host.frame(&mut t);
    t.set_window_rect(account, Rect::new(220.0, 30.0, 200.0, 100.0));
    host.frame(&mut t);
    let change = host.take_account_change().expect("handed out");
    assert_eq!(change.wire.len(), 1);
    let (serial, flags, edges) = change.wire[0];
    assert_eq!(serial, 68);
    assert_eq!(flags & 0x01, 0, "the blob's hidden bit, not the frame's");
    assert_eq!([edges[0], edges[1]], [220, 30]);
    // The next map: a new tree, the session's rows win over the blob's.
    let mut next = tree();
    let account = window(&mut next, ACCOUNT_KEY);
    let mut host = LayoutHost::default();
    host.set_account_layout(&blob(false), Some(&change.rows));
    host.frame(&mut next);
    let r = next.rect(account).expect("placed");
    assert_eq!([r.x, r.y], [220.0, 30.0]);
    assert!(next.visible(account), "a hidden row never hides a window");
}

/// The effect monitor's whole chain: the login blob holds it at an old
/// place (the local file a stale third one); customize mode's drop, a move
/// and a resize (the place handles), is handed out as an account change, its `'w'`
/// entry (serial 5) goes into the account upload, and the next login's blob
/// (that upload) opens the monitor where and as large as it was dropped,
/// opened after the blob as the controlled agent's arrival opens it, still
/// there frames later, with no account change handed out; the next map of
/// the same session too. Catches any link that drops or reverts the drop or its
/// size.
#[test]
#[expect(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    reason = "one round trip read top to bottom: drop, upload, next map, next login"
)]
fn the_effect_monitor_dropped_in_customize_mode_opens_there_at_the_next_login() {
    use eden_client::options::save::{PrefBlob, build_account_upload};
    use eden_client::prefs::windows::{WireWindow, encode_body};
    use eden_ui::game::Notify;
    use eden_ui::game::effects::EffectMonitor;
    use eden_ui::game::layout::{hud, to_placement, wire_from_layout};
    use eden_ui::game::place::{PlaceHandles, PlaceTarget};
    const SCREEN: [f32; 2] = [1280.0, 800.0];
    let to_wire = |w: &[(u32, u32, [i32; 4])]| -> Vec<WireWindow> {
        w.iter()
            .map(|&(serial, flags, edges)| WireWindow {
                serial,
                flags,
                edges,
            })
            .collect()
    };
    let one_row = |at: Rect| {
        let mut file = LayoutFile::default();
        file.rows
            .insert(hud::EFFECTS, to_placement(at, SCREEN, false));
        file
    };
    let old = one_row(Rect::new(20.0, 30.0, 312.0, 104.0));
    let mut base = PrefBlob::invented();
    base.windows = encode_body(&to_wire(&wire_from_layout(&old, |_| true)));
    let base = base.encode();
    let stale = one_row(Rect::new(600.0, 600.0, 312.0, 104.0));
    let path = scratch("effects.txt");
    for at in [
        [900.0, 300.0],
        [40.0, 650.0],
        [500.0, 20.0],
        [900.0, 670.0],
        [480.0, 340.0],
    ] {
        std::fs::write(&path, stale.encode()).expect("the stale file");
        let mut t = tree();
        let mut host = LayoutHost::default();
        host.set_path(Some(path.clone()));
        host.set_account_layout(&base, None);
        host.frame(&mut t);
        let m = EffectMonitor::open(&mut t);
        host.frame(&mut t);
        let r = t.abs_rect(m.frame).expect("placed");
        assert_eq!([r.x, r.y], [20.0, 30.0], "{at:?}: the login's place");
        assert!(
            host.take_account_change().is_none(),
            "{at:?}: no change yet"
        );
        let mut handles = PlaceHandles::open(
            &mut t,
            &[PlaceTarget {
                frame: m.frame,
                title: None,
                force_edge: false,
            }],
        );
        let handle = t.children(t.root()).last().copied().expect("the handle");
        let hr = t.rect(handle).expect("the handle's rect");
        // Moved and resized (wider and taller) in one drop.
        let (w, h) = (hr.w + 60.0, hr.h + 20.0);
        t.set_rect(handle, Rect::new(at[0], at[1], w, h));
        handles.sync(&mut t);
        assert!(handles.on_notify(&mut t, Notify::Resized(handle)));
        handles.close(&mut t);
        let dropped = t.abs_rect(m.frame).expect("placed");
        assert!(
            (dropped.x - at[0]).abs() < 0.5
                && (dropped.y - at[1]).abs() < 0.5
                && (dropped.w - w).abs() < 0.5
                && (dropped.h - h).abs() < 0.5,
            "{at:?}: dropped at {dropped:?}"
        );
        host.frame(&mut t);
        // Fails on the drop, handed out and written into the upload.
        let change = host
            .take_account_change()
            .unwrap_or_else(|| panic!("{at:?}: the drop is no account change"));
        let entry = change.wire.iter().find(|w| w.0 == 5);
        assert!(entry.is_some(), "{at:?}: no serial 5 in {:?}", change.wire);
        let (upload, sent) =
            build_account_upload(&base, None, Some(&to_wire(&change.wire))).expect("a base");
        assert!(sent, "{at:?}: the windows go");
        // The same session's next map: the session's rows over the login's.
        let mut map = tree();
        let mut host = LayoutHost::default();
        host.set_path(Some(path.clone()));
        host.set_account_layout(&base, Some(&change.rows));
        host.frame(&mut map);
        let m = EffectMonitor::open(&mut map);
        host.frame(&mut map);
        let r = map.abs_rect(m.frame).expect("placed");
        assert_eq!(r, dropped, "{at:?}: the next map");
        // (b) The next login: the upload is its blob.
        let mut next = tree();
        let mut host = LayoutHost::default();
        host.set_path(Some(path.clone()));
        host.set_account_layout(&upload.blob, None);
        host.frame(&mut next);
        let m = EffectMonitor::open(&mut next);
        for _ in 0..3 {
            host.frame(&mut next);
        }
        let r = next.abs_rect(m.frame).expect("placed");
        assert_eq!(r, dropped, "{at:?}: the next login");
        assert!(
            host.take_account_change().is_none(),
            "{at:?}: the login's own rows are no change"
        );
    }
    let _ = std::fs::remove_file(&path);
}

/// A moved account window comes back where it was dropped: the drop's row
/// goes through the account save (the blob's `'w'` record) and the next
/// login's blob places it there, for a drop in each part of the screen
/// (each anchor the drop picks). Catches a row whose edges or anchors do not
/// survive the blob's `'w'` record.
#[test]
fn a_moved_account_window_round_trips_through_the_account_save() {
    use eden_client::options::save::{PrefBlob, build_account_upload};
    use eden_client::prefs::windows::WireWindow;
    let base = PrefBlob::invented().encode();
    for at in [
        [220.0, 30.0],
        [1000.0, 30.0],
        [600.0, 650.0],
        [20.0, 690.0],
        [1070.0, 690.0],
        [540.0, 350.0],
    ] {
        let mut t = tree();
        let account = window(&mut t, ACCOUNT_KEY);
        let mut host = LayoutHost::default();
        host.set_account_layout(&base, None);
        host.frame(&mut t);
        t.set_window_rect(account, Rect::new(at[0], at[1], 200.0, 100.0));
        host.frame(&mut t);
        let change = host.take_account_change().expect("handed out");
        let wire: Vec<WireWindow> = change
            .wire
            .iter()
            .map(|&(serial, flags, edges)| WireWindow {
                serial,
                flags,
                edges,
            })
            .collect();
        let (upload, sent) = build_account_upload(&base, None, Some(&wire)).expect("a base");
        assert!(sent, "{at:?}: the windows go");
        let mut next = tree();
        let account = window(&mut next, ACCOUNT_KEY);
        let mut host = LayoutHost::default();
        host.set_account_layout(&upload.blob, None);
        host.frame(&mut next);
        let r = next.rect(account).expect("placed");
        assert_eq!([r.x, r.y, r.w, r.h], [at[0], at[1], 200.0, 100.0], "{at:?}");
    }
}

/// A remembered dialog (`AgentCommander0`, window preference 0x37) hidden
/// in the login blob: its open is one account change whose upload sets the
/// visible bit, its close one that clears it, nothing between. A dialog the
/// client does not remember (`Salvage`, 0x54) opened and closed hands out
/// nothing. Catches a remembered dialog's open or close not reaching the save
/// (or the upload keeping the blob's bit), and another dialog's doing so.
#[test]
fn only_a_remembered_dialogs_open_and_close_reach_the_account_save() {
    let mut t = tree();
    let mut host = LayoutHost::default();
    host.set_account_layout(&blob(false), None);
    host.frame(&mut t);
    host.frame(&mut t);
    assert!(host.take_account_change().is_none(), "the blob's rows");
    let salvage = window(&mut t, WindowKey(0x54));
    host.frame(&mut t);
    t.remove(salvage);
    host.frame(&mut t);
    assert!(host.take_account_change().is_none(), "another dialog");
    let bit = |change: Option<super::AccountWindows>| {
        let change = change.expect("handed out");
        let entry = change.wire.iter().find(|w| w.0 == 68).expect("its entry");
        entry.1 & 0x01
    };
    let dialog = window(&mut t, ACCOUNT_KEY);
    host.frame(&mut t);
    assert_eq!(bit(host.take_account_change()), 1, "opened");
    host.frame(&mut t);
    assert!(host.take_account_change().is_none(), "nothing while open");
    t.remove(dialog);
    host.frame(&mut t);
    assert_eq!(bit(host.take_account_change()), 0, "closed");
}

/// The login blob with the Trade button's row: centre / top, visible.
fn trade_button_blob() -> Vec<u8> {
    use eden_client::options::save::PrefBlob;
    use eden_client::prefs::windows::{WireWindow, encode_body};
    use eden_ui::game::layout::{HAnchor, VAnchor, hud, wire_from_layout};
    let mut file = LayoutFile::default();
    file.rows.insert(
        hud::BTN_TRADE,
        WindowPlacement {
            h: HAnchor::Centre,
            v: VAnchor::Top,
            visible: true,
            pinned: false,
            at_default: false,
            edges: [-28, 0, 84, 37],
        },
    );
    let wire: Vec<WireWindow> = wire_from_layout(&file, |_| true)
        .into_iter()
        .map(|(serial, flags, edges)| WireWindow {
            serial,
            flags,
            edges,
        })
        .collect();
    let mut blob = PrefBlob::invented();
    blob.windows = encode_body(&wire);
    blob.encode()
}

/// The Trade button hidden and shown by the selection (no partner at login,
/// then one, then none) is the game control's show alone: no account
/// change is handed out (no upload) and the saved row keeps the login
/// blob's visible bit. Catches the runtime show writing the row's visible bit.
#[test]
fn the_trade_buttons_show_never_changes_the_account_layout() {
    use eden_ui::game::layout::hud;
    let mut t = tree();
    let root = t.root();
    let button = t.add(
        root,
        FrameSpec::new(
            Rect::new(0.0, 0.0, 112.0, 37.0),
            Box::new(eden_ui::game::widgets::panel::Panel::new(0, None)),
        ),
    );
    t.set_window_key(button, hud::BTN_TRADE);
    let mut inventory = eden_feeds::inventory_feed::InventoryHost::with_trade_button(button);
    let mut host = LayoutHost::default();
    host.set_account_layout(&trade_button_blob(), None);
    host.frame(&mut t);
    assert!(
        t.placements().rows[&hud::BTN_TRADE].visible,
        "the blob's row"
    );
    for target in [None, Some(7), None] {
        inventory.set_trade_target(&mut t, None, target);
        host.frame(&mut t);
        assert_eq!(t.visible(button), target.is_some(), "{target:?}: shown");
        assert!(
            host.take_account_change().is_none(),
            "{target:?}: no account change"
        );
        assert!(
            t.placements().rows[&hud::BTN_TRADE].visible,
            "{target:?}: the row keeps the blob's visible bit"
        );
    }
}

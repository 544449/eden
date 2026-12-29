//! The drop menu's entries as drawn. Names are invented.

use eden_client::friends::{FriendEvent, FriendTable, action, action_text};
use eden_client::guild_window::seal;
use eden_client::ui_strings::{Language, StringKey, StringService};

use super::{ImageList, MenuItem, MenuKind, MenuPopup};
use crate::game::test_support::announce_skip;

/// A synthetic friend's action menu, each entry
/// the coded text `(action, 7 friend name)`, decoded by the retail string
/// service and read back as the menu draws it: the name is in every entry that
/// names it. Fails when the menu draws its entries without their wire runs.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn retail_friend_menu_entries_draw_the_friend_name() {
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        announce_skip("EDEN_GAME_DAT unset");
        return;
    };
    let exe = std::env::var_os("EDEN_GAME_EXE").map_or_else(
        || dat.parent().expect("dat dir").join("Gw.exe"),
        std::path::PathBuf::from,
    );
    let mut service = StringService::open(&dat, &exe, Language::ENGLISH).expect("strings");
    let mut table = FriendTable::new();
    let id = table
        .apply(&FriendEvent::Data {
            state: 1,
            guid: [4; 16],
            friend_name: "Qz Acct".encode_utf16().collect(),
        })
        .expect("a friend");
    let name = table.get(id).expect("the record").friend_name.clone();
    let actions = [action::REMOVE, action::TO_IGNORE];
    let items: Vec<MenuItem> = actions
        .iter()
        .map(|&a| {
            let units = action_text(a, &name).expect("an entry");
            let handle = service.submit_wire(seal(units).expect("valid"));
            MenuItem {
                value: a,
                icon: 0,
                text: StringKey::Wire(handle),
                enabled: true,
            }
        })
        .collect();
    let mut res = crate::game::test_support::stepped_resources();
    let tree = crate::game::test_support::stepped_tree([1280, 800]);
    let icons = ImageList {
        file: 0,
        cell: [0, 0],
        sheet: [0, 0],
    };
    let popup = MenuPopup::new(MenuKind::FriendAction, tree.root(), items, icons, None);
    for i in 0..actions.len() {
        assert!(popup.entry_text(i, &mut res).is_none(), "pending");
    }
    for key in res.strings().drain_requests() {
        service.request(key);
    }
    let mut landed = 0;
    let start = std::time::Instant::now();
    while landed < actions.len() && start.elapsed().as_secs() < 30 {
        for l in service.poll() {
            res.strings().land(l);
            landed += 1;
        }
        std::thread::yield_now();
    }
    assert_eq!(landed, actions.len(), "both entries resolved");
    let texts: Vec<String> = (0..actions.len())
        .map(|i| popup.entry_text(i, &mut res).expect("ready"))
        .collect();
    // English: "Remove %str1% from my Friends list.",
    // "Ignore %str1%.".
    for t in &texts {
        assert!(t.contains("Qz Acct"), "the entry names the friend: {t:?}");
    }
}

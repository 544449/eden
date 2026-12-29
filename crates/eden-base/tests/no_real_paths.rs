//! A crate above switches `test-support` on for its tests: this one then
//! reaches no file of the user's. Built as they see it, without `cfg(test)`.

use eden_base::{account_store, prefs, profile};

/// Eden's data files, the prefs store and the account store name no real path.
/// Fails when a guard checks `cfg!(test)` alone.
///
/// The only test of its binary, as it sets a variable.
#[test]
fn a_test_build_names_no_real_path() {
    assert_eq!(profile::data_file("eden.toml"), None);
    assert_eq!(account_store::root("AccountInventory"), None);
    let dir = account_store::set_test_root("base-guard");
    assert_eq!(account_store::root("AccountInventory"), Some(dir.clone()));
    // SAFETY: the one test of this binary; no other thread reads variables.
    unsafe { std::env::set_var("EDEN_PREFS", dir.join("eden.toml")) };
    assert_eq!(prefs::store(), None, "not even the named one");
    drop(std::fs::remove_dir_all(&dir));
}

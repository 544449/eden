use super::*;

/// A desktop tree at Normal in a 1280 x 720 frame.
fn tree() -> Tree {
    let heights = eden_ui::game::FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    };
    Tree::new(eden_ui::game::UiScale::new(
        eden_ui::game::ScaleInputs::desktop(eden_ui::game::UiScaleLevel::Normal),
        &heights,
        [1280, 720],
    ))
}

/// Shader Quality Low runs the AO
/// at half resolution, Medium and High at full; `EdenAoHalf` on forces
/// half; the default prefs (High) run half (the row's default
/// is on).
///
/// Fails if only the row counts (Low stays full).
#[test]
fn the_ao_resolution_follows_shader_quality_and_the_row_overrides() {
    assert!(ao_half_for(1, false), "Low: half");
    assert!(!ao_half_for(2, false), "Medium: full");
    assert!(!ao_half_for(3, false), "High: full");
    assert!(ao_half_for(3, true), "the row forces half");
    assert!(ao_half_for(0, false), "below Low reads as Low");
    let defaults = OptionsPrefs::new();
    let quality = defaults.get(PrefId::Enum(enum_pref::SHADER_QUALITY));
    assert_eq!(quality, 3, "the default is High");
    assert!(ao_half_for(
        quality,
        defaults.on(PrefId::Eden(EdenPref::AoHalf))
    ));
}

/// Shader Quality Low turns the contact shadows off whatever the row says;
/// Medium and High follow the row.
///
/// Fails if the row alone counts (Low keeps them on).
#[test]
fn low_shader_quality_turns_the_contact_shadows_off() {
    assert!(!contact_for(1, true), "Low: off");
    assert!(!contact_for(0, true), "below Low reads as Low");
    assert!(contact_for(2, true), "Medium: the row");
    assert!(contact_for(3, true), "High: the row");
    assert!(!contact_for(3, false), "the row off");
    assert_eq!(
        Some(CONTACT_SWITCH),
        EdenPref::ContactShadows.env(),
        "the row's own switch"
    );
}

/// A test build drops the archive's
/// `UiScale` and keeps the other keys, so the Interface size stays unset and
/// the UI lays out at Normal.
///
/// Fails if `imports_client_ui_scale` lacks `!cfg!(any(test, feature = "test-support"))`.
#[test]
fn a_test_build_lays_out_at_normal_over_the_archives_ui_scale() {
    assert!(!imports_client_ui_scale());
    let archive = [
        ("UiScale", "1".to_owned()),
        ("FloaterScale", "50".to_owned()),
    ];
    let interface = PrefId::Enum(enum_pref::INTERFACE_SIZE);

    let mut prefs = OptionsPrefs::new();
    wire::import_ini(
        &mut prefs,
        &ini_pairs(&archive, imports_client_ui_scale(), true, true),
    );
    assert!(!prefs.is_imported(interface));
    assert!(prefs.is_imported(PrefId::Value(value::FLOATER_SCALE)));

    // The window's read keeps it.
    let mut window = OptionsPrefs::new();
    wire::import_ini(&mut window, &ini_pairs(&archive, true, true, true));
    assert_eq!(window.get(interface), 1);
}

/// On the mobile tier Gw.dat's INI (another machine's) leaves the phone's
/// anti-aliasing and interface size alone: MSAA 8x and Extra Large stay
/// out, the tier's None holds; its other rows still come in. Fails if the
/// device filter is dropped.
#[test]
fn the_mobile_tier_keeps_the_ini_device_rows_out() {
    let archive = [
        ("MultiSample", "4".to_owned()),
        ("UiScale", "2".to_owned()),
        ("FloaterScale", "50".to_owned()),
    ];
    let mut prefs = OptionsPrefs::new();
    prefs.set_tier(Some(HwTier::Mobile));
    wire::import_ini(&mut prefs, &ini_pairs(&archive, true, false, true));
    assert!(!prefs.is_imported(PrefId::AntiAlias));
    assert_eq!(prefs.get(PrefId::AntiAlias), 0);
    assert!(!prefs.is_imported(PrefId::Enum(enum_pref::INTERFACE_SIZE)));
    assert!(prefs.is_imported(PrefId::Value(value::FLOATER_SCALE)));
    let mut desktop = OptionsPrefs::new();
    wire::import_ini(&mut desktop, &ini_pairs(&archive, true, true, true));
    assert!(desktop.is_imported(PrefId::AntiAlias));
}

/// The host hands the window one version line, the client's build then Eden's
/// version, and the profile and the game data as its tip, in that order.
///
/// Fails if `version_line` lacks Eden's version.
#[test]
fn child_zero_gets_the_client_and_eden_line_and_the_folders_tip() {
    let (line, tip) = version_line();
    assert!(line.starts_with("Game build"), "{line}");
    assert!(line.contains(" - Eden "), "{line}");
    assert!(tip[0].starts_with("Profile: "), "{tip:?}");
    assert!(tip[1].starts_with("Game data: "), "{tip:?}");
}

/// The number a live start read is taken without another read, and only for
/// the program it was read from: one replaced since, or another one, is read.
///
/// Fails if `of` always reads, takes the noted number for any program (at
/// "replaced"), or does not note what it read.
#[test]
fn a_build_number_is_the_one_of_the_program_in_use() {
    let dir = std::env::temp_dir().join(format!("eden-build-of-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let (exe, other) = (dir.join("Gw.exe"), dir.join("Gw-2.exe"));
    std::fs::write(&exe, b"one").expect("write");
    std::fs::write(&other, b"one").expect("write");
    let reads = std::cell::Cell::new(0);
    let read = |build| {
        let reads = &reads;
        move |_: &Path| {
            reads.set(reads.get() + 1);
            Some(build)
        }
    };
    let builds = ProgramBuild(Mutex::new(None));
    builds.note(FileState::now(&exe).expect("there"), Some(5));
    assert_eq!(builds.of(&exe, read(6)), Some(5), "the live start's");
    assert_eq!(reads.get(), 0);
    std::fs::write(&exe, b"another").expect("write");
    assert_eq!(builds.of(&exe, read(7)), Some(7), "replaced");
    assert_eq!(builds.of(&exe, read(8)), Some(7), "read once");
    assert_eq!(builds.of(&other, read(9)), Some(9), "another file");
    assert_eq!(reads.get(), 2);
    assert_eq!(builds.of(&dir.join("none"), read(1)), None);
    drop(std::fs::remove_dir_all(&dir));
}

#[test]
fn the_default_field_of_view_is_the_viewers() {
    assert!((camera_fov_y(75) - eden_mapdraw::map_controls::FOV_Y).abs() < 1e-5);
}

/// **"Hide Options when entering explorable area" closes
/// the dialog on entering one** (GWToolbox's
/// `hide_when_entering_explorable`, off): off, it stays; on, it closes
/// on the outpost-to-explorable step only, not while staying or loading.
/// Fails when the switch is ignored or the dialog closes at every frame.
#[test]
fn the_hide_in_explorable_switch_closes_the_dialog_on_entering() {
    let mut tree = tree();
    let mut host = OptionsHost::default();
    host.hide_in_explorable(&mut tree, Some(false));
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    host.hide_in_explorable(&mut tree, Some(true));
    assert!(host.is_open(), "off: it stays");
    host.hide_in_explorable(&mut tree, Some(false));
    host.set_pref(PrefId::Eden(EdenPref::OptionsHideInExplorable), 1);
    host.hide_in_explorable(&mut tree, None);
    assert!(host.is_open(), "loading changes nothing");
    host.hide_in_explorable(&mut tree, Some(true));
    assert!(!host.is_open(), "on: entering closes it");
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    host.hide_in_explorable(&mut tree, Some(true));
    assert!(host.is_open(), "reopened in the explorable, it stays");
}

#[test]
fn f11_toggles_the_dialog_and_0xc1_opens_it_on_interface() {
    let mut tree = tree();
    let mut host = OptionsHost::default();
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    assert!(host.is_open());
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    assert!(!host.is_open());
    assert!(!host.action(&mut tree, None, ACTION_OPEN_INTERFACE, true));
    assert!(host.action(&mut tree, None, ACTION_OPEN_INTERFACE, false));
    host.close(&mut tree);
    assert_eq!(host.tab, INTERFACE_TAB);
    // Eden's "Search options": opens the dialog with the
    // search field focused; pressed again it stays open, focused.
    for _ in 0..2 {
        assert!(host.action(&mut tree, None, ACTION_SEARCH, false));
        assert!(host.is_open());
        let focus = tree.key_focus().expect("a focused frame");
        assert_eq!(tree.name(focus), Some("EdenSearch"));
    }
    host.close(&mut tree);
}

/// The search's windows: the thirteen Start menu items Eden has a window
/// for (not Log Out, Party, the leave prompt, nor
/// Options) and the Armory; greyed in the pregame. Catches an inert item
/// listed, the Armory missing, or a world window enabled in the pregame.
#[test]
fn the_search_lists_the_windows_eden_has() {
    use eden_client::start_menu::{Item, Window};
    let world = search_windows(false);
    assert_eq!(world.len(), 14);
    assert!(world.iter().all(|w| w.enabled));
    assert_eq!(world.last().map(|w| w.id), Some(ARMORY_WINDOW));
    for w in &world[..13] {
        let item = u8::try_from(w.id)
            .ok()
            .and_then(Item::new)
            .expect("an item");
        assert!(!matches!(
            item.window(),
            Window::LogoutDialog | Window::Party | Window::LeaveObserve | Window::Options
        ));
    }
    assert!(search_windows(true).iter().all(|w| !w.enabled));
}

/// The Options window's list editors edit the host's
/// lists — "Add" on the hidden words list gives the host a row at
/// once, which its features read; an edit of the row's cell follows.
/// Fails if the host does not read `take_lists`.
#[test]
fn an_options_list_edit_reaches_the_host() {
    use eden_client::qol::lists::ListId;
    let mut tree = tree();
    let mut host = OptionsHost::default();
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    let [add, _, _] = host
        .window
        .as_ref()
        .and_then(|w| w.list_editor(ListId::ChatWords))
        .expect("the words editor")
        .list_buttons();
    assert_eq!(
        host.on_notify(&mut tree, Notify::Activated(add.expect("add"))),
        None
    );
    assert_eq!(host.lists().get(ListId::ChatWords).len(), 1);
}

/// The Mods page edits the texture-pack list. Dropped /
/// added files: the packs go to the top, enabled, the first topmost,
/// and a file that is not a pack is refused; the page's Down button
/// reorders, its tick disables, its Delete removes the pack and its
/// copy; every step is in the list's own file (a reopened list reads
/// it). Fails at the reorder if `ListsHost::set` stores the Mods rows instead
/// of editing the pack list.
#[test]
fn the_mods_page_adds_reorders_disables_and_removes_packs() {
    use eden_client::mods::ModList;
    use eden_client::qol::lists::ListId;
    let _turn = super::lists::packs_turn();
    let root = std::env::temp_dir().join(format!("eden-gmodmenu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (source, mods) = (root.join("source"), root.join("mods"));
    std::fs::create_dir_all(&source).expect("the source folder");
    let files: Vec<std::path::PathBuf> = ["a.dds", "b.TPF", "notes.txt"]
        .iter()
        .map(|name| {
            let path = source.join(name);
            std::fs::write(&path, b"not a real pack").expect("a file");
            path
        })
        .collect();
    let mut tree = tree();
    let mut host = OptionsHost::default();
    host.lists.set_mods_dir(mods.clone());
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    let stored = |mods: &std::path::Path| -> Vec<(String, bool)> {
        ModList::open(mods.to_path_buf())
            .entries()
            .iter()
            .map(|e| (e.file.clone(), e.enabled))
            .collect()
    };
    let pair = |a: &str, b: bool| (a.to_owned(), b);
    // Add / drop.
    assert_eq!(
        host.install_mods(&mut tree, &files).paths,
        [files[2].clone()]
    );
    assert_eq!(stored(&mods), [pair("a.dds", true), pair("b.TPF", true)]);
    assert!(host.lists.take_mods_changed());
    let editor = |host: &OptionsHost| {
        let e = host
            .window
            .as_ref()
            .and_then(|w| w.list_editor(ListId::Mods))
            .expect("the packs' editor");
        (e.rows().to_vec(), e.row_buttons(0), e.cell_frame(0, 0))
    };
    let (rows, [_, down, _], _) = editor(&host);
    assert_eq!(rows[0][..2], ["1".to_owned(), "a.dds".to_owned()]);
    // Reorder: the top pack one down.
    host.on_notify(&mut tree, Notify::Activated(down.expect("down")));
    assert_eq!(stored(&mods), [pair("b.TPF", true), pair("a.dds", true)]);
    // Disable the top pack.
    let (_, _, tick) = editor(&host);
    host.on_notify(&mut tree, Notify::CheckedOff(tick.expect("the tick")));
    assert_eq!(stored(&mods), [pair("b.TPF", false), pair("a.dds", true)]);
    // Remove it: gone from the list and the folder.
    let (_, [_, _, delete], _) = editor(&host);
    host.on_notify(&mut tree, Notify::Activated(delete.expect("delete")));
    assert_eq!(stored(&mods), [pair("a.dds", true)]);
    assert!(!mods.join("b.TPF").exists() && mods.join("a.dds").exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// More packs than the list shows: a tick and two deletes in the editor take
/// only the packs they name, and the packs that were never shown stay listed
/// and on disk. **Fails if** a pack missing from the rows is removed without
/// having been shown, or the editor does not show the pack that moved up.
#[test]
fn a_pack_past_the_lists_limit_survives_an_edit() {
    use eden_client::mods::ModList;
    use eden_client::qol::lists::{ListId, MAX_ROWS};
    let _turn = super::lists::packs_turn();
    let (root, mut tree, mut host) = long_lists("packs");
    let mods = root.join("mods");
    std::fs::create_dir_all(&mods).expect("the packs folder");
    let names: Vec<String> = (0..MAX_ROWS + 2).map(|i| format!("{i}.dds")).collect();
    let mut text = String::new();
    for name in &names {
        std::fs::write(mods.join(name), b"not a real pack").expect("a pack");
        text.push('+');
        text.push_str(name);
        text.push('\n');
    }
    std::fs::write(mods.join("mods.txt"), text).expect("the list");
    let stored = || -> Vec<String> {
        let list = ModList::open(mods.clone());
        list.entries().iter().map(|e| e.file.clone()).collect()
    };
    assert_eq!(stored(), names, "the list as written");
    host.lists.set_mods_dir(mods.clone());
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    let tick = editor_of(&host, ListId::Mods).cell_frame(0, 0);
    host.on_notify(&mut tree, Notify::CheckedOff(tick.expect("the tick")));
    assert_eq!(stored(), names, "a tick removes nothing");
    for gone in 1..=2 {
        let [_, _, delete] = editor_of(&host, ListId::Mods).row_buttons(0);
        host.on_notify(&mut tree, Notify::Activated(delete.expect("delete")));
        assert_eq!(stored(), names[gone..], "only the deleted pack goes");
        assert_eq!(editor_of(&host, ListId::Mods).rows().len(), MAX_ROWS);
    }
    for (i, name) in names.iter().enumerate() {
        assert_eq!(mods.join(name).exists(), i >= 2, "{name}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// 300 markers in the file: an edit leaves 300, each delete takes one, and
/// the file's last marker is still there. **Fails if** the markers past the
/// list's limit are dropped, or the editor does not show the one that moved
/// up (the second delete then takes two).
#[test]
fn a_marker_past_the_lists_limit_survives_an_edit() {
    use eden_client::qol::lists::ListId;
    let (root, mut tree, mut host) = long_lists("markers");
    std::fs::create_dir_all(&root).expect("a temp folder");
    let path = root.join("Markers.json");
    let markers: Vec<String> = (0..300)
        .map(|i| format!(r#"{{"name":"m{i}","x":{i}.5,"y":2,"size":100,"map":7}}"#))
        .collect();
    std::fs::write(&path, format!(r#"{{"markers":[{}]}}"#, markers.join(","))).expect("the file");
    let read = || {
        let text = std::fs::read_to_string(&path).expect("the file");
        eden_client::maps::shapes::parse(&text)
            .expect("json")
            .markers
    };
    let before = read();
    host.lists.set_markers_file(path.clone());
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    let tick = editor_of(&host, ListId::MinimapMarkers).cell_frame(0, 0);
    host.on_notify(&mut tree, Notify::CheckedOff(tick.expect("the tick")));
    let after = read();
    assert!(!after[0].visible);
    assert_eq!(after[1..], before[1..]);
    for gone in 1..=2 {
        let [_, _, delete] = editor_of(&host, ListId::MinimapMarkers).row_buttons(0);
        host.on_notify(&mut tree, Notify::Activated(delete.expect("delete")));
        assert_eq!(read(), before[gone..]);
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// An import with the dialog open: the editor takes the imported rows, and an
/// edit right after it (before a frame) keeps them. **Fails if** the editor
/// keeps its old rows: its next edit then writes them over the import.
#[test]
fn an_edit_after_an_import_keeps_the_imported_rows() {
    use eden_client::qol::lists::ListId;
    let (root, mut tree, mut host) = long_lists("import");
    std::fs::create_dir_all(&root).expect("a temp folder");
    host.lists.set_store(root.join(lists::STORE_FILE));
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    let words = |host: &mut OptionsHost| host.lists().get(ListId::ChatWords).to_vec();
    let [add, _, _] = editor_of(&host, ListId::ChatWords).list_buttons();
    host.on_notify(&mut tree, Notify::Activated(add.expect("add")));
    let mut row = words(&mut host).pop().expect("the added row");
    let text = row.iter().position(String::is_empty).expect("a text cell");
    let mut rows = Vec::new();
    for word in ["first", "second"] {
        row[text] = word.to_owned();
        rows.push(row.clone());
    }
    host.import_list(ListId::ChatWords, rows.clone());
    // The import's frame may come after the dialog's: a click comes first.
    let [add, _, _] = editor_of(&host, ListId::ChatWords).list_buttons();
    host.on_notify(&mut tree, Notify::Activated(add.expect("add")));
    assert_eq!(words(&mut host)[..2], rows, "the import survives a click");
    assert_eq!(editor_of(&host, ListId::ChatWords).rows()[..2], rows);
    let [add, _, _] = editor_of(&host, ListId::ChatWords).list_buttons();
    let before = words(&mut host).len();
    host.on_notify(&mut tree, Notify::Activated(add.expect("add")));
    assert_eq!(words(&mut host).len(), before + 1, "the shown editor edits");
    assert_eq!(words(&mut host)[..2], rows);
    let _ = std::fs::remove_dir_all(&root);
}

/// The undo's reload with the dialog open: the lists come back from the file,
/// the packs from their own list, and an edit of the packs deletes none.
/// **Fails if** the reload leaves the pack rows empty (the editor then shows
/// none) or the editors keep the rows from before it.
#[test]
fn a_reload_shows_the_lists_again_and_keeps_the_packs() {
    use eden_client::qol::lists::ListId;
    let _turn = super::lists::packs_turn();
    let (root, mut tree, mut host) = long_lists("reload");
    let mods = root.join("mods");
    std::fs::create_dir_all(&mods).expect("the packs folder");
    for name in ["a.dds", "b.dds"] {
        std::fs::write(mods.join(name), b"not a real pack").expect("a pack");
    }
    std::fs::write(mods.join("mods.txt"), "+a.dds\n+b.dds\n").expect("the list");
    let store = root.join(lists::STORE_FILE);
    host.lists.set_store(store.clone());
    host.lists.set_mods_dir(mods.clone());
    let row = vec!["gh".to_owned(), "Great Temple".to_owned()];
    host.set_list(ListId::TravelAliases, vec![row]);
    let kept = host.lists().get(ListId::TravelAliases).to_vec();
    assert_eq!(kept.len(), 1);
    let file = std::fs::read(&store).expect("the lists file");
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    host.import_list(ListId::TravelAliases, Vec::new());
    assert_eq!(
        host.lists().get(ListId::TravelAliases),
        Vec::<Vec<String>>::new()
    );

    std::fs::write(&store, file).expect("the undo's write");
    host.reload_stores();
    host.show_lists(&mut tree);
    assert_eq!(host.lists().get(ListId::TravelAliases), kept);
    assert_eq!(editor_of(&host, ListId::TravelAliases).rows(), kept);
    let packs = editor_of(&host, ListId::Mods);
    assert_eq!(packs.rows().len(), 2, "the packs are shown");
    let tick = packs.cell_frame(0, 0);
    host.on_notify(&mut tree, Notify::CheckedOff(tick.expect("the tick")));
    assert!(mods.join("a.dds").exists() && mods.join("b.dds").exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// The undo's reload keeps the values the servers gave (no file holds them)
/// and takes the file's others. **Fails if** the reload starts a model with
/// only the file and the client's own file under it.
#[test]
fn a_reload_keeps_the_servers_values() {
    let root = std::env::temp_dir().join(format!("eden-reload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("a temp folder");
    let store = root.join(eden_client::setup::settings::SETTINGS_FILE);
    let mut host = OptionsHost::default();
    let own = PrefId::Eden(EdenPref::DownloadSpeed);
    let was = host.pref(own);
    host.store = Some(store.clone());
    host.save();
    let file = std::fs::read(&store).expect("eden.toml");
    let served = PrefId::Flag(flag::INVERT_CAMERA);
    let other = 1 - host.pref(served);
    host.prefs.set_character(Some("synthetic".to_owned()));
    assert!(host.prefs.import(served, other));
    host.set_pref(own, 1 - was);
    assert_ne!(host.pref(own), was);

    std::fs::write(&store, file).expect("the undo's write");
    host.reload_stores();
    assert_eq!(host.pref(own), was, "the file's value is back");
    assert_eq!(host.pref(served), other, "the server's value stays");
    assert_eq!(host.prefs.character(), Some("synthetic"));
    let _ = std::fs::remove_dir_all(&root);
}

/// An empty temp folder's path, a tree and a host, for the long-list tests.
fn long_lists(name: &str) -> (std::path::PathBuf, Tree, OptionsHost) {
    let root = std::env::temp_dir().join(format!("eden-long-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    (root, tree(), OptionsHost::default())
}

/// The open dialog's editor of `id`.
fn editor_of(
    host: &OptionsHost,
    id: eden_client::qol::lists::ListId,
) -> &eden_ui::game::list_edit::ListEditor {
    host.window
        .as_ref()
        .and_then(|w| w.list_editor(id))
        .expect("the list's editor")
}

/// An imported option is in effect as one changed in the dialog: its switch
/// is handed to the renderer and an account option waits for the servers'
/// save. One the user's environment fixed is only saved. **Fails if** the
/// import only stores the values, or hands a fixed one over.
#[test]
fn imported_options_are_in_effect_at_once() {
    let reflect = PrefId::Eden(EdenPref::WaterReflections);
    let account = PrefId::Flag(flag::INVERT_CAMERA);
    let name = EdenPref::WaterReflections.env().expect("a switch");
    let mut host = OptionsHost::default();
    let (was, camera) = (host.pref(reflect), host.pref(account));
    let start = EdenPref::WaterReflections.env_text(was);
    eden_render::switches::set(name, start);
    let saves = host.saves;

    host.import_prefs_under(&[(reflect, 1 - was)], &[reflect]);
    assert_eq!(host.pref(reflect), 1 - was);
    let switch = || eden_render::switches::var(name);
    assert_eq!(switch().as_deref(), Some(start), "the environment's stands");

    host.import_prefs(&[(reflect, was), (account, camera)]);
    host.import_prefs(&[(reflect, 1 - was), (account, 1 - camera)]);
    let text = EdenPref::WaterReflections.env_text(1 - was);
    assert_ne!(text, start);
    assert_eq!(switch().as_deref(), Some(text), "handed over");
    assert_eq!(host.saves, saves + 3, "one save each");
    let sent = host.take_prefs_save().expect("the servers' save");
    assert!(sent.account);
    eden_render::switches::set(name, start);
}

/// The Interface page boxes `DnStat` as the client does, labelled with the
/// light's own title (text `0xe21b`), and its pref (window preference `0x0b`)
/// hides and shows the light. Without the light there is no box. Fails if
/// `HUD_WINDOWS`' `DnStat` row is dropped.
#[test]
fn the_interface_page_boxes_the_network_light() {
    use eden_ui::game::inspect::{TextSource, snapshot};
    let heights = eden_ui::game::FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    };
    let scale = eden_ui::game::UiScale::new(
        eden_ui::game::ScaleInputs::desktop(eden_ui::game::UiScaleLevel::Normal),
        &heights,
        [1280, 720],
    );
    let boxes = |tree: &Tree| -> Vec<TextSource> {
        snapshot(tree)
            .rows
            .iter()
            .filter(|r| r.name == Some("DnStat") && r.kind != "net_status")
            .map(|r| r.text)
            .collect()
    };
    let mut tree = Tree::new(scale);
    let mut host = OptionsHost::default();
    assert!(host.action(&mut tree, None, ACTION_OPEN_INTERFACE, false));
    assert_eq!(boxes(&tree), [], "no light, no box");
    host.close(&mut tree);
    let root = tree.root();
    let light = eden_ui::game::net_status::NetStatus::open(&mut tree, root);
    assert!(host.action(&mut tree, None, ACTION_OPEN_INTERFACE, false));
    assert_eq!(boxes(&tree), [TextSource::Authored(0xe21b)]);
    let pref = PrefId::WindowVisible(0x0b);
    assert_ne!(host.pref(pref), 0, "shown by default");
    host.apply_windows(&mut tree);
    assert!(tree.visible(light.frame));
    host.set_pref(pref, 0);
    host.apply_windows(&mut tree);
    assert!(!tree.visible(light.frame), "the box off hides the light");
    host.set_pref(pref, 1);
    host.apply_windows(&mut tree);
    assert!(tree.visible(light.frame));
}

/// A toolbox window dragged for many frames writes the prefs file once, when
/// a frame passes without a change, not once per frame of the drag; another
/// pref still writes at once. **Fails if** every geometry change saves.
#[test]
fn a_dragged_window_saves_once_when_it_settles() {
    let mut host = OptionsHost::default();
    let x = PrefId::ToolboxWindow(0, eden_client::options::toolbox_window::POS_X);
    for frame in 0..30_u32 {
        host.set_pref(x, 100 + frame);
        host.settle_save();
    }
    assert_eq!(host.saves, 0, "no write during the drag");
    host.settle_save();
    assert_eq!(host.saves, 1, "one write once it settles");
    host.settle_save();
    assert_eq!(host.saves, 1, "nothing more to write");
    host.set_pref(PrefId::Eden(EdenPref::OptionsHideInExplorable), 1);
    assert_eq!(host.saves, 2, "another pref writes at once");
    // Day and Night's window sets many at once, or one every frame.
    for pref in EdenPref::ALL.iter().filter(|p| p.is_day_night()) {
        host.set_pref(PrefId::Eden(*pref), 1);
    }
    host.settle_save();
    assert_eq!(host.saves, 2, "no write for each");
    host.settle_save();
    assert_eq!(host.saves, 3, "one write for all");
}

/// A slider of the dialog dragged for many frames writes the prefs file once,
/// when it settles; a change of the last frame before the dialog or the game
/// closes is written then. **Fails if** each change saves, or a close or the
/// drop does not.
#[test]
fn a_dragged_slider_saves_once_and_a_close_saves_it() {
    use eden_ui::game::widgets::slider::Slider;
    let mut tree = tree();
    let mut host = OptionsHost::default();
    let drag = |host: &mut OptionsHost, tree: &mut Tree, to: f32| {
        let slider = tree
            .find_by_hash(eden_ui::game::tree::frame_name_hash("SliderMaster"))
            .expect("the master volume");
        tree.control_mut::<Slider>(slider)
            .expect("a slider")
            .set_value(to);
        assert_eq!(host.on_notify(tree, Notify::Activated(slider)), None);
    };
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    for to in [0.1, 0.2, 0.3, 0.4] {
        drag(&mut host, &mut tree, to);
        host.settle_save();
    }
    assert_eq!(host.saves, 0, "no write during the drag");
    host.settle_save();
    assert_eq!(host.saves, 1, "one write once it settles");

    drag(&mut host, &mut tree, 0.5);
    host.close(&mut tree);
    assert_eq!(host.saves, 2, "the dialog closing writes it");

    let file = std::env::temp_dir().join(format!("eden-options-{}.toml", std::process::id()));
    let _ = std::fs::remove_file(&file);
    host.store = Some(file.clone());
    assert!(host.action(&mut tree, None, ACTION_OPEN, false));
    drag(&mut host, &mut tree, 0.6);
    assert!(!file.exists(), "still waiting");
    drop(host);
    assert!(file.exists(), "the game closing writes it");
    let _ = std::fs::remove_file(&file);
}

/// Value `0x25` changed in the dialog asks the open window once per change
/// of its mode, every way between the three rows (row 2, windowed full
/// screen, is its own mode); an unchanged value asks nothing, and a value
/// the user's environment fixed never asks. Without `window_mode_change`'s call
/// the window keeps its mode until a restart.
#[test]
fn a_window_mode_change_asks_the_window_once_per_change() {
    let id = PrefId::Value(value::SCREEN_BORDERLESS);
    let mut host = OptionsHost::default();
    host.mode_sent = Some(WindowMode::Windowed);
    let change = |host: &mut OptionsHost, row: u32, fixed: &[PrefId]| {
        let _ = host.prefs.set(id, row);
        host.window_mode_change(&[id], fixed)
    };
    assert_eq!(
        change(&mut host, 1, &[]),
        Some(WindowMode::Borderless),
        "row 0 -> 1"
    );
    assert_eq!(
        change(&mut host, 2, &[]),
        Some(WindowMode::FullScreen),
        "row 1 -> 2"
    );
    assert_eq!(change(&mut host, 2, &[]), None, "unchanged");
    assert_eq!(
        change(&mut host, 0, &[]),
        Some(WindowMode::Windowed),
        "row 2 -> 0"
    );
    assert_eq!(
        change(&mut host, 2, &[]),
        Some(WindowMode::FullScreen),
        "row 0 -> 2"
    );
    assert_eq!(
        change(&mut host, 1, &[]),
        Some(WindowMode::Borderless),
        "row 2 -> 1"
    );
    assert_eq!(
        change(&mut host, 0, &[id]),
        None,
        "the environment fixed it"
    );
    let other = PrefId::Flag(flag::VERTICAL_SYNC);
    assert_eq!(host.window_mode_change(&[other], &[]), None, "another pref");
    // The commands the rows send: row 2 covers the monitor, row 1 does not.
    assert_eq!(
        WindowMode::FullScreen.command(),
        eden_platform::WindowCommand::SetWindowMode {
            borderless: true,
            cover_monitor: true
        }
    );
    assert_eq!(
        WindowMode::Borderless.command(),
        eden_platform::WindowCommand::SetWindowMode {
            borderless: true,
            cover_monitor: false
        }
    );
    assert_eq!(WindowMode::from_pref(2).switch_text(), "2");
}

/// "Shadow quality" sizes Eden's sun shadow map: Ultra 4096, High 3072, Off
/// to Medium 2048, each one of the "Shadow map size" row's sides.
#[test]
fn shadow_quality_picks_the_sun_shadow_side() {
    let sides = [0, 1, 2, 3, 4].map(shadow_size_for);
    assert_eq!(sides, ["2048", "2048", "2048", "3072", "4096"]);
    for side in sides {
        assert!(
            eden_render::shadow::settings::SIZES.contains(&side.parse().unwrap_or(0)),
            "{side} is one of the row's sides"
        );
    }
}

/// "Undo Changes" is made disabled, turns on once a listed window's box
/// differs from how the Interface page found it, and puts it back, off
/// again.
#[test]
fn undo_changes_puts_the_interface_back_as_the_page_found_it() {
    let mut tree = tree();
    let mut host = OptionsHost::default();
    assert!(host.action(&mut tree, None, ACTION_OPEN_INTERFACE, false));
    host.customize(&mut tree);
    let undo = tree
        .find_by_hash(eden_ui::game::tree::frame_name_hash("BtnUndoChanges"))
        .expect("the button");
    assert!(!tree.is_enabled(undo), "off until something changes");
    let pref = PrefId::WindowVisible(HUD_WINDOWS[0].pref);
    let was = host.pref(pref);
    host.set_pref(pref, u32::from(was == 0));
    host.customize(&mut tree);
    assert!(tree.is_enabled(undo), "a box changed");
    assert_eq!(
        host.on_notify(&mut tree, eden_ui::game::Notify::Activated(undo)),
        None
    );
    assert_eq!(host.pref(pref), was, "back as the page found it");
    host.customize(&mut tree);
    assert!(!tree.is_enabled(undo), "off again");
    host.close(&mut tree);
}

/// `EDEN_HW_TIER` pins the tier whatever the run and the device: a name
/// wins over a shot run, over Android and over the probe (which is not
/// asked); `reference` and an unknown name are the reference.
///
/// Fails if the probe is asked first.
#[test]
fn hw_tier_env_pins_the_tier() {
    let never = || -> Option<HwClass> { panic!("the probe is not asked") };
    assert_eq!(
        decide_tier(Some("integrated"), true, true, never),
        Some(HwTier::Integrated)
    );
    assert_eq!(
        decide_tier(Some("discrete"), false, false, never),
        Some(HwTier::Discrete)
    );
    assert_eq!(decide_tier(Some("reference"), false, false, never), None);
    assert_eq!(decide_tier(Some("fastest"), false, false, never), None);
}

/// A shot run or a test build takes the reference (every spec default),
/// so pictures do not change with the machine; else Android is mobile and
/// a desktop takes the probe's class.
#[test]
fn shot_runs_take_the_reference_tier() {
    let discrete = || Some(HwClass::Discrete);
    assert_eq!(decide_tier(None, true, false, discrete), None);
    assert_eq!(decide_tier(None, true, true, discrete), None);
    assert_eq!(
        decide_tier(None, false, true, discrete),
        Some(HwTier::Mobile)
    );
    assert_eq!(
        decide_tier(None, false, false, discrete),
        Some(HwTier::Discrete)
    );
    assert_eq!(
        decide_tier(None, false, false, || Some(HwClass::SmallCard)),
        Some(HwTier::SmallCard)
    );
    assert_eq!(decide_tier(None, false, false, || None), None, "no device");
}

/// A switch the user's environment set stands: the tier's default is not
/// exported over it, while the other switches take the tier's.
///
/// Fails without the `fixed` filter.
#[test]
fn user_env_beats_tier() {
    let mut prefs = OptionsPrefs::new();
    prefs.set_tier(Some(HwTier::Integrated));
    let shadows = PrefId::Eden(EdenPref::Shadows);
    let far = EdenPref::ShadowFarHalf.env().expect("a switch");
    let exports = eden_exports(&prefs, &[shadows]);
    let name = EdenPref::Shadows.env().expect("a switch");
    assert!(
        exports.iter().all(|&(n, _)| n != name),
        "the user's EDEN_SHADOWS stands"
    );
    assert!(
        exports.contains(&(far, "1")),
        "the tier's far-half goes out"
    );
    let all = eden_exports(&prefs, &[]);
    assert!(
        all.contains(&(name, "dynamic")),
        "unfixed: the tier's dynamic"
    );
}

/// The map shot's variable (`EDEN_SHOT`: the headless map shot and every timing run)
/// makes a reference run, as the UI shots do: the tier is the reference
/// whatever the probe says. A window's frame timing keeps its own tier.
///
/// Fails if `map_shot::SHOT_ENV` is not in the list.
#[test]
fn the_map_shot_takes_the_reference_tier() {
    for env in [
        eden_base::run_env::MAP_SHOT_ENV,
        eden_base::run_env::WORLD_SHOT_ENV,
    ] {
        let reference = reference_run(|name| name == env);
        assert!(reference, "{env}");
        assert_eq!(
            decide_tier(None, reference, false, || Some(HwClass::Integrated)),
            None
        );
    }
    assert!(!reference_run(|_| false), "a plain run probes");
    assert!(
        !reference_run(|name| name == eden_base::frame_timing::FRAME_TIMING_ENV),
        "a window's timing probes"
    );
}

/// With no language chosen in Eden the first screen opens in the one the
/// client saved; one chosen in Eden wins, English too; a value that is no
/// language, one that does not read and a missing one are English. A test
/// build never takes this machine's own. Catches the client's language ignored,
/// or put over the player's choice.
#[test]
fn a_first_start_takes_the_clients_text_language() {
    use eden_client::setup::settings::SETTINGS_FILE;
    const GERMAN: Language = Language(3);
    // The client's file, made up: UTF-16 with its mark.
    let client = |line: &str| {
        let text = format!("\u{feff}[Prefs]\r\nVolUi=7\r\n{line}\r\nUiScale=1\r\n");
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        wire::read_ini(&bytes).expect("the pairs")
    };
    let first = |line: &str| language_at_start(OptionsPrefs::new(), &client(line));
    assert_eq!(first("Language=3"), GERMAN);
    assert_eq!(first("Language=17"), Language(17));
    for none in [
        "Language=11",
        "Language=4294967295",
        "Language=de",
        "Language=",
        "AudioLanguage=3",
    ] {
        assert_eq!(first(none), Language::ENGLISH, "{none}");
    }
    assert_eq!(
        language_at_start(OptionsPrefs::new(), &[]),
        Language::ENGLISH,
        "no file"
    );

    assert!(!imports_client_language(), "a test build");
    let kept = ini_pairs(&client("Language=3"), true, true, false);
    assert!(kept.iter().all(|(key, _)| *key != LANGUAGE_KEY));
    assert_eq!(kept.len(), 2, "the other keys stay");

    // The host over the same pairs: English picked there is saved and wins.
    let root = std::env::temp_dir().join(format!("eden-first-language-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("the folder");
    let mut host = OptionsHost::default();
    host.set_folder(&root);
    wire::import_ini(&mut host.prefs, &client("Language=3"));
    assert_eq!(host.language_request(), Some(GERMAN));
    host.set_pref(LANGUAGE, u32::from(Language::ENGLISH.0));
    assert_eq!(host.language_request(), Some(Language::ENGLISH));
    let saved = load_file(Some(&root.join(SETTINGS_FILE)));
    assert_eq!(
        language_at_start(saved, &client("Language=3")),
        Language::ENGLISH,
        "chosen in Eden"
    );
    std::fs::remove_dir_all(&root).expect("cleaned up");
}

/// The text language is English at first, is kept in the prefs file and read
/// back before the screens are built, asks its host once per change, and is
/// English again for a value that is no language.
///
/// Fails if `set_language` does not save.
#[test]
fn the_text_language_is_saved_and_an_unknown_one_is_english() {
    use eden_client::setup::settings::SETTINGS_FILE;
    const GERMAN: Language = Language(3);
    const POLISH: Language = Language(9);
    let root = std::env::temp_dir().join(format!("eden-language-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("the folder");
    let file = root.join(SETTINGS_FILE);
    let at_start = || language_of(&load_file(Some(&file)));
    assert_eq!(at_start(), Language::ENGLISH, "no file");

    let mut host = OptionsHost::default();
    host.set_folder(&root);
    assert_eq!(host.language_request(), None, "the screens opened in it");
    assert_eq!(host.take_language_told(), None, "the flow starts with it");
    // F8: applied by the window already, and saved.
    host.set_language(GERMAN);
    assert_eq!(host.language_request(), None);
    assert_eq!(
        host.take_language_told(),
        Some(3),
        "the login server is told"
    );
    assert_eq!(at_start(), GERMAN);
    // The dialog's list.
    host.set_pref(LANGUAGE, u32::from(POLISH.0));
    assert_eq!(host.language_request(), Some(POLISH));
    assert_eq!(host.language_request(), None, "once");
    assert_eq!(host.take_language_told(), Some(9));
    assert_eq!(host.take_language_told(), None, "once");
    assert_eq!(at_start(), POLISH);

    let saved = std::fs::read_to_string(&file).expect("the file");
    for unknown in ["11", "99", "-1", "\"de\""] {
        let text = saved.replace("\nLanguage = 9", &format!("\nLanguage = {unknown}"));
        assert_ne!(text, saved, "the line: {saved}");
        std::fs::write(&file, text).expect("written");
        assert_eq!(at_start(), Language::ENGLISH, "{unknown}");
    }
    std::fs::remove_dir_all(&root).expect("cleaned up");
}

/// Every client graphics option a switch stands for is fixed by the user's
/// own variable, and by that one alone. Fails if a pair is missing from
/// `fixed_by`'s list.
#[test]
fn a_graphics_switch_the_user_set_fixes_its_option() {
    for (name, id) in [
        ("EDEN_TEX_FILTER", PrefId::Value(value::TEX_FILTER_MODE)),
        ("EDEN_TEXTURE_LOD", PrefId::Value(value::TEXTURE_LOD)),
        (
            "EDEN_TERRAIN_QUALITY",
            PrefId::Enum(enum_pref::TERRAIN_QUALITY),
        ),
        (
            "EDEN_WATER_REFLECT_DETAIL",
            PrefId::Enum(enum_pref::REFLECTIONS),
        ),
        ("EDEN_POST_PROCESS", PrefId::Flag(flag::POST_PROCESS)),
    ] {
        assert_eq!(fixed_by(|set| set == name), [id], "{name}");
    }
    assert_eq!(fixed_by(|_| false), []);
}

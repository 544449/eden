//! Tests of the import from `GWToolbox`, on made-up files.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use std::path::{Path, PathBuf};

use super::*;
use crate::options::SPECS;

/// A folder of its own, removed at the end.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("eden-toolbox-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn put(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn plan(&self) -> ImportPlan {
        plan_of(&self.0)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn plan_of(folder: &Path) -> ImportPlan {
    folder::read(folder).expect("a settings folder").plan(
        &OptionsPrefs::new(),
        &Lists::default(),
        None,
    )
}

fn new_of(plan: &ImportPlan, pref: EdenPref) -> Option<u32> {
    let id = PrefId::Eden(pref);
    plan.prefs.iter().find(|c| c.id == id).map(|c| c.new)
}

fn list(plan: &ImportPlan, id: ListId) -> Vec<Vec<String>> {
    let rows = plan.lists.iter().find(|(l, _)| *l == id);
    rows.map_or_default(|(_, rows)| rows.clone())
}

fn file(plan: &ImportPlan, f: ShareFile) -> Option<&str> {
    let found = plan.files.iter().find(|(x, _)| *x == f);
    found.map(|(_, text)| text.as_str())
}

const MODULES: &str = "configs/default/modules";

/// Every row names a setting once, its conversion fits its option's domain,
/// its default (theirs) is one the option can hold, and no row names a
/// secret. Catches a colour row on a number, a percent on a check box, a
/// password in the table.
#[test]
fn every_row_fits_its_option() {
    let mut seen = std::collections::BTreeSet::new();
    for row in table::ROWS {
        let name = format!("{} / {}", row.section, row.key);
        assert!(seen.insert(name.clone()), "{name} twice");
        let spec = SPECS
            .iter()
            .find(|s| s.id == PrefId::Eden(row.pref))
            .expect("a spec");
        let fits = match row.how {
            As::Switch | As::Reversed => spec.domain == Domain::Bool,
            As::Nearest => matches!(spec.domain, Domain::Set(_)),
            As::Colour => spec.domain == Domain::Range(0, u32::MAX),
            As::Number | As::Times(_) | As::Plus(_) => {
                matches!(spec.domain, Domain::Range(..))
                    && spec.domain != Domain::Range(0, u32::MAX)
            }
        };
        assert!(fits, "{name}: {:?} on {:?}", row.how, spec.domain);
        for word in ["password", "token", "api_key", "apikey", "secret", "email"] {
            assert!(!row.key.contains(word), "{name} is a secret");
        }
    }
}

/// The newer files: a changed setting comes over in Eden's units, one at
/// `GWToolbox`'s default does not, nor does anything of a module that is
/// switched off; a widget is shown when it and its module are.
#[test]
fn changed_settings_come_over() {
    let t = Temp::new("changed");
    t.put(
        &format!("{MODULES}/Health.json"),
        r#"{"visible":true,"hide_in_outpost":true,"font_size_header":19,"font_size_perc_value":0}"#,
    );
    t.put(
        &format!("{MODULES}/Skill Range Rings.json"),
        r#"{"opacity":0.25,"color_aoe":"0x80112233","z_lift":5}"#,
    );
    t.put(
        &format!("{MODULES}/Game Settings.json"),
        r#"{"disable_camera_smoothing":true,"remember_online_status":true}"#,
    );
    t.put(
        &format!("{MODULES}/Clock.json"),
        r#"{"visible":true,"use_24h_clock":false}"#,
    );
    t.put(
        &format!("{MODULES}/Toolbox Modules.json"),
        r#"{"Clock":false,"Health":true}"#,
    );
    let plan = t.plan();
    assert_eq!(new_of(&plan, EdenPref::HealthWidget), Some(1));
    assert_eq!(new_of(&plan, EdenPref::HealthHideOutpost), Some(1));
    assert_eq!(new_of(&plan, EdenPref::HealthTextHeader), Some(18));
    assert_eq!(new_of(&plan, EdenPref::HealthTextPercent), Some(0));
    assert_eq!(new_of(&plan, EdenPref::SkillRingsOpacity), Some(25));
    assert_eq!(
        new_of(&plan, EdenPref::SkillRingsAoeColour),
        Some(0x8011_2233)
    );
    assert_eq!(new_of(&plan, EdenPref::SkillRingsLift), None);
    assert_eq!(new_of(&plan, EdenPref::CameraSmoothing), Some(0));
    assert_eq!(new_of(&plan, EdenPref::RememberOnlineStatus), None);
    assert_eq!(new_of(&plan, EdenPref::ClockWidget), None);
    assert_eq!(new_of(&plan, EdenPref::ClockWidget24h), None);
}

/// Values outside an option's range end at its nearer end; ones that do not
/// read change nothing.
#[test]
fn odd_values_stay_in_bounds() {
    let range = Domain::Range(5, 500);
    let text = |s: &str| Value::String(s.to_owned());
    assert_eq!(
        convert(As::Number, &Value::Number(9000.0), range),
        Some(500)
    );
    assert_eq!(convert(As::Number, &Value::Number(-3.0), range), Some(5));
    assert_eq!(convert(As::Plus(100), &text("-20.0"), range), Some(80));
    assert_eq!(convert(As::Number, &text("nan"), range), None);
    assert_eq!(convert(As::Number, &text("wide"), range), None);
    assert_eq!(convert(As::Switch, &text("perhaps"), Domain::Bool), None);
    assert_eq!(convert(As::Switch, &text("On"), Domain::Bool), Some(1));
    let colours = Domain::Range(0, u32::MAX);
    assert_eq!(
        convert(As::Colour, &text("0xFFC0C0BF"), colours),
        Some(0xFFC0_C0BF)
    );
    assert_eq!(convert(As::Colour, &text("red"), colours), None);
}

/// The older `.ini` alone: options, lists with numbered keys, hotkeys,
/// builds, hero builds and markers.
#[test]
fn the_older_files_come_over() {
    let t = Temp::new("older");
    t.put(
        "GWToolbox.ini",
        "\u{feff}; made up\n[Health]\nvisible = true\nhide_in_outpost = true\n\
         [Chat Command Aliases]\n10:zz = /age\n2:yy = /resign\n\
         [Travel]\nalias_count = 1\nAlias0_key = home\nAlias0_map = 55\nAlias0_district = 3\n\
         dest_count = 1\nDest0 = 81\n\
         [Party Window]\n1234 = Friendly Moa\u{1}55\nparty_sorting_count = 1\n\
         party_sorting_0_map_id = 0\nparty_sorting_0_party_size = 8\n\
         party_sorting_0_profession_count = 2\nparty_sorting_0_profession_0 = 257\n\
         party_sorting_0_profession_1 = 768\n\
         [Item Filter]\nalways_hide_for_party = [[1045,\"Scroll\"]]\n\
         [Pcons]\ncupcake_threshold = 33\n\
         [hotkey-0001:SendChat]\nkey_combo = 65\nactive = true\nmsg = age\nchannel = /\n",
    );
    t.put(
        "builds.ini",
        "[builds001]\nbuildname = Test Team\ncount = 1\nname0 = One\ntemplate0 = OQASEZ\n\
         pcons0 = cupcake,apple\n[preferred_skill_orders]\nOQASEZ = 1\n",
    );
    t.put(
        "herobuilds.ini",
        "[herobuildgroup0]\nname = Farm\nsort_order = 0\n\
         [builds000]\nbuildname = Test Heroes\ngroup = Farm\nname1 = Two\ntemplate1 = OQASEZ\n\
         heroid1 = 2\nbehavior1 = 2\n",
    );
    t.put(
        "Markers.ini",
        "[custommarker000]\nname = Spot\nx = 10.0\ny = -20.0\nsize = 50\nshape = 1\n\
         map = 55\ncolor = 0xFF112233\n",
    );
    t.put("FilterByContent.txt", "first\n\n second \n");
    let plan = t.plan();
    assert_eq!(new_of(&plan, EdenPref::HealthWidget), Some(1));
    assert_eq!(new_of(&plan, EdenPref::HealthHideOutpost), Some(1));
    assert_eq!(
        list(&plan, ListId::CommandAliases),
        [["yy", "/resign"], ["zz", "/age"]]
    );
    assert_eq!(
        list(&plan, ListId::TravelAliases),
        [["home", "55", "3", "0"]]
    );
    assert_eq!(list(&plan, ListId::TravelDestinations), [["81", "0", "0"]]);
    assert_eq!(
        list(&plan, ListId::SpecialNpcs),
        [["Friendly Moa", "1234", "55"]]
    );
    assert_eq!(list(&plan, ListId::PartySort), [["0", "8", "1/1 3/0"]]);
    assert_eq!(list(&plan, ListId::DropsHideParty), [["Scroll", "1045"]]);
    assert_eq!(list(&plan, ListId::ChatWords), [["first"], ["second"]]);
    assert_eq!(list(&plan, ListId::PreferredSkillOrders), [["OQASEZ"]]);
    let cupcake = list(&plan, ListId::Pcons);
    assert!(cupcake.contains(&vec!["cupcake".into(), "33".into(), "1".into()]));
    let (keys, notes) =
        crate::qol::hotkeys::decode(file(&plan, ShareFile::Hotkeys).expect("hotkeys"));
    assert_eq!((keys.len(), notes.len()), (1, 0));
    let teams = crate::qol::builds::parse_builds(file(&plan, ShareFile::Builds).unwrap()).unwrap();
    assert_eq!(teams[0].name, "Test Team");
    assert_eq!(teams[0].builds[0].pcons, ["cupcake", "apple"]);
    let heroes = file(&plan, ShareFile::HeroBuilds).unwrap();
    let heroes = crate::qol::builds::parse_hero_builds(heroes).unwrap();
    assert_eq!((heroes[0].builds.len(), heroes[0].builds[1].hero), (8, 2));
    let markers = crate::maps::shapes::parse(file(&plan, ShareFile::Markers).unwrap()).unwrap();
    assert_eq!(markers.markers[0].name, "Spot");
    assert_eq!(markers.markers[0].colour, 0xFF11_2233);
}

/// The newer lists and hotkeys; a key the JSON has wins over the older
/// file's, an empty list too.
#[test]
fn the_newer_lists_come_over() {
    let t = Temp::new("newer");
    t.put(
        &format!("{MODULES}/Hotkeys.json"),
        r#"{"hotkeys":[{"type":"SendChat","fields":{"key_combo":"65","msg":"age","channel":"/","active":"true"}},
            {"type":"Unheard","fields":{"active":"true"}}]}"#,
    );
    t.put(
        &format!("{MODULES}/Travel.json"),
        r#"{"user_aliases":[{"alias":"home","map_id":55,"district":1,"district_number":2}],"user_destinations":[]}"#,
    );
    t.put(
        &format!("{MODULES}/Minimap.json"),
        r#"{"range_circles":[{"label":"Test","radius":777,"line_thickness":2,"color":"0xFF112233","visible":true,"on_target":true}]}"#,
    );
    t.put(
        &format!("{MODULES}/Health.json"),
        r#"{"thresholds":[{"active":false,"name":"Low","modelId":0,"skillId":0,"mapId":0,"value":20,"color":"0xFF112233"}]}"#,
    );
    t.put(
        "GWToolbox.ini",
        "[Travel]\nalias_count = 1\nAlias0_key = old\nAlias0_map = 1\ndest_count = 1\nDest0 = 81\n\
         [hotkey-0001:SendChat]\nkey_combo = 66\nmsg = old\nchannel = /\n",
    );
    let plan = t.plan();
    assert_eq!(
        list(&plan, ListId::TravelAliases),
        [["home", "55", "1", "2"]]
    );
    assert_eq!(list(&plan, ListId::TravelDestinations), [[""; 0]; 0]);
    assert_eq!(
        list(&plan, ListId::RangeCircles),
        [["1", "Test", "777", "1", "2", "#112233FF"]]
    );
    assert_eq!(
        list(&plan, ListId::HealthThresholds),
        [["0", "Low", "0", "0", "0", "20", "#112233FF"]]
    );
    let keys = file(&plan, ShareFile::Hotkeys).expect("hotkeys");
    assert_eq!(crate::qol::hotkeys::decode(keys).0.len(), 1);
    assert!(!keys.contains("old"), "{keys}");
    assert_eq!(plan.refused, 1);
}

/// Lists as they start in `GWToolbox` and files without an entry change
/// nothing: an import never empties Eden's builds, markers or hotkeys.
#[test]
fn nothing_changed_is_an_empty_plan() {
    let t = Temp::new("unchanged");
    t.put(&format!("{MODULES}/Hotkeys.json"), r#"{"hotkeys":[]}"#);
    t.put(&format!("{MODULES}/Travel.json"), r#"{"user_aliases":[]}"#);
    t.put(
        "configs/default/builds.json",
        r#"{"preferred_skill_orders":[],"teambuilds":[]}"#,
    );
    t.put(
        "configs/default/herobuilds.json",
        r#"{"groups":[],"teambuilds":[]}"#,
    );
    t.put(
        "configs/default/Markers.json",
        r#"{"lines":[],"markers":[],"polygons":[]}"#,
    );
    assert_eq!(t.plan(), ImportPlan::default());
}

/// An item list in another order is the same list; a shorter one is not.
#[test]
fn an_item_list_in_another_order_changes_nothing() {
    let t = Temp::new("order");
    let mut rows = defaults(ListId::DropsKeepParty);
    assert!(rows.len() > 1, "a list with rows");
    rows.reverse();
    let put = |rows: &[ListRow]| {
        let items: Vec<String> = rows
            .iter()
            .map(|r| format!("\"{}\":\"{}\"", r[1], r[0]))
            .collect();
        let text = format!("{{\"dont_hide_for_party\":{{{}}}}}", items.join(","));
        t.put(&format!("{MODULES}/Item Filter.json"), &text);
    };
    put(&rows);
    assert_eq!(t.plan(), ImportPlan::default());
    put(&rows[1..]);
    assert_eq!(
        list(&t.plan(), ListId::DropsKeepParty).len(),
        rows.len() - 1
    );
}

/// Keys, tokens and passwords in the files reach no part of the plan.
#[test]
fn no_secret_is_taken() {
    let t = Temp::new("secret");
    let secret = "MADE-UP-SECRET";
    for (module, key) in [
        ("Twitch", "irc_password"),
        ("Teamspeak 3", "teamspeak3_api_key"),
        ("Teamspeak 5", "teamspeak5_api_key"),
        ("Text-to-speech", "elevenlabs_api_key"),
        ("Reroll", "return_password"),
    ] {
        t.put(
            &format!("{MODULES}/{module}.json"),
            &format!(r#"{{"{key}":"{secret}","enabled":true}}"#),
        );
    }
    let plan = t.plan();
    assert!(!format!("{plan:?}").contains(secret), "{plan:?}");
}

/// A shown widget keeps its place, the module's own over the layout file's;
/// a hidden one's is not taken, and what Eden has beside them stays.
#[test]
fn shown_widgets_keep_their_places() {
    let t = Temp::new("places");
    t.put(
        "configs/default/interface.ini",
        "[Window][Health]\nPos=100,200\nSize=150,100\nCollapsed=0\n\n\
         [Window][Timer]\nPos=1,2\nSize=3,4\n\n[Window][Distance]\nPos=-5,2\nSize=3,4\n\n\
         [Window][Vanquish]\nPos=9,9\nSize=9,9\n",
    );
    t.put(&format!("{MODULES}/Health.json"), r#"{"visible":true}"#);
    t.put(
        &format!("{MODULES}/Timer.json"),
        r#"{"visible":true,"normal_pos":[10.4,20],"normal_size":[30,40]}"#,
    );
    t.put(&format!("{MODULES}/Distance.json"), r#"{"visible":true}"#);
    t.put(&format!("{MODULES}/Vanquish.json"), r#"{"visible":false}"#);
    let box_ = folder::read(&t.0).unwrap();
    let text = box_.layout("Kept 1 1 1 1\nQolHealth 5 5 5 5\n").unwrap();
    let layout = WidgetLayout::parse(&text);
    assert_eq!(layout.get("Kept"), Some([1; 4]));
    assert_eq!(layout.get("QolHealth"), Some([100, 200, 150, 100]));
    assert_eq!(layout.get("TimerWidget"), Some([10, 20, 30, 40]));
    assert_eq!(layout.get("QolDistance"), None);
    assert_eq!(layout.get("VanquishWidget"), None);
    assert_eq!(box_.layout(&text), None);
}

/// This computer's folder is found first, else the one written last; a
/// folder without settings is none; the picked one may be the computer's, a
/// config's or the one above.
#[test]
fn the_folder_is_found() {
    let t = Temp::new("found");
    t.put(
        "GWToolboxpp/OTHER-PC/GWToolbox.ini",
        "[Health]\nvisible = true\n",
    );
    t.put("GWToolboxpp/EMPTY/readme.txt", "nothing");
    let documents = [t.0.join("absent"), t.0.clone()];
    let root = t.0.join("GWToolboxpp");
    let other = Some(root.join("OTHER-PC"));
    assert_eq!(folder::find(&documents, Some("THIS-PC")), other);
    assert_eq!(folder::find(&documents, None), other);
    t.put(
        "GWToolboxpp/THIS-PC/configs/default/modules/Health.json",
        r#"{"visible":true}"#,
    );
    let own = root.join("THIS-PC");
    assert_eq!(folder::find(&documents, Some("THIS-PC")), Some(own.clone()));
    assert!(folder::find(&[t.0.join("absent")], Some("THIS-PC")).is_none());
    for picked in [own.clone(), own.join("configs").join("default"), root] {
        let plan = plan_of(&picked);
        assert_eq!(new_of(&plan, EdenPref::HealthWidget), Some(1), "{picked:?}");
    }
    assert!(folder::read(&t.0.join("GWToolboxpp").join("EMPTY")).is_none());
}

/// Cut, huge or foreign bytes: read as nothing, never a panic.
#[test]
fn broken_files_are_left_out() {
    let t = Temp::new("broken");
    t.put(&format!("{MODULES}/Health.json"), r#"{"visible":tr"#);
    t.put(&format!("{MODULES}/Clock.json"), "[1,2,3]");
    t.put(
        &format!("{MODULES}/Timer.json"),
        r#"{"visible":{"a":[]},"normal_pos":[1]}"#,
    );
    t.put("configs/default/builds.json", "{\"teambuilds\":[{\"name\":");
    t.put("configs/default/Markers.json", "\u{0}\u{1}");
    std::fs::write(t.0.join("GWToolbox.ini"), [0xff, b'[', b'\n', b'=', 0xfe]).unwrap();
    assert_eq!(t.plan(), ImportPlan::default());
}

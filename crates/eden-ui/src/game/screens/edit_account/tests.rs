use eden_client::PregameCharacters;
use eden_client::session::access_key::AddKeyOutcome;
use eden_client::ui_strings::StringKey;

use super::content::{self, lists};
use super::*;
use crate::game::screens::{PregameEvent, PregameModel, PregameUi, Screen, login};

fn setup() -> (Tree, Resources, PregameUi, PregameModel) {
    let model = PregameModel::demo();
    let (tree, res, ui) =
        crate::game::test_support::pregame_ui([1280, 800], Screen::CharSelect, &model);
    (tree, res, ui, model)
}

/// Character select's `EditAcct` click, through the screens.
fn open(tree: &mut Tree, res: &mut Resources, ui: &mut PregameUi, model: &PregameModel) {
    let edit = ui
        .char_select()
        .and_then(|c| c.ids().child("EditAcct"))
        .expect("EditAcct exists");
    let ev = press(tree, res, ui, model, edit);
    assert_eq!(ev, [PregameEvent::EditAccountClicked]);
}

/// The first state by billing, with its title and form.
#[test]
fn the_first_state_follows_the_billing() {
    let table: [(u32, u8, u32, &str); 12] = [
        (4, 0x18, 0x96, form::NC_COIN),
        (13, 0x18, 0x96, form::NC_COIN),
        (5, 0x12, 0x95, form::TYPE_DEFAULT),
        (11, 0x12, 0x95, form::TYPE_DEFAULT),
        (8, 0x1a, 0x99, form::PLAY_NC),
        (9, 0x17, 0x97, form::NC_COIN),
        (10, 0x15, 0xb90a, form::BASE),
        (12, 0x15, 0xb90a, form::BASE),
        (17, 0x13, 0x95, form::ACCOUNT_SITE),
        (18, 0x13, 0x95, form::ACCOUNT_SITE),
        (0, 0x13, 0x95, form::ACCOUNT_SITE),
        (6, 0x13, 0x95, form::ACCOUNT_SITE),
    ];
    for (billing, s, title, f) in table {
        assert_eq!(first_state(billing), s, "billing {billing}");
        assert_eq!(text::TITLES[usize::from(s)], title, "billing {billing}");
        assert_eq!(form_of(s), f, "billing {billing}");
    }
}

/// Billing 8: Next is disabled until a choice; Password and Address open
/// the support site and stay; Keys steps to the content page, whose Back
/// returns with Keys still picked.
#[test]
fn each_choice_on_billing_8_does_what_the_client_does() {
    let (mut tree, mut res, mut ui, model) = setup();
    open(&mut tree, &mut res, &mut ui, &model);
    let d = ui.edit_account().expect("open");
    let [_, password, address, keys, ..] = d.radios;
    let (next, prev) = (d.next_button, d.prev);
    assert_eq!(d.state(), state::PLAY_NC);
    assert!(!tree.is_enabled(next), "nothing picked");
    assert!(
        !tree.visible(d.radios[0]),
        "no account-name choice on billing 8"
    );
    let support = [PregameEvent::UrlLaunch(login::link_urls::SUPPORT)];
    for radio in [password, address] {
        let ev = check(&mut tree, &mut res, &mut ui, &model, radio);
        assert_eq!(ev, []);
        assert!(tree.is_enabled(next));
        let ev = press(&mut tree, &mut res, &mut ui, &model, next);
        assert_eq!(ev, support);
        assert_eq!(
            ui.edit_account().map(EditAccountDialog::state),
            Some(state::PLAY_NC)
        );
    }
    check(&mut tree, &mut res, &mut ui, &model, keys);
    press(&mut tree, &mut res, &mut ui, &model, next);
    let d = ui.edit_account().expect("open");
    assert_eq!(d.state(), state::CONTENT);
    assert!(tree.visible(d.content) && tree.visible(prev));
    assert!(!tree.visible(next) && !tree.visible(d.cancel));
    press(&mut tree, &mut res, &mut ui, &model, prev);
    let d = ui.edit_account().expect("open");
    assert_eq!(d.state(), state::PLAY_NC);
    assert_eq!(d.next_state(), Some(state::CONTENT));
    let link = d.play_nc;
    let ev = press(&mut tree, &mut res, &mut ui, &model, link);
    assert_eq!(
        ev,
        [PregameEvent::UrlLaunch(login::link_urls::ACCOUNT_SITE)]
    );
}

/// Cancel closes the screen and character select shows as it was; no
/// event reaches the shell.
#[test]
fn cancel_restores_character_select() {
    let (mut tree, mut res, mut ui, model) = setup();
    let frame = ui.char_select().map(|c| c.frame).expect("char select");
    let shown = |tree: &Tree| -> Vec<FrameId> {
        tree.children(frame)
            .iter()
            .copied()
            .filter(|&c| tree.visible(c))
            .collect()
    };
    let before = shown(&tree);
    open(&mut tree, &mut res, &mut ui, &model);
    assert!(
        shown(&tree).len() < before.len(),
        "the select frame's children hide"
    );
    let cancel = ui.edit_account().map(|d| d.cancel).expect("open");
    let ev = press(&mut tree, &mut res, &mut ui, &model, cancel);
    assert_eq!(ev, []);
    assert!(ui.edit_account().is_none());
    assert_eq!(shown(&tree), before);
}

/// Every radio's next state in each type state the table names.
#[test]
fn the_radios_set_the_clients_next_states() {
    assert_eq!(radio_next(Radio::Password, state::PLAY_NC), 3);
    assert_eq!(radio_next(Radio::Address, state::PLAY_NC), 10);
    assert_eq!(radio_next(Radio::Password, state::NC_COIN_9), 7);
    assert_eq!(radio_next(Radio::Address, state::NC_COIN_B), 8);
    assert_eq!(radio_next(Radio::Password, state::NC_COIN_B), 9);
    assert_eq!(radio_next(Radio::Address, state::BASE_BILLING), 4);
    assert_eq!(radio_next(Radio::AccountName, state::TYPE_DEFAULT_B), 5);
    assert_eq!(radio_next(Radio::AccountName, state::TYPE_DEFAULT), 0xe);
    for s in [state::PLAY_NC, state::TYPE_DEFAULT, state::ACCOUNT_SITE] {
        assert_eq!(radio_next(Radio::Keys, s), state::CONTENT);
        for r in [Radio::Password, Radio::Address, Radio::AccountName] {
            assert!(launches_support(radio_next(r, s)), "{r:?} in {s:#x}");
        }
    }
    assert!(!launches_support(state::CONTENT));
}

fn account(billing: u32, features: Vec<u32>, bits: Option<[u64; 2]>) -> PregameCharacters {
    let a = PregameCharacters::from_login(2, billing, features);
    match bits {
        Some([major, minor]) => a.with_content_bits(major, minor),
        None => a,
    }
}

/// A feature entry `{u16 id, u16 count}`.
fn feature(id: u16, count: u16) -> u32 {
    u32::from(id) | u32::from(count) << 16
}

/// Synthetic bits: the three campaigns and Eye of the North, a pack, a
/// counted and a plain feature.
#[test]
fn the_content_lists_follow_bits_and_features() {
    let a = account(
        8,
        vec![feature(1, 4), feature(3, 1)],
        Some([0b111, 0x2_0000 | 0x40]),
    );
    let l = lists(&a);
    let major: Vec<u32> = l.major.iter().map(|k| k.id()).collect();
    assert_eq!(major, [0x5b, 0x5c, 0xca33, 0xe215]);
    assert_eq!(
        l.major[0],
        StringKey::nested(0x5b, &[content::CAMPAIGN_NAMES[1]]).expect("one id")
    );
    let minor: Vec<u32> = l.minor.iter().map(|k| k.id()).collect();
    assert_eq!(minor, [0x70, content::text::COUNTED, 0x9f7a]);
    assert_eq!(
        l.minor[1],
        StringKey::nested_numbered(content::text::COUNTED, &[0x79], 4).expect("one id")
    );
}

/// The empty cases: nothing owned; a demo alone; billing 17; time cards.
#[test]
fn the_content_lists_empty_cases() {
    let none = lists(&account(8, Vec::new(), None));
    assert_eq!(none.major, [StringKey::Id(content::text::NO_RELEASE)]);
    assert_eq!(none.minor, [StringKey::Id(content::text::NO_FEATURES)]);
    let demo = lists(&account(8, Vec::new(), Some([0, 0x1000_0000])));
    assert_eq!(demo.major, [StringKey::Id(content::text::DEMO_ONLY)]);
    assert_eq!(demo.minor.len(), 1);
    let used = lists(&account(8, Vec::new(), Some([0, 0x1000_0000_1000_0000])));
    assert_eq!(
        used.minor.first().map(|k| k.id()),
        Some(0xaa94),
        "the used text"
    );
    let b17 = lists(&account(17, Vec::new(), Some([0, 0])));
    assert_eq!(
        b17.major,
        [StringKey::Id(content::text::NO_RELEASE_BILLING_17)]
    );
    let china = lists(&account(10, Vec::new(), Some([0, 0])));
    assert_eq!(
        china.major,
        [StringKey::Id(content::text::NO_RELEASE_CHINA)]
    );
    let feat = lists(&account(8, vec![feature(0x44, 1)], Some([0, 0])));
    assert_eq!(
        feat.major,
        [StringKey::Id(content::text::NO_RELEASE_FEATURE_A)]
    );
    let cards = lists(&account(
        8,
        Vec::new(),
        Some([content::MAJOR_TIME_CARDS, 0]),
    ));
    assert!(
        cards.major.is_empty(),
        "time cards: nothing, and never their row"
    );
}

/// The territory gates the regional rows (row 7 is territory 1 only).
#[test]
fn regional_rows_follow_the_territory() {
    let bits = Some([0, 0x80]);
    let at = |t| {
        let a = PregameCharacters::from_login(t, 8, Vec::new());
        let a = match bits {
            Some([major, minor]) => a.with_content_bits(major, minor),
            None => a,
        };
        lists(&a).minor.iter().map(|k| k.id()).collect::<Vec<_>>()
    };
    assert_eq!(at(1), [0x76]);
    assert_eq!(at(4), [0x226c]);
    assert_eq!(at(0), [0x7c55]);
}

/// The plain forms name every form the screen reads.
#[test]
fn the_plain_forms_have_every_form() {
    let f = PLAIN.forms();
    for name in [
        form::BASE,
        form::TYPE_DEFAULT,
        form::ACCOUNT_SITE,
        form::NC_COIN,
        form::PLAY_NC,
        form::CONTENT,
    ] {
        assert!(f.form(name).is_some(), "{name}");
    }
}

/// Billing 8's title is "Edit Account" (as the client shows it), every other
/// state its table entry; the top bar is character creation's title frame.
#[test]
fn the_title_follows_the_billing_state() {
    assert_eq!(title_of(state::PLAY_NC), text::PLAY_NC_TITLE);
    assert_eq!(title_of(state::CONTENT), 0x9a);
    assert_eq!(title_of(state::TYPE_DEFAULT), 0x95);
    let (mut tree, mut res, mut ui, model) = setup();
    open(&mut tree, &mut res, &mut ui, &model);
    let title = ui.edit_account().map(|d| d.title).expect("open");
    let shown = tree.control_mut::<TitleFrame>(title).map(|t| t.text_key());
    assert_eq!(shown, Some(StringKey::Id(text::PLAY_NC_TITLE)));
}

/// The title and the buttons come after the pages, so they draw and take
/// the pointer over them.
#[test]
fn the_title_and_buttons_are_over_the_pages() {
    let (mut tree, mut res, mut ui, model) = setup();
    open(&mut tree, &mut res, &mut ui, &model);
    let d = ui.edit_account().expect("open");
    let order = tree.children(d.window);
    let at = |id| order.iter().position(|&c| c == id);
    for top in [d.title, d.next_button, d.cancel, d.prev] {
        assert!(
            at(top) > at(d.content) && at(top) > at(d.explain),
            "{top:?}"
        );
    }
}

/// Billing 8 takes Eden's layout: all five choices in the panel, 50 apart from
/// 200, none in the bottom left corner.
#[test]
fn billing_8_shows_five_choices_in_the_panel() {
    let (mut tree, mut res, mut ui, model) = setup();
    open(&mut tree, &mut res, &mut ui, &model);
    let d = ui.edit_account().expect("open");
    let at = |r: Radio| {
        let i = Radio::ALL.iter().position(|&x| x == r).expect("a radio");
        d.radios[i]
    };
    let ys: Vec<f32> = PLAY_NC_RADIOS
        .iter()
        .map(|&(r, _)| {
            assert!(tree.visible(at(r)), "{r:?} shows");
            tree.rect(at(r)).expect("placed").y
        })
        .collect();
    assert!(ys.windows(2).all(|w| w[1] > w[0]), "{ys:?}: top to bottom");
    let gaps: Vec<f32> = ys.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(
        gaps.iter().all(|&g| (g - gaps[0]).abs() < 0.5),
        "{gaps:?}: even"
    );
}

/// One press through the screens, with no shell: what they asked for.
fn press(
    tree: &mut Tree,
    res: &mut Resources,
    ui: &mut PregameUi,
    model: &PregameModel,
    button: FrameId,
) -> Vec<PregameEvent> {
    ui.events(tree, res, &[Notify::Activated(button)], model, None)
}

/// [`press`] for a radio that goes on.
fn check(
    tree: &mut Tree,
    res: &mut Resources,
    ui: &mut PregameUi,
    model: &PregameModel,
    radio: FrameId,
) -> Vec<PregameEvent> {
    ui.events(tree, res, &[Notify::CheckedOn(radio)], model, None)
}

/// Picks `choice` and presses Next: the request's number.
fn ask(
    tree: &mut Tree,
    res: &mut Resources,
    ui: &mut PregameUi,
    model: &PregameModel,
    choice: Radio,
) -> u32 {
    let d = ui.edit_account().expect("open");
    let radio = d.radios[Radio::ALL
        .iter()
        .position(|&x| x == choice)
        .expect("a radio")];
    let next = d.next_button;
    check(tree, res, ui, model, radio);
    let ev = press(tree, res, ui, model, next);
    let [PregameEvent::AccountSiteLink { request, delete }] = ev[..] else {
        panic!("one request, not {ev:?}");
    };
    assert_eq!(delete, choice == Radio::Delete);
    request
}

/// Manage Account and Account Deletion: Next asks for the link, the
/// "Connecting..." box stays shown through a placement, its Cancel brings the
/// type page back usable; an error answer shows one error box and the page
/// is usable; the answer that is waited for is wanted.
#[test]
fn the_site_link_choices_wait_and_come_back() {
    let (mut tree, mut res, mut ui, model) = setup();
    open(&mut tree, &mut res, &mut ui, &model);
    let next = ui.edit_account().map(|d| d.next_button).expect("open");
    for choice in [Radio::Manage, Radio::Delete] {
        ask(&mut tree, &mut res, &mut ui, &model, choice);
        assert!(
            ui.edit_account()
                .is_some_and(EditAccountDialog::awaits_site_link)
        );
        let b = ui
            .site_link_box()
            .map(|b| (b.window, b.cancel))
            .expect("the box");
        ui.place(&mut tree, &mut res, None);
        assert!(tree.visible(b.0), "a placement leaves the box shown");
        press(&mut tree, &mut res, &mut ui, &model, b.1);
        assert!(ui.site_link_box().is_none());
        assert_eq!(
            ui.edit_account().map(EditAccountDialog::state),
            Some(state::PLAY_NC)
        );
        assert!(tree.is_enabled(next), "usable again");
    }
    let failed = ask(&mut tree, &mut res, &mut ui, &model, Radio::Manage);
    assert!(!ui.site_link_answer(&mut tree, &mut res, None, failed, Some(0x3a)));
    assert!(ui.login_error(&tree).is_some(), "the error box");
    assert_eq!(
        ui.edit_account().map(EditAccountDialog::state),
        Some(state::PLAY_NC)
    );
    let wanted = ask(&mut tree, &mut res, &mut ui, &model, Radio::Manage);
    assert!(ui.site_link_answer(&mut tree, &mut res, None, wanted, None));
    assert!(ui.site_link_box().is_none());
}

/// An abandoned request's answer is never taken for the next one: Account
/// Deletion, Cancel on the box, Manage Account; the deletion's answer (link
/// or error) arrives while Manage waits and changes nothing, shows no box.
/// The same after closing and reopening the screen.
#[test]
fn a_late_answer_is_never_the_next_requests() {
    let (mut tree, mut res, mut ui, model) = setup();
    open(&mut tree, &mut res, &mut ui, &model);
    let cancel_box = |ui: &mut PregameUi, tree: &mut Tree, res: &mut Resources| {
        let b = ui.site_link_box().map(|b| b.cancel).expect("the box");
        press(tree, res, ui, &model, b);
    };
    let deletion = ask(&mut tree, &mut res, &mut ui, &model, Radio::Delete);
    cancel_box(&mut ui, &mut tree, &mut res);
    let manage = ask(&mut tree, &mut res, &mut ui, &model, Radio::Manage);
    assert_ne!(deletion, manage);
    assert!(!ui.site_link_answer(&mut tree, &mut res, None, deletion, None));
    assert!(!ui.site_link_answer(&mut tree, &mut res, None, deletion, Some(0x3a)));
    assert!(
        ui.login_error(&tree).is_none(),
        "no box for an abandoned request"
    );
    assert!(ui.site_link_box().is_some(), "Manage still waits");
    // Closed and reopened while Manage's request is out.
    ui.close_edit_account(&mut tree);
    open(&mut tree, &mut res, &mut ui, &model);
    let again = ask(&mut tree, &mut res, &mut ui, &model, Radio::Manage);
    assert!(!ui.site_link_answer(&mut tree, &mut res, None, manage, None));
    assert!(ui.site_link_box().is_some(), "the new request still waits");
    assert!(ui.site_link_answer(&mut tree, &mut res, None, again, None));
}

/// A refused add's outcome.
fn refused(error: u32) -> AddKeyOutcome {
    AddKeyOutcome::Refused { error }
}

/// Types an invented whole key into the key page's five groups.
fn type_key(tree: &mut Tree, res: &mut Resources, ui: &mut PregameUi, model: &PregameModel) {
    let groups = ui
        .edit_account()
        .map(|d| d.keys.entry.groups)
        .expect("open");
    for g in groups {
        let units: Vec<u16> = "ABCDE".encode_utf16().collect();
        if let Some(e) = tree.control_mut::<crate::game::widgets::edit_box::EditBox>(g) {
            e.set_text(&units);
        }
        ui.events(tree, res, &[Notify::EditChanged(g)], model, None);
    }
}

/// Opens the screen's key page, types a whole key and presses Next: the check
/// is out.
fn send_key(tree: &mut Tree, res: &mut Resources, ui: &mut PregameUi, model: &PregameModel) {
    open(tree, res, ui, model);
    ui.edit_account_key_page(tree, res, None);
    type_key(tree, res, ui, model);
    let next = ui.edit_account().map(|d| d.keys.key_next).expect("open");
    press(tree, res, ui, model, next);
}

/// The key path: every session, a real server's included, shows the content
/// page's Add Key with nothing set by the shell, and its press sends nothing
/// and opens the key page. Next waits for a whole key and asks once per press;
/// a known key shows Add Key, which asks once; the overlap's Yes asks again
/// with the flag; the success box's OK closes the screen with the key cleared.
#[test]
fn the_key_path_asks_once_per_press_and_closes_on_success() {
    let (mut tree, mut res, mut ui, model) = setup();
    open(&mut tree, &mut res, &mut ui, &model);
    ui.edit_account_content(&mut tree, &mut res, None);
    let d = ui.edit_account().expect("open");
    let (content_add, key_next, add_key) = (d.keys.content_add, d.keys.key_next, d.keys.add_key);
    let groups = d.keys.entry.groups;
    assert!(tree.visible(content_add), "the content page's Add Key");
    let sent = press(&mut tree, &mut res, &mut ui, &model, content_add);
    assert!(sent.is_empty(), "the press sends nothing");
    assert_eq!(
        ui.edit_account().map(EditAccountDialog::state),
        Some(state::KEY)
    );
    assert!(
        tree.visible(key_next) && !tree.is_enabled(key_next),
        "no key yet"
    );
    type_key(&mut tree, &mut res, &mut ui, &model);
    assert!(tree.is_enabled(key_next), "a whole key");
    assert_eq!(
        press(&mut tree, &mut res, &mut ui, &model, key_next),
        [PregameEvent::EditKeyCheck]
    );
    assert!(ui.edit_account_awaits_key());
    assert_eq!(
        ui.take_edit_account_key(&mut tree).map(|k| k.len()),
        Some(25),
        "the groups joined"
    );
    assert!(
        press(&mut tree, &mut res, &mut ui, &model, key_next).is_empty(),
        "one send"
    );
    ui.edit_key_checked(&mut tree, &mut res, None, None);
    assert_eq!(
        ui.edit_account().map(EditAccountDialog::state),
        Some(state::KEY_INFO)
    );
    assert!(tree.visible(add_key) && tree.is_enabled(add_key));
    let add = [PregameEvent::EditKeyAdd { force: false }];
    assert_eq!(press(&mut tree, &mut res, &mut ui, &model, add_key), add);
    assert!(
        press(&mut tree, &mut res, &mut ui, &model, add_key).is_empty(),
        "one send"
    );
    ui.edit_key_added(&mut tree, &mut res, None, refused(keys::OVERLAP));
    let yes = ui.overlap_box().map(|o| o.yes).expect("the overlap box");
    let forced = [PregameEvent::EditKeyAdd { force: true }];
    assert_eq!(press(&mut tree, &mut res, &mut ui, &model, yes), forced);
    assert!(ui.overlap_box().is_none());
    ui.edit_key_added(&mut tree, &mut res, None, AddKeyOutcome::Added);
    assert_eq!(
        ui.login_error(&tree),
        Some(StringKey::Id(text::KEY_ADDED)),
        "the success box"
    );
    for g in groups {
        let typed = tree
            .control_mut::<crate::game::widgets::edit_box::EditBox>(g)
            .map(|e| e.typed_units().len());
        assert_eq!(typed, Some(0), "the key cleared");
    }
    let ok = ui.login_error_ok(&tree).expect("OK");
    press(&mut tree, &mut res, &mut ui, &model, ok);
    assert!(ui.edit_account().is_none(), "OK closes the screen");
}

/// A refused add returns to the key page with the error box, Back to the
/// content page; an answer nothing waits for changes nothing.
#[test]
fn a_refused_add_returns_to_the_key_page() {
    let (mut tree, mut res, mut ui, model) = setup();
    open(&mut tree, &mut res, &mut ui, &model);
    ui.edit_account_key_page(&mut tree, &mut res, None);
    ui.edit_key_added(&mut tree, &mut res, None, refused(0x66));
    assert!(ui.login_error(&tree).is_none(), "no add is out");
    type_key(&mut tree, &mut res, &mut ui, &model);
    let d = ui.edit_account().expect("open");
    let (key_next, add_key, prev) = (d.keys.key_next, d.keys.add_key, d.prev);
    press(&mut tree, &mut res, &mut ui, &model, key_next);
    ui.edit_key_checked(&mut tree, &mut res, None, None);
    press(&mut tree, &mut res, &mut ui, &model, add_key);
    ui.edit_key_added(&mut tree, &mut res, None, refused(0x66));
    assert!(ui.login_error(&tree).is_some(), "the error box");
    assert_eq!(
        ui.edit_account().map(EditAccountDialog::state),
        Some(state::KEY_AGAIN)
    );
    assert!(!ui.edit_account_awaits_key());
    let ok = ui.login_error_ok(&tree).expect("OK");
    press(&mut tree, &mut res, &mut ui, &model, ok);
    assert!(
        ui.edit_account().is_some(),
        "an error's OK keeps the screen"
    );
    press(&mut tree, &mut res, &mut ui, &model, prev);
    assert_eq!(
        ui.edit_account().map(EditAccountDialog::state),
        Some(state::CONTENT)
    );
}

/// The key checked is the key added: the edits are locked while the check
/// is out (also after the wait box's Cancel), and free again after a
/// refusal; a send the flow refused ends the wait and says so.
#[test]
fn the_edits_are_locked_while_an_answer_is_out() {
    let (mut tree, mut res, mut ui, model) = setup();
    send_key(&mut tree, &mut res, &mut ui, &model);
    let d = ui.edit_account().expect("open");
    let (key_next, groups) = (d.keys.key_next, d.keys.entry.groups);
    let cancel = ui.key_wait_box().map(|b| b.cancel).expect("the wait box");
    press(&mut tree, &mut res, &mut ui, &model, cancel);
    assert!(ui.key_wait_box().is_none());
    assert!(
        groups.iter().all(|&g| !tree.is_enabled(g)),
        "locked while out"
    );
    ui.edit_key_checked(&mut tree, &mut res, None, Some(0x66));
    assert!(
        groups.iter().all(|&g| tree.is_enabled(g)),
        "free after the answer"
    );
    press(&mut tree, &mut res, &mut ui, &model, key_next);
    ui.edit_key_not_sent(&mut tree, &mut res, None, false);
    assert!(!ui.edit_account_awaits_key(), "the wait ends");
    assert!(tree.is_enabled(key_next), "usable again");
    assert!(ui.key_wait_box().is_none());
    let not_sent = StringKey::Eden {
        text: eden_client::eden_text::EdenText::EditKeyNotSent,
        num: None,
    };
    assert_eq!(ui.login_error(&tree), Some(not_sent));
}

/// An add out when the screen closes is still told: added, or its error.
#[test]
fn an_add_out_is_told_with_the_screen_closed() {
    for (outcome, text) in [
        (AddKeyOutcome::Added, StringKey::Id(text::KEY_ADDED)),
        (refused(0x66), login::net_error_text(0x66)),
    ] {
        let (mut tree, mut res, mut ui, model) = setup();
        send_key(&mut tree, &mut res, &mut ui, &model);
        let add_key = ui.edit_account().map(|d| d.keys.add_key).expect("open");
        ui.edit_key_checked(&mut tree, &mut res, None, None);
        let ev = press(&mut tree, &mut res, &mut ui, &model, add_key);
        assert_eq!(ev, [PregameEvent::EditKeyAdd { force: false }]);
        ui.close_edit_account(&mut tree);
        ui.edit_key_added(&mut tree, &mut res, None, outcome);
        assert_eq!(ui.login_error(&tree), Some(text));
        assert!(ui.edit_account().is_none());
    }
}

/// Back while the check is out (after Cancel on the wait box): the answer
/// still ends the wait, so the next Next asks again.
#[test]
fn back_while_a_check_is_out_still_ends_the_wait() {
    let (mut tree, mut res, mut ui, model) = setup();
    send_key(&mut tree, &mut res, &mut ui, &model);
    let d = ui.edit_account().expect("open");
    let (key_next, prev, content_add) = (d.keys.key_next, d.prev, d.keys.content_add);
    let cancel = ui.key_wait_box().map(|b| b.cancel).expect("the wait box");
    press(&mut tree, &mut res, &mut ui, &model, cancel);
    press(&mut tree, &mut res, &mut ui, &model, prev);
    assert_eq!(
        ui.edit_account().map(EditAccountDialog::state),
        Some(state::CONTENT)
    );
    ui.edit_key_checked(&mut tree, &mut res, None, None);
    assert!(!ui.edit_account_awaits_key(), "the wait ended");
    assert_eq!(
        ui.edit_account().map(EditAccountDialog::state),
        Some(state::CONTENT)
    );
    press(&mut tree, &mut res, &mut ui, &model, content_add);
    type_key(&mut tree, &mut res, &mut ui, &model);
    let ev = press(&mut tree, &mut res, &mut ui, &model, key_next);
    assert_eq!(ev, [PregameEvent::EditKeyCheck], "Next asks again");
    // The page left and opened again while that check is out: its "known"
    // is not the empty page's.
    press(&mut tree, &mut res, &mut ui, &model, prev);
    press(&mut tree, &mut res, &mut ui, &model, content_add);
    ui.edit_key_checked(&mut tree, &mut res, None, None);
    assert_eq!(
        ui.edit_account().map(EditAccountDialog::state),
        Some(state::KEY)
    );
}

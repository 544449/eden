//! The pregame shot's pages (`EDEN_UI_PREGAME_SHOT`): each page's screen and
//! what is open over it, in the order the shot takes them.

use eden_ui::game::screens::Screen;
use eden_ui::game::screens::char_create::context::CreateState;
use eden_ui::game::screens::char_select::SortOrder;

/// One shot page: its file stem, its screen, whether the delete dialog is
/// open (on card 0, nothing typed), the `Sort` droplist's pick, whether the
/// first empty card is pressed (the player's pick), and the creation
/// state a creation page steps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent shot switches")]
pub(super) struct ShotPage {
    pub(super) stem: &'static str,
    pub(super) screen: Screen,
    pub(super) delete_open: bool,
    pub(super) sort: SortOrder,
    pub(super) empty_pressed: bool,
    pub(super) create_state: Option<CreateState>,
    /// The map-change loading screen over the page (`loading`), for the
    /// fixture roster's first character's outpost, its bar at this percent.
    pub(super) loading: Option<u8>,
    /// The login error box over the page, for this network error code
    /// (`login_error`).
    pub(super) login_error: Option<u32>,
    /// The borderless window's caption buttons over the
    /// page, the screen clear of them.
    pub(super) caption: bool,
    /// The second-factor dialog over the login screen for
    /// this `AuthType`.
    pub(super) second_factor: Option<u32>,
    /// The login screen with its message of the day, as
    /// after a login (`login_succeeded`).
    pub(super) motd: bool,
    /// The account-create dialog over the login
    /// screen, on its first page.
    pub(super) account_create: bool,
    /// The account-create dialog on its key page.
    pub(super) account_create_key: bool,
    /// The account-create dialog on its e-mail page.
    pub(super) account_create_email: bool,
    /// The account-create dialog with invented mismatched entries.
    pub(super) account_create_errors: bool,
    /// The loading screen's bar is the download
    /// track (the map's files still on their way), at `loading`'s percent.
    pub(super) loading_download: bool,
    /// Eden's bug report over the login screen.
    pub(super) bug_report: bool,
    /// Edit Account over character select for [`shot_account`].
    pub(super) edit_account: bool,
    /// Edit Account on its content page.
    pub(super) edit_account_content: bool,
    /// Edit Account on its key page (empty: nothing typed, nothing sent).
    pub(super) edit_account_key: bool,
    /// Pref flag `0x71` on for the page (the `…Mobile` login and loading
    /// forms), whatever the options file holds.
    pub(super) mobile: bool,
}

impl ShotPage {
    /// A plain page of `screen`.
    const fn of(stem: &'static str, screen: Screen) -> Self {
        Self {
            stem,
            screen,
            delete_open: false,
            sort: SortOrder::None,
            empty_pressed: false,
            create_state: None,
            loading: None,
            login_error: None,
            caption: false,
            second_factor: None,
            motd: false,
            account_create: false,
            account_create_key: false,
            account_create_email: false,
            account_create_errors: false,
            loading_download: false,
            bug_report: false,
            edit_account: false,
            edit_account_content: false,
            edit_account_key: false,
            mobile: false,
        }
    }

    /// The loading screen over the play page, its bar at `percent`.
    const fn loading(stem: &'static str, percent: u8) -> Self {
        Self {
            loading: Some(percent),
            ..Self::of(stem, Screen::Play)
        }
    }

    /// A creation page at `state`.
    const fn create(stem: &'static str, state: CreateState) -> Self {
        Self {
            create_state: Some(state),
            ..Self::of(stem, Screen::CharCreate)
        }
    }
}

/// The shot's pages, in order. Character select has card 0 selected;
/// the next two re-sort it by the droplist's other two items; the next
/// presses the first empty card instead. Then the type picker and the six
/// creation states, and the loading screen with
/// its bar at 0, 37 and 100 %. Last, the login
/// screen with the error box for a refused password (the portal's
/// server code 11, network error code `0x0b`), and character
/// select under the borderless window's caption buttons.
pub(super) const SHOT_PAGES: [ShotPage; 32] = [
    ShotPage::of("pregame_login", Screen::Login),
    ShotPage::of("pregame_charselect", Screen::CharSelect),
    ShotPage {
        delete_open: true,
        ..ShotPage::of("pregame_delete", Screen::CharSelect)
    },
    ShotPage {
        sort: SortOrder::Alphabetize,
        ..ShotPage::of("pregame_sort_alpha", Screen::CharSelect)
    },
    ShotPage {
        sort: SortOrder::PvpFirst,
        ..ShotPage::of("pregame_sort_pvp", Screen::CharSelect)
    },
    ShotPage {
        empty_pressed: true,
        ..ShotPage::of("pregame_empty", Screen::CharSelect)
    },
    ShotPage::of("pregame_createtype", Screen::CreateType),
    ShotPage::create("pregame_create_campaign", CreateState::Campaign),
    ShotPage::create("pregame_create_profession", CreateState::Profession),
    ShotPage::create("pregame_create_sex", CreateState::Sex),
    ShotPage::create("pregame_create_appearance", CreateState::Appearance),
    ShotPage::create("pregame_create_body", CreateState::Body),
    ShotPage::create("pregame_create_name", CreateState::Name),
    ShotPage::loading("pregame_loading_0", 0),
    ShotPage::loading("pregame_loading_37", 37),
    ShotPage::loading("pregame_loading_100", 100),
    ShotPage {
        login_error: Some(SHOT_LOGIN_ERROR),
        ..ShotPage::of("pregame_login_error", Screen::Login)
    },
    ShotPage {
        caption: true,
        ..ShotPage::of("pregame_charselect_chrome", Screen::CharSelect)
    },
    // The second-factor dialog, e-mail (`AuthType` 4) and the
    // authenticator (5).
    ShotPage {
        second_factor: Some(4),
        ..ShotPage::of("pregame_second_factor_email", Screen::Login)
    },
    ShotPage {
        second_factor: Some(5),
        ..ShotPage::of("pregame_second_factor_app", Screen::Login)
    },
    // The message of the day beside the centred dialog.
    ShotPage {
        motd: true,
        ..ShotPage::of("pregame_login_motd", Screen::Login)
    },
    // "Create Account or Add Access Key"'s dialog.
    ShotPage {
        account_create: true,
        ..ShotPage::of("pregame_account_create", Screen::Login)
    },
    ShotPage {
        account_create: true,
        account_create_key: true,
        ..ShotPage::of("pregame_account_create_key", Screen::Login)
    },
    ShotPage {
        account_create: true,
        account_create_email: true,
        ..ShotPage::of("pregame_account_create_email", Screen::Login)
    },
    ShotPage {
        account_create: true,
        account_create_errors: true,
        ..ShotPage::of("pregame_account_create_errors", Screen::Login)
    },
    // The map's files still downloading.
    ShotPage {
        loading_download: true,
        ..ShotPage::loading("pregame_loading_download", SHOT_DOWNLOAD.0)
    },
    ShotPage {
        bug_report: true,
        ..ShotPage::of("pregame_bug_report", Screen::Login)
    },
    // Edit Account's type page and its content page, invented data.
    ShotPage {
        edit_account: true,
        ..ShotPage::of("pregame_edit_account", Screen::CharSelect)
    },
    ShotPage {
        edit_account: true,
        edit_account_content: true,
        ..ShotPage::of("pregame_edit_account_content", Screen::CharSelect)
    },
    ShotPage {
        edit_account: true,
        edit_account_key: true,
        ..ShotPage::of("pregame_edit_account_key", Screen::CharSelect)
    },
    // The login and loading screens under pref flag `0x71`.
    ShotPage {
        mobile: true,
        ..ShotPage::of("pregame_login_mobile", Screen::Login)
    },
    ShotPage {
        mobile: true,
        ..ShotPage::loading("pregame_loading_mobile", 37)
    },
];

/// The Edit Account pages' account, invented: billing 8, the three
/// campaigns and Eye of the North, a pack, two counted features and one
/// plain one.
pub(super) fn shot_account() -> eden_client::PregameCharacters {
    /// A feature entry `{u16 id, u16 count}`.
    const fn feature(id: u32, count: u32) -> u32 {
        id | count << 16
    }
    eden_client::PregameCharacters::from_login(
        2,
        8,
        vec![feature(1, 6), feature(3, 1), feature(89, 2), feature(95, 1)],
    )
    .with_content_bits(0b111, 0x2_0000 | 0x40 | 0x4000)
}

/// The download page's reading: 75 % (3 files answered, 1 waiting), an
/// invented 2.0 MB at 500 KB/sec.
pub(super) const SHOT_DOWNLOAD: (u8, [u32; 4]) = (75, [3, 1, 2_048_000, 512_000]);

/// The login error page's network error code: a refused password.
pub(super) const SHOT_LOGIN_ERROR: u32 = 0x0b;

/// The loading page's server address: TEST-NET-1 (RFC 5737), a documentation
/// address standing in for `AtoC 9`'s, never a server.
pub(super) const SHOT_SERVER: [u8; 4] = [192, 0, 2, 1];

/// Seconds the tree ticks before a character-select still, after its build,
/// selection and press: the info block's fade (`char_select::INFO_FADE`,
/// 0.25 s) done and the pressed card's grow spring (smooth time 0.1 s,
/// `card_ring.rs`) at rest.
pub(super) const STILL_SETTLE: f32 = 0.6;
const _: () = assert!(STILL_SETTLE >= eden_ui::game::screens::char_select::INFO_FADE);

/// The stems of [`SHOT_PAGES`], for
/// [`Content::shot_pages`](crate::ui_demo::Content::shot_pages).
pub(super) const SHOT_STEMS: [&str; 32] = [
    SHOT_PAGES[0].stem,
    SHOT_PAGES[1].stem,
    SHOT_PAGES[2].stem,
    SHOT_PAGES[3].stem,
    SHOT_PAGES[4].stem,
    SHOT_PAGES[5].stem,
    SHOT_PAGES[6].stem,
    SHOT_PAGES[7].stem,
    SHOT_PAGES[8].stem,
    SHOT_PAGES[9].stem,
    SHOT_PAGES[10].stem,
    SHOT_PAGES[11].stem,
    SHOT_PAGES[12].stem,
    SHOT_PAGES[13].stem,
    SHOT_PAGES[14].stem,
    SHOT_PAGES[15].stem,
    SHOT_PAGES[16].stem,
    SHOT_PAGES[17].stem,
    SHOT_PAGES[18].stem,
    SHOT_PAGES[19].stem,
    SHOT_PAGES[20].stem,
    SHOT_PAGES[21].stem,
    SHOT_PAGES[22].stem,
    SHOT_PAGES[23].stem,
    SHOT_PAGES[24].stem,
    SHOT_PAGES[25].stem,
    SHOT_PAGES[26].stem,
    SHOT_PAGES[27].stem,
    SHOT_PAGES[28].stem,
    SHOT_PAGES[29].stem,
    SHOT_PAGES[30].stem,
    SHOT_PAGES[31].stem,
];

//! The mobile interface's menu: one window at a time in place of the
//! separate ones. Here the page's own window wears the menu's frame
//! ([`dress`]), which looks and acts as the client's. The page is on layer 7,
//! so the HUD stays live under it
//! (seen through the window's body, as on every window); the menu button is
//! on layer 8, over it. As in the client there is no backdrop and a tap
//! beside the page closes nothing: a page's key or menu item closes it.

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::super::widgets::window_frame::client_border;
use super::super::{FrameId, Rect, Tree, Unit, WindowKey};

/// The narrowest screen on which the menu takes the full height, width over
/// height. On a narrower one it keeps this shape at the full width.
const WIDE: f32 = 16.0 / 9.0;
/// The screen height at which a page has its own width.
const PAGE_SCREEN_HEIGHT: Unit = 429.0;
/// The least share of the screen's width a page's own width may be; a
/// narrower page takes the full width.
const LEAST_SHARE: f32 = 0.5;
/// The menu window's layer (as the client's): over the HUD and every other
/// window, whenever they open.
pub const PAGE_LAYER: i32 = 7;
/// The menu button's layer (8): over the open page.
pub const BUTTON_LAYER: i32 = 8;

/// A window that is a page of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    /// The key action that opens it, which its Start menu item has too.
    pub action: u16,
    /// Its window.
    pub window: WindowKey,
    /// The title the menu shows over it, a client string.
    pub title: u32,
    /// The form that places the page on the mobile menu, and that
    /// form's `DefSize` width (the retail file's, for a run without the
    /// archive): the page's own width there. `None`: its window's default
    /// width.
    pub form: Option<(&'static str, u16)>,
}

const fn page(action: u16, window: u16, title: u32) -> Page {
    Page {
        action,
        window: WindowKey(window),
        title,
        form: None,
    }
}

const fn formed(action: u16, window: u16, title: u32, form: &'static str, width: u16) -> Page {
    Page {
        form: Some((form, width)),
        ..page(action, window, title)
    }
}

/// The `DefSize` width of the three 400-wide mobile forms (Friends, Guild,
/// Observe), as the retail forms file has it.
const NARROW_FORM_WIDTH: u16 = 400;

impl Page {
    /// The page's own width: its form's `DefSize` width from `forms` (else
    /// the retail one), or `None` for a page with no form.
    #[must_use]
    pub fn form_width(&self, forms: Option<&UiForms>) -> Option<Unit> {
        let (name, retail) = self.form?;
        let width = forms
            .and_then(|f| f.form(name))
            .map_or(retail, |f| f.def_size[0]);
        Some(Unit::from(width))
    }
}

/// The pages. The equipment and the bags are one page, which both their
/// actions open; the desktop's bag window stands under its title too. Options is no page:
/// it keeps its own window.
pub const PAGES: [Page; 12] = [
    // Friends, Guild, Help.
    formed(0xb9, 0x3e, 0x53f, "FriendsListMobile", NARROW_FORM_WIDTH),
    formed(0xba, 0x3f, 0x540, "GuildMobile", NARROW_FORM_WIDTH),
    page(0xe4, 0x41, 0x1_0de9),
    // Hero and Skills, one page, in the Skills window.
    page(0x8a, 0x3a, 0x2c2),
    page(0x8f, 0x3c, 0x2c2),
    // The equipment and the bags.
    page(0x8b, 0x42, 0x351),
    page(0xb8, 0x44, 0x351),
    // The mission map, the observer's list, the quest log, the score chart.
    page(0xb6, 0x46, 0x2bb),
    formed(
        OBSERVE_ACTION,
        0x48,
        0x33b,
        "ObserveMobile",
        NARROW_FORM_WIDTH,
    ),
    page(0x8e, 0x53, 0x45c),
    page(0xbd, 0x55, 0x47f),
    // The client's Party Search (its toggle is the party key's in an
    // outpost), placed by `PartyMobile`.
    formed(
        super::super::party_list_window::TOGGLE_ACTION,
        super::super::party_list_window::PREF_WINDOW.0,
        super::super::party_list_window::TITLE,
        "PartyMobile",
        PARTY_FORM_WIDTH,
    ),
];

/// `PartyMobile`'s `DefSize` width, as the retail forms file has it.
const PARTY_FORM_WIDTH: u16 = 700;

/// The observer list's action. While observing it asks to leave instead.
pub const OBSERVE_ACTION: u16 = 0xc2;

/// The page `action` opens.
#[must_use]
pub fn page_of(action: u16) -> Option<Page> {
    PAGES.into_iter().find(|p| p.action == action)
}

/// The shown page windows, the topmost (the last opened) last.
#[must_use]
pub fn open_pages(tree: &Tree) -> Vec<(FrameId, Page)> {
    let of = |id: &FrameId| {
        tree.visible(*id).then_some(())?;
        let key = tree.window_key(*id)?;
        let page = PAGES.into_iter().find(|p| p.window == key)?;
        Some((*id, page))
    };
    tree.children(tree.root()).iter().filter_map(of).collect()
}

/// Where the menu stands on `screen` for a page whose own width is `width`:
/// the full height, `width` scaled with the screen's height, centred. The
/// full width when that is less than half the screen or more than all of
/// it, and on a screen narrower than 16:9, where it is centred in height.
#[must_use]
pub fn rect(screen: [Unit; 2], width: Unit) -> Rect {
    let [w, h] = screen;
    if w < h * WIDE {
        let menu_h = w / WIDE;
        return Rect::new(0.0, (h - menu_h) * 0.5, w, menu_h);
    }
    let own = width * h / PAGE_SCREEN_HEIGHT;
    if own >= w * LEAST_SHARE && own < w {
        Rect::new((w - own) * 0.5, 0.0, own, h)
    } else {
        Rect::new(0.0, 0.0, w, h)
    }
}

/// Puts the menu's frame and `title` on the window `id` and stands it in its
/// place for a page `width` wide (`None`: the window's default width), on
/// [`PAGE_LAYER`]; it can be neither moved nor resized. Run each frame: whatever the
/// window's host changed since is put right. `true` when its rect or its
/// border changed, so its children need a layout.
pub fn dress(tree: &mut Tree, id: FrameId, title: u32, width: Option<Unit>) -> bool {
    let Some(window) = tree.window_chrome_mut(id) else {
        return false;
    };
    window.wear_menu_frame();
    let title = StringKey::Id(title);
    if window.title_key() != Some(title) {
        window.set_title_key(title);
    }
    let border = client_border(window.style());
    // Over the HUD and every window, whenever they open (unchanged: a no-op).
    tree.set_layer(id, PAGE_LAYER);
    if tree.resizable(id) != [false; 2] {
        // Off and on again: a host that set its chrome anew has its grips back.
        tree.set_grips_off(id, false);
        tree.set_grips_off(id, true);
    }
    if let Some(mut nc) = tree.nonclient(id)
        && nc.caption != Rect::default()
    {
        nc.caption = Rect::default();
        tree.set_nonclient(id, Some(nc));
    }
    #[allow(
        clippy::float_cmp,
        reason = "the inset this function set, read back unchanged"
    )]
    let bordered = tree.content_inset(id) == border;
    if !bordered {
        tree.set_content_inset(id, border);
    }
    let width = width.unwrap_or_else(|| tree.default_size(id).unwrap_or_default()[0]);
    let at = rect(tree.scale().screen, width);
    let placed = tree.rect(id) == Some(at);
    if !placed {
        tree.set_rect(id, at);
    }
    !(bordered && placed)
}

#[cfg(test)]
mod tests {
    use super::super::super::test_support::tree;
    use super::*;

    /// The menu's shape: 16:9 and centred on a narrower screen, the page's
    /// own width on a wide one unless that is under half the screen or over
    /// all of it.
    /// Catches a height or width rule swapped at 16:9, and a page scaled by the
    /// width.
    #[test]
    fn the_menu_stands_by_the_screens_shape() {
        let near = |got: Rect, want: [f32; 4]| {
            for (g, w) in [got.x, got.y, got.w, got.h].into_iter().zip(want) {
                assert!((g - w).abs() < 0.01, "{got:?}, not {want:?}");
            }
        };
        near(rect([1280.0, 800.0], 500.0), [0.0, 40.0, 1280.0, 720.0]);
        // Scaled by 858 / 429.
        near(rect([1900.0, 858.0], 500.0), [450.0, 0.0, 1000.0, 858.0]);
        near(rect([1900.0, 858.0], 400.0), [0.0, 0.0, 1900.0, 858.0]);
        near(rect([1900.0, 858.0], 950.0), [0.0, 0.0, 1900.0, 858.0]);
    }

    /// A dressed window has the large title bar's border and no grip, stands
    /// in the menu's place on layer 7 over every frame raised after it, with
    /// nothing under it but the screen's own frames (no backdrop), and stays
    /// so when its host asks for the pin or the frame comes round again.
    ///
    /// Fails when `dress` skips the page's layer (later frames), or
    /// `Window::show_pin` its test of the large title (style).
    #[test]
    fn a_dressed_window_is_the_menu() {
        use super::super::super::FrameSpec;
        use super::super::super::friends_window::{FriendsView, FriendsWindow};
        use super::super::super::widgets::panel::Panel;
        use super::super::super::widgets::window_frame::{show_pin, style};
        let mut t = tree([1280, 800]);
        let page = FriendsWindow::open(&mut t, &FriendsView::default()).window;
        let [(id, row)] = open_pages(&t)[..] else {
            panic!("one page");
        };
        assert_eq!((id, row.action), (page, 0xb9));
        let root = t.root();
        let before = t.children(root).len();
        assert!(
            dress(&mut t, page, row.title, row.form_width(None)),
            "changed"
        );
        assert_eq!(t.children(root).len(), before, "no frame added");
        let on_top = |t: &Tree| t.children(t.root()).last().copied();
        assert_eq!(on_top(&t), Some(page));
        // A HUD frame or window made after it stays under the page (layer 7).
        let later = t.add(
            root,
            FrameSpec::new(Rect::new(0.0, 0.0, 9.0, 9.0), Box::new(Panel::new(0, None))),
        );
        t.raise_top_level(later);
        assert_eq!(on_top(&t), Some(page), "the page over later frames");
        assert_eq!(t.layer(page), PAGE_LAYER);
        assert_eq!(t.rect(page), Some(rect(t.scale().screen, 0.0)));
        assert_eq!(t.content_inset(page), [14.0, 48.0, 14.0, 16.0]);
        assert_eq!(t.resizable(page), [false; 2]);

        show_pin(&mut t, page, true);
        let pin = |t: &Tree| t.window_chrome(page).map(|w| w.style() & style::PIN);
        assert_eq!(pin(&t), Some(0), "its host's pin");
        assert!(
            !dress(&mut t, page, row.title, row.form_width(None)),
            "nothing to lay out"
        );
        assert_eq!(on_top(&t), Some(page));
        let chrome = t.window_chrome(page).expect("a window");
        assert_eq!(chrome.title_key(), Some(StringKey::Id(0x53f)));
    }
}

//! The store promotion: the banner, title, subtitle
//! and button ([`StorePromo`]).

use super::WHITE;
use crate::game::measure::{self, Measure};
use crate::game::skin;
use crate::game::text::{LabelText, LayoutFlags, effect};
use crate::game::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree,
    Unit,
};

// ---- store promotion ----------------------------------------------------------

/// A promotion banner's art.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromoArt {
    /// The archive file id.
    pub file_id: u32,
    /// The declared sheet size (the UV denominator).
    pub sheet: [u32; 2],
    /// The drawn sub-rectangle's offset and extent, texels.
    pub offset: [u32; 2],
    /// Its extent.
    pub extent: [u32; 2],
}

/// What the store panel shows: a banner and two client strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreProduct {
    /// The banner.
    pub art: PromoArt,
    /// The large line.
    pub title: u32,
    /// The line under it.
    pub subtitle: u32,
}

/// The Xunlai storage-pane promotion.
///
/// **The panel is server-driven.** The client picks the banner from the
/// shop promotion bits and the text from the featured product, both server
/// state. This is a static placeholder until that state reaches Eden. What is
/// known:
/// - Banner: promotion bit `0x8` draws `fileId 350610` (units `5f91 0105`,
///   256×256 ATEX DXT5, the vault chest). Sheet `{256, 256}`, offset
///   `{6, 0}`, extent `{244, 256}`. Bit `0x2000` selects the same art and
///   sets the featured product to `0x3e`.
/// - Text: product `0x3e` → title `0x156a0`, subtitle `0x141dc`.
/// - Assumed: the Xunlai promotion is product `0x3e`.
pub const XUNLAI_STORAGE: StoreProduct = StoreProduct {
    art: PromoArt {
        file_id: 350_610,
        sheet: [256, 256],
        offset: [6, 0],
        extent: [244, 256],
    },
    title: 0x156a0,
    subtitle: 0x141dc,
};

/// The panel's native size for a `{244, 256}` banner.
pub const STORE_PROMO_SIZE: [Unit; 2] = [244.0, 256.0];
/// The title's text style on desktop (7 on the mobile layout).
pub const STORE_TITLE_STYLE: u32 = 9;
/// The subtitle's style on desktop: 7 (0 on the mobile layout). This is for a
/// product with the two-line flag (product `0x3e` has it).
pub const STORE_SUBTITLE_STYLE: u32 = 7;
/// The two texts' layout: centred across, top, wrapping.
pub const STORE_TEXT_FLAGS: LayoutFlags = LayoutFlags(LayoutFlags::H_CENTRE);
/// The Enter Store button's style word: skin C, blue.
pub const STORE_BUTTON_STYLE: u32 = 0x44_0100;
/// The button's label: client string `0x3c`.
pub const STORE_BUTTON_TEXT: u32 = 0x3c;
/// The button's width floor: 100.
pub const STORE_BUTTON_FLOOR: Unit = 100.0;
/// The margin for the Xunlai banner (promotion bit `0x8`): 15 at the bottom,
/// the top and the left, none at the right. Bit `0x4` instead takes 20 left,
/// 15 right, 110 bottom.
pub const STORE_MARGIN: Unit = 15.0;

/// The store panel's banner (the client's `Purchase`). Its text and button are
/// child frames ([`build_store_promo`]).
#[derive(Debug)]
pub struct StorePromo {
    art: PromoArt,
}

impl StorePromo {
    /// The banner for `art`.
    pub fn new(art: PromoArt) -> Self {
        Self { art }
    }
}

impl Control for StorePromo {
    fn kind(&self) -> &'static str {
        "store_promo"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let a = self.art;
        let Some((tex, _)) = res.image(a.file_id) else {
            return;
        };
        let uv = skin::image_uv(a.offset, a.extent, a.sheet);
        out.push_quad(
            view.scale.to_device(view.rect),
            uv,
            tex,
            WHITE,
            Blend::Alpha,
        );
    }

    fn min_size(&self) -> [Unit; 2] {
        STORE_PROMO_SIZE
    }
}

/// The store panel's frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorePromoIds {
    /// The panel ([`StorePromo`]).
    pub frame: FrameId,
    /// The large line.
    pub title: FrameId,
    /// The line under it.
    pub subtitle: FrameId,
    /// Enter Store: its `Notify::Activated` is the screen's Purchase
    /// event. Nothing is sent.
    pub button: FrameId,
}

/// The child rects inside a panel of `size` (panel-relative, top-down):
/// title, subtitle, button, for the children's native sizes (`native` maps
/// the room left to a size) and the panel's default text height `text_h`.
///
/// Laid from the bottom up (the Xunlai banner): [`STORE_MARGIN`] off the
/// bottom, top and left; the button, centred across at the bottom; half the
/// default text height; then the subtitle and the title above it the same way,
/// each at its native size.
pub fn store_promo_rects(
    size: [Unit; 2],
    text_h: Unit,
    mut native: impl FnMut(usize, [Unit; 2]) -> [Unit; 2],
) -> [Rect; 3] {
    let m = STORE_MARGIN;
    let (x0, x1, top) = (m, size[0], m);
    let mut bottom = size[1] - m;
    let mut place = |i: usize, bottom: &mut Unit| {
        let room = [(x1 - x0).max(0.0), (*bottom - top).max(0.0)];
        // A native size is kept to the room it is given.
        let [w, h] = native(i, room);
        let [w, h] = [w.min(room[0]), h.min(room[1])];
        let r = Rect::new(x0 + (room[0] - w) * 0.5, *bottom - h, w, h);
        *bottom = (*bottom - h).max(top);
        r
    };
    let button = place(2, &mut bottom);
    bottom = (bottom - text_h * 0.5).max(top);
    let subtitle = place(1, &mut bottom);
    let title = place(0, &mut bottom);
    [title, subtitle, button]
}

/// Places the store panel's children at their measured native sizes
/// ([`store_promo_rects`]); a string still pending keeps its stand-in size
/// (one text line, the button one line plus its border).
/// `panel` is the [`StorePromo`] frame [`build_store_promo`] made (its
/// children in creation order: title, subtitle, button).
pub fn place_store_promo(
    tree: &mut Tree,
    panel: FrameId,
    product: StoreProduct,
    res: &mut Resources,
) {
    let (Some(rect), &[title, subtitle, button_id]) = (tree.rect(panel), tree.children(panel))
    else {
        return;
    };
    let panel = rect;
    let scale = *tree.scale();
    let text_h = crate::game::screens::char_select::text_height(u32::MAX, &scale);
    let label = Measure::line(u32::MAX).effects(effect::SOFT_SHADOW | effect::MNEMONIC);
    let button =
        measure::string_size(res, &scale, STORE_BUTTON_TEXT, label).unwrap_or([0.0, text_h]);
    let button =
        crate::game::widgets::button::native_size(button, STORE_BUTTON_STYLE, STORE_BUTTON_FLOOR);
    let lines = [
        (product.title, STORE_TITLE_STYLE),
        (product.subtitle, STORE_SUBTITLE_STYLE),
    ];
    let rects = store_promo_rects([panel.w, panel.h], text_h, |i, room| {
        let Some(&(id, style)) = lines.get(i) else {
            return [button[0].min(room[0]), button[1]];
        };
        let m = Measure::wrapped(style, room[0].max(1.0)).effects(effect::OUTLINE);
        measure::string_size(res, &scale, id, m).unwrap_or([
            room[0],
            crate::game::screens::char_select::text_height(style, &scale),
        ])
    });
    for (id, r) in [title, subtitle, button_id].into_iter().zip(rects) {
        if tree.rect(id) != Some(r) {
            tree.set_rect(id, r);
        }
    }
}

/// Builds the panel at `rect` under `parent` and its three children in order:
/// the title (style [`STORE_TITLE_STYLE`], outlined, white), the subtitle
/// (likewise) and the button (style [`STORE_BUTTON_STYLE`], label
/// [`STORE_BUTTON_TEXT`]). The texts are client strings, placed at stand-in
/// sizes until [`place_store_promo`] measures them.
pub fn build_store_promo(
    tree: &mut Tree,
    parent: FrameId,
    rect: Rect,
    product: StoreProduct,
) -> StorePromoIds {
    use crate::game::widgets::button::{Button, ButtonSkin};
    use crate::game::widgets::label::Label;
    let frame = tree.add(
        parent,
        FrameSpec::new(rect, Box::new(StorePromo::new(product.art))),
    );
    tree.set_identity(frame, Some(9), Some("Purchase"));
    tree.set_mouse_enabled(frame, false);
    let line = crate::game::screens::char_select::text_height(u32::MAX, tree.scale());
    let button_h = crate::game::widgets::button::native_height(tree.scale());
    let [title_rect, subtitle_rect, button_rect] =
        store_promo_rects([rect.w, rect.h], line, |i, room| match i {
            2 => [
                STORE_BUTTON_FLOOR + crate::game::widgets::button::BORDER_SUM[0],
                button_h,
            ],
            _ => [room[0], line],
        });
    let text = |id: u32, style: u32| {
        Box::new(
            Label::new(
                LabelText::client(id),
                TextSource::Authored(id),
                style,
                effect::OUTLINE,
                STORE_TEXT_FLAGS,
            )
            .with_colour(WHITE),
        )
    };
    let title = tree.add(
        frame,
        FrameSpec::new(title_rect, text(product.title, STORE_TITLE_STYLE)),
    );
    tree.set_identity(title, Some(1), None);
    tree.set_mouse_enabled(title, false);
    let subtitle = tree.add(
        frame,
        FrameSpec::new(subtitle_rect, text(product.subtitle, STORE_SUBTITLE_STYLE)),
    );
    tree.set_identity(subtitle, Some(2), None);
    tree.set_mouse_enabled(subtitle, false);
    let button = tree.add(
        frame,
        FrameSpec::new(
            button_rect,
            Box::new(Button::new(
                LabelText::client(STORE_BUTTON_TEXT),
                TextSource::Authored(STORE_BUTTON_TEXT),
                ButtonSkin::of_style(STORE_BUTTON_STYLE),
            )),
        ),
    );
    tree.set_identity(button, Some(0), None);
    StorePromoIds {
        frame,
        title,
        subtitle,
        button,
    }
}

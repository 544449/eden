//! Tests of the card pages: availability, initial picks, the chapter
//! change, the description, the sex, the double click.

use super::pages::*;
use super::*;
use crate::game::screens::{PregameUi, Screen};

fn open(mask: u8, seed: u64) -> (Tree, Resources, PregameUi, PregameModel) {
    let mut model = PregameModel::demo();
    model.creation.chapter_mask_pvm = mask;
    model.creation.seed = seed;
    let (tree, res, ui) =
        crate::game::test_support::pregame_ui([1024, 768], Screen::CharCreate, &model);
    (tree, res, ui, model)
}

fn screen(ui: &PregameUi) -> &CharCreateScreen {
    ui.char_create().expect("the creation screen is up")
}

fn deck(tree: &mut Tree, id: Option<FrameId>) -> &mut cards::ArtCards {
    id.and_then(|id| tree.control_mut::<cards::ArtCards>(id))
        .expect("a card select")
}

/// 6 professions in Prophecies, 8 in Factions and Nightfall; the
/// Assassin and Ritualist only in Factions, the Paragon and Dervish only in
/// Nightfall.
#[test]
fn each_campaign_offers_its_professions() {
    let mut ctx = context::CreateContext::new(1);
    let mut got = Vec::new();
    for chapter in 1..=3 {
        ctx.set_chapter(chapter);
        got.push(available_professions(&ctx));
    }
    assert_eq!(
        got,
        vec![
            vec![1, 2, 3, 4, 5, 6],
            vec![1, 2, 3, 4, 5, 6, 7, 8],
            vec![1, 2, 3, 4, 5, 6, 9, 10],
        ]
    );
    assert_eq!(profession_params(1).visible, 8);
    assert_eq!(profession_params(3).visible, 10);
}

/// Nightfall if it is available, else Factions, else Prophecies; the
/// chapter follows (`pick + 1`), and the cards are enabled by their bits.
#[test]
fn the_campaign_page_starts_on_the_newest_available_campaign() {
    for (mask, pick, enabled) in [
        (0x2_u8, 0, [true, false, false]),
        (0x6, 1, [true, true, false]),
        (0xe, 2, [true, true, true]),
        (0x8, 2, [false, false, true]),
        (0x0, 0, [false, false, false]),
    ] {
        assert_eq!(initial_chapter_card(mask), pick, "{mask:#x}");
        let (mut tree, _, ui, _) = open(mask, 1);
        let s = screen(&ui);
        assert_eq!(usize::from(s.context().chapter()), pick + 1, "{mask:#x}");
        let chapter = s.page_cards().chapter;
        let d = deck(&mut tree, chapter);
        assert_eq!(d.selected(), Some(pick), "{mask:#x}");
        let on: Vec<bool> = d.cards().iter().map(|c| c.enabled).collect();
        assert_eq!(on, enabled, "{mask:#x}");
        assert_eq!(d.select_ref().params(), &CHAPTER_PARAMS);
    }
}

/// A campaign pick sets the chapter with a click and rebuilds the
/// professions; a profession that is gone falls back to the Warrior.
#[test]
fn a_chapter_change_rebuilds_the_professions_and_falls_back_to_the_warrior() {
    let (mut tree, mut res, mut ui, model) = open(0xe, 1);
    let (chapter, profession) = {
        let c = screen(&ui).page_cards();
        (c.chapter, c.profession)
    };
    // Nightfall: pick the Dervish (card 7).
    let pro = profession.expect("profession cards");
    let pick = |ui: &mut PregameUi, tree: &mut Tree, res: &mut Resources, id, index| {
        let n = Notify::Selected { id, index };
        ui.events(tree, res, &[n], &model, None)
    };
    let _ = tree.frame(&mut res);
    pick(&mut ui, &mut tree, &mut res, pro, 7);
    assert_eq!(screen(&ui).context().profession(), 10, "the Dervish");
    assert!(
        tree.frame(&mut res).sounds.is_empty(),
        "no creation-screen click"
    );
    // Prophecies: the Dervish is gone.
    let ch = chapter.expect("chapter cards");
    pick(&mut ui, &mut tree, &mut res, ch, 0);
    let s = screen(&ui);
    assert_eq!(s.context().chapter(), 1);
    assert_eq!(s.context().profession(), context::WARRIOR);
    assert_eq!(s.professions(), &[1, 2, 3, 4, 5, 6]);
    assert_ne!(s.page_cards().profession, profession, "rebuilt");
    assert_eq!(tree.frame(&mut res).sounds, vec![CLICK_SOUND]);
    let new = s.page_cards().profession;
    let d = deck(&mut tree, new);
    assert_eq!(d.selected(), Some(0));
    assert_eq!(d.select_ref().params().visible, 8);
    assert!(
        d.cards()
            .iter()
            .all(|c| c.vertical && c.uv == PROFESSION_UV)
    );
    // Factions keeps a Monk.
    let (mut tree, mut res, mut ui, _) = open(0xe, 1);
    let pro = screen(&ui).page_cards().profession.expect("cards");
    pick(&mut ui, &mut tree, &mut res, pro, 2);
    let ch = screen(&ui).page_cards().chapter.expect("cards");
    pick(&mut ui, &mut tree, &mut res, ch, 1);
    assert_eq!(screen(&ui).context().profession(), 3, "the Monk stays");
    let new = screen(&ui).page_cards().profession;
    assert_eq!(deck(&mut tree, new).selected(), Some(2), "its card");
}

/// A key moving the Campaign cards onto a campaign the account lacks does
/// not choose it, as a press on that card does not. Fails if the page takes
/// the pick unchecked: the chapter becomes Nightfall and the Paragon and
/// Dervish are offered.
#[test]
fn a_disabled_campaign_card_is_not_chosen() {
    let (mut tree, mut res, mut ui, model) = open(0x6, 1);
    let ch = screen(&ui).page_cards().chapter.expect("chapter cards");
    assert!(
        !deck(&mut tree, Some(ch)).select_ref().is_enabled(2),
        "no Nightfall"
    );
    let before = screen(&ui).context().chapter();
    let _ = ui.events(
        &mut tree,
        &mut res,
        &[Notify::Selected { id: ch, index: 2 }],
        &model,
        None,
    );
    let s = screen(&ui);
    assert_eq!(s.context().chapter(), before);
    assert!(!s.professions().contains(&10), "{:?}", s.professions());
}

/// The description is `desc[prof]` with the profession's name nested.
#[test]
fn the_description_follows_the_profession() {
    let (mut tree, mut res, mut ui, model) = open(0xe, 1);
    let (desc, pro) = {
        let c = screen(&ui).page_cards();
        (c.description, c.profession)
    };
    let key = |tree: &mut Tree| {
        desc.and_then(|d| tree.control_mut::<DescriptionBox>(d))
            .map(|d| d.text_key())
    };
    assert_eq!(key(&mut tree), Some(description_key(1)));
    assert_eq!(
        description_key(1),
        eden_client::ui_strings::StringKey::nested(0x1a9, &[0x7f9]).expect("nested")
    );
    let n = Notify::Selected {
        id: pro.expect("cards"),
        index: 1,
    };
    let _ = ui.events(&mut tree, &mut res, &[n], &model, None);
    assert_eq!(key(&mut tree), Some(description_key(2)), "the Ranger's");
}

/// The Sex page starts on the context's random sex, and a pick changes it.
#[test]
fn the_sex_page_starts_on_the_seeded_sex() {
    for seed in 0..8 {
        let (mut tree, mut res, mut ui, model) = open(0xe, seed);
        let (sex, cards) = {
            let s = screen(&ui);
            (s.context().sex(), s.page_cards().sex)
        };
        assert_eq!(
            deck(&mut tree, cards).selected(),
            Some(usize::from(sex)),
            "seed {seed}"
        );
        assert_eq!(deck(&mut tree, cards).select_ref().params(), &SEX_PARAMS);
        let other = u32::from(1 - sex);
        let n = Notify::Selected {
            id: cards.expect("cards"),
            index: other,
        };
        let _ = ui.events(&mut tree, &mut res, &[n], &model, None);
        assert_eq!(u32::from(screen(&ui).context().sex()), other);
    }
}

/// A card page's double click advances, with the click; a card page takes
/// the key focus when shown.
#[test]
fn a_double_click_on_a_card_page_advances() {
    let (mut tree, mut res, mut ui, model) = open(0xe, 1);
    let chapter = screen(&ui).page_cards().chapter;
    assert_eq!(tree.key_focus(), chapter, "the campaign cards");
    let _ = tree.frame(&mut res);
    let n = Notify::Activated(chapter.expect("cards"));
    let _ = ui.events(&mut tree, &mut res, &[n], &model, None);
    assert_eq!(screen(&ui).state(), Some(context::CreateState::Profession));
    assert_eq!(tree.frame(&mut res).sounds, vec![CLICK_SOUND]);
    assert_eq!(tree.key_focus(), screen(&ui).page_cards().profession);
}

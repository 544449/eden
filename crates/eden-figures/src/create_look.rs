//! A creation look and the character card that draws it.

use eden_client::{CharacterCard, PieceDye};
use eden_ui::game::screens::char_create;

/// The creation preview's look
/// ([`PregameEvent::PreviewAppearance`](eden_ui::game::screens::PregameEvent::PreviewAppearance)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateLook {
    pub appearance: u32,
    pub chapter: u8,
    pub dye: u8,
}

/// A creation doll's character ([`create_slot_card`] of its look), for
/// `create_dolls::CreateDolls::sync` (here and the Armory's faces).
pub fn create_doll_card(d: &char_create::CreateDoll) -> CharacterCard {
    let mut card = create_slot_card(CreateLook {
        appearance: d.look.appearance,
        chapter: d.look.chapter,
        dye: d.look.dye,
    });
    // The doll's own pieces instead of the starter clothing.
    if let Some(worn) = d.worn {
        let pieces = worn.iter().filter(|&&(id, _, _)| id != 0);
        card.worn = pieces.clone().map(|&(id, _, _)| id).collect();
        card.dye = pieces
            .map(|&(_, color, material)| PieceDye { color, material })
            .collect();
    }
    card
}

/// The create-slot character of `look`: its word, wearing the starter
/// clothing of its chapter and profession dyed `look.dye`
/// (`eden_client::ui_creation::starter_clothing`). The name is empty and
/// nothing else on the card is read by the geometry path.
pub fn create_slot_card(look: CreateLook) -> CharacterCard {
    let profession = u8::try_from((look.appearance >> 20) & 0xf).unwrap_or(0);
    let (worn, dye) =
        eden_client::ui_creation::starter_clothing(look.chapter, profession, look.dye);
    CharacterCard {
        name: eden_client::CharacterName::new(String::new()),
        error: 0,
        last_outpost: 0,
        campaign: look.chapter,
        level: 1,
        is_pvp: false,
        helm_shown: true,
        has_guild: false,
        primary_profession: profession,
        secondary_profession: 0,
        appearance_word: look.appearance,
        worn,
        dye,
        beta_modes: eden_client::qol::beta_modes::BetaModes::NONE,
    }
}

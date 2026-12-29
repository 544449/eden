//! What the NPC dialog's pages show.

use eden_client::quest_log::text as qtext;
use eden_client::ui_strings::StringKey;

/// The NPC dialog pages' body: "Party Formation" (`super::super::npc`'s shot).
pub(super) const NPC_BODY: u32 = 0xe1d2;

/// The answers page's body key (**invented**: no such string, so the service
/// fails it and [`land_npc_answers`] lands the page's own text).
pub(super) const NPC_ANSWERS: u32 = 0x00ff_ffff;

/// The answers page's body (**invented**): a quest offer, its reward lines
/// and its two answers as anchors, as a live offer (accept; decline `0x80`).
const NPC_ANSWERS_BODY: &str = "Eden: an invented offer. The watch post lies ahead and \
the road is not safe. Will you carry word to it?\
<p>Reward:<brx>1,500 Gold<brx>9,000 Balthazar Faction<brx><c=@ItemUnique>Copper Coins</c>\
<p><a=1>Sure, I can do that.</a><p><a=128>No, I don't have time.</a>";

/// Lands [`NPC_ANSWERS_BODY`] as [`NPC_ANSWERS`]'s text once the service
/// has failed the key (the answers page only: no other page asks for it).
pub(super) fn land_npc_answers(res: &mut eden_ui::game::Resources) {
    use eden_client::ui_art::{Template, rich_text};
    use eden_client::ui_strings::{Landed, UiText};
    use eden_ui::game::strings::StringState;
    static UNITS: std::sync::LazyLock<Vec<u16>> =
        std::sync::LazyLock::new(|| NPC_ANSWERS_BODY.encode_utf16().collect());
    let key = StringKey::Id(NPC_ANSWERS);
    let strings = res.strings();
    if strings.version(key) == 0 || !matches!(strings.get(key), StringState::Failed(_)) {
        return;
    }
    let epoch = strings.epoch();
    strings.land(Landed {
        key,
        epoch,
        result: Ok(std::sync::Arc::new(UiText::from_rich(rich_text(
            &Template::from_static(&UNITS),
        )))),
    });
}

/// The stylist page's options (**invented**), `(icon type, string)`: long
/// client strings that wrap in an option — the ground-drop confirm, the quest
/// abandon confirm, the sale confirm, the gold prompt — and Cancel.
pub(super) const NPC_STYLIST: [(u32, u32); 5] = [
    (0x0b, eden_client::item_drop::text::CONFIRM_TRADED),
    (0x0f, qtext::CONFIRM),
    (0x0b, eden_client::vendor::SELL_CONFIRM_TEXT),
    (0x0f, eden_client::item_drop::text::GOLD_PROMPT),
    (0x13, 0x18),
];

/// The festival hat page's options (**invented**), repeated
/// [`NPC_HAT_ROUNDS`] times: more than the view's 350 units hold.
pub(super) const NPC_HATS: [(u32, u32); 4] = [
    (0x0b, 0x7acd),
    (0x0f, qtext::CONFIRM),
    (0x0b, 0x4bc),
    (0x0f, eden_client::item_drop::text::GOLD_PROMPT),
];

/// How many times the hat page repeats [`NPC_HATS`].
pub(super) const NPC_HAT_ROUNDS: usize = 4;

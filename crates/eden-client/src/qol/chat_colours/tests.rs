//! The chat colour layer's prefs.

#![allow(clippy::unwrap_used, reason = "test fixtures")]

use super::*;

/// A fresh profile is the client's colours on every channel and token; a
/// set Trade sender and Guild message colour reach only their channel, and a
/// token its slot. **Fails if** a default is not the client's, a row is
/// crossed with another channel, or a token lands on another.
#[test]
fn the_chat_colours_default_to_the_clients_and_reach_their_channel() {
    let mut prefs = OptionsPrefs::new();
    let fresh = ChatColours::from_prefs(&prefs);
    // GWCA1 is GWToolbox's Twitch channel: its sender in `irc_chat_color`,
    // its message in the guild's (`TwitchModule.cpp` 367-369).
    assert_eq!(fresh.name_colour(CommType::Type2), 0xFFAD_83FA);
    assert_eq!(
        fresh.message_colour(CommType::Type2),
        CommType::Guild.message_colour()
    );
    for comm in CommType::ALL.into_iter().filter(|&c| c != CommType::Type2) {
        assert_eq!(fresh.name_colour(comm), comm.name_colour(), "{comm:?}");
        assert_eq!(
            fresh.message_colour(comm),
            comm.message_colour(),
            "{comm:?}"
        );
    }
    assert_eq!(
        fresh.tokens,
        eden_text::markup::NAMED_COLOURS.map(|(_, c)| c)
    );
    // The client's timestamp colour by default, the row's when set.
    assert_eq!(fresh.timestamp, 0xC8FF_FFFF);
    let mut stamped = OptionsPrefs::new();
    stamped.set(PrefId::Eden(EdenPref::ChatTimestampColour), 0xFFC0_C0BF);
    assert_eq!(ChatColours::from_prefs(&stamped).timestamp, 0xFFC0_C0BF);
    prefs.set(PrefId::Eden(EdenPref::ChatSenderTrade), 0xFF12_3456);
    prefs.set(PrefId::Eden(EdenPref::ChatMessageGuild), 0xFF65_4321);
    prefs.set(PrefId::Eden(EdenPref::ChatTokenItemRare), 0xFF00_00FF);
    let set = ChatColours::from_prefs(&prefs);
    assert_eq!(set.name_colour(CommType::Trade), 0xFF12_3456);
    assert_eq!(
        set.message_colour(CommType::Trade),
        CommType::Trade.message_colour()
    );
    assert_eq!(set.message_colour(CommType::Guild), 0xFF65_4321);
    assert_eq!(set.message_colour(CommType::Type2), 0xFF65_4321);
    assert_eq!(
        set.name_colour(CommType::Guild),
        CommType::Guild.name_colour()
    );
    assert_eq!(set.name_colour(CommType::All), CommType::All.name_colour());
    let rare = eden_text::markup::NAMED_COLOURS
        .iter()
        .position(|(n, _)| *n == "ItemRare")
        .unwrap();
    assert_eq!(set.tokens[rare], 0xFF00_00FF);
    assert_eq!(set.tokens.iter().filter(|&&c| c == 0xFF00_00FF).count(), 1);
    // The palette the string service parses with.
    assert_eq!(fresh.palette(), eden_text::markup::Palette::CLIENT);
    let rare_units: Vec<u16> = "ItemRare".encode_utf16().collect();
    assert_eq!(set.palette().named(&rare_units), Some(0xFF00_00FF));
}

/// A palette reaches the markup a string converts to (the parse takes it as a
/// value; the default conversion stays the client's). **Fails if** `rich_text_with` ignores it.
#[test]
fn a_palette_colours_the_converted_text() {
    use crate::ui_art::{Template, rich_text, rich_text_with};
    let units: Vec<u16> = "<c=@ItemRare>x".encode_utf16().collect();
    let template = Template::from_static(Box::leak(units.into_boxed_slice()));
    let mut palette = eden_text::markup::Palette::CLIENT;
    palette.0[4] = 0xFF00_00FF;
    let coloured = rich_text_with(&template, &palette);
    let client = rich_text(&template);
    let colour = |r: &crate::ui_art::RichText| r.runs.first().and_then(|run| run.style.colour);
    assert_ne!(colour(&coloured), colour(&client));
}

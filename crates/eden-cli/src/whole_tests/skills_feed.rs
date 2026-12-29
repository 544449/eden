//! From `skills_feed/tests.rs`.

#![allow(clippy::expect_used, clippy::indexing_slicing, reason = "a test")]

use eden_client::skillbar::SkillId;
use eden_ui::game::test_support::{stepped_resources as res, stepped_tree};

use crate::skills_feed::SkillsHost;

const AGENT: u32 = 11;

/// A title-scaled skill is described at the player's rank in its title, and at
/// 0 before the title is known; a hero has no titles, so its bar shows 0. The
/// server's title messages re-make the window's view.
#[test]
fn a_title_scaled_skill_is_described_at_the_players_title_rank() {
    use eden_client::skill::{ATTRIBUTE_NONE, DescriptionKind, SkillData, SkillRecord};
    use eden_client::ui_strings::StringKey;
    use eden_link::game::{ItemMessage, TitleInv, TitleMessage};
    use eden_link::kinds::EncodedText;
    use eden_ui::game::text::LabelText;

    const HERO: u32 = 12;
    const TITLE: u8 = 1;
    const TIER: u32 = 40;
    let mut res = res();
    let mut tree = stepped_tree([1280, 800]);
    let mut ui = crate::world_ui::WorldUi::default();
    let records = vec![
        SkillRecord::default(),
        SkillRecord {
            id: SkillId(1),
            attribute: ATTRIBUTE_NONE,
            title: TITLE,
            ..SkillRecord::default()
        },
    ];
    let data = SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new());
    let host = ui.skills_mut();
    host.data = Some(data.clone());
    host.set_posse(Some(AGENT), vec![HERO], |_| None);
    for agent in [AGENT, HERO] {
        host.sheet_for(agent).bar = [1, 0, 0, 0, 0, 0, 0, 0].map(SkillId);
    }
    host.dirty = false;
    // The rank the described bar and the tip give the skill on `agent`'s bar.
    let mut ranks = |host: &mut SkillsHost, agent: u32| {
        let kind = |key: StringKey| match key {
            StringKey::Description(d) => d.kind,
            other => panic!("not a description: {other:?}"),
        };
        let sheet = host.sheets.get(&agent).expect("the sheet");
        let (view, _) = host.view(sheet, &data, res.strings());
        let described = view.described.first().and_then(|d| d.description);
        host.shown = Some(agent);
        let tip = match host.tip_of(SkillId(1)).expect("a tip").body {
            Some(LabelText::Client(slot)) => slot.key(),
            other => panic!("no client text: {other:?}"),
        };
        (kind(described.expect("described")), kind(tip))
    };
    let at = |rank| (DescriptionKind::AtRank(rank), DescriptionKind::AtRank(rank));
    assert_eq!(ranks(host, AGENT), at(0), "no title yet");

    ui.pump_items(
        vec![
            ItemMessage::Title(TitleMessage::Tier {
                tier: TIER,
                flags: 0,
                rank: 5,
                name: EncodedText(Vec::new()),
            }),
            ItemMessage::Title(TitleMessage::UpdateFull {
                title: u32::from(TITLE),
                inv: TitleInv {
                    points: 500,
                    tier: TIER,
                    field_1c: 20,
                    ..TitleInv::default()
                },
                progress: EncodedText(Vec::new()),
                name: EncodedText(Vec::new()),
            }),
        ],
        &mut tree,
    );
    let host = ui.skills_mut();
    assert!(host.dirty, "the described bar follows");
    assert_eq!(ranks(host, AGENT), at(7), "5 * 30 / 20");
    assert_eq!(ranks(host, HERO), at(0), "a hero has no titles");
}

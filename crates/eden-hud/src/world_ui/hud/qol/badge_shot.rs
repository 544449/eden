//! The shot page of the title badges over a name (invented).

use std::collections::BTreeMap;

use eden_client::chat::WireSink;
use eden_client::ui_strings::{StringKey, WireHandle, WireText};
use eden_ui::game::Tree;

/// The `hud_qol_badges` shot page — one player's name tag at
/// the view's centre with all three beta-mode badges. **Invented**: the
/// name (English text landed straight into the string store, the shot has
/// no service for coded text), the agent, the style colour.
#[derive(Debug, Default)]
pub(in crate::world_ui::hud) struct BadgeShot {
    pub(super) names: eden_ui::game::agent_text::AgentNames,
}

/// The shot tag's agent (invented).
const BADGE_SHOT_AGENT: u32 = 1;

/// The titled shot tag's agent (invented).
const BADGE_SHOT_TITLED: u32 = 2;

/// The shot name's handle, far from the service's own.
pub(super) const BADGE_SHOT_HANDLE: WireHandle = WireHandle(u64::MAX - 0xbe7a);

/// The shot name (invented).
const BADGE_SHOT_NAME: &str = "Eden Example";

/// Hands out [`BADGE_SHOT_HANDLE`]; keeps nothing.
struct BadgeShotSink;

impl WireSink for BadgeShotSink {
    fn submit(&mut self, _text: WireText) -> WireHandle {
        BADGE_SHOT_HANDLE
    }

    fn release(&mut self, _handle: WireHandle) {}
}

impl BadgeShot {
    /// The tag, shown, with the badge word `0x7`.
    pub(in crate::world_ui::hud) fn open(tree: &mut Tree) -> Self {
        use eden_client::agent_text::{NAME_EFFECTS, NameEvent, NameMessage, TagState, names};
        let mut shot = Self::default();
        let units: Vec<u16> = BADGE_SHOT_NAME.encode_utf16().collect();
        let Some(name) = names::player_name(&units) else {
            return shot;
        };
        let message = NameMessage {
            agent: BADGE_SHOT_AGENT,
            backing: true,
            clickable: true,
            name,
            state: TagState::Hovered,
            colour: 0,
            style: 0,
            effects: NAME_EFFECTS,
        };
        shot.names
            .apply(tree, &mut BadgeShotSink, NameEvent::Show(message.clone()));
        shot.names.set_badges(
            tree,
            BADGE_SHOT_AGENT,
            eden_client::qol::beta_modes::BetaModes(0x7),
        );
        // A titled tag under it (the title box art).
        shot.names.apply(
            tree,
            &mut BadgeShotSink,
            NameEvent::Show(NameMessage {
                agent: BADGE_SHOT_TITLED,
                ..message.clone()
            }),
        );
        shot.names.set_title(
            tree,
            &mut BadgeShotSink,
            BADGE_SHOT_TITLED,
            Some((message.name.clone(), 0)),
        );
        // The titled tag also shows the status bit 31
        // marker (an invented status).
        shot.names.set_status(
            tree,
            BADGE_SHOT_TITLED,
            eden_ui::game::agent_text::STATUS_MARKER_BIT,
        );
        // The pad's agent glyph over the first tag (the interaction list's
        // activate badge).
        shot.names.set_glyph(
            tree,
            Some((
                BADGE_SHOT_AGENT,
                eden_ui::game::proximity_interactions::ACTIVATE_BUTTON,
            )),
        );
        shot
    }

    /// Each frame: the name landed (once), the tag placed at the centre.
    pub(in crate::world_ui::hud) fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut eden_ui::game::Resources,
    ) {
        use eden_client::ui_strings::{Landed, UiText};
        use eden_ui::game::agent_text::TagInput;
        let key = StringKey::Wire(BADGE_SHOT_HANDLE);
        if !matches!(
            res.strings().get(key),
            eden_ui::game::strings::StringState::Ready(_)
        ) {
            let epoch = res.strings().epoch();
            res.strings().land(Landed {
                key,
                epoch,
                result: Ok(std::sync::Arc::new(UiText::from_rich(
                    eden_client::ui_art::RichText::plain(BADGE_SHOT_NAME),
                ))),
            });
        }
        let inputs = BTreeMap::from([
            (
                BADGE_SHOT_AGENT,
                TagInput {
                    ndc: Some([0.0, 0.0]),
                    opacity: 1.0,
                },
            ),
            (
                BADGE_SHOT_TITLED,
                TagInput {
                    ndc: Some([0.0, -0.3]),
                    opacity: 1.0,
                },
            ),
        ]);
        self.names.place(tree, res, &inputs);
    }

    /// The tag goes.
    pub(in crate::world_ui::hud) fn close(mut self, tree: &mut Tree) {
        self.names.close(tree, &mut BadgeShotSink);
    }
}

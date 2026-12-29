//! The world UI's `/transmo` orders onto the session
//! (`eden_client::qol::transmo::steps`): a class record created when the
//! instance has none (`86`/`87`), then the session's own `174` path
//! (`SessionWorld::override_class`), which the scene redraws as a class
//! override. Nothing is sent. The offline sets have no session: nothing
//! happens there.
//!
//! Source: GWToolbox++ `TransmoModule.cpp` `TransmoAgent` (`origin/dev`
//! `090f4ef59`).

use eden_client::agent_model::AgentKind;
use eden_client::qol::transmo::{Step, TransmoOrder, class_tag, steps};

use super::live_of;
use eden_session::session_world::SessionWorld;

/// `orders` onto the drawn session, if any.
pub fn transmo(content: Option<&crate::map_load::content::MapContent>, orders: &[TransmoOrder]) {
    if orders.is_empty() {
        return;
    }
    let Some(live) = live_of(content) else {
        return;
    };
    if let Some(session) = live.session.as_ref() {
        apply(session, orders);
    }
}

/// Each order's steps on `session`.
pub(crate) fn apply(session: &SessionWorld, orders: &[TransmoOrder]) {
    for order in orders {
        let known = session.has_kind(class_tag(order.class));
        for step in steps(order, known) {
            match step {
                Step::CreateClass { tag, model_file_id } => {
                    session.insert_kinds([(tag, AgentKind::Npc { model_file_id })]);
                }
                Step::Piece { tag, file } => session.insert_npc_pieces(tag, vec![file]),
                Step::Override { agent, class } => session.override_class(agent, class),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list class the instance lacks is created, then the agent's `174`
    /// queues a redraw as that (now known) class; a class with no record
    /// and no files changes nothing. Fails when the record is not created (the
    /// redraw would say unknown) or an override is queued without one.
    #[test]
    fn a_transmo_creates_the_class_then_overrides() {
        let session = SessionWorld::default();
        apply(
            &session,
            &[TransmoOrder {
                agent: 7,
                class: 5,
                create: Some((277_573, 277_576)),
            }],
        );
        assert!(session.has_kind(class_tag(5)));
        assert_eq!(session.take_class_overrides(), [(7, true)]);
        apply(
            &session,
            &[TransmoOrder {
                agent: 7,
                class: 55,
                create: None,
            }],
        );
        assert!(
            session.take_class_overrides().is_empty(),
            "no overrides left"
        );
        apply(
            &session,
            &[TransmoOrder {
                agent: 7,
                class: 0,
                create: None,
            }],
        );
        assert_eq!(session.take_class_overrides(), [(7, false)], "the revert");
    }
}

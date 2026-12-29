//! A name tag's own mouse focus as the hover, before the world pick.
//! Far tags overlap and the avoidance pass pushes them up off their models, so the
//! world pick under them finds another agent or none; the client hovers the tag's
//! agent instead (`eden_client::agent_text::TagHover`).

use eden_client::agent_text::TagHover;

/// A tag gaining the focus is the hover at once, and while one holds it the world pick
/// waits. `(hover, free)` is the hover pin's answer; `under` the clickable tag under
/// the pointer.
pub(super) fn tag_hover_step(
    tag: &mut TagHover,
    under: Option<u32>,
    (hover, free): (Option<u32>, bool),
) -> (Option<u32>, bool) {
    match tag.frame(under) {
        Some(agent) => (Some(agent), false),
        None => (hover, free && !tag.held()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pointer onto a far tag: its agent becomes the hover at once
    /// (whatever the world pick had), the pick waits while the tag keeps
    /// the focus, and runs again once it leaves, the hover kept until then.
    /// Fails when the tag hover is ignored (far overlapping tags) or the pick
    /// overrides it.
    #[test]
    fn a_tag_under_the_pointer_is_the_hover_and_holds_the_pick() {
        let mut tag = TagHover::default();
        assert_eq!(
            tag_hover_step(&mut tag, None, (Some(3), true)),
            (Some(3), true)
        );
        assert_eq!(
            tag_hover_step(&mut tag, Some(9), (Some(3), true)),
            (Some(9), false),
            "the tag's agent, not the pick's"
        );
        assert_eq!(
            tag_hover_step(&mut tag, Some(9), (Some(9), true)),
            (Some(9), false),
            "held"
        );
        assert_eq!(
            tag_hover_step(&mut tag, None, (Some(9), true)),
            (Some(9), true),
            "released, the hover kept"
        );
        // A pin (a new target) still pins.
        assert_eq!(
            tag_hover_step(&mut tag, None, (Some(4), false)),
            (Some(4), false)
        );
    }
}

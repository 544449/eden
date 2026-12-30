//! The skill trainer's cost line: "Cost: 1 skill point, 50 gold", each part
//! red on its own while the character is short of it.

use eden_client::ui_strings::StringKey;
use eden_client::vendor::learn_skill::{POINTS_COST, Training, text};

use super::super::strings::TextSlot;
use super::super::text::{self as draw_text, LabelText, LayoutFlags, TextRequest};
use super::super::ui_art::{RichText, RunContent, TextRun};
use super::super::{Control, DrawList, FrameView, Resources, TextSource};

/// The line's colour.
const COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The client's warning colour, a part's the character is short of.
const COLOUR_SHORT: [u8; 4] = [0xed, 0x00, 0x02, 0xff];

/// The cost line.
#[derive(Debug)]
pub(super) struct CostLine {
    cost: Training,
    template: LabelText,
    points: LabelText,
    separator: LabelText,
    gold: LabelText,
}

/// The gold's name: "50 gold", "1 platinum".
const fn gold_key(amount: u32) -> StringKey {
    StringKey::Gold {
        outer: None,
        amount,
        platinum: true,
    }
}

impl CostLine {
    /// The line for `cost`.
    pub(super) fn new(cost: Training) -> Self {
        let points = StringKey::numbered(text::POINTS, &[POINTS_COST])
            .unwrap_or(StringKey::Id(text::POINTS));
        Self {
            cost,
            template: LabelText::client(text::COST),
            points: LabelText::Client(TextSlot::new(points)),
            separator: LabelText::client(text::SEPARATOR),
            gold: LabelText::Client(TextSlot::new(gold_key(cost.gold))),
        }
    }

    /// Another cost.
    pub(super) fn set(&mut self, cost: Training) {
        if self.cost.gold != cost.gold {
            self.gold.set_client(gold_key(cost.gold));
        }
        self.cost = cost;
    }

    /// The cost shown (tests).
    #[cfg(test)]
    pub(super) const fn cost(&self) -> Training {
        self.cost
    }

    /// The whole line; `None` while a part is pending.
    fn line(&self, res: &mut Resources) -> Option<RichText> {
        let mut runs = |t: &LabelText| Some(t.resolve(res)?.0.rich().runs.clone());
        // All four are asked for at once, whichever is pending.
        let parts = [&self.template, &self.points, &self.separator, &self.gold].map(&mut runs);
        let [Some(template), Some(points), Some(separator), Some(gold)] = parts else {
            return None;
        };
        Some(compose(template, points, separator, gold, self.cost))
    }
}

/// `template` with the parts in its slot (at its end when it has none).
fn compose(
    template: Vec<TextRun>,
    points: Vec<TextRun>,
    separator: Vec<TextRun>,
    gold: Vec<TextRun>,
    cost: Training,
) -> RichText {
    let part = |mut runs: Vec<TextRun>, short: bool| {
        if short {
            for r in &mut runs {
                r.style.colour = Some(COLOUR_SHORT);
            }
        }
        runs
    };
    let mut parts = part(points, cost.points_short);
    parts.extend(separator);
    parts.extend(part(gold, cost.gold_short));
    let mut runs = Vec::new();
    for run in template {
        if matches!(run.content, RunContent::Slot(_)) {
            runs.append(&mut parts);
        } else {
            runs.push(run);
        }
    }
    runs.append(&mut parts);
    RichText {
        runs,
        anchors: Vec::new(),
    }
}

impl Control for CostLine {
    fn kind(&self) -> &'static str {
        "training_cost"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(line) = self.line(res) else {
            return;
        };
        let req = TextRequest {
            text: &line,
            rect: view.rect,
            style: u32::MAX,
            extra_effects: 0,
            colour: Some(COLOUR),
            flags: LayoutFlags(LayoutFlags::RIGHT | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: 0,
        };
        draw_text::frame_text(out, res, &req, view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support;

    /// Each run's text and whether it is red.
    fn shape(line: &RichText) -> Vec<(String, bool)> {
        line.runs
            .iter()
            .map(|r| {
                let text = match &r.content {
                    RunContent::Text(t) => t.iter().collect(),
                    RunContent::Slot(n) => format!("slot {n}"),
                };
                (text, r.style.colour == Some(COLOUR_SHORT))
            })
            .collect()
    }

    /// The line reads label, points, comma, gold, and only the part the
    /// character is short of is red. **Fails if** one missing part reddens the
    /// other or the label, or the template's text after the slot is lost.
    #[test]
    fn only_the_missing_part_is_red() {
        let runs = |s: &str| RichText::from_text(s).runs;
        let mut template = runs("Cost: ");
        let mut slot = template.clone();
        if let Some(r) = slot.first_mut() {
            r.content = RunContent::Slot(0);
        }
        template.append(&mut slot);
        template.extend(runs("."));
        let line = |cost| {
            shape(&compose(
                template.clone(),
                runs("1 point"),
                runs(", "),
                runs("50 gold"),
                cost,
            ))
        };
        let want = |points, gold| {
            [
                ("Cost: ", false),
                ("1 point", points),
                (", ", false),
                ("50 gold", gold),
                (".", false),
            ]
            .map(|(t, red)| (t.to_owned(), red))
        };
        assert_eq!(line(Training::new(50, 1, 50)), want(false, false));
        assert_eq!(line(Training::new(50, 0, 50)), want(true, false));
        assert_eq!(line(Training::new(50, 1, 49)), want(false, true));
        assert_eq!(line(Training::new(50, 0, 0)), want(true, true));
    }

    /// Nothing is drawn until every part's text has landed; 1000 gold is asked
    /// for as the client's coin name. **Fails if** the line shows half a price.
    #[test]
    fn the_line_waits_for_all_its_parts() {
        let mut res = test_support::resources();
        let line = CostLine::new(Training::new(1_000, 1, 1_000));
        assert!(line.line(&mut res).is_none());
        let points = StringKey::numbered(text::POINTS, &[POINTS_COST]).expect("one number");
        for (key, t) in [
            (StringKey::Id(text::COST), "Cost: "),
            (points, "1 skill point"),
            (StringKey::Id(text::SEPARATOR), ", "),
        ] {
            test_support::land(res.strings(), key, RichText::from_text(t));
        }
        assert!(line.line(&mut res).is_none(), "the gold is pending");
        test_support::land(
            res.strings(),
            gold_key(1_000),
            RichText::from_text("1 platinum"),
        );
        let all: String = line
            .line(&mut res)
            .map_or_default(|l| shape(&l).into_iter().map(|(t, _)| t).collect());
        assert_eq!(all, "Cost: 1 skill point, 1 platinum");
    }
}

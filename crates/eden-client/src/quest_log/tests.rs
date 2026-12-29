//! The quest log's tests (the store and the rules).

use super::*;

fn add(id: u32, log_state: u32, accepted: bool) -> QuestUpdate {
    let mut q = Quest::new(id);
    q.log_state = log_state;
    q.name = vec![0x41];
    QuestUpdate::Add {
        quest: Box::new(q),
        accepted,
    }
}

#[test]
fn sorted_and_log_state_on_insert_only() {
    let mut log = QuestLog::default();
    for id in [9, 2, 5] {
        log.apply(add(id, 0, true));
    }
    assert_eq!(
        log.quests().iter().map(|q| q.id).collect::<Vec<_>>(),
        [2, 5, 9]
    );
    assert_eq!(log.active, 5);
    log.apply(QuestUpdate::Marker {
        id: 2,
        marker: [1.0, 2.0],
        map_to: 0,
        earned: true,
        select: false,
    });
    log.apply(add(2, 0x20, true));
    assert_eq!(log.get(2).map(|q| q.log_state), Some(log_state::EARNED));
}

#[test]
fn who_sets_the_active_quest() {
    let mut log = QuestLog::default();
    log.apply(add(1, 0, false));
    log.apply(add(2, 0, false));
    assert_eq!(log.active, 0);
    log.apply(add(3, 0, true));
    assert_eq!(log.active, 3);
    log.apply(QuestUpdate::Remove { id: 3 });
    assert_eq!(log.active, 0);
}

#[test]
fn status_waits_for_the_description() {
    let mut log = QuestLog::default();
    log.apply(add(7, 0, true));
    assert!(!log.apply(QuestUpdate::Status {
        id: 7,
        objectives: vec![0x41]
    }));
    log.apply(QuestUpdate::Desc {
        id: 7,
        description: vec![],
        objectives: vec![],
    });
    assert!(log.apply(QuestUpdate::Status {
        id: 7,
        objectives: vec![0x42]
    }));
    assert_eq!(log.get(7).map(|q| q.objectives.clone()), Some(vec![0x42]));
    assert!(!log.apply(QuestUpdate::Status {
        id: 99,
        objectives: vec![]
    }));
}

#[test]
fn clicks_and_the_pull() {
    let mut log = QuestLog::default();
    log.apply(add(2, 0, true));
    log.apply(add(5, 0, false));
    log.apply(add(2, 0, true));
    assert_eq!(
        log.click(QuestTag::Quest(5)),
        Some(QuestCommand::Select {
            quest: 5,
            need_marker: true
        })
    );
    assert_eq!(log.click(QuestTag::Quest(5)), None);
    assert_eq!(
        log.needs_description(5),
        Some(QuestCommand::Describe { quest: 5 })
    );
    assert_eq!(log.click(QuestTag::Mission), Some(QuestCommand::Deselect));
    assert_eq!(log.active, DESELECTED);
}

#[test]
fn abandon_has_no_map_gate() {
    let mut q = Quest::new(1);
    q.log_state = log_state::MISSION;
    assert!(!abandon_button(Some(&q)).shown);
    q.log_state = log_state::NO_ABANDON;
    assert_eq!(
        abandon_button(Some(&q)),
        AbandonButton {
            shown: true,
            enabled: false,
            tip: Some(text::NO_ABANDON_TIP)
        }
    );
    q.log_state = 0;
    assert!(abandon_button(Some(&q)).enabled);
}

#[test]
fn the_grouping_precedence() {
    let mut q = Quest::new(1);
    let g = |q: &Quest| group(QuestTag::Quest(q.id), Some(q));
    q.log_state = 0x30;
    assert_eq!(g(&q), GroupKey::Mission);
    q.log_state = 0x60;
    assert_eq!(g(&q), GroupKey::Primary);
    q.log_state = 0x40;
    assert!(matches!(g(&q), GroupKey::Area(_)));
    q.log_state = 0;
    assert!(matches!(g(&q), GroupKey::Location(_)));
}

/// The tracker's task: goals in the store keep the quest out, all done shows
/// nothing, three open ones at most behind the current map's name in one
/// text, with that map's picture (0 stays 0: none).
#[test]
fn a_mission_with_goals_shows_them_and_never_the_quest() {
    let goal = |id: u32, kind| Goal {
        id,
        text: vec![0x100 + u16::try_from(id).expect("small")],
        kind,
    };
    let map = |m: u32| (Some(m + 1000), if m == 5 { 77 } else { 0 });
    let quest = Quest::new(1);
    let goals = [goal(1, 3), goal(2, 1), goal(3, 0), goal(4, 1), goal(5, 1)];
    let shown = task(Some(&quest), &goals, Some(5), map).expect("open goals");
    let name = plain(1005);
    let first = wrap(text::TASK_QUEST, &[&name, &goals[1].text]);
    let second = wrap(text::TASK_STEP, &[&first, &goals[2].text]);
    let third = wrap(text::TASK_STEP, &[&second, &goals[3].text]);
    assert_eq!(shown.text, third);
    assert_eq!(shown.status, Coded::new());
    assert_eq!(shown.pictures, [77; 2]);
    let done = [goal(1, 3), goal(2, 2)];
    assert_eq!(task(Some(&quest), &done, Some(5), map), None);
    let other = task(Some(&quest), &goals, Some(6), map).expect("open goals");
    assert_eq!(other.pictures, [0; 2]);
}

/// Without goals the active quest: its name and status, the stand-in picture
/// and then its giver's map's, the stand-in again where that has none.
#[test]
fn a_quests_picture_is_its_givers_map() {
    let map = |m: u32| (None, if m == 5 { 77 } else { 0 });
    let mut quest = Quest::new(1);
    quest.map_from = 5;
    quest.map_to = 6;
    quest.objectives = vec![0x200];
    let shown = task(Some(&quest), &[], None, map).expect("a quest");
    assert_eq!(shown.text, task_line(&quest));
    assert_eq!(shown.status, quest.objectives);
    assert_eq!(shown.pictures, [TASK_PICTURE, 77]);
    quest.map_from = 6;
    let shown = task(Some(&quest), &[], None, map).expect("a quest");
    assert_eq!(shown.pictures, [TASK_PICTURE; 2]);
    assert_eq!(task(None, &[], Some(5), map), None);
}

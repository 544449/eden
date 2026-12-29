//! The store per `StoC` row, the list's order / grid / pop, and the press
//! truth table.

#![allow(clippy::float_cmp, reason = "integer-valued units, compared exactly")]

use super::input::{DOUBLE_CLICK_SLOP, DOUBLE_CLICK_TIME};
use super::upkeep::{ANCHOR_LOWER, ANCHOR_RIGHT};
use super::{
    AgentId, BuffBroadcast, BuffEvent, BuffId, BuffSource, BuffStore, MouseDown, Press, SkillId,
    UpkeepAction, UpkeepInput, UpkeepList,
};

/// The player: the caster, the list's agent.
const ME: AgentId = AgentId(10);
/// A party member the upkeeps are maintained on.
const ALLY: AgentId = AgentId(20);
/// Another party member.
const OTHER: AgentId = AgentId(30);

fn add(target: AgentId, agent: AgentId, skill: u32, buff: u32) -> BuffEvent {
    BuffEvent::SourceAdd {
        target,
        agent,
        skill: SkillId(skill),
        value: 0,
        buff_id: BuffId(buff),
    }
}

fn remove(agent: AgentId, buff: u32) -> BuffEvent {
    BuffEvent::SourceRemove {
        agent,
        buff_id: BuffId(buff),
    }
}

/// Applies `ev` to the store and feeds its broadcast to the list.
fn feed(store: &mut BuffStore, list: &mut UpkeepList, ev: BuffEvent) -> Option<BuffBroadcast> {
    let b = store.apply(ev);
    if let Some(b) = &b {
        list.on_broadcast(b);
    }
    b
}

fn buff_ids(list: &UpkeepList) -> Vec<u32> {
    list.icons().iter().map(|i| i.buff_id.0).collect()
}

/// The default `SkillUpkeep` window (416 × 32) at
/// (100, 700) on 1024 × 768: left half, lower half, one line of 32-unit cells
/// filling left to right, `y = 0`. Icon `i` covers screen
/// `[100 + 32 i, 132 + 32 i) × [700, 732)`.
fn hud_list(store: &BuffStore) -> UpkeepList {
    let mut list = UpkeepList::new();
    list.set_rect([100.0, 700.0], [416.0, 32.0], [1024.0, 768.0]);
    list.set_agent(Some(ME), store);
    list
}

/// The centre of slot `i` of [`hud_list`], screen units.
fn slot(i: u8) -> [f32; 2] {
    [116.0 + 32.0 * f32::from(i), 716.0]
}

fn press(t: f64, pos: [f32; 2]) -> Press {
    Press {
        time: t,
        pos,
        button: 0,
        alert: false,
    }
}

const ALIVE: fn(AgentId) -> bool = |_| true;

// ---- the store -------------------------------------------------------------

/// `StoC` 63 inserts sorted by `buffId`; `StoC` 64 removes by `buffId`; each reports the
/// change. Adversarial: the removed id is the middle one, so a remove-by-index or remove-first
/// fails.
#[test]
fn store_adds_sorted_and_removes_by_buff_id() {
    let mut s = BuffStore::new();
    for b in [30, 10, 20] {
        let got = s.apply(add(ALLY, ME, 5, b));
        assert_eq!(
            got,
            Some(BuffBroadcast::SourceAdded {
                agent: ME,
                buff: BuffSource {
                    skill: SkillId(5),
                    value: 0,
                    buff_id: BuffId(b),
                    target: ALLY,
                },
            })
        );
    }
    let ids: Vec<u32> = s.sources(ME).iter().map(|x| x.buff_id.0).collect();
    assert_eq!(
        ids,
        [10, 20, 30],
        "the buff enumeration order is the buff id"
    );
    assert_eq!(
        s.apply(remove(ME, 20)),
        Some(BuffBroadcast::SourceRemoved {
            agent: ME,
            buff_id: BuffId(20),
        })
    );
    let ids: Vec<u32> = s.sources(ME).iter().map(|x| x.buff_id.0).collect();
    assert_eq!(ids, [10, 30]);
}

/// A second add of a `buffId` already on the agent is refused: no change reported, the first
/// entry kept. Adversarial: the duplicate carries a different skill and target, so
/// overwriting would show.
#[test]
fn store_refuses_a_duplicate_buff_id() {
    let mut s = BuffStore::new();
    assert!(s.apply(add(ALLY, ME, 5, 7)).is_some());
    assert_eq!(s.apply(add(OTHER, ME, 6, 7)), None);
    assert_eq!(s.sources(ME).len(), 1);
    assert_eq!(s.sources(ME)[0].skill, SkillId(5));
    assert_eq!(s.sources(ME)[0].target, ALLY);
    // The same id on ANOTHER agent is a different entry.
    assert!(s.apply(add(ALLY, OTHER, 5, 7)).is_some());
}

/// A remove of an unknown `buffId`, or for an agent with no state, is refused with no change.
#[test]
fn store_ignores_a_remove_of_an_unknown_id() {
    let mut s = BuffStore::new();
    s.apply(add(ALLY, ME, 5, 7));
    assert_eq!(s.apply(remove(ME, 8)), None, "unknown buffId");
    assert_eq!(s.apply(remove(OTHER, 7)), None, "unknown agent");
    assert_eq!(s.sources(ME).len(), 1);
}

/// The store does not check skills: an add naming a skill outside any table is stored, and the
/// list shows an icon for it. Adversarial: skill 0 is stored but gets no icon.
#[test]
fn store_accepts_an_add_for_an_unknown_skill() {
    let mut s = BuffStore::new();
    let mut list = hud_list(&s);
    assert!(feed(&mut s, &mut list, add(ALLY, ME, 0xFFFF, 7)).is_some());
    assert_eq!(buff_ids(&list), [7]);
    assert!(feed(&mut s, &mut list, add(ALLY, ME, 0, 8)).is_some());
    assert_eq!(s.sources(ME).len(), 2, "stored");
    assert_eq!(buff_ids(&list), [7], "no icon for skill 0");
}

// ---- the list --------------------------------------------------------------

/// Every upkeep icon is sort group 3, so live adds append (arrival order)
/// and a rebuild follows the store (`buffId` order). Adversarial: arrival
/// order is not `buffId` order.
#[test]
fn list_orders_arrivals_last_and_rebuilds_by_buff_id() {
    let mut s = BuffStore::new();
    let mut list = hud_list(&s);
    for b in [30, 10, 20] {
        feed(&mut s, &mut list, add(ALLY, ME, 5, b));
    }
    assert_eq!(buff_ids(&list), [30, 10, 20]);
    list.set_agent(Some(OTHER), &s);
    assert!(list.icons().is_empty(), "another agent's list");
    list.set_agent(Some(ME), &s);
    assert_eq!(buff_ids(&list), [10, 20, 30]);
}

/// Only adds for the list's own agent create icons; a remove names the
/// `buffId` alone (the icon ignores the agent).
#[test]
fn list_adds_its_agent_only_and_removes_by_buff_id_alone() {
    let mut s = BuffStore::new();
    let mut list = hud_list(&s);
    feed(&mut s, &mut list, add(ALLY, OTHER, 5, 7));
    assert!(list.icons().is_empty(), "OTHER's upkeep");
    feed(&mut s, &mut list, add(ALLY, ME, 5, 8));
    feed(&mut s, &mut list, add(ALLY, ME, 5, 9));
    // OTHER's buff 7 ends: not ours, nothing changes.
    feed(&mut s, &mut list, remove(OTHER, 7));
    assert_eq!(buff_ids(&list), [8, 9]);
    // A broadcast for buffId 8 removes our icon even if it names OTHER.
    list.on_broadcast(&BuffBroadcast::SourceRemoved {
        agent: OTHER,
        buff_id: BuffId(8),
    });
    assert_eq!(buff_ids(&list), [9]);
}

/// The grid: the n-th icon's origin in the default window (one line, so the
/// 14th runs past the edge), with the right-half anchor (right to left), and
/// in a two-line window (wrap, and bottom-up when low on the screen).
#[test]
fn list_places_the_nth_icon() {
    let mut s = BuffStore::new();
    let mut list = hud_list(&s);
    for b in 1..=14 {
        feed(&mut s, &mut list, add(ALLY, ME, 5, b));
    }
    assert_eq!(list.anchor(), ANCHOR_LOWER);
    let o = list.icon_origins();
    assert_eq!(o[0], [0.0, 0.0]);
    assert_eq!(o[1], [32.0, 0.0]);
    assert_eq!(o[12], [384.0, 0.0]);
    assert_eq!(o[13], [416.0, 0.0], "one line: past the edge, no wrap");

    // Right half: fill right to left from the right edge.
    list.set_rect([600.0, 700.0], [416.0, 32.0], [1024.0, 768.0]);
    assert_eq!(list.anchor(), ANCHOR_RIGHT | ANCHOR_LOWER);
    let o = list.icon_origins();
    assert_eq!(o[0], [384.0, 0.0]);
    assert_eq!(o[1], [352.0, 0.0]);

    // 312 × 104 with the 52 default: 6 per row, 2 rows.
    list.set_rect([0.0, 0.0], [312.0, 104.0], [1024.0, 768.0]);
    assert_eq!(list.anchor(), 0, "top-left quadrant");
    let o = list.icon_origins();
    assert_eq!(o[5], [260.0, 0.0]);
    assert_eq!(o[6], [0.0, 52.0], "the 7th wraps to the second row");
    assert_eq!(
        o[12],
        [0.0, 104.0],
        "the 13th lands on a third row, outside"
    );
    list.set_rect([0.0, 600.0], [312.0, 104.0], [1024.0, 768.0]);
    let o = list.icon_origins();
    assert_eq!(o[0], [0.0, 52.0], "low on the screen: the bottom row first");
    assert_eq!(o[6], [0.0, 0.0]);
}

/// Every created icon pops once: a live add, each icon of a rebuild; a remove
/// does not.
#[test]
fn list_pops_each_created_icon_once() {
    let mut s = BuffStore::new();
    let mut list = hud_list(&s);
    feed(&mut s, &mut list, add(ALLY, ME, 5, 9));
    feed(&mut s, &mut list, add(ALLY, ME, 5, 4));
    assert_eq!(list.take_pops(), [BuffId(9), BuffId(4)]);
    assert!(list.take_pops().is_empty(), "drained");
    feed(&mut s, &mut list, remove(ME, 9));
    assert!(list.take_pops().is_empty(), "a remove does not pop");
    list.set_agent(None, &s);
    list.set_agent(Some(ME), &s);
    assert_eq!(list.take_pops(), [BuffId(4)], "a rebuild pops again");
}

/// A sync from the store ends where the broadcasts would: a new buff
/// appends and pops once, a gone one leaves, another agent's changes
/// nothing. A sync that rebuilds (clear + enumerate) would reorder `[30, 10]`
/// to `[10, 30]` and pop again.
#[test]
fn a_sync_follows_the_store_as_the_broadcasts_would() {
    let mut s = BuffStore::new();
    let mut list = hud_list(&s);
    for b in [30, 10] {
        let _ = s.apply(add(ALLY, ME, 5, b));
        list.sync(&s);
    }
    let _ = s.apply(add(ALLY, OTHER, 5, 50));
    list.sync(&s);
    assert_eq!(buff_ids(&list), [30, 10]);
    assert_eq!(list.take_pops(), [BuffId(30), BuffId(10)]);
    let _ = s.apply(remove(ME, 30));
    let _ = s.apply(add(ALLY, ME, 5, 20));
    list.sync(&s);
    assert_eq!(buff_ids(&list), [10, 20]);
    assert_eq!(list.take_pops(), [BuffId(20)], "only the new one pops");
}

// ---- input -----------------------------------------------------------------

/// A list with one icon: `buffId` 101, skill 5, maintained on ALLY by ME.
fn one_icon() -> (BuffStore, UpkeepList) {
    let mut s = BuffStore::new();
    let mut list = hud_list(&s);
    feed(&mut s, &mut list, add(ALLY, ME, 5, 101));
    (s, list)
}

/// The first press at `t` on the EMPTY cell, the icon added at `t + δ`,
/// the second press at `t + Δ` (inside the window) on it drops that buff.
#[test]
fn first_press_before_the_icon_still_drops_it() {
    let (mut s, mut list) = one_icon();
    let mut input = UpkeepInput::new();
    assert!(
        input.press(press(10.0, slot(1)), &list, ALIVE).is_empty(),
        "nothing under the first press"
    );
    feed(&mut s, &mut list, add(OTHER, ME, 6, 202)); // t + δ: `StoC` 63
    let second = [slot(1)[0] + 1.0, slot(1)[1] - 1.0]; // a little off, inside the slop
    assert_eq!(
        input.press(press(10.3, second), &list, ALIVE),
        [UpkeepAction::Drop(BuffId(202))]
    );
}

// ---- input: adversarial -----------------------------------------------------

/// Two presses further apart than the window are two single clicks.
#[test]
fn presses_outside_the_window_are_two_single_clicks() {
    let (_, list) = one_icon();
    let mut input = UpkeepInput::new();
    let one = [UpkeepAction::SelectTarget(ALLY)];
    assert_eq!(input.press(press(1.0, slot(0)), &list, ALIVE), one);
    assert_eq!(input.press(press(1.6, slot(0)), &list, ALIVE), one);
}

/// Two quick presses on two different icons: a cell apart is outside the
/// double-click rectangle, so both are single clicks selecting each target.
#[test]
fn presses_on_two_icons_are_two_single_clicks() {
    let (mut s, mut list) = one_icon();
    feed(&mut s, &mut list, add(OTHER, ME, 6, 202));
    let mut input = UpkeepInput::new();
    assert_eq!(
        input.press(press(1.0, slot(0)), &list, ALIVE),
        [UpkeepAction::SelectTarget(ALLY)]
    );
    assert_eq!(
        input.press(press(1.1, slot(1)), &list, ALIVE),
        [UpkeepAction::SelectTarget(OTHER)]
    );
}

/// The icon is removed between the presses: with nothing under the second press nothing
/// happens; when the list re-lays out and ANOTHER icon slides under it, that icon is dropped
/// (the press goes to what is under the pointer).
#[test]
fn the_icon_removed_between_the_presses() {
    let (mut s, mut list) = one_icon();
    let mut input = UpkeepInput::new();
    input.press(press(1.0, slot(0)), &list, ALIVE);
    feed(&mut s, &mut list, remove(ME, 101));
    assert_eq!(input.press(press(1.2, slot(0)), &list, ALIVE), []);

    let (mut s, mut list) = one_icon();
    feed(&mut s, &mut list, add(OTHER, ME, 6, 202)); // slot 1
    let mut input = UpkeepInput::new();
    input.press(press(1.0, slot(0)), &list, ALIVE);
    feed(&mut s, &mut list, remove(ME, 101)); // 202 moves into slot 0
    assert_eq!(
        input.press(press(1.2, slot(0)), &list, ALIVE),
        [UpkeepAction::Drop(BuffId(202))]
    );
}

/// The window's edges, inclusive as `eden-ui`'s tree: exactly the time and
/// exactly the slop are a double click; a hair beyond either is not. And a
/// third press after a double click is single again.
#[test]
fn the_double_click_window_boundary() {
    let (_, list) = one_icon();
    let drop = [UpkeepAction::Drop(BuffId(101))];
    let select = [UpkeepAction::SelectTarget(ALLY)];
    let p0 = slot(0);
    let at = |dx: f32| [p0[0] + dx, p0[1]];

    let mut i = UpkeepInput::new();
    i.press(press(1.0, p0), &list, ALIVE);
    assert_eq!(
        i.press(press(1.0 + DOUBLE_CLICK_TIME, p0), &list, ALIVE),
        drop
    );
    assert_eq!(
        i.press(press(1.6, p0), &list, ALIVE),
        select,
        "a third press"
    );

    let mut i = UpkeepInput::new();
    i.press(press(1.0, p0), &list, ALIVE);
    assert_eq!(
        i.press(press(1.0 + DOUBLE_CLICK_TIME + 1e-6, p0), &list, ALIVE),
        select
    );

    let mut i = UpkeepInput::new();
    i.press(press(1.0, p0), &list, ALIVE);
    assert_eq!(
        i.press(press(1.1, at(DOUBLE_CLICK_SLOP)), &list, ALIVE),
        drop
    );

    let mut i = UpkeepInput::new();
    i.press(press(1.0, p0), &list, ALIVE);
    assert_eq!(
        i.press(press(1.1, at(DOUBLE_CLICK_SLOP + 0.25)), &list, ALIVE),
        select
    );
}

/// The other branches: a right press does nothing; a single click on a dead or absent target
/// does nothing (and sends no alert); the link modifier adds the alert naming the caster and
/// the buff.
#[test]
fn the_click_guards_and_the_alert() {
    let (_, list) = one_icon();
    let local = [16.0, 16.0];
    let down = |button, double, alert| MouseDown {
        pos: local,
        button,
        double,
        alert,
    };
    assert_eq!(list.mouse_down(down(2, false, false), ALIVE), []);
    assert_eq!(list.mouse_down(down(2, true, false), ALIVE), []);
    assert_eq!(list.mouse_down(down(0, false, true), |_| false), []);
    assert_eq!(
        list.mouse_down(down(0, false, true), ALIVE),
        [
            UpkeepAction::SelectTarget(ALLY),
            UpkeepAction::Alert {
                caster: ME,
                buff_id: BuffId(101),
            },
        ]
    );
    // A dead target does not stop the drop.
    assert_eq!(
        list.mouse_down(down(0, true, false), |_| false),
        [UpkeepAction::Drop(BuffId(101))]
    );
}

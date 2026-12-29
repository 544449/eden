use super::*;

/// A group's default and the flips on a rank change: an attribute with points
/// opens, one without stays closed, the others are open; a toggle holds until
/// the rank flips again.
#[test]
fn ranked_attribute_groups_open() {
    let key = |sort, code| GroupKey { sort, code };
    let attribute = |a| key(grouping::sort::ATTRIBUTE, a);
    let mut m = GroupMemory::default();
    assert!(!m.is_open(attribute(3)));
    assert!(m.is_open(attribute(grouping::NO_ATTRIBUTE_CODE)));
    assert!(m.is_open(attribute(0x35)), "a title's group");
    assert!(
        m.is_open(key(grouping::sort::RECHARGE, 3)),
        "another sort: open"
    );
    m.sync(&BTreeMap::from([(3, 9), (4, 0)]));
    assert!(m.is_open(attribute(3)), "points: open");
    assert!(!m.is_open(attribute(4)), "none: closed");
    m.toggle(attribute(3));
    m.sync(&BTreeMap::from([(3, 10)]));
    assert!(!m.is_open(attribute(3)), "the toggle holds");
    m.sync(&BTreeMap::new());
    m.sync(&BTreeMap::from([(3, 1)]));
    assert!(m.is_open(attribute(3)), "0 then points: open again");
    m.toggle(key(grouping::sort::RECHARGE, 3));
    assert!(!m.is_open(key(grouping::sort::RECHARGE, 3)));
    assert!(m.is_open(key(grouping::sort::COST, 3)), "per sort");
}

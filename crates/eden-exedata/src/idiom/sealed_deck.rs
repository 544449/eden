//! The class lists a sealed mission's skill deck is drawn from, found through the program's test
//! of whether a skill is in the deck.
//!
//! That test has two halves, one for elite skills and one for the others. Each gives, for every
//! profession, how many skills of it the deck has, the lists to draw from and the skills always
//! in the deck, in the order in which the deck draws the professions' random numbers. A
//! profession without a fixed skill still has a fixed-skill table, so whether it has one is told
//! by whether the amount to draw is lessened. Anything else than ten professions a half is
//! refused.

use crate::pe::PeImage;

use super::code::Code;

/// The professions a deck holds (ids 1..=10).
pub const SEALED_PROFESSIONS: usize = 10;
/// The check text both halves start with.
const ASSERT: &[u8] = b"profession < CHAR_PROFESSIONS";
/// The check's fixed bytes at their offsets.
const ASSERT_OPCODES: [(usize, u8); 7] = [
    (0, 0x83),
    (1, 0xFE),
    (2, 0x0B),
    (3, 0x7C),
    (5, 0x68),
    (10, 0xBA),
    (15, 0xB9),
];
/// Where the check's distance is read, and the end it counts from.
const ASSERT_JUMP: (usize, usize) = (4, 5);
/// The text address's offset in the check.
const ASSERT_EXPR_AT: usize = 16;
/// The matched length of the check.
const ASSERT_LEN: usize = ASSERT_EXPR_AT + size_of::<u32>();
/// The search bytes before the amount table's address.
const LOAD: [u8; 3] = [0x8B, 0x04, 0xB5];
/// The most values read for one profession.
const PUSHES: usize = 9;
/// How far past a profession's lookup its fixed skills are looked for (the elites' last one ends
/// past the others' half, which has such places).
const FIXED_WITHIN: usize = 0x30;
/// The longest list accepted.
const MAX_LIST: u32 = 0x200;

/// One profession's share of the deck.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SealedClass {
    /// The profession's id, 1..=10.
    pub profession: u8,
    /// Skills always in the deck.
    pub fixed: Vec<u32>,
    /// Short lists of which one skill each is drawn first, in this order.
    pub first: Vec<Vec<u32>>,
    /// The other non-elite skills.
    pub skills: Vec<u32>,
    /// How many non-elite skills the deck has, `fixed` included.
    pub amount: u32,
    /// The elite skills.
    pub elites: Vec<u32>,
    /// How many of them the deck has.
    pub elite_amount: u32,
}

/// The lists, in the order in which a deck draws the random numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SealedLists {
    /// Every profession once.
    pub classes: Vec<SealedClass>,
}

/// Why the lists could not be read.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum SealedListsError {
    /// Not exactly one half of each kind in the program.
    #[error("{elite} elite and {normal} other deck lookups in this image, not one of each")]
    Sites {
        /// The halves found without fixed skills.
        elite: usize,
        /// The halves found with them.
        normal: usize,
    },
    /// The two halves do not name the ten professions once each in one order.
    #[error("the deck lookup's professions are not the ten expected")]
    Professions,
    /// A list is not constant data in the file, or longer than any known.
    #[error("the deck list at {va:#010x} ({len} words) is not constant data")]
    List {
        /// Its address.
        va: u32,
        /// Its length in words.
        len: u32,
    },
}

/// One profession's share of a half: its lists as `(address, words)`, main list first.
struct Block {
    profession: u8,
    lists: [(u32, u32); 3],
    /// The fixed skills' table and how many it has.
    fixed: Option<(u32, u32)>,
}

/// One half: its amount table and its professions.
struct Half {
    amounts: u32,
    blocks: Vec<Block>,
}

/// `at` moved by a signed distance.
fn jump(at: usize, by: i32) -> Option<usize> {
    at.checked_add_signed(isize::try_from(by).ok()?)
}

/// Every place in `code` that starts a half.
fn halves(image: &PeImage<'_>, code: &[u8]) -> Vec<Half> {
    code.windows(ASSERT_LEN)
        .enumerate()
        .filter(|(_, window)| {
            ASSERT_OPCODES
                .iter()
                .all(|&(offset, byte)| window.get(offset) == Some(&byte))
        })
        .filter_map(|(at, window)| {
            let expr = Code::new(window).u32(ASSERT_EXPR_AT)?;
            (image.cstring_va(u64::from(expr), 64) == ASSERT).then_some(())?;
            half(Code::new(code), at)
        })
        .collect()
}

/// The half whose check is at `at`.
fn half(code: Code<'_>, at: usize) -> Option<Half> {
    let (disp, from) = ASSERT_JUMP;
    let by = code.i8(at.checked_add(disp)?)?;
    let load = jump(at.checked_add(from)?, i32::from(by))?;
    for (offset, byte) in LOAD.iter().enumerate() {
        (code.u8(load.checked_add(offset)?)? == *byte).then_some(())?;
    }
    let table = load.checked_add(LOAD.len())?;
    let amounts = code.u32(table)?;
    let mut blocks = Vec::new();
    let mut next = table.checked_add(size_of::<u32>());
    while let Some((block, after)) = next.and_then(|at| block(code, at)) {
        blocks.push(block);
        next = (blocks.len() < SEALED_PROFESSIONS).then_some(after);
    }
    (!blocks.is_empty()).then_some(Half { amounts, blocks })
}

/// The profession at `at`, and where the next one starts.
fn block(code: Code<'_>, at: usize) -> Option<(Block, usize)> {
    let byte = |offset: usize| code.u8(at.checked_add(offset)?);
    (byte(0)? == 0x83 && byte(1)? == 0xFE).then_some(())?;
    let profession = byte(2)?;
    let (body, after) = match byte(3)? {
        0x75 => {
            let body = at.checked_add(5)?;
            let by = code.i8(at.checked_add(4)?)?;
            (body, jump(body, i32::from(by))?)
        }
        0x0F if byte(4)? == 0x85 => {
            let body = at.checked_add(9)?;
            (body, jump(body, code.i32(at.checked_add(5)?)?)?)
        }
        _ => return None,
    };
    let Pushes { values, fixed, end } = pushes(code, body)?;
    let &[
        _,
        _,
        third_len,
        third,
        second_len,
        second,
        main_len,
        main,
        ..,
    ] = values.as_slice()
    else {
        return None;
    };
    Some((
        Block {
            profession,
            lists: [
                (main?, main_len?),
                (second?, second_len?),
                (third?, third_len?),
            ],
            fixed: (end..after)
                .take(FIXED_WITHIN)
                .find_map(|at| fixed_table(code, at))
                .map(|(table, len)| (table, len.min(fixed))),
        },
        after,
    ))
}

/// What one profession's part passes on.
struct Pushes {
    /// The values (`None`: not a constant).
    values: Vec<Option<u32>>,
    /// By how much the amount is lessened: the fixed skills.
    fixed: u32,
    /// Where the values end.
    end: usize,
}

/// The values from `at`.
fn pushes(code: Code<'_>, mut at: usize) -> Option<Pushes> {
    let mut out = Vec::with_capacity(PUSHES);
    let mut fixed = 0;
    while out.len() <= PUSHES {
        let len = match code.u8(at)? {
            0x50..=0x57 => {
                out.push(None);
                1
            }
            0xFF if code.is(at.checked_add(1)?, 0x75) => {
                out.push(None);
                3
            }
            0x6A => {
                out.push(Some(u32::from(code.u8(at.checked_add(1)?)?)));
                2
            }
            0x68 => {
                out.push(Some(code.u32(at.checked_add(1)?)?));
                5
            }
            0x8B if code.is(at.checked_add(1)?, 0x75) => 3,
            0x83 if code.is(at.checked_add(1)?, 0xC0) => {
                let by = code.i8(at.checked_add(2)?)?;
                fixed = u32::try_from(by.checked_neg()?).ok()?;
                3
            }
            0x48 => {
                fixed = 1;
                1
            }
            0xE8 | 0xE9 | 0xEB => {
                return Some(Pushes {
                    values: out,
                    fixed,
                    end: at,
                });
            }
            _ => return None,
        };
        at = at.checked_add(len)?;
    }
    None
}

/// The fixed skills' table and its words, when its use is at `at`.
fn fixed_table(code: Code<'_>, at: usize) -> Option<(u32, u32)> {
    let is = |offset: usize, byte: u8| at.checked_add(offset).is_some_and(|i| code.is(i, byte));
    let shaped = [(0, 0x39), (1, 0xB0), (6, 0x0F), (7, 0x84), (12, 0x83)]
        .into_iter()
        .chain([(13, 0xC0), (14, 4), (15, 0x83), (16, 0xF8), (18, 0x72)])
        .all(|(offset, byte)| is(offset, byte));
    shaped.then_some(())?;
    let bytes = code.u8(at.checked_add(17)?)?;
    Some((code.u32(at.checked_add(2)?)?, u32::from(bytes >> 2)))
}

/// `len` words at `va`.
fn words(image: &PeImage<'_>, (va, len): (u32, u32)) -> Result<Vec<u32>, SealedListsError> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let refused = SealedListsError::List { va, len };
    if len > MAX_LIST {
        return Err(refused);
    }
    let bytes = super::initializer::const_bytes(image, va, len.saturating_mul(4)).ok_or(refused)?;
    Ok(bytes
        .as_chunks::<{ size_of::<u32>() }>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect())
}

/// `amounts[profession]`.
fn amount(image: &PeImage<'_>, amounts: u32, profession: u8) -> Result<u32, SealedListsError> {
    let va = amounts.wrapping_add(u32::from(profession).wrapping_mul(4));
    words(image, (va, 1)).map(|w| w.first().copied().unwrap_or(0))
}

/// The class lists (module docs).
///
/// # Errors
///
/// Each [`SealedListsError`] variant.
pub fn sealed_lists(image: &PeImage<'_>) -> Result<SealedLists, SealedListsError> {
    let (mut normal, mut elite): (Vec<Half>, Vec<Half>) = image
        .code_sections()
        .flat_map(|(_, code)| halves(image, code))
        .partition(|half| half.blocks.iter().any(|b| b.fixed.is_some()));
    let sites = SealedListsError::Sites {
        elite: elite.len(),
        normal: normal.len(),
    };
    let (Some(normal), Some(elite), true, true) = (
        normal.pop(),
        elite.pop(),
        normal.is_empty(),
        elite.is_empty(),
    ) else {
        return Err(sites);
    };
    let ids = |half: &Half| half.blocks.iter().map(|b| b.profession).collect::<Vec<_>>();
    let mut sorted = ids(&normal);
    sorted.sort_unstable();
    if ids(&normal) != ids(&elite) || !sorted.into_iter().eq(1..=10) {
        return Err(SealedListsError::Professions);
    }
    let class = |(normal_block, elite_block): (&Block, &Block)| {
        let [main, second, third] = normal_block.lists;
        let mut first = Vec::new();
        for list in [second, third] {
            let list = words(image, list)?;
            if !list.is_empty() {
                first.push(list);
            }
        }
        let profession = normal_block.profession;
        Ok(SealedClass {
            profession,
            fixed: words(image, normal_block.fixed.unwrap_or_default())?,
            first,
            skills: words(image, main)?,
            amount: amount(image, normal.amounts, profession)?,
            elites: words(image, elite_block.lists[0])?,
            elite_amount: amount(image, elite.amounts, profession)?,
        })
    };
    Ok(SealedLists {
        classes: (normal.blocks.iter())
            .zip(&elite.blocks)
            .map(class)
            .collect::<Result<_, _>>()?,
    })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::cast_possible_truncation,
        clippy::arithmetic_side_effects,
        reason = "test fixtures of a few hundred bytes"
    )]

    use super::{ASSERT, SealedClass, SealedListsError, sealed_lists};
    use crate::pe::PeImage;
    use crate::synthetic::{IMAGE_BASE, PeBuilder, SCN_CODE_EXEC_READ, SCN_INIT_READ};

    const TEXT_RVA: u32 = 0x1000;
    const RDATA_RVA: u32 = 0x4000;
    /// The draw order of the fixture (the program's own differs).
    const ORDER: [u8; 10] = [7, 5, 4, 6, 3, 1, 2, 10, 8, 9];

    /// `.rdata` under construction: the assertion's text first.
    struct Data(Vec<u8>);

    impl Data {
        fn new() -> Self {
            let mut bytes = ASSERT.to_vec();
            bytes.resize(0x40, 0);
            Self(bytes)
        }

        /// Appends `words`; their address.
        fn put(&mut self, words: &[u32]) -> u32 {
            let va = IMAGE_BASE + RDATA_RVA + self.0.len() as u32;
            for word in words {
                self.0.extend_from_slice(&word.to_le_bytes());
            }
            va
        }
    }

    fn load(amounts: u32) -> Vec<u8> {
        let mut c = vec![0x83, 0xFE, 0x0B, 0x7C, 0x11, 0x68, 0x9A, 0x06, 0, 0, 0xBA];
        c.extend_from_slice(&(IMAGE_BASE + RDATA_RVA + 0x30).to_le_bytes());
        c.push(0xB9);
        c.extend_from_slice(&(IMAGE_BASE + RDATA_RVA).to_le_bytes());
        c.extend_from_slice(&[0x33, 0xC0, 0x8B, 0x04, 0xB5]);
        c.extend_from_slice(&amounts.to_le_bytes());
        c
    }

    fn push_list(c: &mut Vec<u8>, (va, len): (u32, u8)) {
        c.extend_from_slice(&[0x6A, len]);
        if va == 0 {
            c.extend_from_slice(&[0x6A, 0]);
        } else {
            c.push(0x68);
            c.extend_from_slice(&va.to_le_bytes());
        }
    }

    /// One profession's part over `lists` (third, second, main); `fixed`, in the others' half:
    /// the fixed skills' table and what lessens the amount. `far`: the next part is that many
    /// bytes further off.
    fn block(
        profession: u8,
        lists: [(u32, u8); 3],
        fixed: Option<(u32, &[u8])>,
        far: Option<usize>,
    ) -> Vec<u8> {
        let mut body = Vec::new();
        if let Some((_, less)) = fixed {
            body.extend_from_slice(&[0x8B, 0x75, 0x08]);
            body.extend_from_slice(less);
        }
        body.extend_from_slice(&[0x50, 0xFF, 0x75, 0xE0]);
        for list in lists {
            push_list(&mut body, list);
        }
        if let Some((fixed, _)) = fixed {
            body.extend_from_slice(&[0x56, 0xE8, 0, 0, 0, 0, 0x85, 0xC0, 0x39, 0xB0]);
            body.extend_from_slice(&fixed.to_le_bytes());
            body.extend_from_slice(&[0x0F, 0x84, 0, 0, 0, 0, 0x83, 0xC0, 4, 0x83, 0xF8, 8]);
            body.extend_from_slice(&[0x72, 0xEC, 0x33, 0xC0, 0xC3]);
        } else {
            body.extend_from_slice(&[0xEB, 0xC7]);
        }
        let mut out = vec![0x83, 0xFE, profession];
        if let Some(past) = far {
            out.extend_from_slice(&[0x0F, 0x85]);
            out.extend_from_slice(&((body.len() + past) as u32).to_le_bytes());
        } else {
            out.extend_from_slice(&[0x75, body.len() as u8]);
        }
        out.extend(body);
        out
    }

    /// An image whose two halves list `order`'s professions; profession `p`'s lists count up
    /// from `p * 100`.
    fn image(order: &[u8]) -> Vec<u8> {
        let mut data = Data::new();
        let amounts = data.put(&[0, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4]);
        let elite_amounts = data.put(&[0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
        let (mut elites, mut others) = (load(elite_amounts), load(amounts));
        let mut elite_lists = Vec::new();
        for &p in order {
            let base = u32::from(p) * 100;
            let list = |data: &mut Data, from: u32, len: u32| {
                (data.put(&(from..from + len).collect::<Vec<_>>()), len as u8)
            };
            elite_lists.push((p, list(&mut data, base + 90, 3)));
            let second = if p == 7 {
                list(&mut data, base + 50, 2)
            } else {
                (0, 0)
            };
            let main = list(&mut data, base + 1, 6);
            let fixed = data.put(&[base, base + 60]);
            // Profession 3 has none, whatever its table says, 2 has both.
            let less: &[u8] = match p {
                3 => &[],
                2 => &[0x83, 0xC0, 0xFE],
                _ => &[0x48],
            };
            let fixed = Some((fixed, less));
            others.extend(block(p, [(0, 0), second, main], fixed, None));
        }
        for (i, (p, elite)) in elite_lists.into_iter().enumerate() {
            let far = (i == 9).then_some(others.len());
            elites.extend(block(p, [(0, 0), (0, 0), elite], None, far));
        }
        elites.extend(others);
        elites.push(0xC3);
        PeBuilder::with_code(Vec::new())
            .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, elites)
            .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, data.0)
            .build()
    }

    /// Every value lands in its place, in the program's order. Catches a swapped list, a lost
    /// second list, the marker of no fixed skill taken for one and a half taken for the other.
    #[test]
    fn the_lookups_operands_are_the_lists() {
        let bytes = image(&ORDER);
        let lists = sealed_lists(&PeImage::parse(&bytes).unwrap()).unwrap();
        let order: Vec<u8> = lists.classes.iter().map(|c| c.profession).collect();
        assert_eq!(order, ORDER);
        assert_eq!(
            lists.classes[0],
            SealedClass {
                profession: 7,
                fixed: vec![700],
                first: vec![vec![750, 751]],
                skills: (701..707).collect(),
                amount: 4,
                elites: vec![790, 791, 792],
                elite_amount: 1,
            }
        );
        assert!(lists.classes[4].fixed.is_empty(), "profession 3");
        assert_eq!(lists.classes[6].fixed, [200, 260], "profession 2");
        assert_eq!(lists.classes[9].elites, [990, 991, 992], "the far jump");
    }

    /// A half without a profession, or with one twice, and an image without the lists are
    /// refused. Catches a deck that would silently miss a class.
    #[test]
    fn other_shapes_are_refused() {
        let mut twice = ORDER;
        twice[9] = 7;
        for order in [&ORDER[..9], &twice[..]] {
            let bytes = image(order);
            assert_eq!(
                sealed_lists(&PeImage::parse(&bytes).unwrap()),
                Err(SealedListsError::Professions)
            );
        }
        let none = PeBuilder::with_code(vec![0xC3; 64]).build();
        assert_eq!(
            sealed_lists(&PeImage::parse(&none).unwrap()),
            Err(SealedListsError::Sites {
                elite: 0,
                normal: 0
            })
        );
    }

    /// Every retail program names ten classes with more skills than it draws.
    #[test]
    #[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
    fn retail_programs_hold_the_lists() {
        let Some(exes) = crate::tests::retail::executables() else {
            return;
        };
        for path in &exes {
            let bytes = crate::tests::retail::read(path);
            let lists = sealed_lists(&PeImage::parse(&bytes).unwrap())
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            for c in &lists.classes {
                assert!(c.skills.len() > c.amount as usize, "{c:?}");
                assert!(c.elites.len() > c.elite_amount as usize, "{c:?}");
                assert!(c.skills.iter().chain(&c.elites).all(|&s| s != 0), "{c:?}");
            }
            println!(
                "{}: {:?}",
                path.display(),
                (lists.classes.iter())
                    .map(|c| (c.profession, &c.fixed, c.amount, c.elite_amount))
                    .collect::<Vec<_>>()
            );
        }
    }
}

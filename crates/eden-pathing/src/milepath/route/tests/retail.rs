//! The route-pair list for the GWToolbox reference's `FindMapRoute`. `#[ignore]`:
//! it only prints.
//!
//! ```text
//! cargo test -p eden-pathing --lib -- --ignored --nocapture milepath::route::tests::retail
//! ```
//!
//! Each `pair` line: index, source map, start x and y (`f32` bits, hex), goal
//! map, goal x and y (hex), then the same values in decimal after `#`. Ends
//! are connection endpoints of GWToolbox's default set, picked by xorshift32
//! from [`PAIR_SEED`]; source ≠ destination.

use super::*;

/// The seed.
const PAIR_SEED: u32 = 0x1234_5678;

/// Route pairs (50).
const PAIRS: usize = 50;

fn xorshift(state: &mut u32) -> u32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

/// The pairs: `(source endpoint, destination endpoint)`.
fn route_pairs() -> Vec<(Endpoint, Endpoint)> {
    let c = Connections::default_set();
    let ends: Vec<&Endpoint> = c
        .rows()
        .iter()
        .filter(|r| {
            r.from.kind != ConnectionType::Disabled && r.to.kind != ConnectionType::Disabled
        })
        .map(|r| &r.from)
        .collect();
    let mut state = PAIR_SEED;
    let mut out = Vec::new();
    let pick = |s: &mut u32| usize::try_from(xorshift(s)).unwrap() % ends.len();
    while out.len() < PAIRS {
        let (a, b) = (ends[pick(&mut state)], ends[pick(&mut state)]);
        if a.map != b.map {
            out.push((a.clone(), b.clone()));
        }
    }
    out
}

#[test]
fn the_pair_list_is_deterministic() {
    assert_eq!(route_pairs(), route_pairs());
    assert_eq!(route_pairs().len(), PAIRS);
}

#[test]
#[ignore = "prints the reference's pair list"]
fn print_route_pairs() {
    println!("# route pairs, seed {PAIR_SEED:#x}, GWToolbox default connections");
    for (i, (a, b)) in route_pairs().iter().enumerate() {
        println!(
            "pair {i} {} {:08x} {:08x} {} {:08x} {:08x} # {} ({}, {}) -> {} ({}, {})",
            a.map.0,
            a.pos[0].to_bits(),
            a.pos[1].to_bits(),
            b.map.0,
            b.pos[0].to_bits(),
            b.pos[1].to_bits(),
            a.map.0,
            a.pos[0],
            a.pos[1],
            b.map.0,
            b.pos[0],
            b.pos[1]
        );
    }
}

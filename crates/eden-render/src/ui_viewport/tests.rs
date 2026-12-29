use super::*;

fn sc(x: u32, y: u32, w: u32, h: u32) -> Scissor {
    Scissor {
        offset: [x, y],
        extent: [w, h],
    }
}

fn area(v: &[Scissor]) -> u32 {
    v.iter().map(|s| s.extent[0] * s.extent[1]).sum()
}

#[test]
fn the_hidden_bands_tile_the_rect_minus_the_clip() {
    let a = sc(10, 20, 100, 50);
    for b in [
        sc(10, 20, 100, 50),
        sc(30, 30, 20, 10),
        sc(10, 20, 40, 50),
        sc(60, 40, 50, 30),
    ] {
        let bands = subtract(a, b);
        assert_eq!(area(&bands) + b.extent[0] * b.extent[1], 100 * 50, "{b:?}");
        for x in &bands {
            assert_eq!(intersect(*x, b).extent[0] * intersect(*x, b).extent[1], 0);
            assert_eq!(intersect(*x, a), *x, "inside the rect");
        }
    }
}

#[test]
fn a_slot_keeps_its_whole_rect_for_the_aspect_when_clipped() {
    let viewport = UiRect {
        min: [-20.0, 10.0],
        max: [80.0, 60.0],
    };
    let clip = UiRect {
        min: [0.0, 0.0],
        max: [50.0, 40.0],
    };
    let s = Slot::new([64, 64], viewport, clip).expect("partly visible");
    assert_eq!(s.origin, [-20.0, 10.0]);
    assert_eq!(s.size, [100, 50], "the aspect is the frame rect's");
    assert_eq!(s.rect, sc(0, 10, 64, 50));
    assert_eq!(s.shown, sc(0, 10, 50, 30));
    let off = UiRect {
        min: [100.0, 100.0],
        max: [120.0, 120.0],
    };
    assert_eq!(Slot::new([64, 64], viewport, off), None, "clipped away");
}

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    reason = "test fixtures"
)]

use super::*;

/// A 1×1 image of one colour.
fn solid(file_id: u32, c: [u8; 4], side: u32) -> Arc<UiImage> {
    let n = usize::try_from(side * side).expect("small");
    Arc::new(UiImage {
        file_id,
        width: side,
        height: side,
        rgba: Arc::from(c.repeat(n)),
    })
}

struct Art {
    chunk: Option<u32>,
    loads: usize,
}

impl TerrainArt for Art {
    fn chunk_file(&self, _world: u32, cell: [u32; 2]) -> Option<u32> {
        (cell == [0, 0]).then_some(self.chunk?)
    }
    fn image(&mut self, file_id: u32) -> Option<Arc<UiImage>> {
        self.loads += 1;
        match file_id {
            FILL_PATTERN => Some(solid(file_id, [1, 2, 3, 255], 4)),
            77 => Some(solid(file_id, [200, 100, 50, 255], CHUNK_SIDE)),
            88 => Some(solid(file_id, [9, 9, 9, 255], 8)),
            _ => None,
        }
    }
}

const MAP: Rect4f = Rect4f {
    x0: 0.0,
    y0: 0.0,
    x1: 40_000.0,
    y1: 40_000.0,
};

fn world() -> TerrainSource {
    TerrainSource::World {
        world: 0,
        rect: Rect4u {
            x0: 0,
            y0: 0,
            x1: 400,
            y1: 400,
        },
    }
}

/// The window is 32-aligned and holds the 4500 reach; a move inside it does
/// not refill, crossing its edge does.
#[test]
fn refills_only_when_the_window_moves() {
    let mut art = Art {
        chunk: Some(77),
        loads: 0,
    };
    let mut t = CompassTerrain::default();
    // Tile x 160.0 exactly: the window's left edge (160 − 46.875 → 113 → 96).
    let p = GamePos {
        x: 160.0 * 96.0,
        y: 40_000.0 - 160.0 * 96.0,
    };
    assert!(t.update(p, MAP, world(), &mut art));
    let w = t.image().expect("filled").window;
    assert_eq!((w.x0, w.y0), (96, 96));
    assert_eq!((w.x1, w.y1), (224, 224));
    assert_eq!(w.x0 % WINDOW_ALIGN, 0);
    // Sixteen tiles east: still inside.
    let near = GamePos {
        x: p.x + 16.0 * 96.0,
        y: p.y,
    };
    assert!(!t.update(near, MAP, world(), &mut art));
    // Far enough that the right edge passes 224.
    let far = GamePos {
        x: p.x + 40.0 * 96.0,
        y: p.y,
    };
    assert!(t.update(far, MAP, world(), &mut art));
    assert_eq!(t.generation(), 2);
}

/// Inside chunk (0, 0): the chunk's texel; outside the map: the pattern; an
/// empty zone rect: the pattern everywhere.
#[test]
fn sources_and_the_blank_fill() {
    let mut art = Art {
        chunk: Some(77),
        loads: 0,
    };
    let mut t = CompassTerrain::default();
    let p = GamePos {
        x: 100.0,
        y: 40_000.0 - 100.0,
    };
    t.update(p, MAP, world(), &mut art);
    let img = t.image().expect("filled").clone();
    // Window starts negative (outside the map): the first texel is pattern.
    assert!(img.window.x0 < 0);
    assert_eq!(&img.rgba[..4], &[1, 2, 3, 255]);
    // Tile (0, 0) is chunk 77.
    let col = usize::try_from(-img.window.x0).expect("positive");
    let row = usize::try_from(-img.window.y0).expect("positive");
    let w = usize::try_from(img.size[0]).expect("small");
    let at = (row * w + col) * 4;
    assert_eq!(&img.rgba[at..at + 4], &[200, 100, 50, 255]);

    let mut empty = CompassTerrain::default();
    let none = TerrainSource::World {
        world: 0,
        rect: Rect4u::default(),
    };
    empty.update(p, MAP, none, &mut art);
    let img = empty.image().expect("filled");
    assert!(
        img.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|c| *c == [1, 2, 3, 255])
    );
}

#[test]
fn the_isolated_image_wins_and_rect_b_needs_map_1() {
    let a = Rect4u {
        x0: 1,
        ..Rect4u::default()
    };
    let b = Rect4u {
        x0: 2,
        ..Rect4u::default()
    };
    assert_eq!(
        TerrainSource::for_zone(88, 0, a, b, 0),
        TerrainSource::Isolated { image: 88 }
    );
    assert_eq!(
        TerrainSource::for_zone(0, 3, a, b, 0),
        TerrainSource::World { world: 3, rect: a }
    );
    // No fallback: B is taken even when it is empty.
    assert_eq!(
        TerrainSource::for_zone(0, 3, a, Rect4u::default(), 1),
        TerrainSource::World {
            world: 3,
            rect: Rect4u::default()
        }
    );
}

/// The rescaled transform puts the origin's tile at the centre texel and
/// the rim 46.875 tiles away.
#[test]
fn the_transform_maps_the_disc_onto_the_window() {
    let mut art = Art {
        chunk: Some(77),
        loads: 0,
    };
    let mut t = CompassTerrain::default();
    let p = GamePos {
        x: 160.0 * 96.0,
        y: 40_000.0 - 160.0 * 96.0,
    };
    t.update(p, MAP, world(), &mut art);
    let m = t
        .transform(p, CompassBasis { x: 0.0, y: 1.0 }, MAP)
        .expect("filled");
    let apply = |x: f32, y: f32| {
        [
            m.u[0] * m.scale * x + m.u[1] * m.scale * y + m.u[3],
            m.v[0] * m.scale * x + m.v[1] * m.scale * y + m.v[3],
        ]
    };
    // Window 96..224 (128 wide): tile 160 is at 0.5.
    assert!((apply(0.0, 0.0)[0] - 0.5).abs() < 1e-5);
    // North-up: the top of the disc is 46.875 tiles north (smaller y).
    let top = apply(0.0, 1.0);
    assert!((top[1] - (0.5 - 46.875 / 128.0)).abs() < 1e-4);
}

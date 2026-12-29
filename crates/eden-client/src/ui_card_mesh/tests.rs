#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    clippy::integer_division,
    clippy::cast_precision_loss,
    reason = "test fixtures"
)]

use super::*;

/// A push run with the given addresses.
fn anchor(indices: u32, vertices: u32) -> Vec<u8> {
    let mut out = vec![0x68];
    out.extend(indices.to_le_bytes());
    out.extend([0x68, 0xF6, 0x03, 0, 0, 0x68]);
    out.extend(vertices.to_le_bytes());
    out.extend([0x68, 0x07, 0x01, 0, 0, 0x68, 0xB8, 0, 0, 0]);
    out
}

#[test]
fn the_anchor_is_found_once_or_refused() {
    let mut text = vec![0xCC; 7];
    text.extend(anchor(0x0040_1000, 0x0040_2000));
    text.extend([0xE8, 0, 0, 0, 0]);
    assert_eq!(find_anchor(&text), Ok((0x0040_1000, 0x0040_2000)));
    let twice = [text.clone(), text.clone()].concat();
    assert_eq!(find_anchor(&twice), Err(UiCardMeshError::Anchor));
    // One count off: not the frame's call.
    let mut other = text.clone();
    other[13] = 0xF7;
    assert_eq!(find_anchor(&other), Err(UiCardMeshError::Anchor));
}

#[test]
fn vertices_need_every_float_written_and_plausible() {
    let mut w = Writes::new();
    for k in 0..VERTEX_COUNT as u32 {
        for off in FLOAT_SLOTS {
            w.insert(0x100 + k * STRIDE + off, 0.125_f32.to_le_bytes());
        }
    }
    let v = collect_vertices(0x100, &w).unwrap();
    assert_eq!(v.len(), VERTEX_COUNT);
    assert_eq!(v[0], [0.125; 6]);
    let mut gap = w.clone();
    gap.remove(&(0x100 + 7 * STRIDE + 20));
    assert_eq!(collect_vertices(0x100, &gap), Err(UiCardMeshError::Shape));
    let mut far = w;
    far.insert(0x100, 5.0_f32.to_le_bytes());
    assert_eq!(collect_vertices(0x100, &far), Err(UiCardMeshError::Shape));
}

#[test]
fn groups_are_read_per_vertex_and_refused_out_of_range() {
    let base = 0x100_u32;
    let group_of = |k: u32| k % 4;
    let read = move |va: u32| {
        let k = (va - base - GROUP_SLOT) / STRIDE;
        Some(group_of(k).to_le_bytes())
    };
    let g = collect_groups(base, &read).unwrap();
    assert_eq!(g.len(), VERTEX_COUNT);
    assert_eq!(&g[..5], &[0, 1, 2, 3, 0]);
    // A group of 4 (only 4 groups), a wide value, an unreadable one.
    let four = move |va: u32| Some(if va == base + GROUP_SLOT { 4_u32 } else { 0 }.to_le_bytes());
    assert_eq!(collect_groups(base, &four), Err(UiCardMeshError::Shape));
    let wide = |_: u32| Some(0x0000_0100_u32.to_le_bytes());
    assert_eq!(collect_groups(base, &wide), Err(UiCardMeshError::Shape));
    let none = |_: u32| None;
    assert_eq!(collect_groups(base, &none), Err(UiCardMeshError::Shape));
    // An address past the top of the space.
    assert_eq!(
        collect_groups(u32::MAX - 20, &read),
        Err(UiCardMeshError::Shape)
    );
}

#[test]
fn with_groups_needs_one_in_range_group_per_vertex() {
    let mesh = CardFrameMesh::from_parts(vec![[0.0; 6]; 3], vec![0, 1, 2]).unwrap();
    assert_eq!(mesh.groups(), []);
    assert_eq!(
        mesh.clone().with_groups(vec![0, 3, 1]).unwrap().groups(),
        &[0, 3, 1]
    );
    assert_eq!(
        mesh.clone().with_groups(vec![0, 1]),
        Err(UiCardMeshError::Shape)
    );
    assert_eq!(
        mesh.with_groups(vec![0, 1, GROUP_COUNT]),
        Err(UiCardMeshError::Shape)
    );
}

#[test]
fn from_parts_checks_the_triangles() {
    let v = vec![[0.0; 6]; 3];
    assert!(CardFrameMesh::from_parts(v.clone(), vec![0, 1, 2]).is_ok());
    assert_eq!(
        CardFrameMesh::from_parts(v.clone(), vec![0, 1, 3]),
        Err(UiCardMeshError::Shape)
    );
    assert_eq!(
        CardFrameMesh::from_parts(v.clone(), vec![0, 1]),
        Err(UiCardMeshError::Shape)
    );
    let mut nan = v;
    nan[1][4] = f32::NAN;
    assert_eq!(
        CardFrameMesh::from_parts(nan, vec![0, 1, 2]),
        Err(UiCardMeshError::Shape)
    );
    assert!(CardFrameMesh::empty().is_empty());
    assert!(matches!(
        CardFrameMesh::open(Path::new("no/such/Gw.exe")),
        Err(UiCardMeshError::Exe(_))
    ));
}

const IMAGE_BASE: u32 = 0x0040_0000;
const TEXT_RVA: u32 = 0x1000;
const RDATA_RVA: u32 = 0x2_0000;
const DATA_RVA: u32 = 0x3_0000;
const INIT_READ: u32 = 0x4000_0040;
const INIT_READ_WRITE: u32 = 0xC000_0040;
const CODE: u32 = 0x6000_0020;

/// A synthetic frame, laid out as the client's is: a `.text` initializer
/// that copies `.rdata` constants into the vertices in `.data` (groups
/// static there), the push-run anchor, and the indices in `.rdata`.
/// Eden-made bytes only.
struct Synthetic {
    indices: Vec<u16>,
    groups: Vec<u32>,
    constants_flags: u32,
    indices_flags: u32,
}

impl Synthetic {
    fn frame() -> Self {
        let n = VERTEX_COUNT as u16;
        let indices = (0..INDEX_COUNT as u16 / 3)
            .flat_map(|t| [t % n, (t + 1) % n, (t + 2) % n])
            .collect();
        let groups = (0..VERTEX_COUNT)
            .map(|k| {
                let [x, y] = Self::xy(k);
                u32::from(corner(x, y).unwrap())
            })
            .collect();
        Self {
            indices,
            groups,
            constants_flags: INIT_READ,
            indices_flags: INIT_READ,
        }
    }

    /// Vertex `k` on a ±0.19 square's outline, off the axes.
    fn xy(k: usize) -> [f32; 2] {
        let a = (k as f32 + 0.5) / VERTEX_COUNT as f32 * std::f32::consts::TAU;
        [0.19 * a.cos(), 0.19 * a.sin()]
    }

    fn build(&self) -> Vec<u8> {
        let rdata_va = IMAGE_BASE + RDATA_RVA;
        let data_va = IMAGE_BASE + DATA_RVA;
        // Constants: per vertex x, y, z, nx, ny, nz, u, v.
        let mut consts = Vec::new();
        for k in 0..VERTEX_COUNT {
            let [x, y] = Self::xy(k);
            for f in [x, y, -0.01, 0.0, 0.0, -1.0, 0.5, 0.5] {
                consts.extend(f.to_le_bytes());
            }
        }
        let mut code = vec![0x55, 0x8B, 0xEC];
        for k in 0..VERTEX_COUNT as u32 {
            for (slot, &off) in FLOAT_SLOTS.iter().enumerate() {
                let from = rdata_va + (k * 8 + slot as u32) * 4;
                let to = data_va + k * STRIDE + off;
                code.extend([0xD9, 0x05]);
                code.extend(from.to_le_bytes());
                code.extend([0xD9, 0x1D]);
                code.extend(to.to_le_bytes());
            }
        }
        code.extend([0x5D, 0xC3]);
        let indices_va = IMAGE_BASE + DATA_RVA + 0x1_0000;
        code.extend(anchor(indices_va, data_va));
        code.push(0xC3);
        let mut vertices = vec![0_u8; VERTEX_COUNT * STRIDE as usize];
        for (k, g) in self.groups.iter().enumerate() {
            let at = k * STRIDE as usize + GROUP_SLOT as usize;
            vertices[at..at + 4].copy_from_slice(&g.to_le_bytes());
        }
        let index_bytes: Vec<u8> = self.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        pe(&[
            (TEXT_RVA, CODE, code),
            (RDATA_RVA, self.constants_flags, consts),
            (DATA_RVA, INIT_READ_WRITE, vertices),
            (DATA_RVA + 0x1_0000, self.indices_flags, index_bytes),
        ])
    }

    fn read(&self) -> Result<CardFrameMesh, UiCardMeshError> {
        let bytes = self.build();
        CardFrameMesh::from_image(&PeImage::parse(&bytes).unwrap())
    }
}

/// A minimal PE32: `(rva, characteristics, bytes)` per section, the
/// first one named `.text`.
fn pe(sections: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
    const ALIGN: usize = 0x200;
    let nt = 0x80;
    let table = nt + 24 + 0xE0;
    let mut out = vec![0_u8; (table + sections.len() * 40).div_ceil(ALIGN) * ALIGN];
    out[0..2].copy_from_slice(b"MZ");
    out[0x3C..0x40].copy_from_slice(&(nt as u32).to_le_bytes());
    out[nt..nt + 4].copy_from_slice(b"PE\0\0");
    out[nt + 4..nt + 6].copy_from_slice(&0x014C_u16.to_le_bytes());
    out[nt + 6..nt + 8].copy_from_slice(&(sections.len() as u16).to_le_bytes());
    out[nt + 20..nt + 22].copy_from_slice(&0xE0_u16.to_le_bytes());
    out[nt + 22..nt + 24].copy_from_slice(&0x0102_u16.to_le_bytes());
    let opt = nt + 24;
    out[opt..opt + 2].copy_from_slice(&0x010B_u16.to_le_bytes());
    out[opt + 0x1C..opt + 0x20].copy_from_slice(&IMAGE_BASE.to_le_bytes());
    out[opt + 0x20..opt + 0x24].copy_from_slice(&0x1000_u32.to_le_bytes());
    out[opt + 0x24..opt + 0x28].copy_from_slice(&(ALIGN as u32).to_le_bytes());
    out[opt + 0x38..opt + 0x3C].copy_from_slice(&0x10_0000_u32.to_le_bytes());
    let headers = out.len() as u32;
    out[opt + 0x3C..opt + 0x40].copy_from_slice(&headers.to_le_bytes());
    out[opt + 0x5C..opt + 0x60].copy_from_slice(&16_u32.to_le_bytes());
    for (i, (rva, flags, data)) in sections.iter().enumerate() {
        let pointer = out.len() as u32;
        let raw = data.len().div_ceil(ALIGN) * ALIGN;
        out.extend(data);
        out.resize(pointer as usize + raw, 0);
        let h = table + i * 40;
        let name: &[u8; 8] = if i == 0 {
            b".text\0\0\0"
        } else {
            b".sect\0\0\0"
        };
        out[h..h + 8].copy_from_slice(name);
        out[h + 8..h + 12].copy_from_slice(&(data.len() as u32).to_le_bytes());
        out[h + 12..h + 16].copy_from_slice(&rva.to_le_bytes());
        out[h + 16..h + 20].copy_from_slice(&(raw as u32).to_le_bytes());
        out[h + 20..h + 24].copy_from_slice(&pointer.to_le_bytes());
        out[h + 36..h + 40].copy_from_slice(&flags.to_le_bytes());
    }
    out
}

#[test]
fn a_synthetic_frame_reads_and_each_wrong_one_is_refused() {
    let good = Synthetic::frame()
        .read()
        .expect("the synthetic frame reads");
    assert_eq!(good.vertices().len(), VERTEX_COUNT);
    assert_eq!(good.indices().len(), INDEX_COUNT);
    assert_eq!(
        Some(good.groups()[0]),
        corner(Synthetic::xy(0)[0], Synthetic::xy(0)[1])
    );
    // Zeroed indices: every triangle degenerate.
    let mut zero = Synthetic::frame();
    zero.indices = vec![0; INDEX_COUNT];
    assert_eq!(zero.read(), Err(UiCardMeshError::Shape));
    // 0, 1, 2 repeated: 181 vertices unused.
    let mut few = Synthetic::frame();
    few.indices = [0, 1, 2].repeat(INDEX_COUNT / 3);
    assert_eq!(few.read(), Err(UiCardMeshError::Shape));
    // A group on the wrong corner.
    let mut group = Synthetic::frame();
    group.groups[5] ^= 1;
    assert_eq!(group.read(), Err(UiCardMeshError::Shape));
    // Zero-filled group slots (an uninitialized `.data`).
    let mut zeroed = Synthetic::frame();
    zeroed.groups = vec![0; VERTEX_COUNT];
    assert_eq!(zeroed.read(), Err(UiCardMeshError::Shape));
    // Constants or indices in a writable section.
    let mut consts = Synthetic::frame();
    consts.constants_flags = INIT_READ_WRITE;
    assert_eq!(consts.read(), Err(UiCardMeshError::Initializer));
    let mut indices = Synthetic::frame();
    indices.indices_flags = INIT_READ_WRITE;
    assert_eq!(indices.read(), Err(UiCardMeshError::Shape));
}

#[test]
fn the_frame_shape_needs_spans_used_vertices_and_whole_triangles() {
    let square = |h: f32| {
        let v = [[-h, h], [h, h], [-h, -h], [h, -h]]
            .map(|[x, y]| [x, y, 0.0, 0.0, 0.0, -1.0])
            .to_vec();
        CardFrameMesh::from_parts(v, vec![0, 1, 2, 1, 3, 2])
            .unwrap()
            .with_groups(vec![0, 1, 2, 3])
            .unwrap()
    };
    assert!(frame_shape(&square(0.19)));
    assert!(!frame_shape(&square(0.04)), "spans under 0.1");
    let unused =
        CardFrameMesh::from_parts(square(0.19).vertices().to_vec(), vec![0, 1, 2]).unwrap();
    assert!(!frame_shape(&unused.with_groups(vec![0, 1, 2, 3]).unwrap()));
    let no_groups =
        CardFrameMesh::from_parts(square(0.19).vertices().to_vec(), vec![0, 1, 2, 1, 3, 2])
            .unwrap();
    assert!(!frame_shape(&no_groups));
    // Every vertex used, one triangle degenerate.
    let flat = CardFrameMesh::from_parts(
        square(0.19).vertices().to_vec(),
        vec![0, 1, 2, 1, 3, 2, 0, 0, 3],
    )
    .unwrap()
    .with_groups(vec![0, 1, 2, 3])
    .unwrap();
    assert!(!frame_shape(&flat));
    // A span under 0.1 on one axis only.
    let thin = [[-0.19, 0.04], [0.19, 0.04], [-0.19, -0.04], [0.19, -0.04]]
        .map(|[x, y]| [x, y, 0.0, 0.0, 0.0, -1.0])
        .to_vec();
    let thin = CardFrameMesh::from_parts(thin, vec![0, 1, 2, 1, 3, 2])
        .unwrap()
        .with_groups(vec![0, 1, 2, 3])
        .unwrap();
    assert!(!frame_shape(&thin));
    let tall: Vec<[f32; 6]> = thin
        .vertices()
        .iter()
        .map(|v| [v[1], v[0], 0.0, 0.0, 0.0, -1.0])
        .collect();
    let groups = tall.iter().map(|v| corner(v[0], v[1]).unwrap()).collect();
    let tall = CardFrameMesh::from_parts(tall, vec![0, 1, 2, 1, 3, 2])
        .unwrap()
        .with_groups(groups)
        .unwrap();
    assert!(!frame_shape(&tall));
    // A vertex on an axis has no corner, whatever its group.
    let mut axis = square(0.19).vertices().to_vec();
    axis[1][0] = 0.0;
    for g in 0..GROUP_COUNT {
        let on = CardFrameMesh::from_parts(axis.clone(), vec![0, 1, 2, 1, 3, 2])
            .unwrap()
            .with_groups(vec![0, g, 2, 3])
            .unwrap();
        assert!(!frame_shape(&on), "{g}");
    }
    assert_eq!(corner(0.1, -0.0), None);
}

/// A real game executable: `EDEN_GAME_EXE`, else the game executable beside `EDEN_GAME_DAT`.
/// Only shape and a few extents are asserted; no mesh bytes are kept.
#[test]
#[ignore = "requires a real Gw.exe; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_retail_exe_yields_the_frame_mesh() {
    let exe = std::env::var_os("EDEN_GAME_EXE")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("EDEN_GAME_DAT")
                .map(|d| std::path::PathBuf::from(d).with_file_name("Gw.exe"))
        });
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(exe) = exe.filter(|p| p.exists()) else {
        assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 but no Gw.exe");
        println!("SKIPPED -- NOT A PASS: no Gw.exe (EDEN_GAME_EXE / EDEN_GAME_DAT)");
        return;
    };
    let mesh = CardFrameMesh::open(&exe).expect("reads");
    assert_eq!(mesh.vertices().len(), VERTEX_COUNT);
    assert_eq!(mesh.indices().len(), INDEX_COUNT);
    let xs = mesh.vertices().iter().map(|v| v[0]);
    let (lo, hi) = xs.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
    assert!(
        (lo + 0.1946).abs() < 1e-3 && (hi - 0.1946).abs() < 1e-3,
        "{lo} {hi}"
    );
    let zs = mesh.vertices().iter().map(|v| v[2]);
    let (zlo, zhi) = zs.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
    assert!(zlo < -0.015 && zhi > 0.0, "{zlo} {zhi}");
    // One group per corner: 0 (−x, +y), 1 (+x, +y), 2 (−x, −y), 3 (+x, −y).
    assert_eq!(mesh.groups().len(), VERTEX_COUNT);
    for (v, &g) in mesh.vertices().iter().zip(mesh.groups()) {
        let corner = u8::from(v[0] > 0.0) + 2 * u8::from(v[1] < 0.0);
        assert_eq!(g, corner, "{v:?}");
    }
}

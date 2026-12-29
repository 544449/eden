#![no_main]

use eden_assets::material::AmatFile;
use eden_assets::material::amat::GRSN_OP_TABLE;
use libfuzzer_sys::fuzz_target;

// `.amat` files: a chunk walk whose lengths and one self-relative offset come
// straight off disk. A parse that succeeds must hold no more ops than the input
// has room for, and every remapped op must be a value the client's table can
// produce -- so an offset bug that reads outside the GRSN chunk shows here.
fuzz_target!(|data: &[u8]| {
    let Ok(amat) = AmatFile::parse(data) else {
        return;
    };
    if let Some(raw) = &amat.raw_ops {
        assert!(raw.len().saturating_mul(4) <= data.len());
    }
    if let Some(grmt) = amat.grmt {
        assert!((1..=16).contains(&grmt.sort_band()));
    }
    for op in amat.tex_ops().unwrap_or_default() {
        assert!(op == 0 || GRSN_OP_TABLE.contains(&op));
    }
});

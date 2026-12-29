#![no_main]

use eden_assets::model::TextureTable;
use libfuzzer_sys::fuzz_target;

// The FFNA model texture-reference table (chunk `0x0FA5`) — the encoded-string
// table `texPathIndex` resolves against, over the archive bytes.
//
// Parsing alone would be a weak target. This format has exactly two hostile
// shapes and both are about what happens *after* a successful parse:
//
//  1. A declared `u32` count against variable-length entries. The count is
//     bounded at two bytes per entry before the entry vector is reserved, so
//     the property is that a parse which *succeeds* produced exactly that many
//     entries, and that the borrowed code units of each are a sub-slice of the
//     input with an even length — an entry that borrowed past its terminator
//     would alias the next entry and yield a plausible wrong file id.
//  2. The seven-bit index the material side supplies. Every value `0..=0x7F`
//     is fed to `get`, so an accessor that wraps, clamps or panics on an
//     out-of-range `texPathIndex` surfaces here rather than as a backdrop
//     wearing the wrong texels.
fuzz_target!(|data: &[u8]| {
    let Ok(table) = TextureTable::parse(data) else {
        return;
    };

    // The declared count is honoured exactly, and it fits the payload at the
    // minimum entry size.
    assert_eq!(table.len(), table.entries().len());
    assert_eq!(table.is_empty(), table.len() == 0);
    assert!(
        table.len().saturating_mul(2) <= data.len(),
        "{} entries cannot fit in {} bytes",
        table.len(),
        data.len()
    );

    // The header plus every entry and its terminator must fit the input. An
    // entry that borrowed past its own terminator — and so aliased the next
    // entry, yielding a plausible wrong file id — overshoots this sum.
    let mut consumed = 4usize;
    for entry in table.entries() {
        let units = entry.code_units();
        assert!(units.len().is_multiple_of(2), "an entry is whole u16s");
        assert_eq!(entry.len(), units.len() / 2);
        assert_eq!(entry.is_empty(), units.is_empty());
        consumed = consumed.saturating_add(units.len()).saturating_add(2);

        // A file id is produced only for a two-unit entry that clears the
        // encoding floor, and the arithmetic never wraps.
        if let Some(id) = entry.file_id() {
            assert_eq!(entry.len(), 2);
            assert!(id.get() >= 1, "the encoding floor forbids id 0");
        }
    }
    assert!(
        consumed <= data.len(),
        "walked {consumed} bytes of {}",
        data.len()
    );

    // Every value a `texPathIndex` can take. `None` past the count is the
    // client's white-texture case and must never be a panic or a wrap.
    for index in 0..=0x7Fu8 {
        let got = table.get(index);
        assert_eq!(got.is_some(), usize::from(index) < table.len());
        assert_eq!(
            table.file_id(index),
            got.and_then(|entry| entry.file_id()),
            "file_id must agree with get().file_id()"
        );
    }
});

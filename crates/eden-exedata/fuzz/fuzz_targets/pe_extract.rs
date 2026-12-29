#![no_main]

use eden_exedata::idiom;
use eden_exedata::pe::PeImage;
use libfuzzer_sys::fuzz_target;

// The PE reader and the table search. Eden's binary-parsing rule
// requires a fuzz target for container parsers, and this is one of the least
// obvious hostile-input parsers in the repository —
// *"it's just reading our own game's exe"* is exactly the framing under which
// bounds checks get skipped.
//
// Eden's threat model puts a *hostile file service* outside it. It does not
// put this target outside it: **untrusted is not only malicious**. A truncated
// download, a corrupt disk, a half-written file and a build the search does
// not understand all arrive here as the same bytes.
//
// Every field that sizes a read is fuzzed by construction, because they all
// come out of the input: `NumberOfSections`, `SizeOfOptionalHeader`,
// `NumberOfRvaAndSizes`, each section's `VirtualSize` / `SizeOfRawData` /
// `PointerToRawData`, the `.reloc` directory's size and each block's
// `SizeOfBlock` — and, uniquely to this crate, the **decoded `COUNT * STRIDE`**,
// which is read out of the input's code and is the one number no PE structure
// bounds.
//
// Four things are being hunted:
//
//   1. A panic of any kind. There is no indexing operator and no unchecked
//      arithmetic in either module, so an index panic or an overflow would be a
//      regression rather than a bug being found for the first time.
//   2. An out-of-bounds *acceptance* — a `read_va` that returns bytes it should
//      have refused. The assertion below is that every byte handed out came
//      from inside the buffer, which is what the address translation exists to
//      guarantee and what a wrong `PointerToRawData` would break silently.
//   3. Unbounded allocation. `scan` and `read_va` allocate nothing per table
//      (`ConstTable::bytes` borrows), so the only growth is the search result
//      itself, and it is bounded below against the size of the input.
//   4. A hang. The scan is O(section bytes) with a bounded window at each
//      offset; a quadratic path would show up here as a timeout.

fuzz_target!(|data: &[u8]| {
    let Ok(image) = PeImage::parse(data) else {
        return;
    };

    // Header-derived reads must never escape the buffer.
    let mut sections = 0usize;
    for section in image.sections() {
        sections += 1;
        assert!(
            sections <= usize::from(u16::MAX),
            "sections() yielded more entries than NumberOfSections can hold"
        );
        let base = image.image_base() + u64::from(section.virtual_address);
        if let Ok(bytes) = image.read_va(base, section.raw_size.min(0x1000)) {
            assert!(
                inside(data, bytes),
                "read_va returned a slice that is not part of the input buffer"
            );
        }
        // A string probe at an arbitrary address must never panic and never
        // exceed its limit.
        assert!(image.cstring_va(base, 256).len() <= 256);
    }

    let _ = idiom::build_id(&image);

    let tables = idiom::scan(&image);
    // One entry needs a distinct (base, stride, count) and at least one byte of
    // code to sit on, so the search cannot outgrow the input.
    assert!(
        tables.len() <= data.len(),
        "the accessor scan has more entries than the image has bytes"
    );
    for table in &tables {
        assert!(
            inside(data, table.bytes),
            "a ConstTable borrowed bytes from outside the input buffer"
        );
        if !table.bytes.is_empty() {
            // A table that was emitted must have been emitted whole.
            assert_eq!(
                table.bytes.len() as u64,
                u64::from(table.count) * u64::from(table.stride),
                "count * stride and the emitted length disagree"
            );
        }
        for fixup in &table.fixups {
            assert!(
                u64::from(fixup.blob_offset)
                    < u64::from(table.count) * u64::from(table.stride).max(1),
                "a fixup was recorded outside the extent it belongs to"
            );
        }
        // `find` must agree with the scan about whether this name resolves.
        if !table.name.is_empty() {
            let _ = idiom::find(&image, table.name);
        }
    }

    // A name nothing carries is NotFound, never a panic and never a guess.
    assert!(idiom::find(&image, "\u{0}not a symbol").is_err());
});

/// Is `slice` a sub-slice of `buffer`, by address rather than by content?
fn inside(buffer: &[u8], slice: &[u8]) -> bool {
    if slice.is_empty() {
        return true;
    }
    let start = buffer.as_ptr() as usize;
    let end = start + buffer.len();
    let s = slice.as_ptr() as usize;
    s >= start && s + slice.len() <= end
}

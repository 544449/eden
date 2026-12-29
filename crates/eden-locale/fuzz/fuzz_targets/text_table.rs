#![no_main]

use eden_locale::{TextFile, TextTable};
use libfuzzer_sys::fuzz_target;

// The text-table record walk. Container parsers require a fuzz
// target, and this one earns it twice over: the input is
// a decompressed archive payload, which is untrusted input, and
// a malformed archive can hold **two cases that would break a naive walk**.
//
// Those two are this target's first job, and both are seeded in
// `corpus/text_table/`:
//
//   1. `bitsPerChar == 0`, which decoding would divide by. Eden must reject it
//      at walk time, which is what makes `Template::decode` infallible.
//   2. `size < 6`. `p += size` advances by less than a header, and `size == 0`
//      does not advance at all, so a walk would produce strings-per-file
//      **overlapping** records off one 6-byte header. Eden must reject that
//      too.
//
// Both refusals are deliberate, in the same class as
// `eden_text::MAX_NESTING_DEPTH`, and this target is what would notice either
// of them going missing: a record that reached `decode` with `bitsPerChar == 0`
// would divide by zero, and one with `size == 0` would make the walk quadratic
// and the third assertion below fail.
//
// The first byte of the input picks the strings-per-file count, because it is a
// **parameter and not a format constant**, and a target that only ever passed
// `0x400` would never explore the bound between it and the file length --
// which is where the one caller-sized allocation lives.
fuzz_target!(|data: &[u8]| {
    let (strings_per_file, body) = match data.split_first() {
        // `0` is a case, not a skip: `TextFile::parse` must refuse it rather
        // than divide by it. The escape value takes the count the body walks
        // to, so the read-from-the-file path is explored too.
        Some((&0xFF, rest)) => (TextFile::count_records(rest).unwrap_or(1), rest),
        Some((&n, rest)) => (u32::from(n), rest),
        None => (1, data),
    };

    let Ok(file) = TextFile::parse(body, strings_per_file) else {
        return;
    };

    // A successful walk produced exactly the number of records asked for --
    // the count is never read from the file.
    assert_eq!(
        file.len(),
        strings_per_file as usize,
        "walk produced {} records for strings-per-file {strings_per_file}",
        file.len()
    );

    let mut total_units = 0usize;
    for index in 0..strings_per_file {
        let Some(template) = file.template(index) else {
            // Absent (`size == 6`), which is a distinct outcome from empty.
            continue;
        };

        // A `Template` is the WHOLE record, header included.
        assert_eq!(template.as_bytes().len(), template.size());
        assert!(template.size() >= 7, "a present record is header + payload");
        assert_eq!(
            template.payload().len(),
            template.size() - 6,
            "payload is size - sizeof(StringHeader)"
        );

        // If either walk-time refusal is ever removed, a crafted input reaches
        // here.
        let bits = template.bits_per_char();
        assert!(
            (1..=16).contains(&bits),
            "bitsPerChar {bits} escaped the walk"
        );

        let decoded = template.decode();
        assert!(
            decoded.len() <= template.max_decoded_units(),
            "record {index} decoded {} units, stated bound {}",
            decoded.len(),
            template.max_decoded_units()
        );
        total_units = total_units.saturating_add(decoded.len());
    }

    // The allocation invariant, made checkable. Every code unit costs at least
    // one bit of payload and every payload byte belongs to exactly one record,
    // so decoding a whole file is O(input) with a constant of 8 -- there is no
    // length field to lie about. This is what would fail if a future edit ever
    // sized a buffer from `size` rather than from the bytes actually present,
    // and it is also what `size == 0` overlapping records would break, since
    // they would let one payload byte be counted 1024 times.
    assert!(
        total_units <= body.len().saturating_mul(8),
        "decoded {total_units} units from {} bytes",
        body.len()
    );

    // The trailer is the only self-describing field, and the only thing that
    // can disconfirm the strings-per-file count. A table accepts the file if and only
    // if the trailer's INDEX byte says what the caller said -- never the
    // language byte, which a table makes no claim about. 256 is in the list
    // because `file_index` is a `u8`: no file can ever be filed there.
    // 256 files declared, so `insert` refuses only what the trailer refuses
    // and the two checks stay distinguishable.
    if let Ok(mut table) = TextTable::new(strings_per_file, 256) {
        let index = file.trailer().map(|t| u32::from(t.file_index));
        for candidate in [0u32, 1, 255] {
            let accepted = table.insert(candidate, body).is_ok();
            assert_eq!(
                accepted,
                index == Some(candidate),
                "insert({candidate}) disagreed with the trailer"
            );
        }
    }
});

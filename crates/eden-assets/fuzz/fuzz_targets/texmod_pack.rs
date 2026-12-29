#![no_main]

use eden_assets::texmod::pack::{Pack, PackKind, deobfuscate_tpf};
use eden_assets::texmod::zip::MAX_ENTRY_BYTES;
use libfuzzer_sys::fuzz_target;

// A texture pack, as a `.tpf` (de-obfuscated, then ZipCrypto) and as a plain
// `.zip`: the central directory, `texmod.def`, the hash scan and every
// entry's read. A pack is untrusted input from the internet.
//
// Properties beyond "never panics":
//
//   1. every indexed entry carries a non-zero hash and names a ZIP entry of
//      the pack (no bare-`.dds` entry in a ZIP);
//   2. an entry that reads is at most `MAX_ENTRY_BYTES`, whatever the
//      archive claims;
//   3. de-obfuscation keeps the length and leaves the last byte zero or the
//      input empty.
fuzz_target!(|data: &[u8]| {
    let mut plain = data.to_vec();
    deobfuscate_tpf(&mut plain);
    assert_eq!(plain.len(), data.len());
    assert!(plain.last().is_none_or(|&b| b == 0));

    for kind in [PackKind::Tpf, PackKind::Zip] {
        let Ok(pack) = Pack::open(kind, "fuzz", data.to_vec()) else {
            continue;
        };
        for (i, entry) in pack.index().entries.iter().enumerate() {
            assert_ne!(entry.hash, 0);
            assert!(entry.zip_entry.is_some());
            if let Ok(bytes) = pack.entry_data(i) {
                assert!(bytes.len() <= MAX_ENTRY_BYTES);
            }
        }
    }
});

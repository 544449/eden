//! Windows' performance counters for the cards' memory, the numbers its Task
//! Manager shows.

use std::ptr::null_mut;

use windows_sys::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE, PDH_FMT_LARGE, PDH_HQUERY,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue,
    PdhOpenQueryW,
};

/// `ERROR_SUCCESS`.
const SUCCESS: u32 = 0;

/// A card's memory in use, bytes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Used {
    /// By every program.
    pub(super) all: u64,
    /// By this one.
    pub(super) own: u64,
}

/// What is used of the card with the locally unique id `card`.
pub(super) fn used(card: [u8; 8]) -> Option<Used> {
    let [adapter, process] = paths(card, std::process::id());
    Some(Used {
        all: read(&adapter)?,
        // A program that holds nothing yet may have no counter.
        own: read(&process).unwrap_or(0),
    })
}

/// The counters of the whole card and of process `pid` on it.
fn paths(card: [u8; 8], pid: u32) -> [String; 2] {
    let id = u64::from_le_bytes(card);
    let (high, low) = (id >> 32, id & 0xffff_ffff);
    let card = format!("luid_0x{high:08X}_0x{low:08X}_phys_0");
    [
        format!(r"\GPU Adapter Memory({card})\Dedicated Usage"),
        format!(r"\GPU Process Memory(pid_{pid}_{card})\Dedicated Usage"),
    ]
}

/// An open query, closed when dropped.
struct Query(PDH_HQUERY);

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the query is open, and closed only here.
        unsafe { PdhCloseQuery(self.0) };
    }
}

/// The counter `path` now; `None` when there is none.
fn read(path: &str) -> Option<u64> {
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut query: PDH_HQUERY = null_mut();
    // SAFETY: a null source is the running system; `query` is writable.
    if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &raw mut query) } != SUCCESS {
        return None;
    }
    let query = Query(query);
    let mut counter = null_mut();
    // SAFETY: the query is open, `path` ends with 0, `counter` is writable.
    let added = unsafe { PdhAddEnglishCounterW(query.0, path.as_ptr(), 0, &raw mut counter) };
    // SAFETY: the query is open.
    if added != SUCCESS || unsafe { PdhCollectQueryData(query.0) } != SUCCESS {
        return None;
    }
    let mut value = PDH_FMT_COUNTERVALUE::default();
    // SAFETY: `counter` is the open query's; the type is not asked for, and
    // `value` is writable.
    let got =
        unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_LARGE, null_mut(), &raw mut value) };
    if got != SUCCESS || ![PDH_CSTATUS_VALID_DATA, PDH_CSTATUS_NEW_DATA].contains(&value.CStatus) {
        return None;
    }
    // SAFETY: `PDH_FMT_LARGE` fills the 64-bit number.
    u64::try_from(unsafe { value.Anonymous.largeValue }).ok()
}

#[cfg(test)]
mod tests {
    /// The counters' names: the id's high half first, and the program's own.
    ///
    /// Fails when the halves are changed over.
    #[test]
    fn the_counters_are_named_by_the_card_s_id() {
        let card = [0x3f, 0xd3, 0, 0, 1, 0, 0, 0];
        assert_eq!(
            super::paths(card, 42),
            [
                r"\GPU Adapter Memory(luid_0x00000001_0x0000D33F_phys_0)\Dedicated Usage",
                r"\GPU Process Memory(pid_42_luid_0x00000001_0x0000D33F_phys_0)\Dedicated Usage",
            ]
        );
    }
}

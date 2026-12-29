//! The local time zone: how far the OS's local time is from UTC,
//! for the clocks that show local time (GWToolbox's Clock widget, the
//! client's clock mode 1). Eden keeps time as UTC `FILETIME`s; this is the
//! one place that asks the OS for the zone.
//!
//! **One path on every OS**: `jiff`'s `TimeZone::system` and
//! the offset it gives NOW. That is the client's rule on every OS:
//! `FileTimeToLocalFileTime` (the call GWCA's `ChatMessageWithTimestamp`
//! uses) applies the zone's bias with the daylight bias **in force now**,
//! not the bias of the given date — so a timestamp from another season
//! still shifts by today's offset. The given instant does not choose the
//! offset (Unix's `localtime_r` used to, a per-OS difference now gone).
//! No zone (`jiff` cannot read the system's): `None`, the caller shows UTC.
//!
//! Eden-original; no reference-project provenance.

/// Seconds east of UTC that local time is at the UTC `FILETIME`
/// `utc_filetime` (100 ns since 1601) as the client shifts it: the offset in
/// force now, whatever the date (`FileTimeToLocalFileTime`'s documented
/// behaviour). `None` when the system zone is unknown.
#[must_use]
pub fn utc_offset_seconds(utc_filetime: u64) -> Option<i64> {
    let _ = utc_filetime;
    Some(offset_now(&jiff::tz::TimeZone::try_system().ok()?))
}

/// `zone`'s offset at this instant, seconds east of UTC.
fn offset_now(zone: &jiff::tz::TimeZone) -> i64 {
    i64::from(zone.to_offset(jiff::Timestamp::now()).seconds())
}

#[cfg(test)]
mod tests {
    /// 2026-10-30 12:00 UTC as a `FILETIME`.
    const NOON: u64 = 134_378_352_000_000_000;
    /// 2026-07-01 12:00 UTC (another season).
    const SUMMER: u64 = 134_273_808_000_000_000;

    /// The offset in force NOW for every timestamp (`FileTimeToLocalFileTime`),
    /// so two dates in different seasons shift alike, and equal the zone's
    /// offset at this instant. Fails in a zone with daylight saving if the
    /// offset is taken at the given date (`localtime_r`'s rule).
    #[test]
    fn every_timestamp_takes_the_offset_in_force_now() {
        let zone = jiff::tz::TimeZone::try_system().expect("a system zone");
        let now = Some(super::offset_now(&zone));
        assert_eq!(super::utc_offset_seconds(NOON), now);
        assert_eq!(super::utc_offset_seconds(SUMMER), now);
    }
}

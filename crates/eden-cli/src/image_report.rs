//! `-image`'s closing summary: the lines a finished run prints to stderr.
//!
//! They include the announced-executable line (`ImageOutcome::latest_exe`). The lines are
//! built by [`lines`], which is pure, so the wording is testable without a
//! run; [`report_sizes`] only prints them.

use eden_client::ImageOutcome;

/// Prints the run's summary through the composition root's stderr helper.
pub(crate) fn report_sizes(outcome: &ImageOutcome) {
    for line in lines(outcome) {
        crate::report(&format_args!("{line}"));
    }
}

/// The three byte counters a run should be judged on, and what each covers.
pub(crate) fn lines(outcome: &ImageOutcome) -> Vec<String> {
    let did = outcome.report;
    let mut out = vec![format!(
        "-image: {} assets, {} already held, {} not served",
        did.assets, did.already_held, did.not_served
    )];
    // The announced executable is one of the counted assets; say whether the
    // container holds it, since the dependency table never names it.
    if let Some(exe) = outcome.latest_exe {
        let held = if outcome.latest_exe_held {
            "held"
        } else {
            "NOT held"
        };
        out.push(format!("-image: executable {} {held}", exe.raw()));
    }
    if did.not_served > 0 {
        // The number that judges the survey rather than the download. See
        // `ImageReport::not_served`: a large count says the id set inferred
        // from the dependency table is too wide, and that is a finding about
        // `eden_store::depend`, not about the transport.
        out.push(format!(
            "-image: {} surveyed ids were refused by the service;              that is a finding about the id set, not the download",
            did.not_served
        ));
    }
    // **The labels are load-bearing.** The first two count what *this run*
    // fetched; the third measures the *whole archive*, including everything
    // earlier runs put there. Printed unlabelled and adjacent they invite a
    // container/decompressed ratio -- which on a resumed run divides a
    // whole-archive numerator by a partial denominator and reports the codec
    // as INFLATING data it in fact compressed. Measured on the first complete
    // run: 4,181,866,018 over 2,569,011,474 reads as 1.63x expansion, where
    // the honest figure over the same 171,249 assets is about 0.87x.
    out.push(format!(
        "-image: this run: {} off the wire, {} decompressed, {} assets",
        outcome.wire_bytes, did.bytes, did.assets
    ));
    out.push(match outcome.container_bytes {
        Some(bytes) => format!(
            "-image: archive on disk: {bytes} bytes holding {} assets",
            did.assets.saturating_add(did.already_held)
        ),
        // Unknown, never zero: a zero would read as a finding.
        None => "-image: container size could not be measured".to_owned(),
    });
    if did.already_held > 0 {
        out.push(
            "-image: the first line covers this run only, so it is not comparable              with the second -- a codec ratio needs one complete run from empty"
                .to_owned(),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use eden_client::{ImageOutcome, ImageReport};
    use eden_core::AssetId;

    fn outcome(latest_exe: Option<AssetId>, latest_exe_held: bool) -> ImageOutcome {
        ImageOutcome {
            report: ImageReport {
                assets: 483,
                bytes: 153_425_564,
                already_held: 171_116,
                not_served: 0,
                complete: true,
            },
            wire_bytes: 111_512_277,
            container_bytes: Some(4_116_077_705),
            latest_exe,
            latest_exe_held,
            repair: eden_client::image::RepairCounts::default(),
        }
    }

    /// Fails on a summary that drops the executable line, or reports a missing
    /// exe as held.
    #[test]
    fn the_summary_says_whether_the_announced_executable_is_held() {
        let exe = AssetId::from_raw(390_281);
        let held = super::lines(&outcome(Some(exe), true));
        assert_eq!(
            held.get(1).map(String::as_str),
            Some("-image: executable 390281 held")
        );
        let missing = super::lines(&outcome(Some(exe), false));
        assert_eq!(
            missing.get(1).map(String::as_str),
            Some("-image: executable 390281 NOT held")
        );
        let none = super::lines(&outcome(None, false));
        assert!(none.iter().all(|l| !l.contains("executable")), "{none:?}");
        assert_eq!(held.len(), none.len() + 1);
    }
}

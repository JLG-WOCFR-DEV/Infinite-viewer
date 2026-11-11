//! Lot B2: staging a file and converting it into a buffer the caller owns gives the one-step decode's image, bit
//! for bit, for every conformance chart and every benchmark source. The measures of criterion 3 therefore hold
//! for what the decode worker writes into its shared region.

use std::error::Error;

use v2_conformance::staged::{Staging, compare};
use v2_conformance::{bench, fixtures};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn every_chart_staged_is_the_chart_decoded_in_one_step() -> TestResult {
    let charts = fixtures::all()?;
    assert_eq!(charts.len(), 8);
    for chart in charts {
        assert_eq!(
            compare(&chart.bytes, Some(chart.container.extension())),
            Staging::Same,
            "{}",
            chart.id
        );
    }
    Ok(())
}

#[test]
fn every_benchmark_source_staged_is_the_source_decoded_in_one_step() -> TestResult {
    // Small, and still several strips or rows per source.
    let sources = bench::sources(96, 64)?;
    assert!(sources.len() >= 6, "only {} sources", sources.len());
    for source in sources {
        assert_eq!(
            compare(&source.bytes, Some(source.extension)),
            Staging::Same,
            "{}",
            source.id
        );
    }
    Ok(())
}

#[test]
fn a_file_neither_path_decodes_is_refused_by_both() {
    assert_eq!(compare(b"not an image", Some("png")), Staging::RefusedByBoth);
}

//! The autotest report returns its file name, never a local path: callers write it to the log.
#![cfg(feature = "autotest")]
#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use infinite_viewer_gpui::autotest::write_report_to;
use ui_kit::gpui;
use ui_kit::testing::TestAppContext;

#[gpui::test]
fn the_report_is_written_and_named_without_its_directory(cx: &mut TestAppContext) {
    let out = match tempfile::tempdir() {
        Ok(out) => out,
        Err(error) => panic!("tempdir: {error}"),
    };
    let (_, shell) = support::open_shell(cx);
    let file = shell.read_with(cx, |shell, _| write_report_to(shell, "check", out.path()));
    assert_eq!(file, "check.json");
    assert!(out.path().join("check.json").is_file());
    assert!(out.path().join("check-frames.json").is_file());
}

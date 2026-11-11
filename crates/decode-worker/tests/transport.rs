//! The worker, its client and shared memory, as separate processes, with and without failures. Every test ends by
//! checking that no region name is left behind.
#![cfg(unix)]

use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::time::Duration;

use base64::Engine as _;
use decoded_image::DecodedImage;
use media_decode::{Limits, decode_working};
use media_transport::{ClientOptions, DecodeClient, SLOTS, TransportError, region_exists};

type TestResult = Result<(), Box<dyn Error>>;

const WORKER: &str = env!("CARGO_BIN_EXE_infinite-viewer-decode-worker");

fn fixture(encoded: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    Ok(base64::engine::general_purpose::STANDARD.decode(encoded.split_whitespace().collect::<String>())?)
}

fn avif() -> Result<Vec<u8>, Box<dyn Error>> {
    fixture(include_str!(
        "../../../tests/fixtures/ffmpeg-av1-hlg-10bit-420-256x48.avif.b64"
    ))
}

fn gain_map_jpeg() -> Result<Vec<u8>, Box<dyn Error>> {
    fixture(include_str!(
        "../../../tests/fixtures/imageio-iso-gainmap-192x256.jpg.b64"
    ))
}

fn file(directory: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, Box<dyn Error>> {
    let path = directory.join(name);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

fn options(arguments: &[&str]) -> ClientOptions {
    let mut options = ClientOptions::new(PathBuf::from(WORKER));
    options.worker_arguments = arguments.iter().map(|&argument| argument.to_owned()).collect();
    options
}

fn assert_no_region(session: u64) {
    for slot in 0..SLOTS {
        assert!(!region_exists(session, slot), "slot {slot} leaked");
    }
}

#[test]
fn a_decode_crosses_the_process_boundary_intact() -> TestResult {
    let directory = tempfile::tempdir()?;
    let client = DecodeClient::spawn(options(&[]))?;
    for (name, bytes) in [("a.avif", avif()?), ("b.jpg", gain_map_jpeg()?)] {
        let path = file(directory.path(), name, &bytes)?;
        let received = client.decode(&path)?;
        let expected = decode_working(&bytes, Limits::default())?;
        assert_eq!(received, expected, "{name}");
    }
    assert_no_region(client.session());
    let session = client.session();
    drop(client);
    assert_no_region(session);
    Ok(())
}

#[test]
fn an_image_outlives_its_client() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = file(directory.path(), "a.avif", &avif()?)?;
    let client = DecodeClient::spawn(options(&[]))?;
    let image: DecodedImage = client.decode(&path)?;
    drop(client);
    assert_eq!(image, decode_working(&avif()?, Limits::default())?);
    Ok(())
}

#[test]
fn slots_are_recycled_under_concurrent_decodes() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = file(directory.path(), "a.avif", &avif()?)?;
    let client = DecodeClient::spawn(options(&[]))?;
    let expected = decode_working(&avif()?, Limits::default())?;
    // More decodes than slots, from more threads than slots.
    std::thread::scope(|scope| -> TestResult {
        let handles: Vec<_> = (0..u32::from(SLOTS) * 2)
            .map(|_| scope.spawn(|| client.decode(&path)))
            .collect();
        for handle in handles {
            let image = handle.join().map_err(|_| "a decode panicked")??;
            assert_eq!(image, expected);
        }
        Ok(())
    })?;
    assert_no_region(client.session());
    Ok(())
}

/// Lot B1: with a memory budget no two decodes fit in, every decode is still done, one after the other, and a file
/// whose header cannot be read takes its turn alone like any other. The budget never refuses a file.
#[test]
fn a_budget_too_small_for_two_decodes_still_decodes_them_all() -> TestResult {
    let directory = tempfile::tempdir()?;
    let good = file(directory.path(), "a.avif", &avif()?)?;
    let other = file(directory.path(), "b.jpg", &gain_map_jpeg()?)?;
    let bad = file(directory.path(), "bad.avif", b"not an image")?;
    let client = DecodeClient::spawn(options(&["--memory-budget", "1"]))?;
    let expected = decode_working(&avif()?, Limits::default())?;
    std::thread::scope(|scope| -> TestResult {
        let decodes: Vec<_> = (0..6)
            .map(|index| {
                let path = [&good, &other, &bad][index % 3];
                (index % 3, scope.spawn(|| client.decode(path)))
            })
            .collect();
        for (kind, handle) in decodes {
            let result = handle.join().map_err(|_| "a decode panicked")?;
            match kind {
                0 => assert_eq!(result?, expected),
                1 => assert!(result.is_ok(), "{result:?}"),
                _ => assert!(matches!(result, Err(TransportError::Decode(_))), "{result:?}"),
            }
        }
        Ok(())
    })?;
    assert_no_region(client.session());
    Ok(())
}

#[test]
fn a_file_that_fails_leaves_the_worker_running() -> TestResult {
    let directory = tempfile::tempdir()?;
    let bad = file(directory.path(), "bad.avif", b"not an image")?;
    let good = file(directory.path(), "good.avif", &avif()?)?;
    let client = DecodeClient::spawn(options(&[]))?;
    assert!(matches!(client.decode(&bad), Err(TransportError::Decode(_))));
    let missing = client.decode(&directory.path().join("absent.avif"));
    let Err(TransportError::Decode(message)) = missing else {
        return Err("a missing file must fail".into());
    };
    assert!(!message.contains("absent"), "no path in messages: {message}");
    assert!(client.decode(&good).is_ok());
    assert_no_region(client.session());
    Ok(())
}

#[cfg(feature = "fault-injection")]
mod faults {
    use super::*;

    fn crash(fault: &str) -> TestResult {
        let directory = tempfile::tempdir()?;
        let path = file(directory.path(), "a.avif", &avif()?)?;
        let client = DecodeClient::spawn(options(&["--fault", fault]))?;
        assert!(
            matches!(client.decode(&path), Err(TransportError::WorkerExited)),
            "{fault}"
        );
        assert!(!client.is_alive());
        assert_no_region(client.session());
        assert!(matches!(client.decode(&path), Err(TransportError::WorkerExited)));
        // A new worker takes over.
        let next = DecodeClient::spawn(options(&[]))?;
        assert!(next.decode(&path).is_ok());
        Ok(())
    }

    #[test]
    fn a_worker_that_dies_after_the_header_leaks_nothing() -> TestResult {
        crash("crash-after-header")
    }

    #[test]
    fn a_worker_that_dies_mid_write_leaks_nothing() -> TestResult {
        crash("crash-mid-write")
    }

    #[test]
    fn a_worker_that_dies_before_reporting_leaks_nothing() -> TestResult {
        crash("crash-before-report")
    }

    #[test]
    fn an_expired_lease_leaks_nothing_and_its_late_answer_is_ignored() -> TestResult {
        let directory = tempfile::tempdir()?;
        let path = file(directory.path(), "a.avif", &avif()?)?;
        let mut options = options(&["--fault", "stall"]);
        options.lease_timeout = Duration::from_millis(100);
        let client = DecodeClient::spawn(options)?;
        assert!(matches!(client.decode(&path), Err(TransportError::LeaseExpired)));
        // The worker publishes for the dead lease while nothing holds the slot.
        std::thread::sleep(Duration::from_secs(2));
        assert!(client.is_alive());
        assert_no_region(client.session());
        Ok(())
    }

    #[test]
    fn a_recycled_slot_serves_its_new_lease_despite_the_old_one() -> TestResult {
        let directory = tempfile::tempdir()?;
        let path = file(directory.path(), "a.avif", &avif()?)?;
        let mut options = options(&["--fault", "stall"]);
        options.lease_timeout = Duration::from_millis(700);
        let client = DecodeClient::spawn(options)?;
        assert!(matches!(client.decode(&path), Err(TransportError::LeaseExpired)));
        // The same slot, a new generation, while the old job sleeps on the other decode thread.
        assert_eq!(
            client.decode(&path)?,
            decode_working(&avif()?, Limits::default())?
        );
        // The old job now publishes into the slot, and nothing may come of it.
        std::thread::sleep(Duration::from_secs(2));
        assert_no_region(client.session());
        assert_eq!(
            client.decode(&path)?,
            decode_working(&avif()?, Limits::default())?
        );
        assert_no_region(client.session());
        Ok(())
    }

    #[test]
    fn stopping_with_a_job_still_running_leaks_nothing() -> TestResult {
        let directory = tempfile::tempdir()?;
        let path = file(directory.path(), "a.avif", &avif()?)?;
        let mut options = options(&["--fault", "stall"]);
        options.lease_timeout = Duration::from_millis(100);
        let client = DecodeClient::spawn(options)?;
        assert!(matches!(client.decode(&path), Err(TransportError::LeaseExpired)));
        // The worker is still in its stall, and publishes after the host asked it to stop.
        let session = client.session();
        drop(client);
        assert_no_region(session);
        Ok(())
    }
}

#[test]
fn a_worker_whose_host_vanished_removes_its_regions() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = file(directory.path(), "a.avif", &avif()?)?;
    let session = 0x0a0b_0c0d_u64 ^ (u64::from(std::process::id()) << 32);
    let mut worker = Process::new(WORKER)
        .args(["--session", &format!("{session:016x}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdin = worker.stdin.take().ok_or("stdin")?;
    let mut stdout = BufReader::new(worker.stdout.take().ok_or("stdout")?);
    let mut line = String::new();
    stdout.read_line(&mut line)?;
    assert!(line.contains("ready"), "{line}");
    let command = serde_json::json!({
        "command": "decode", "job": 1, "lease": { "slot": 3, "generation": 9 }, "path": path, "maxPixels": 1_000_000,
    });
    writeln!(stdin, "{command}")?;
    line.clear();
    stdout.read_line(&mut line)?;
    assert!(line.contains("decoded"), "{line}");
    assert!(region_exists(session, 3), "published, unclaimed");
    drop(stdin);
    assert!(worker.wait()?.success());
    assert_no_region(session);
    Ok(())
}

#[test]
fn the_next_start_removes_what_a_crash_of_both_left() -> TestResult {
    let directory = tempfile::tempdir()?;
    let path = file(directory.path(), "a.avif", &avif()?)?;
    let session_file = directory.path().join("session");
    // A previous session whose host and worker both died, with a region published.
    let session = 0x0102_0304_u64 ^ (u64::from(std::process::id()) << 32);
    let mut worker = Process::new(WORKER)
        .args(["--session", &format!("{session:016x}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdin = worker.stdin.take().ok_or("stdin")?;
    let mut stdout = BufReader::new(worker.stdout.take().ok_or("stdout")?);
    let mut line = String::new();
    stdout.read_line(&mut line)?;
    let command = serde_json::json!({
        "command": "decode", "job": 1, "lease": { "slot": 5, "generation": 1 }, "path": path, "maxPixels": 1_000_000,
    });
    writeln!(stdin, "{command}")?;
    stdout.read_line(&mut line)?;
    worker.kill()?;
    worker.wait()?;
    assert!(region_exists(session, 5), "the crash left it");
    std::fs::write(&session_file, format!("{session:016x}"))?;

    let mut options = options(&[]);
    options.session_file = Some(session_file.clone());
    let client = DecodeClient::spawn(options)?;
    assert_no_region(session);
    assert_eq!(
        std::fs::read_to_string(&session_file)?,
        format!("{:016x}", client.session())
    );
    drop(client);
    assert!(!session_file.exists(), "a clean end leaves no record");
    Ok(())
}

#[test]
fn a_worker_that_cannot_start_is_an_error() {
    let options = ClientOptions::new(PathBuf::from("/nonexistent/worker"));
    assert!(matches!(
        DecodeClient::spawn(options),
        Err(TransportError::Spawn(_))
    ));
}

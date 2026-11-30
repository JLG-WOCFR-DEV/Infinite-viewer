//! The worker, its client and shared memory, as separate processes, with and without failures. Every test ends by
//! checking that no region name is left behind.
#![cfg(unix)]

use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use base64::Engine as _;
use decoded_image::DecodedImage;
use media_decode::{Limits, decode_working};
use media_transport::{
    Cancellation, ClientOptions, DecodeClient, GivenUp, SLOTS, TransportError, region_exists,
};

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

/// A little-endian 8-bit RGB TIFF of one strip, written by hand with its directory before its pixels, and cut in
/// the middle of them when `cut`.
fn directory_first_tiff(cut: bool) -> Vec<u8> {
    const SIDE: u32 = 64;
    const ENTRIES: u16 = 9;
    let bits_at = 8 + 2 + u32::from(ENTRIES) * 12 + 4;
    let data_at = bits_at + 6;
    let data_bytes = SIDE * SIDE * 3;
    let (short, long) = (3_u16, 4_u16);
    let entries: [(u16, u16, u32, u32); ENTRIES as usize] = [
        (256, short, 1, SIDE),
        (257, short, 1, SIDE),
        (258, short, 3, bits_at),
        (259, short, 1, 1),
        (262, short, 1, 2),
        (273, long, 1, data_at),
        (277, short, 1, 3),
        (278, short, 1, SIDE),
        (279, long, 1, data_bytes),
    ];
    let mut tiff = b"II\x2a\x00\x08\x00\x00\x00".to_vec();
    tiff.extend_from_slice(&ENTRIES.to_le_bytes());
    for (tag, kind, count, value) in entries {
        tiff.extend_from_slice(&tag.to_le_bytes());
        tiff.extend_from_slice(&kind.to_le_bytes());
        tiff.extend_from_slice(&count.to_le_bytes());
        tiff.extend_from_slice(&value.to_le_bytes());
    }
    tiff.extend_from_slice(&0_u32.to_le_bytes());
    tiff.extend_from_slice(&[8, 0, 8, 0, 8, 0]);
    let kept = if cut { data_bytes / 2 } else { data_bytes };
    tiff.extend((0..kept).map(|index| index.to_le_bytes()[0]));
    tiff
}

/// Since lot B2 the worker converts into its region, so a file can fail after the region exists: a TIFF whose
/// directory is whole and whose pixels are cut. The region must not outlive the failure.
#[test]
fn a_file_that_fails_while_it_converts_leaves_no_region() -> TestResult {
    let directory = tempfile::tempdir()?;
    let cut = file(directory.path(), "cut.tif", &directory_first_tiff(true))?;
    let whole = file(directory.path(), "whole.tif", &directory_first_tiff(false))?;
    let client = DecodeClient::spawn(options(&[]))?;
    assert!(matches!(client.decode(&cut), Err(TransportError::Decode(_))));
    assert_no_region(client.session());
    // The same file with all its pixels decodes: only the cut made it fail.
    let image = client.decode(&whole)?;
    assert_eq!((image.width(), image.height()), (64, 64));
    drop(image);
    assert!(matches!(client.decode(&cut), Err(TransportError::Decode(_))));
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

    /// How long a decode that was given up may take to say so: far less than the stall of the job in its way.
    const PROMPT: Duration = Duration::from_millis(900);

    /// The worker alone, spoken to line by line: a job given up answers `cancelled` from wherever it was, and leaves
    /// no region. With a budget of one byte the jobs run one at a time: the first stalls after its codec, the
    /// second waits for the budget on the other decode thread, the third waits for a thread.
    #[test]
    fn a_job_given_up_answers_from_the_queue_from_the_budget_and_after_its_codec() -> TestResult {
        let directory = tempfile::tempdir()?;
        let path = file(directory.path(), "a.avif", &avif()?)?;
        let session = 0x0c0a_0b0d_u64 ^ (u64::from(std::process::id()) << 32);
        let mut worker = Process::new(WORKER)
            .args(["--session", &format!("{session:016x}")])
            .args(["--fault", "stall", "--memory-budget", "1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stdin = worker.stdin.take().ok_or("stdin")?;
        let mut stdout = BufReader::new(worker.stdout.take().ok_or("stdout")?);
        let mut next_event = || -> Result<serde_json::Value, Box<dyn Error>> {
            let mut line = String::new();
            stdout.read_line(&mut line)?;
            Ok(serde_json::from_str(&line)?)
        };
        assert_eq!(next_event()?["event"], "ready");
        for job in 1..=3_u8 {
            let command = serde_json::json!({
                "command": "decode", "job": job, "lease": { "slot": job, "generation": job }, "path": path,
                "maxPixels": 1_000_000,
            });
            writeln!(stdin, "{command}")?;
            // Each job is where the test wants it before the next one is asked.
            std::thread::sleep(Duration::from_millis(200));
        }
        let cancel = |job: u8| serde_json::json!({ "command": "cancel", "job": job });
        // A job never asked is ignored.
        writeln!(stdin, "{}", cancel(99))?;
        writeln!(stdin, "{}", cancel(3))?;
        let from_the_queue = next_event()?;
        assert_eq!(
            (&from_the_queue["event"], &from_the_queue["job"]),
            (&"cancelled".into(), &3.into())
        );
        writeln!(stdin, "{}", cancel(2))?;
        let from_the_budget = next_event()?;
        assert_eq!(
            (&from_the_budget["event"], &from_the_budget["job"]),
            (&"cancelled".into(), &2.into())
        );
        // Neither waited for the job that stalls: it is still to answer, and was not even given up yet. Had they
        // waited, its `decoded` would have come first.
        // The job that runs is in its stall, past its codec: it stops there instead of publishing.
        writeln!(stdin, "{}", cancel(1))?;
        let after_the_codec = next_event()?;
        assert_eq!(
            (&after_the_codec["event"], &after_the_codec["job"]),
            (&"cancelled".into(), &1.into())
        );
        assert_no_region(session);
        // The worker goes on, and the budget is whole again.
        let command = serde_json::json!({
            "command": "decode", "job": 4, "lease": { "slot": 1, "generation": 4 }, "path": path,
            "maxPixels": 1_000_000,
        });
        writeln!(stdin, "{command}")?;
        let decoded = next_event()?;
        assert_eq!(
            (&decoded["event"], &decoded["job"]),
            (&"decoded".into(), &4.into())
        );
        drop(stdin);
        assert!(worker.wait()?.success());
        assert_no_region(session);
        Ok(())
    }

    /// From the host's side: the call answers at once, the slot comes back when the worker has answered, and the
    /// worker serves the next decode.
    #[test]
    fn a_decode_given_up_answers_its_caller_at_once_and_leaks_nothing() -> TestResult {
        let directory = tempfile::tempdir()?;
        let path = file(directory.path(), "a.avif", &avif()?)?;
        let client = DecodeClient::spawn(options(&["--fault", "stall"]))?;
        let expected = decode_working(&avif()?, Limits::default())?;
        let cancellation = Cancellation::default();
        let started = Instant::now();
        let given_up = std::thread::scope(|scope| {
            let decode = scope.spawn(|| client.decode_unless(&path, &cancellation));
            // The worker is in its stall.
            std::thread::sleep(Duration::from_millis(200));
            cancellation.cancel();
            decode.join()
        });
        assert!(
            matches!(given_up, Ok(Err(TransportError::Cancelled))),
            "{given_up:?}"
        );
        assert!(started.elapsed() < PROMPT, "{:?}", started.elapsed());
        // The slot of the decode given up is not reused while the worker may still write under its name.
        assert_eq!(client.decode(&path)?, expected);
        // Giving it up again, or after the fact, changes nothing.
        cancellation.cancel();
        std::thread::sleep(Duration::from_secs(2));
        assert!(client.is_alive());
        assert_no_region(client.session());
        // Every slot is free again: as many decodes as there are slots, at once.
        std::thread::scope(|scope| -> TestResult {
            let handles: Vec<_> = (0..SLOTS).map(|_| scope.spawn(|| client.decode(&path))).collect();
            for handle in handles {
                assert_eq!(handle.join().map_err(|_| "a decode panicked")??, expected);
            }
            Ok(())
        })?;
        assert_no_region(client.session());
        Ok(())
    }

    /// D24: a codec that has started does not stop, so a worker that still runs a decode given up, and nothing
    /// else, is killed. The client is then over: its decodes answer `WorkerStopped`, nothing leaks, and a new
    /// client works.
    #[test]
    fn a_worker_running_only_a_decode_given_up_is_stopped() -> TestResult {
        let directory = tempfile::tempdir()?;
        let path = file(directory.path(), "a.avif", &avif()?)?;
        let client = DecodeClient::spawn(options(&["--fault", "stall"]))?;
        let cancellation = Cancellation::default();
        assert_eq!(client.stop_given_up(Duration::from_millis(10)), GivenUp::Nothing);
        std::thread::scope(|scope| {
            let decode = scope.spawn(|| client.decode_unless(&path, &cancellation));
            std::thread::sleep(Duration::from_millis(300));
            cancellation.cancel();
            assert!(matches!(decode.join(), Ok(Err(TransportError::Cancelled))));
        });
        let started = Instant::now();
        assert_eq!(client.stop_given_up(Duration::from_millis(100)), GivenUp::Killed);
        assert!(started.elapsed() < PROMPT, "{:?}", started.elapsed());
        assert!(!client.is_alive() && client.was_stopped());
        assert!(matches!(client.decode(&path), Err(TransportError::WorkerStopped)));
        assert_eq!(client.stop_given_up(Duration::from_millis(10)), GivenUp::Killed);
        assert_no_region(client.session());
        let next = DecodeClient::spawn(options(&[]))?;
        assert_eq!(next.decode(&path)?, decode_working(&avif()?, Limits::default())?);
        Ok(())
    }

    /// With a wanted decode beside the one given up, the worker is left alone: the wanted one would be lost.
    #[test]
    fn a_worker_that_also_runs_a_wanted_decode_is_left_alone() -> TestResult {
        let directory = tempfile::tempdir()?;
        let path = file(directory.path(), "a.avif", &avif()?)?;
        let gate = directory.path();
        let client = DecodeClient::spawn(options(&["--publish-gate", gate.to_str().ok_or("test path")?]))?;
        let wait_for_job = |index: u8| -> TestResult {
            let ready = gate.join(format!("ready-{index}"));
            let deadline = Instant::now() + Duration::from_secs(5);
            while !ready.exists() {
                if Instant::now() >= deadline {
                    return Err("worker did not reach publication".into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        };
        let expected = decode_working(&avif()?, Limits::default())?;
        let cancellation = Cancellation::default();
        std::thread::scope(|scope| -> TestResult {
            let given_up = scope.spawn(|| client.decode_unless(&path, &cancellation));
            wait_for_job(0)?;
            // Both decodes must still be in the worker when it decides whether to stop.
            let wanted = scope.spawn(|| client.decode(&path));
            wait_for_job(1)?;
            cancellation.cancel();
            assert!(matches!(given_up.join(), Ok(Err(TransportError::Cancelled))));
            let outcome = client.stop_given_up(Duration::from_millis(20));
            std::fs::write(gate.join("release"), [])?;
            assert_eq!(outcome, GivenUp::Busy);
            assert_eq!(wanted.join().map_err(|_| "a decode panicked")??, expected);
            Ok(())
        })?;
        assert!(client.is_alive() && !client.was_stopped());
        Ok(())
    }

    /// A decode that is over before it is given up keeps its image; a cancellation used before the decode starts
    /// asks nothing of the worker.
    #[test]
    fn a_cancellation_that_comes_too_late_or_too_early_is_harmless() -> TestResult {
        let directory = tempfile::tempdir()?;
        let path = file(directory.path(), "a.avif", &avif()?)?;
        let client = DecodeClient::spawn(options(&[]))?;
        let expected = decode_working(&avif()?, Limits::default())?;
        let late = Cancellation::default();
        assert_eq!(client.decode_unless(&path, &late)?, expected);
        late.cancel();
        assert!(late.is_cancelled());
        let early = Cancellation::default();
        early.cancel();
        assert!(matches!(
            client.decode_unless(&path, &early),
            Err(TransportError::Cancelled)
        ));
        assert_eq!(client.decode(&path)?, expected);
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

use std::env;
use std::io::{self, BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Instant;

use magika::Session;

const SAMPLES: usize = 500;

fn sample() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(4096);
    while bytes.len() < 4096 {
        bytes.extend_from_slice(b"function renderGallery(items) { return items.map(x => x.name); }\n");
    }
    bytes
}

fn percentile(values: &mut [u128], percentile: usize) -> u128 {
    values.sort_unstable();
    let index = (values.len() - 1) * percentile / 100;
    values[index]
}

fn rss_kib(pid: u32) -> u64 {
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .expect("ps must run");
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

fn print_report(mode: &str, startup_us: u128, duration_us: u128, rss: u64, mut samples: Vec<u128>) {
    let p50 = percentile(&mut samples.clone(), 50);
    let p95 = percentile(&mut samples.clone(), 95);
    let p99 = percentile(&mut samples.clone(), 99);
    let maximum = percentile(&mut samples, 100);
    println!(
        "{{\"mode\":\"{mode}\",\"samples\":{SAMPLES},\"startupUs\":{startup_us},\"durationUs\":{duration_us},\"rssKiB\":{rss},\"p50Us\":{p50},\"p95Us\":{p95},\"p99Us\":{p99},\"maxUs\":{maximum}}}"
    );
}

fn embedded() {
    let started = Instant::now();
    let mut session = Session::new().expect("session must initialize");
    let startup_us = started.elapsed().as_micros();
    let bytes = sample();
    let mut timings = Vec::with_capacity(SAMPLES);
    let loop_started = Instant::now();
    for _ in 0..SAMPLES {
        let started = Instant::now();
        let _ = session
            .identify_content_sync(&bytes[..])
            .expect("detection must succeed");
        timings.push(started.elapsed().as_micros());
    }
    let duration_us = loop_started.elapsed().as_micros();
    print_report(
        "embedded",
        startup_us,
        duration_us,
        rss_kib(std::process::id()),
        timings,
    );
}

fn server() {
    let mut session = Session::new().expect("session must initialize");
    let bytes = sample();
    println!("READY");
    io::stdout().flush().expect("ready must flush");
    for line in io::stdin().lock().lines() {
        if line.expect("command must be readable") == "STOP" {
            break;
        }
        let result = session
            .identify_content_sync(&bytes[..])
            .expect("detection must succeed");
        println!("{}", result.info().label);
        io::stdout().flush().expect("result must flush");
    }
}

fn sidecar() {
    let executable = env::current_exe().expect("current executable must resolve");
    let started = Instant::now();
    let mut child = Command::new(executable)
        .arg("server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("sidecar must start");
    let mut input = child.stdin.take().expect("sidecar stdin");
    let mut output = BufReader::new(child.stdout.take().expect("sidecar stdout"));
    let mut line = String::new();
    output.read_line(&mut line).expect("ready must be readable");
    assert_eq!(line.trim(), "READY");
    let startup_us = started.elapsed().as_micros();
    let mut timings = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        writeln!(input, "DETECT").expect("command must write");
        input.flush().expect("command must flush");
        line.clear();
        output.read_line(&mut line).expect("result must be readable");
        timings.push(started.elapsed().as_micros());
    }
    let rss = rss_kib(child.id());
    let duration_us: u128 = timings.iter().sum();
    writeln!(input, "STOP").expect("stop must write");
    input.flush().expect("stop must flush");
    child.wait().expect("sidecar must stop");
    print_report("persistent-sidecar", startup_us, duration_us, rss, timings);
}

fn main() {
    match env::args().nth(1).as_deref() {
        Some("server") => server(),
        Some("sidecar") => sidecar(),
        _ => embedded(),
    }
}

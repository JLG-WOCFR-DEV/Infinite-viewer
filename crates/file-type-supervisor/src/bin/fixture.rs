#![allow(
    clippy::panic,
    reason = "this feature-gated executable is an integration-test fault fixture"
)]

use std::env;
use std::fs;
use std::io::{self, Write};
use std::thread;
use std::time::Duration;

use atlas_file_type_protocol::{
    DetectionDecisionWire, DetectionPayload, DetectorDescriptorWire, MAX_FRAME_BYTES, WorkerCommand,
    WorkerResponse, decode_command, encode_response, read_frame, write_frame,
};

fn response(request_id: uuid::Uuid) -> WorkerResponse {
    let descriptor = DetectorDescriptorWire::new("fixture", "1", "model", "mode")
        .unwrap_or_else(|error| panic!("fixture descriptor: {error}"));
    let payload = DetectionPayload::new(
        "png",
        "image/png",
        "image",
        900_000,
        DetectionDecisionWire::Trusted,
        ["png"],
        descriptor,
    )
    .unwrap_or_else(|error| panic!("fixture payload: {error}"));
    WorkerResponse::Detected { request_id, payload }
}

fn main() {
    let mode = env::args().nth(1).unwrap_or_else(|| "success".to_owned());
    let marker = env::args().nth(2);
    if mode == "no-read-once" {
        let marker = marker
            .as_deref()
            .unwrap_or_else(|| panic!("fixture marker required"));
        if !std::path::Path::new(marker).exists() {
            fs::write(marker, b"started").unwrap_or_else(|error| panic!("fixture marker: {error}"));
            thread::sleep(Duration::from_mins(1));
        }
    }
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut output = stdout.lock();
    loop {
        let Some(frame) = read_frame(&mut input).unwrap_or_else(|error| panic!("fixture frame: {error}"))
        else {
            return;
        };
        match decode_command(&frame).unwrap_or_else(|error| panic!("fixture command: {error}")) {
            WorkerCommand::Shutdown => {
                let payload = encode_response(&WorkerResponse::ShutdownAck)
                    .unwrap_or_else(|error| panic!("fixture ack: {error}"));
                write_frame(&mut output, &payload)
                    .unwrap_or_else(|error| panic!("fixture ack frame: {error}"));
                return;
            }
            WorkerCommand::Detect(request) => match mode.as_str() {
                "hang" => thread::sleep(Duration::from_mins(1)),
                "oversized" => {
                    let length = u32::try_from(MAX_FRAME_BYTES + 1)
                        .unwrap_or_else(|_| panic!("fixture bound fits u32"));
                    output
                        .write_all(&length.to_le_bytes())
                        .unwrap_or_else(|error| panic!("fixture oversized: {error}"));
                    output
                        .flush()
                        .unwrap_or_else(|error| panic!("fixture flush: {error}"));
                }
                "malformed" => {
                    output
                        .write_all(&7_u32.to_le_bytes())
                        .unwrap_or_else(|error| panic!("fixture malformed length: {error}"));
                    output
                        .write_all(b"BADBAD!")
                        .unwrap_or_else(|error| panic!("fixture malformed: {error}"));
                    output
                        .flush()
                        .unwrap_or_else(|error| panic!("fixture flush: {error}"));
                }
                "stderr" => {
                    let chunk = [b'x'; 1024];
                    for _ in 0..128 {
                        io::stderr()
                            .write_all(&chunk)
                            .unwrap_or_else(|error| panic!("fixture stderr: {error}"));
                    }
                    send(&mut output, &response(request.request_id()));
                }
                "burst" => {
                    for _ in 0..4 {
                        send(&mut output, &response(request.request_id()));
                    }
                }
                "late-once" => {
                    let marker = marker
                        .as_deref()
                        .unwrap_or_else(|| panic!("fixture marker required"));
                    if !std::path::Path::new(marker).exists() {
                        fs::write(marker, b"started")
                            .unwrap_or_else(|error| panic!("fixture marker: {error}"));
                        thread::sleep(Duration::from_secs(2));
                    }
                    send(&mut output, &response(request.request_id()));
                }
                _ => send(&mut output, &response(request.request_id())),
            },
        }
    }
}

fn send(output: &mut impl Write, response: &WorkerResponse) {
    let payload = encode_response(response).unwrap_or_else(|error| panic!("fixture response: {error}"));
    write_frame(output, &payload).unwrap_or_else(|error| panic!("fixture response frame: {error}"));
}

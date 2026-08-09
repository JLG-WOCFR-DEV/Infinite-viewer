# ADR 0003 — Media decoding runs out of process

- Status: accepted
- Date: 2026-08-07

## Decision

Scanning, metadata parsing, preview decoding and LOD generation run in a separate Rust process. Large decoded buffers use shared-memory or mapped-file leases. Control messages remain small and typed.

## Consequences

- Codec crashes do not terminate the application.
- Jobs can be cancelled and reprioritized.
- Packaging and protocol compatibility must be tested from the beginning.
- “Zero-copy” refers to the IPC boundary; GPU upload still occurs.

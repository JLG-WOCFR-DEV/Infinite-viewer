# ADR 0027 — Optional file-type detection boundary

- Status: accepted
- Date: 2026-08-11
- Scope: R14 file-type detector foundation on macOS and Windows

## Context

Infinite Viewer may later use Magika to warn about content and extension mismatches. Detection is optional and may be
slow, unavailable, unsupported, or stale because the source changed. It must not enter the rename saga, renderer loop,
or Tauri payload as a native path.

## Decision

`atlas-file-type-core` owns an object-safe `FileTypeDetector: Send + Sync`, bounded contracts, a bounded runner, and a
deterministic fake. It has no Tauri, renderer, catalogue, rename, network, or Magika dependency.

- A request carries UUIDs, an opaque native path capability, and exact native file identity/size/mtime evidence. The
  path and fingerprint have no Serde representation and debug output is redacted.
- A result copies the source UUID and fingerprint and identifies detector, adapter version, model version, and mode.
  Text fields are ASCII and bounded; confidence is an integer from 0 through 1,000,000.
- Trust is an explicit adapter decision: `Trusted` or `GenericFallback`. Confidence is informative and cannot promote a
  fallback. Only `Trusted` may yield an extension match or mismatch; fallback, no claim, or no alternatives is
  inconclusive.
- The runner applies one deadline to queueing plus inference and bounds concurrency and waiting admission. Every adapter
  call receives that monotonic deadline and a cooperative cancellation signal. An adapter must not run blocking
  inference on the async executor: an embedded engine requires a dedicated bounded pool that observes cancellation, and
  a sidecar must propagate cancellation or be terminated. Cancellation, timeout, saturation, unsupported input, source
  change, resource exhaustion, internal failure, invalid output, and detector/model unavailability fail closed with
  redacted categories.
- Detection is advisory. It cannot alter a rename plan, plan hash, journal, catalogue, decoder choice, or filesystem.

The R14 fake is scripted by request UUID, records only UUID invocation order, and uses Tokio time so timeout and
cancellation tests can run with paused time. R15 alone will decide embedded Magika versus an isolated sidecar and its
licensing, model distribution, memory, and update policy.

## Consequences

- macOS and Windows adapters can differ internally while sharing a small observable safety contract.
- Per-type and per-mode thresholds remain inside a future adapter; the runner does not guess them.
- Missing or failed detection remains an explicit absence of advisory information, never permission to mutate.

## Required evidence

- Unit tests for bounds, redaction, explicit trust, source fencing, normalized failures, timeout, cooperative adapter
  cancellation, capacity release, and bounded concurrency/queue behavior.
- Strict offline format, test, Clippy, rustdoc, and macOS/Windows compilation gates for the pure crate.
- R15 benchmarks and native integration evidence before selecting or shipping a real detector.

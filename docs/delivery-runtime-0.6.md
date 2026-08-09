# Atlas Delivery Runtime 0.6

## Milestone intent

This milestone turns the delivery design from a set of provider plans into a recoverable execution subsystem. It is
also the final source milestone before the requested Codex handoff.

The work remains Rust-first. Third-party screenshot, viewer, editor, and cloud-client repositories are reference
material only; no implementation code from them was incorporated.

## Source commits

```text
466b9be feat(delivery): execute persistent jobs with crash recovery
bd82e9a test(validation): audit delivery runtime without a compiler
```

The documentation and handoff commit follows these source commits.

## Runtime topology

```text
ArtifactSet
    ↓
DeliveryJob in SQLite
    ↓ transactional claim
DeliveryRuntime
    ├── validate artifact
    ├── select ProviderExecutor
    ├── upload missing artifact
    ├── persist RemoteObject receipt immediately
    ├── create and persist optional ShareLink
    └── complete / retry / fail / cancel
```

`ProviderRegistry` holds executable provider implementations. `RetryPolicy` applies bounded exponential delay. A
`CancellationToken` and `ProgressSink` are passed through the runtime without serializing secrets or large payloads.

## Queue schema v4

The queue now persists:

- exact retry stage;
- next retry timestamp;
- retry count independent from upload attempts;
- pause/resume state;
- remote objects keyed by job and artifact;
- provider-level remote identity as an indexed lookup, not a global primary key;
- public links and revocation time.

Migrations cover schema versions 1, 2, and 3. The v2/v3 migration rebuilds `remote_objects` when the old
`(provider_id, remote_id)` identity is present.

## Pause, cancellation, and restart semantics

- pausing `Queued` returns to `Queued`;
- pausing `Exporting`, `Uploading`, or `CreatingLink` stores that exact stage;
- pausing `RetryWait` preserves the original failed stage;
- resuming active work enters immediately claimable `RetryWait` rather than an unowned active state;
- cancellation is idempotent while the job is already cancelled;
- process recovery moves interrupted active stages to claimable `RetryWait` and increments recovery count;
- already recorded remote objects are validated and reused after recovery.

## Local-folder execution

The local provider is the first provider connected to `ProviderExecutor`.

It adds:

- chunk-level progress and cooperative cancellation before publication;
- durable temporary copy and byte-count verification;
- no-clobber hard-link publication with create-new copy fallback;
- rollback-conscious replacement;
- best-effort temporary cleanup after successful publication so cleanup failure cannot hide a remote object;
- artifact-UUID-derived runtime names for replay-stable `Rename`;
- BLAKE3 verification when a deterministic destination already exists after receipt loss;
- idempotent remote deletion.

The standalone provider API still supports user-facing `capture (1).png` rename behavior. The delivery runtime uses the
deterministic path because replay safety is more important than cosmetic naming inside an automated queue.

## Filen CLI execution

The Filen provider now has a direct bounded runner in addition to its command plans:

- no shell;
- null stdin;
- bounded retained stdout and stderr;
- concurrent pipe draining;
- timeout;
- cooperative cancellation;
- version probe cache;
- retry/fatal exit classification;
- upload and trash-aware remote removal;
- no raw credential arguments.

Public links remain disabled. Live process behavior is unverified until target compilation and fake-CLI fixtures run.

## Delivery lab

`atlas-delivery-lab` provides:

```text
smoke-local [provider-root]
run-local <queue.sqlite3> <provider-root>
inspect <queue.sqlite3>
recover <queue.sqlite3>
```

`smoke-local` creates a real artifact, queues it, executes the local provider, prints the persisted result as JSON,
and runs SQLite `quick_check`.

## Validation improvements

The offline validation suite now audits:

- every Cargo package is a workspace member;
- every path dependency exists, stays inside the workspace, targets the expected package, and forms no cycle;
- Cargo and npm package names are unique;
- top-level unguarded Rust functions are not duplicated in one module;
- delivery queue schema v4 and migration fixtures;
- exact-stage retry, pause/resume, cancellation, recovery, and remote identity;
- runtime registry, retry policy, receipt reuse, and lab commands;
- local deterministic replay and post-publication cleanup invariants;
- Filen runner bounds, no-shell execution, timeout and credential rejection.

This strengthened validator found and removed a duplicate migration helper that delimiter-only validation could not
see.

## Deliberate limitations

- Cargo/rustc were unavailable, so no Rust compilation claim is made.
- Frontend dependencies were not installed, so no complete TypeScript build claim is made.
- pCloud and S3/R2 remain transport-neutral plans, not live executors.
- Keychain and Credential Manager backends remain absent.
- The local replacement path still needs target crash-injection around backup/publish boundaries.
- Filen process-tree termination needs platform-specific fixtures.
- A distributed provider side effect and SQLite receipt are not atomic; provider-specific deterministic addressing or
  idempotency is mandatory.
- Delivery is not yet exposed through Tauri commands or the React chrome.

## Next gate

Codex should not add new product features first. It should establish a green build, run the local delivery smoke test,
fix compiler/Clippy issues, and execute crash fixtures. Only then should it add Keychain/Credential Manager and live
pCloud/S3 transports.

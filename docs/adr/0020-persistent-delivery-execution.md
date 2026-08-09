# ADR 0020 — Delivery execution is receipt-driven and resumes the exact stage

## Status

Accepted for Delivery Runtime 0.6.

## Context

Geometry & Delivery 0.5 defined artifacts, destinations, provider capabilities, a persistent SQLite queue, and
provider-specific plans. It did not yet close the execution loop. Without a runtime, every future provider would have
to invent its own retry policy, cancellation semantics, crash recovery, progress reporting, and remote receipt
persistence.

The dangerous failure window is not only a network error. A provider may publish an object successfully and the
application may terminate before the resulting remote identity is persisted. Retrying blindly can create a duplicate,
overwrite an unrelated object, or lose the ability to revoke a public link.

## Decision

`atlas-delivery-runtime` owns delivery execution. Providers implement `ProviderExecutor`, while
`atlas-delivery-queue` remains the durable source of truth.

The runtime follows these rules:

1. claim one ready job through an immediate SQLite transaction;
2. execute only the stage persisted by the queue;
3. validate local artifacts before an unrecorded upload;
4. persist each `RemoteObject` immediately after the provider returns it;
5. skip an upload when a valid receipt for the same job and artifact already exists;
6. persist a public link before completing the job;
7. resume `Exporting`, `Uploading`, or `CreatingLink` exactly after retry or process recovery;
8. use bounded exponential retry and a monotonic retry counter;
9. treat cancellation as cooperative and terminal for the claimed job;
10. expose explicit link-revocation and remote-deletion operations that update SQLite only after the provider action;
11. never put provider secrets in queue records, progress events, or provider argument vectors.

A paused active stage re-enters the claimable queue as `RetryWait` with the original stage stored in `resume_state`.
This avoids leaving a resumed job in an active but unclaimable state.

Remote-object identity is scoped by `(job_id, artifact_id)`. A provider may legally return the same provider-level
remote ID for two different jobs; recording one must not reassign or delete the other.

For the local-folder executor, runtime `Rename` uses an artifact-UUID-derived file name. If a process terminates after
publication but before the receipt is stored, the retry verifies the existing file by size and BLAKE3 and returns the
same remote object instead of creating `capture (1)`, `capture (2)`, and so on.

## Consequences

- provider implementations remain small and do not own queue policy;
- crash recovery is deterministic at the stage level;
- persisted receipts prevent repeated work after most interruption points;
- local-folder runtime uploads are replay-stable under receipt loss;
- pCloud and S3/R2 transports must choose deterministic remote identities or provider-supported idempotency before
  they can implement `ProviderExecutor`;
- exactly-once publication cannot be claimed for a provider that offers neither deterministic addressing nor an
  idempotency token;
- the current runtime assumes a single logical delivery runner per queue. Multi-runner ownership leases are future
  work if Atlas ever executes delivery from several processes simultaneously.

## Non-goals

This ADR does not define HTTP transport, OAuth, SigV4, OS secret stores, background service installation, or provider
UI. It also does not claim that a remote side effect and the local SQLite receipt form one distributed transaction.

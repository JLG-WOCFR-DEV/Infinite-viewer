# ADR 0029 — Deferred file-type scheduling after catalogue reconciliation

- Status: accepted foundation; product wiring blocked
- Date: 2026-08-11
- Scope: optional local file-type detection after a completed library scan

## Decision

File-type inference must never run in `ScanSession::next_batch`, `apply_scan_batch`, catalogue transactions, React, or
the renderer loop. A post-scan scheduler receives only native requests that were already revalidated after catalogue
reconciliation. Admission is immediate and bounded; the initial product policy is one active inference and at most one
waiting request. Timeout, cancellation, saturation and detector errors remain explicit absences and are never cached.

`atlas-file-type-scheduler` supplies the platform-neutral foundation. Its cache is indexed by the stable location UUID,
exact file ID, byte size, native seconds and nanoseconds, claimed extension, and the complete detector descriptor. Only
successful detections are retained. Each submission receives a unique token; source invalidation removes its current
desire, while global invalidation advances an epoch. A late result therefore cannot re-enter the cache. The bounded
insertion-order queue avoids per-hit or per-insert linear scans on a 10,000-item corpus.

The scheduler returns advisory data only. It cannot modify the scanner snapshot, canonical media type, decoder choice,
rename plan, plan hash, journal, filename, or extension. Native paths remain private Rust capabilities and are absent
from results, errors and `Debug` output.

## Product-wiring blockers

The scheduler must remain disconnected from the desktop until all of these catalogue invariants exist:

1. `asset_locations` persists exact native modification seconds and nanoseconds. The current millisecond field cannot
   be padded with zeroes or treated as an exact fingerprint; legacy rows remain ineligible until rescanned.
2. Each root persists the UUID of its last completed authoritative scan. Publication from any older generation is
   rejected transactionally.
3. The derived cache is keyed by `location_id`, not `asset_id`, and publication revalidates root ownership, exact file
   fingerprint, native relative-path key, claimed extension, and detector descriptor. Hard links therefore keep
   separate extension assessments.

The future catalogue reader uses keyset pagination over cache misses with a maximum page size of 128. It releases every
SQLite transaction before inference. A newer completed scan, root removal, model change or shutdown cancels the prior
generation; the durable publication fence remains authoritative if cancellation arrives late.

## Evidence required before enabling

- migration and rollback tests from the current schema, including legacy nullable nanoseconds;
- same-size/same-millisecond replacement, nanosecond-only mutation, rename/extension change and hard-link tests;
- stale scan A result rejected after scan B completes;
- model/mode change becomes a miss; failures never become durable hits;
- 10,000 distinct-file cold and warm reports with p50/p95/p99/max, duration, RSS/CPU, queue high-water, SQLite timing,
  cache hit rate and cancellation latency on macOS and Windows;
- unchanged scan completion and viewport latency budgets.

# ADR 0026 — Recoverable batch rename semantics

- Status: accepted
- Date: 2026-08-11
- Scope: batch rename 0.1 on macOS and Windows

## Context

A filesystem rename and a SQLite transaction cannot form one atomic transaction. Platform APIs also differ in their
replacement, case, path and identity behavior. A naive call to `std::fs::rename` is unsafe for this product because it
may replace an existing destination. Text-normalized paths are equally unsafe: filesystem identity is not Unicode
display text, and case sensitivity may vary by volume or directory rather than only by operating system.

The product must preserve asset metadata through an intended rename, never overwrite a third-party file, recover after
a crash, and make Undo conditional on the filesystem still matching the operation that Infinite Viewer performed.

## Decision

### Scope and identity

Rename 0.1 changes regular-file leaf names inside their current parent directory. Directory moves, recursive directory
renames, cross-volume copy/delete, remote name generation and automatic extension correction are excluded.

- Every source, staging entry and destination is addressed by an exact `NativePathKey`; display text never establishes
  identity.
- `asset_id` and `location_id` remain persistent UUIDs. A platform file ID plus exact size and modification time fences
  each filesystem mutation, but is not a globally unique database identity.
- The final path component is opened without following a symlink or Windows reparse point. Directories, symlinks,
  reparse points and other special files are rejected in 0.1.
- The source snapshot is revalidated before staging and before publication. A changed, missing or ambiguous source
  blocks that entry; it is never guessed from its display name.

### Name validity and collision policy

Templates are parsed without I/O by `atlas-rename-core`. Literal braces use `{{` and `}}`; variable expressions use
`{identifier}` or `{identifier:format}`. Identifiers are canonical lowercase ASCII and format interpretation belongs to
the variable resolver. The parser is total and bounded to 4,096 input bytes, 256 parts, 32 identifier bytes and 128
format bytes. Control characters are rejected, while Unicode literals remain exact UTF-8 input.

The native preflight layer, not the parser, validates a rendered filename:

- NUL and native separators are rejected on every platform.
- Windows additionally rejects reserved device names, reserved characters, alternate-data-stream syntax, and names
  whose final component ends in a dot or space.
- Component length is queried or probed against the destination filesystem. It is not inferred from a universal
  `PATH_MAX`, `MAX_PATH`, normalization form or fixed character count.
- Case and Unicode collisions are decided by exact directory enumeration and the active filesystem behavior. The plan
  does not lowercase, normalize, or assume that every macOS or Windows volume has the same policy.
- Any destination occupied outside the confirmed source set blocks the plan. Publication is always no-clobber.

### Durable saga

The mutation protocol is:

1. parse and render a deterministic preview from a catalogue/filesystem snapshot;
2. revalidate all source identities and destination vacancies;
3. persist a `prepared` journal and its immutable plan hash;
4. move affected sources to private, unpredictable sibling staging names on the same volume;
5. publish staging entries to final names with a no-replace primitive;
6. commit path, FTS and cache-location changes in one catalogue transaction;
7. mark the operation `completed` and remove recoverable staging metadata.

Case-only renames, swaps and longer cycles always pass through sibling staging. The executor never emulates no-clobber
with a check followed by a replacing rename. Platform backends may use different native syscalls to uphold the same
contract. Network filesystems or providers that cannot prove identity and no-replace behavior are rejected in 0.1.

Each journal transition is monotonic and idempotent. Startup recovery inspects the exact source, staging and target
identity fences before choosing the next transition. Unknown or conflicting state becomes `needs_attention`; recovery
never overwrites, deletes or attaches metadata by inference.

Schema v11 persists operation checkpoints `prepared → staging → publishing → catalog_pending → completed` and the
corresponding per-entry checkpoints. A rollback has its own `rolling_back → rolled_back` path; cancellation is legal
only before staging. Database triggers mirror the Rust transition graph and reject every other jump. An unresolved
operation, including `needs_attention`, holds a partial unique lock on its durable root UUID so a second saga cannot
race its recovery. Display paths are not journal identities, and catalogue asset/location rows are deliberately not
foreign-key parents of recovery evidence: deleting catalogue data must not erase the proof needed to recover files.

### Cancellation and Undo

Cancellation before the first filesystem mutation is immediate. Once staging begins, cancellation means “stop after
the current durable checkpoint, then recover or roll back”; the UI must not claim that the whole batch was ACID.

Rollback before the catalogue commit is two-phase. First, every already-published file returns to its immutable private
staging name using the same identity fence and no-replace primitive. Only when all mutated entries are staged are the
original source names restored. This ordering handles chains, swaps and cycles without temporary replacement. Each
successful syscall and entry transition is checkpointed; startup resumes `rolling_back` after a lost response. A
third-party source occupant blocks restoration, remains untouched and fences the operation into `needs_attention`.

Undo is a new journaled operation, not a database rewind. It is offered only while every current destination still
matches the recorded post-operation identity. If a user or another process has replaced or modified a destination,
Undo fails closed and leaves all files untouched.

### Magika boundary

Magika is an optional, local file-type detector. It neither produces filenames nor runs inside the filesystem saga.
Its result can warn that a rendered extension disagrees with detected content before confirmation. A missing model,
timeout, low confidence or unsupported file never authorizes a rename and never changes the deterministic plan.

## Consequences

- The pure parser can ship and be tested before any mutation backend exists.
- Planning, collision detection, journaling, native execution, catalogue commit and recovery remain separate layers.
- macOS and Windows may use different native primitives; shared code owns only the observable safety contract.
- The first implementation deliberately prefers a blocked operation over a guessed recovery or silent overwrite.

## Required evidence

- Parser golden, malformed-input, byte-span, Unicode and complexity-limit tests.
- Native tests for no-clobber, case-only rename, swaps, cycles, reserved names, exact non-Unicode Unix names, Windows
  UTF-16 names, symlink/reparse rejection and source replacement with identical size/time.
- Fault injection before and after every journal transition, followed by restart and idempotent recovery.
- Undo rejection after third-party modification and successful Undo when all post-operation fences still match.
- Optimized 1,000+ entry reports with p50/p95/p99/max, cancellation latency, memory and machine identity on macOS and
  Windows at the same commit.

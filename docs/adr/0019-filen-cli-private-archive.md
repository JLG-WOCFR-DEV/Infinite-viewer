# ADR 0019 — Filen starts as a private archive provider through the official CLI

## Status

Accepted for Geometry & Delivery 0.5; execution boundary amended by Delivery Runtime 0.6.

## Context

Filen encrypts file contents and metadata on the client. Reimplementing its authentication, key derivation, upload
chunking, metadata encryption, and public-link protocol inside Atlas would create a large cryptographic maintenance
surface. The official Rust SDK is still evolving and introduces licensing constraints that must be reviewed before it
can be linked into a separately licensed desktop product.

The official Filen CLI already provides stateless upload, delete, JSON output, explicit config/auth-config paths, and
client-side encryption. Its public-link command remains an interactive management surface rather than a sufficiently
stable non-interactive contract for this milestone.

## Decision

`atlas-provider-filen-cli` produces command plans for the official CLI. Delivery Runtime 0.6 adds a separate
`FilenCliExecutor` and bounded `FilenCliRunner` in the same crate. The runner invokes the executable directly through
`std::process::Command`; it never spawns a shell.

The plan enforces the following rules:

- the executable path is absolute and selected explicitly;
- CLI version 0.2.7 or newer is required;
- `--skip-update` is always passed so a delivery job cannot replace its own executable;
- `--quiet` and `--json` are always passed for machine-oriented execution;
- authentication uses the CLI default profile or an explicit auth-config file;
- email, password, and two-factor credentials are never accepted as command arguments;
- only deterministic rename uploads are supported, using the artifact UUID;
- replacement and race-prone fail-if-exists behavior are rejected;
- delete uses the normal `rm` command and never passes `--no-trash`, so permanent deletion is not requested;
- public-link capabilities are deliberately disabled.

The runner executes the argument vector directly, validates and caches the CLI version, drains stdout and stderr
concurrently, retains bounded output, applies timeout and cancellation, and maps process failures into delivery retry
classes. Target fixtures must still validate process-tree termination and inherited pipes on macOS and Windows.

## Consequences

- Filen can archive HDR masters and editable projects without placing Filen credentials inside Atlas.
- This provider does not yet satisfy instant public sharing. pCloud and S3/R2 cover that workflow first.
- No dependency on the Filen Rust SDK or its license enters the main application.
- The CLI must be installed and authenticated by the user.
- Live CLI execution and deterministic fake-process fixtures remain mandatory on macOS and Windows before enabling
  this provider in UI.

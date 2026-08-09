# ADR 0021 — External provider tools run without a shell and within explicit bounds

## Status

Accepted for Delivery Runtime 0.6.

## Context

Filen performs client-side encryption and already provides an official CLI. Reimplementing authentication,
key derivation, encrypted metadata, chunk upload, and protocol changes inside Atlas would create a large security and
maintenance surface. Executing a CLI is safer only if the process boundary itself is constrained.

A naive `Command::new("sh").arg("-c")`, unbounded stdout capture, inherited stdin, or missing timeout can introduce
command injection, credential exposure, memory exhaustion, hidden interactivity, and permanently blocked delivery
jobs.

## Decision

`atlas-provider-filen-cli` includes a bounded direct process runner with these rules:

- the executable path must be absolute and belongs to a validated account configuration;
- arguments are passed as an array directly to `std::process::Command`; no shell is involved;
- stdin is null;
- stdout and stderr are drained concurrently so the child cannot block on full pipes;
- retained stdout and stderr have independent byte limits while excess bytes are still drained;
- every command has a timeout and a bounded polling interval;
- cancellation attempts to terminate and reap the child;
- the CLI version is probed and cached before provider work;
- self-update is disabled during jobs;
- raw email, password, and two-factor flags are rejected before spawn;
- non-zero exits are classified into retryable and fatal delivery failures;
- the provider advertises private encrypted archive only until a stable non-interactive public-link contract is
  proven.

## Consequences

- Filen can participate in the common delivery runtime without linking its evolving Rust SDK;
- credentials stay in the official CLI profile or auth-config rather than Atlas arguments;
- runaway output cannot grow memory without limit;
- timeouts and cancellation become visible delivery outcomes;
- live target validation is still mandatory because child process-tree termination differs between macOS and
  Windows, and descendants may inherit pipes;
- the current runner has not been compiled or executed in this environment.

## Follow-up requirements

Before UI activation, Codex must add deterministic fake-CLI fixtures for success, non-zero exit, timeout, cancellation,
large output, malformed version output, and a descendant process that inherits stdout/stderr. Windows should use a Job
Object and macOS should use a process-group strategy if tests show that killing only the direct child is insufficient.

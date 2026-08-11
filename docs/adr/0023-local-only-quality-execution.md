# ADR 0023 — Local-only quality execution

## Status

Accepted on 11 August 2026. This ADR amends ADR 0022 only for where and when gates run; the gates themselves remain
mandatory.

## Context

GitHub-hosted Actions consume account credits and were enabled without an explicit product-owner decision. Infinite
Viewer already owns the commands, fixtures and artifact contracts needed to execute the same checks on developer
machines. Native macOS and Windows behavior also needs evidence from those platforms rather than an indirect Linux
runner result.

## Decision

1. GitHub Actions is disabled at repository level. The repository contains no workflow YAML and no Dependabot update
   configuration.
2. Quality, browser E2E, native E2E and optimized performance gates run through the cross-platform local runner.
3. The supported profiles are `fast`, `quality`, `native`, `performance` and `full`. A profile fails on the first red
   gate; retries may gather evidence but never change a failure into a pass.
4. Native evidence is produced independently on macOS and Windows from the exact same Git commit. A result from one OS
   never proves the other.
5. Reports remain under `artifacts/`, are sanitized locally and are not uploaded automatically. A valid performance
   report still includes the git SHA, machine identity, profile, sample count and duration. A local-run manifest marks
   a dirty or unknown source revision as ineligible milestone evidence.
6. Dependency upgrades are initiated and reviewed manually. Offline policy checks remain in `quality` and `full`;
   vulnerability audits are added explicitly with `--with-dependency-audits` because they may contact registries.
7. Re-enabling any hosted automation requires an explicit product-owner decision covering cost, triggers, permissions
   and artifact retention.

## Consequences

- A push or pull request no longer proves quality by itself. The handoff records the exact local profile, commit, OS and
  artifact paths that passed.
- The complete release gate requires access to both a macOS machine and a Windows machine or VM.
- There is no scheduled soak or dependency-update bot. These tasks are run manually through the same versioned local
  commands.
- Removing hosted runners changes orchestration, not acceptance criteria: rustfmt, Clippy, Vitest, browser/native E2E,
  dependency policy and optimized benchmark JSON remain blocking.

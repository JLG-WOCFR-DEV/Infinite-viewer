# ADR 0018 — S3 and Cloudflare R2 remain transport-neutral protocol plans

## Status

Accepted for Geometry & Delivery 0.5.

## Context

Atlas and its future Capture sibling need a provider that can create direct image URLs, use a custom domain, and
archive SDR, HDR, and editable project artifacts. S3-compatible storage covers Cloudflare R2, AWS S3, MinIO,
Backblaze B2 S3, and similar services.

The current environment cannot compile or audit a network and cryptographic dependency stack. Embedding a partial
Signature Version 4 implementation before Cargo validation would create a security boundary that cannot be tested
here.

## Decision

`atlas-provider-s3` contains only validated, serializable protocol plans:

- provider and endpoint identity;
- credential references, never credential bytes;
- bucket and portable object-key validation;
- path-style and virtual-host request targets;
- deterministic rename keys based on the artifact UUID;
- `If-None-Match: *` plans for fail/no-clobber behavior;
- bounded presigned GET plans;
- direct custom-domain URLs only when explicitly configured;
- delete plans and HTTP error classification.

Cloudflare R2 uses its account-scoped S3 endpoint, path addressing, and the `auto` signing region. Presigned GET URLs
are always generated against the private S3 endpoint. A custom domain is used only for an explicitly permanent,
public direct URL; it is never substituted into a SigV4 plan.

The provider does not expose password-protected links or maximum-download counters because those are not native S3
capabilities. A permanent share request fails unless a public base URL has been configured. A private bucket instead
requires an explicit expiration and a presigned GET URL.

## Consequences

- React, SQLite, logs, and delivery JSON contain only `SecretReference` values.
- Rename is stable across retries and does not require a race-prone existence probe.
- A future transport crate can resolve secrets, compute SigV4, stream the file, and report progress without changing
  the delivery model.
- Upload and sharing are not yet network-functional in this milestone.
- Cargo compilation, cryptographic test vectors, clock-skew tests, and live R2/AWS integration remain mandatory before
  enabling this provider in the desktop application.

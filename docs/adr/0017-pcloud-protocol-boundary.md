# ADR 0017 — pCloud uses an allowlisted protocol plan before the HTTP transport

## Status

Accepted for the first native cloud provider.

## Decision

The pCloud crate prepares typed upload, public-link, link-revocation, and remote-delete plans without containing bearer-token bytes or owning an HTTP client.

The API hostname is accepted only when it exactly matches the hostname returned by the pCloud OAuth redirect and belongs to the official US/Europe allowlist:

- `api.pcloud.com`;
- `eapi.pcloud.com`.

The OAuth token remains an opaque `SecretReference`. The future HTTPS adapter will resolve it immediately before setting the `Authorization: Bearer` header and must never serialize or log the token.

The provider uses the official `uploadfile` behavior:

- `nopartial` is enabled;
- Rename maps to `renameifexists`;
- Replace accepts pCloud's revision-preserving overwrite behavior;
- Fail is rejected because a separate existence preflight would not provide atomic no-clobber semantics.

Public links use `getfilepublink` and never request short links by default. pCloud public links are treated as share pages, not durable direct-image hotlinks.

## Deferred work

- reqwest/rustls transport after the workspace compiles with Cargo;
- OAuth callback and code exchange;
- folder-path resolution and creation by folder ID;
- progress polling;
- integration tests against an explicitly configured test account;
- secure token revocation and disconnect workflow.

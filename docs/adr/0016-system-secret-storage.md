# ADR 0016 — Provider secrets remain outside React and SQLite

## Status

Accepted for the shared Atlas/Capture foundation.

## Decision

OAuth tokens, S3 credentials, provider API keys, encrypted-storage keys, and public-link passwords are represented in application state only by an opaque `SecretReference`.

The secret bytes are owned by a Rust `SecretStore` backend. React, Zustand, Tauri command payloads, the catalogue, the delivery queue, logs, crash reports, and exported project files must not contain those bytes.

The production backends will be:

- macOS Keychain;
- Windows Credential Manager;
- an explicit unavailable backend on unsupported or misconfigured systems.

`MemorySecretStore` exists only for deterministic tests. `UnavailableSecretStore` fails closed rather than falling back to a plaintext preferences file.

## Consequences

- Provider account records can be synchronized or backed up without containing credentials.
- Disconnecting an account deletes its referenced secrets separately from ordinary settings.
- Public-link passwords use references, not plaintext queue fields.
- Backend adapters must redact error context before logging.
- The current crate performs a best-effort overwrite before releasing an in-memory secret; the operating-system vault remains the durable security boundary.

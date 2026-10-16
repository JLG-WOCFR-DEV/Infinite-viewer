import {
  LIBRARY_COMMANDS,
  SourceScanSettingsSchema,
  SourceScanGrantSchema,
  SourceScanRequestSchema,
  SourceScanResultSchema,
  SourceScanStatesSchema,
  SourceScanCancellationSchema,
  ScanProgressSchema,
  type SourceScanDepth,
  type SourceScanRequest,
  type ScanProgress,
} from '@infinite-viewer/contracts';
import { Channel, invoke } from '@tauri-apps/api/core';
import { Effect, Schema, Either } from 'effect';

import { isE2EMode } from '../e2e-mode';

interface SourceScanE2EAdapter {
  readonly read: (rootId: string) => Promise<unknown>;
  readonly update: (rootId: string, depth: SourceScanDepth) => Promise<unknown>;
  readonly scan?: (request: SourceScanRequest, onProgress: (progress: unknown) => void) => Promise<unknown>;
}

let e2eAdapter: SourceScanE2EAdapter | null = null;

export function installSourceScanE2EAdapter(adapter: SourceScanE2EAdapter | null): void {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  ) {
    throw new Error('The source scan adapter is only available in an E2E build.');
  }
  e2eAdapter = adapter;
}

function hasTauriRuntime(): boolean {
  return typeof window !== 'undefined' && window.__TAURI_INTERNALS__ !== undefined;
}

export function readSourceScanSettings(rootId: string) {
  return Effect.gen(function* () {
    if (!hasTauriRuntime() && !e2eAdapter) return null;
    const payload = yield* Effect.tryPromise({
      try: () =>
        hasTauriRuntime()
          ? invoke<unknown>(LIBRARY_COMMANDS.readSourceScanSettings, { rootId })
          : e2eAdapter!.read(rootId),
      catch: (cause) => new Error('La portée d’analyse de ce dossier est indisponible.', { cause }),
    });
    const settings = yield* Schema.decodeUnknown(SourceScanSettingsSchema)(payload);
    if (settings.rootId.toLowerCase() !== rootId.toLowerCase()) {
      return yield* Effect.fail(new Error('La portée reçue concerne un autre dossier.'));
    }
    return settings;
  });
}

export function setSourceScanDepth(rootId: string, depth: SourceScanDepth) {
  return Effect.gen(function* () {
    const adapter = e2eAdapter;
    if (!hasTauriRuntime() && !adapter) {
      return yield* Effect.fail(new Error('L’analyse des dossiers nécessite l’application native.'));
    }
    const payload = yield* Effect.tryPromise({
      try: () =>
        hasTauriRuntime()
          ? invoke<unknown>(LIBRARY_COMMANDS.setSourceScanDepth, { rootId, depth })
          : adapter!.update(rootId, depth),
      catch: (cause) => new Error('La portée d’analyse n’a pas pu être enregistrée.', { cause }),
    });
    const grant = yield* Schema.decodeUnknown(SourceScanGrantSchema)(payload);
    if (grant.rootId.toLowerCase() !== rootId.toLowerCase() || grant.depth !== depth) {
      return yield* Effect.fail(new Error('La nouvelle analyse ne correspond pas au dossier demandé.'));
    }
    return grant;
  });
}

function nativeSourceCall<A, I>(command: string, args: Record<string, unknown>, schema: Schema.Schema<A, I>) {
  return Effect.gen(function* () {
    if (!hasTauriRuntime())
      return yield* Effect.fail(new Error('L’analyse des sources nécessite l’application native.'));
    const payload = yield* Effect.tryPromise({
      try: () => invoke<unknown>(command, args),
      catch: (cause) => new Error('La demande d’analyse des sources n’a pas pu aboutir.', { cause }),
    });
    return yield* Schema.decodeUnknown(schema)(payload);
  });
}

export function readSourceScans() {
  return nativeSourceCall(LIBRARY_COMMANDS.sourceScanSnapshot, {}, SourceScanStatesSchema);
}

export function cancelSourceScans(rootId: string) {
  return Effect.gen(function* () {
    const id = yield* Schema.decodeUnknown(Schema.UUID)(rootId);
    const result = yield* nativeSourceCall(
      LIBRARY_COMMANDS.cancelSourceScan,
      { rootId: id },
      SourceScanCancellationSchema,
    );
    if (result.rootId.toLowerCase() !== id.toLowerCase())
      return yield* Effect.fail(new Error('L’annulation reçue concerne une autre source.'));
    return result;
  });
}

export function scanSource(request: SourceScanRequest, onProgress: (progress: ScanProgress) => void) {
  return Effect.gen(function* () {
    const validated = yield* Schema.decodeUnknown(SourceScanRequestSchema)(request);
    const native = hasTauriRuntime();
    const adapter = e2eAdapter;
    if (!native && !adapter?.scan)
      return yield* Effect.fail(new Error('L’analyse des sources nécessite l’application native.'));
    let progressFailure: Error | null = null;
    let active = true;
    const receive = (payload: unknown) => {
      if (!active || progressFailure) return;
      const decoded = Schema.decodeUnknownEither(ScanProgressSchema)(payload);
      if (
        Either.isLeft(decoded) ||
        decoded.right.scanId.toLowerCase() !== validated.scanId.toLowerCase() ||
        decoded.right.rootId.toLowerCase() !== validated.rootId.toLowerCase()
      ) {
        progressFailure = new Error('La progression reçue ne correspond pas à la source demandée.');
        return;
      }
      onProgress(decoded.right);
    };
    const response = native
      ? nativeSourceCall(
          LIBRARY_COMMANDS.scanSource,
          { payload: validated, onProgress: new Channel(receive) },
          SourceScanResultSchema,
        )
      : Effect.tryPromise({
          try: () => adapter!.scan!(validated, receive),
          catch: (cause) => new Error('L’analyse simulée n’a pas pu aboutir.', { cause }),
        }).pipe(Effect.flatMap(Schema.decodeUnknown(SourceScanResultSchema)));
    const result = yield* response.pipe(
      Effect.ensuring(
        Effect.sync(() => {
          active = false;
        }),
      ),
    );
    if (progressFailure) return yield* Effect.fail(progressFailure);
    if (
      result.result.rootId.toLowerCase() !== validated.rootId.toLowerCase() ||
      result.result.scanId.toLowerCase() !== validated.scanId.toLowerCase()
    ) {
      return yield* Effect.fail(new Error('Le résultat reçu concerne une autre analyse.'));
    }
    return result;
  });
}

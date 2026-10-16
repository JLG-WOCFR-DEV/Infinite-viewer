import type { SourceQueryWorkspace } from './source-query-workspace';
import { isE2EMode } from './e2e-mode';
import {
  disposeSourceQueryResumeBarrier,
  withSourceQueryResumeBarrier,
} from './source-query-resume-e2e-barrier';

interface TraceChrome {
  readonly readLayout: () => string;
  readonly subscribe: (listener: () => void) => () => void;
}

// [DEBUG-iv-source-resume] Bounded E2E-only trace until the restart failure is explained.
// Keep catalogue identities, paths and raw errors out of diagnostic artifacts.
interface SourceQueryTraceState {
  readonly intent: string;
  readonly opening: boolean;
  readonly loading: boolean;
  readonly requested: boolean;
  readonly error: 'resume-revision-changed' | 'present' | null;
  readonly revision: number | null;
  readonly offset: number | null;
  readonly residentCount: number;
  readonly total: number | null;
  readonly selectedCount: number;
  readonly activeIndex: number | null;
  readonly hasActive: boolean;
  readonly layout: string;
}
interface SourceQueryTraceEntry extends SourceQueryTraceState {
  readonly sequence: number;
  readonly elapsedMs: number;
  readonly event: string;
  readonly result?: boolean;
  readonly requestedOffset?: number;
  readonly requestedLimit?: number;
}
let trace: SourceQueryTraceEntry[] = [];
let traceSequence = 0;

export function sourceQueryResumeTraceForE2E(): ReadonlyArray<SourceQueryTraceEntry> {
  return [...trace];
}

function traceRestoration(workspace: SourceQueryWorkspace, chrome?: TraceChrome): () => void {
  trace = [];
  traceSequence = 0;
  const started = performance.now();
  let previousState = '';
  let disposed = false;
  const record = (
    event: string,
    detail: {
      readonly result?: boolean;
      readonly requestedOffset?: number;
      readonly requestedLimit?: number;
    } = {},
  ) => {
    if (disposed) return;
    const snapshot = workspace.getSnapshot();
    const state: SourceQueryTraceState = {
      intent: workspace.getRenameIntentKey(),
      opening: snapshot.opening,
      loading: snapshot.session.loading,
      requested: snapshot.requested,
      error:
        snapshot.error === 'La sélection a changé pendant la reprise.'
          ? 'resume-revision-changed'
          : snapshot.error
            ? 'present'
            : null,
      revision: snapshot.page?.revision ?? null,
      offset: snapshot.page?.offset ?? null,
      residentCount: snapshot.assets.length,
      total: snapshot.page?.total ?? null,
      selectedCount: snapshot.selection.selectedLocationKeys.length,
      activeIndex:
        snapshot.assets.find((asset) => asset.displayItemId === snapshot.selection.selectedLocationKey)
          ?.layoutIndex ?? null,
      hasActive: snapshot.selection.selectedLocationKey !== null,
      layout: chrome?.readLayout() ?? 'unobserved',
    };
    const serialized = JSON.stringify(state);
    if (event === 'state' && previousState === serialized) return;
    previousState = serialized;
    trace.push({
      ...state,
      ...detail,
      event,
      sequence: ++traceSequence,
      elapsedMs: performance.now() - started,
    });
    if (trace.length > 128) trace.shift();
  };
  function observe<Args extends unknown[], Result>(
    name: string,
    run: (...args: Args) => Promise<Result>,
    detail: (...args: Args) => {
      readonly requestedOffset?: number;
      readonly requestedLimit?: number;
    } = () => ({}),
  ): (...args: Args) => Promise<Result> {
    return (...args) => {
      record(`${name}:start`, detail(...args));
      const pending = run(...args);
      void pending.then(
        (result) => record(`${name}:complete`, typeof result === 'boolean' ? { result } : {}),
        () => record(`${name}:rejected`),
      );
      return pending;
    };
  }
  const original = {
    resume: workspace.resume.bind(workspace),
    refresh: workspace.refresh.bind(workspace),
    load: workspace.load.bind(workspace),
    setView: workspace.setView.bind(workspace),
  };
  workspace.resume = observe('resume', (bookmark: Parameters<typeof original.resume>[0]) =>
    withSourceQueryResumeBarrier(() => original.resume(bookmark)),
  );
  workspace.refresh = observe('refresh', original.refresh);
  workspace.load = observe('load', original.load, (request) => ({
    requestedOffset: request.offset,
    requestedLimit: request.limit,
  }));
  workspace.setView = observe('set-view', original.setView);
  const stopWorkspace = workspace.subscribe(() => record('state'));
  const stopChrome = chrome?.subscribe(() => record('state'));
  record('registered');
  return () => {
    record('unregistered');
    disposed = true;
    disposeSourceQueryResumeBarrier();
    stopWorkspace();
    stopChrome?.();
    Object.assign(workspace, original);
  };
}

let current: SourceQueryWorkspace | null = null;
export function registerSourceQueryForE2E(
  workspace: SourceQueryWorkspace,
  chrome?: TraceChrome,
): (() => void) | undefined {
  if (
    !isE2EMode(
      import.meta.env.MODE,
      import.meta.env['VITE_INFINITE_VIEWER_E2E'],
      import.meta.env['VITE_ATLAS_E2E'],
    )
  )
    return undefined;
  current = workspace;
  const stopTrace = traceRestoration(workspace, chrome);
  return () => {
    stopTrace();
    if (current === workspace) current = null;
  };
}
export function sourceQueryForE2E(): SourceQueryWorkspace | null {
  return current?.getSnapshot().requested ? current : null;
}

import type {
  ChosenSource,
  ScanFolderResult,
  ScanProgress,
  SourceFolderBatch,
  SourceRemoval,
  SourceScanGrant,
  SourceFolderIntake,
} from '@infinite-viewer/contracts';

export interface SourceManagementPorts {
  readonly list: () => Promise<ReadonlyArray<ChosenSource>>;
  readonly choose: () => Promise<SourceFolderIntake | null>;
  readonly prepare: (batchGrantId: string) => Promise<SourceFolderBatch>;
  readonly discard: (grantId: string) => Promise<boolean>;
  readonly remove: (rootId: string) => Promise<SourceRemoval>;
  readonly scan: (
    grant: SourceScanGrant,
    progress: (progress: ScanProgress) => void,
    signal: AbortSignal,
  ) => Promise<ScanFolderResult>;
}

export interface SourceScanActivity {
  readonly rootId: string;
  readonly state: 'queued' | 'scanning' | 'ready' | 'error' | 'cancelled';
  readonly progress: ScanProgress | null;
  readonly error: string | null;
}

export interface SourceManagementSnapshot {
  readonly sources: ReadonlyArray<ChosenSource>;
  readonly loading: boolean;
  readonly stage: 'idle' | 'choosing' | 'preparing' | 'scanning';
  readonly removingRootId: string | null;
  readonly scans: ReadonlyArray<SourceScanActivity>;
  readonly error: string | null;
}

/** Native source metadata has an external owner; Zustand remains a chrome/selection store. */
export class SourceManagement {
  private listGeneration = 0;
  private operationGeneration = 0;
  private removeGeneration = 0;
  private readonly listeners = new Set<() => void>();
  private readonly running = new Map<string, AbortController>();
  private snapshot: SourceManagementSnapshot = {
    sources: [],
    loading: false,
    stage: 'idle',
    removingRootId: null,
    scans: [],
    error: null,
  };

  constructor(private readonly ports: SourceManagementPorts) {}
  readonly getSnapshot = (): SourceManagementSnapshot => this.snapshot;
  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  async refresh(): Promise<void> {
    const generation = ++this.listGeneration;
    this.publish({ ...this.snapshot, loading: true, error: null });
    try {
      const sources = await this.ports.list();
      if (generation === this.listGeneration) this.publish({ ...this.snapshot, sources, loading: false });
    } catch (cause: unknown) {
      if (generation === this.listGeneration)
        this.publish({ ...this.snapshot, loading: false, error: message(cause) });
    }
  }

  async add(
    onComplete: (result: ScanFolderResult) => Promise<void>,
    onPrepared?: (batch: SourceFolderBatch, intake: SourceFolderIntake) => void,
  ): Promise<ReadonlyArray<string>> {
    return this.admit(this.ports.choose, onComplete, onPrepared);
  }

  async ingest(
    intake: SourceFolderIntake,
    onComplete: (result: ScanFolderResult) => Promise<void>,
    onPrepared?: (batch: SourceFolderBatch, intake: SourceFolderIntake) => void,
  ): Promise<ReadonlyArray<string>> {
    if (this.snapshot.stage !== 'idle' || this.snapshot.removingRootId !== null) {
      await this.ports.discard(intake.batchGrantId);
      this.reportError(new Error('Un ajout de dossiers est déjà en cours.'));
      return [];
    }
    return this.admit(async () => intake, onComplete, onPrepared);
  }

  private async admit(
    choose: SourceManagementPorts['choose'],
    onComplete: (result: ScanFolderResult) => Promise<void>,
    onPrepared?: (batch: SourceFolderBatch, intake: SourceFolderIntake) => void,
  ): Promise<ReadonlyArray<string>> {
    if (this.snapshot.stage !== 'idle' || this.snapshot.removingRootId !== null) return [];
    const operation = ++this.operationGeneration;
    let grants: ReadonlyArray<SourceScanGrant> = [];
    let batchId: string | null = null;
    const completed = new Set<string>();
    this.listGeneration += 1;
    this.publish({ ...this.snapshot, stage: 'choosing', loading: false, error: null });
    try {
      const intake = await choose();
      if (intake === null) return [];
      batchId = intake.batchGrantId;
      if (operation !== this.operationGeneration) return [];
      this.publish({ ...this.snapshot, stage: 'preparing' });
      const batch = await this.ports.prepare(batchId);
      grants = batch.scanGrants;
      if (operation !== this.operationGeneration) return [];
      this.listGeneration += 1;
      this.publish({
        ...this.snapshot,
        sources: batch.chosenSources,
        loading: false,
        error: null,
        stage: 'scanning',
        scans: batch.scanGrants.map(({ rootId }) => ({
          rootId,
          state: 'queued',
          progress: null,
          error: null,
        })),
      });
      onPrepared?.(batch, intake);
      let next = 0;
      const worker = async () => {
        while (operation === this.operationGeneration) {
          const grant = batch.scanGrants[next++];
          if (!grant) return;
          if (!this.hasSource(grant.rootId)) continue;
          const abort = new AbortController();
          this.running.set(grant.rootId.toLowerCase(), abort);
          this.activity(grant.rootId, { state: 'scanning' });
          try {
            // oxlint-disable-next-line eslint/no-await-in-loop -- Two workers bound admission; roots retain independent cancellation.
            const result = await this.ports.scan(
              grant,
              (progress) => {
                if (
                  operation === this.operationGeneration &&
                  this.hasSource(grant.rootId) &&
                  !abort.signal.aborted
                )
                  this.activity(grant.rootId, { progress });
              },
              abort.signal,
            );
            if (
              operation !== this.operationGeneration ||
              abort.signal.aborted ||
              !this.hasSource(grant.rootId)
            )
              continue;
            if (result.rootId.toLowerCase() !== grant.rootId.toLowerCase())
              throw new Error('Le résultat concerne un autre dossier.');
            // oxlint-disable-next-line eslint/no-await-in-loop -- Completion reconciles only this source before the worker takes another grant.
            await onComplete(result);
            if (operation === this.operationGeneration && this.hasSource(grant.rootId)) {
              completed.add(grant.rootId);
              this.activity(grant.rootId, { state: 'ready' });
            }
          } catch (cause: unknown) {
            if (operation === this.operationGeneration)
              this.activity(grant.rootId, {
                state: abort.signal.aborted ? 'cancelled' : 'error',
                error: abort.signal.aborted ? null : message(cause),
              });
          } finally {
            if (this.running.get(grant.rootId.toLowerCase()) === abort)
              this.running.delete(grant.rootId.toLowerCase());
          }
        }
      };
      await Promise.all([worker(), worker()]);
    } catch (cause: unknown) {
      if (operation === this.operationGeneration) this.publish({ ...this.snapshot, error: message(cause) });
    } finally {
      try {
        await this.discardGrants(grants);
        if (batchId !== null) await this.ports.discard(batchId);
      } catch (cause: unknown) {
        if (operation === this.operationGeneration) this.publish({ ...this.snapshot, error: message(cause) });
      }
      if (operation === this.operationGeneration) this.publish({ ...this.snapshot, stage: 'idle' });
    }
    return operation === this.operationGeneration
      ? grants
          .filter((grant) => completed.has(grant.rootId) && this.hasSource(grant.rootId))
          .map((grant) => grant.rootId)
      : [];
  }

  async remove(rootId: string, onRemoved: (rootId: string) => Promise<void>): Promise<void> {
    if (
      this.snapshot.removingRootId !== null ||
      this.snapshot.stage === 'choosing' ||
      this.snapshot.stage === 'preparing'
    )
      return;
    this.listGeneration += 1;
    const removal = ++this.removeGeneration;
    this.publish({ ...this.snapshot, removingRootId: rootId, loading: false, error: null });
    try {
      const result = await this.ports.remove(rootId);
      if (removal !== this.removeGeneration) return;
      this.listGeneration += 1;
      this.running.get(rootId.toLowerCase())?.abort();
      this.publish({ ...this.snapshot, sources: result.chosenSources, loading: false, error: null });
      this.activity(rootId, { state: 'cancelled', progress: null, error: null });
      await onRemoved(rootId);
    } catch (cause: unknown) {
      if (removal === this.removeGeneration) this.publish({ ...this.snapshot, error: message(cause) });
    } finally {
      if (removal === this.removeGeneration) this.publish({ ...this.snapshot, removingRootId: null });
    }
  }

  reportError(cause: unknown): void {
    this.publish({ ...this.snapshot, error: message(cause) });
  }

  stop(): void {
    this.listGeneration += 1;
    this.operationGeneration += 1;
    this.removeGeneration += 1;
    for (const abort of this.running.values()) abort.abort();
    this.running.clear();
    this.publish({
      ...this.snapshot,
      stage: 'idle',
      loading: false,
      removingRootId: null,
      scans: this.snapshot.scans.map((scan) =>
        scan.state === 'queued' || scan.state === 'scanning'
          ? { ...scan, state: 'cancelled', progress: null }
          : scan,
      ),
    });
  }

  private hasSource(rootId: string): boolean {
    return this.snapshot.sources.some((source) => source.rootId.toLowerCase() === rootId.toLowerCase());
  }
  private async discardGrants(grants: ReadonlyArray<SourceScanGrant>): Promise<void> {
    await Promise.all(grants.map(({ folderGrantId }) => this.ports.discard(folderGrantId)));
  }
  private activity(rootId: string, update: Partial<Omit<SourceScanActivity, 'rootId'>>): void {
    this.publish({
      ...this.snapshot,
      scans: this.snapshot.scans.map((scan) =>
        scan.rootId.toLowerCase() === rootId.toLowerCase() ? { ...scan, ...update } : scan,
      ),
    });
  }
  private publish(snapshot: SourceManagementSnapshot): void {
    this.snapshot = snapshot;
    for (const listener of this.listeners) listener();
  }
}

function message(cause: unknown): string {
  return cause instanceof Error ? cause.message : String(cause);
}

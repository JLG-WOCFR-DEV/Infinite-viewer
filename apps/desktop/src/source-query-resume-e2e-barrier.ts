// One-shot native-response barrier for the restart regression; excluded from production builds.
const ARM_KEY = 'infinite-viewer.e2e.source-query-resume-barrier';
export const RESUME_BARRIER_TIMEOUT_MS = 15_000;
type Stage = 'idle' | 'armed' | 'resolving' | 'waiting' | 'released' | 'expired' | 'cancelled';
interface Gate {
  claimed: boolean;
  release: (() => void) | null;
  timer: ReturnType<typeof setTimeout> | null;
}
type BarrierStorage = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

/** Holds one real response, never replaces its contents or the product bookmark. */
export class SourceQueryResumeBarrier {
  private active: Gate | null = null;
  private stage: Stage = 'idle';

  constructor(private readonly storage: BarrierStorage) {}

  arm(): void {
    this.storage.setItem(ARM_KEY, 'selection-response');
    if (!this.active) this.stage = 'armed';
  }

  readonly snapshot = (): { readonly stage: Stage } => ({ stage: this.stage });

  async resume<T>(run: () => Promise<T>): Promise<T> {
    const armed = this.storage.getItem(ARM_KEY) === 'selection-response';
    this.dispose();
    if (!armed) return run();
    this.storage.removeItem(ARM_KEY);
    const gate: Gate = { claimed: false, release: null, timer: null };
    this.active = gate;
    this.stage = 'resolving';
    try {
      return await run();
    } finally {
      if (this.active === gate) {
        if (this.stage === 'resolving' || this.stage === 'waiting') this.finish(gate, 'cancelled');
        this.active = null;
      }
    }
  }

  async selection<T>(run: () => Promise<T>): Promise<T> {
    const gate = this.active;
    if (!gate || gate.claimed) return run();
    gate.claimed = true;
    const result = await run();
    if (this.active !== gate) return result;
    this.stage = 'waiting';
    await new Promise<void>((resolve) => {
      gate.release = resolve;
      gate.timer = setTimeout(() => {
        if (this.active === gate) this.finish(gate, 'expired');
      }, RESUME_BARRIER_TIMEOUT_MS);
    });
    return result;
  }

  release(): boolean {
    if (!this.active || this.stage !== 'waiting') return false;
    this.finish(this.active, 'released');
    return true;
  }

  dispose(): void {
    if (!this.active) return;
    this.finish(this.active, 'cancelled');
    this.active = null;
  }

  private finish(gate: Gate, stage: Stage): void {
    this.stage = stage;
    if (gate.timer !== null) clearTimeout(gate.timer);
    gate.timer = null;
    gate.release?.();
    gate.release = null;
  }
}

let runtime: SourceQueryResumeBarrier | undefined;
const barrier = () => (runtime ??= new SourceQueryResumeBarrier(window.localStorage));
export const armSourceQueryResumeBarrier = (): void => barrier().arm();
export const getSourceQueryResumeBarrier = (): { readonly stage: Stage } =>
  runtime?.snapshot() ?? { stage: 'idle' };
export const releaseSourceQueryResumeBarrier = (): boolean => runtime?.release() ?? false;
export const disposeSourceQueryResumeBarrier = (): void => runtime?.dispose();
export const withSourceQueryResumeBarrier = <T>(run: () => Promise<T>): Promise<T> =>
  typeof window === 'undefined' ? run() : barrier().resume(run);
export const holdSourceQuerySelectionForE2E = <T>(run: () => Promise<T>): Promise<T> =>
  runtime?.selection(run) ?? run();

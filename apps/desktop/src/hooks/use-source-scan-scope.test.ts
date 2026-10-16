import { describe, expect, it, vi } from 'vitest';

import { changeSourceScanScope, type ChangeSourceScanAttempt } from './use-source-scan-scope';

const ROOT = '00000000-0000-4000-8000-000000000001';
const GRANT = '00000000-0000-4000-8000-000000000003';

function attempt(overrides: Partial<ChangeSourceScanAttempt> = {}): ChangeSourceScanAttempt {
  return {
    rootId: ROOT,
    depth: 'recursive',
    isBlocked: () => false,
    isCurrent: () => true,
    canRescan: () => true,
    save: vi.fn<ChangeSourceScanAttempt['save']>(async () => ({
      rootId: ROOT,
      depth: 'recursive',
      folderGrantId: GRANT,
    })),
    rescan: vi.fn<ChangeSourceScanAttempt['rescan']>(async () => undefined),
    onStart: vi.fn<ChangeSourceScanAttempt['onStart']>(),
    onSaved: vi.fn<ChangeSourceScanAttempt['onSaved']>(),
    onError: vi.fn<ChangeSourceScanAttempt['onError']>(),
    onFinish: vi.fn<ChangeSourceScanAttempt['onFinish']>(),
    ...overrides,
  };
}

describe('source scope change ownership', () => {
  it('saves the source preference before forwarding its grant to the shared scan owner', async () => {
    const value = attempt();
    await changeSourceScanScope(value);
    expect(value.onSaved).toHaveBeenCalledWith({ rootId: ROOT, depth: 'recursive' });
    expect(value.rescan).toHaveBeenCalledWith(GRANT);
    expect(value.onError).not.toHaveBeenCalled();
    expect(value.onFinish).toHaveBeenCalledExactlyOnceWith();
  });

  it('does not write or scan while another operation owns the library', async () => {
    const value = attempt({ isBlocked: () => true });
    await changeSourceScanScope(value);
    expect(value.save).not.toHaveBeenCalled();
    expect(value.onStart).not.toHaveBeenCalled();
  });

  it('does not restore a superseded source when its asynchronous save finishes', async () => {
    const value = attempt({ isCurrent: () => false });
    await changeSourceScanScope(value);
    expect(value.rescan).not.toHaveBeenCalled();
    expect(value.onSaved).not.toHaveBeenCalled();
    expect(value.onFinish).not.toHaveBeenCalled();
  });

  it('keeps the saved preference but does not cancel an intervening folder scan', async () => {
    const value = attempt({ canRescan: () => false });
    await changeSourceScanScope(value);
    expect(value.onSaved).toHaveBeenCalled();
    expect(value.rescan).not.toHaveBeenCalled();
  });

  it('reports write failures without starting a scan', async () => {
    const value = attempt({
      save: async () => {
        throw new Error('source unavailable');
      },
    });
    await changeSourceScanScope(value);
    expect(value.onError).toHaveBeenCalledWith('source unavailable');
    expect(value.rescan).not.toHaveBeenCalled();
    expect(value.onFinish).toHaveBeenCalled();
  });
});

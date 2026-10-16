import { rm } from 'node:fs/promises';

const failureMessage = (error: unknown): string => (error instanceof Error ? error.message : String(error));

/** Keep both failures visible to reporters that print only the outer error message. */
export async function withRenameFixtureCleanup(
  scenario: () => Promise<void>,
  cleanup: () => Promise<void>,
): Promise<void> {
  let outcome: { error: unknown } | undefined;
  try {
    await scenario();
  } catch (error) {
    outcome = { error };
  }
  let cleanupOutcome: { error: unknown } | undefined;
  try {
    await cleanup();
  } catch (error) {
    cleanupOutcome = { error };
  }
  if (cleanupOutcome) {
    const { error } = cleanupOutcome;
    if (outcome) {
      throw new AggregateError(
        [outcome.error, error],
        `Scenario failed: ${failureMessage(outcome.error)}\nCleanup also failed: ${failureMessage(error)}`,
        { cause: outcome.error },
      );
    }
    throw error;
  }
  if (outcome) throw outcome.error;
}

/** Failed native cleanup retains the private fixture for recovery instead of deleting live inputs. */
export async function cleanupRenameFixture(
  sourceIds: ReadonlyArray<string>,
  directory: string,
): Promise<void> {
  const errors: unknown[] = [];
  for (const sourceId of sourceIds) {
    try {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Native mutations share one SQLite catalogue; finish each source before starting the next.
      await browser.tauri.execute(async ({ core }, rootId) => {
        await core.invoke('library_e2e_stop_source_watch', { rootId });
        await core.invoke('library_remove_chosen_source', { rootId });
      }, sourceId);
    } catch (error) {
      errors.push(error);
    }
  }
  if (errors.length) {
    throw new AggregateError(
      errors,
      `Native rename fixture cleanup failed; fixture retained: ${errors.map(failureMessage).join('; ')}`,
      { cause: errors[0] },
    );
  }
  await rm(directory, { recursive: true, force: true });
}

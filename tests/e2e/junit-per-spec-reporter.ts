import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import JunitReporter from '@wdio/junit-reporter';
import type { RunnerStats } from '@wdio/reporter';

import { junitArtifactFileName } from './browser-e2e-support.mjs';

function buildJunitXml(reporter: JunitReporter, runner: RunnerStats): string {
  const build = Reflect.get(reporter, '_buildJunitXml');
  if (typeof build !== 'function') {
    throw new TypeError('JUnit reporter is missing XML builder');
  }
  const xml = Reflect.apply(build, reporter, [runner]);
  if (typeof xml !== 'string') {
    throw new TypeError('JUnit reporter produced a non-string report');
  }
  return xml;
}

export default class PerSpecJunitReporter extends JunitReporter {
  constructor(options: ConstructorParameters<typeof JunitReporter>[0]) {
    super({
      ...options,
      stdout: true,
      writeStream: { write: () => true },
    });
  }

  override onRunnerEnd(runner: RunnerStats): void {
    const xml = buildJunitXml(this, runner);
    const specPath = runner.specs[0] ?? 'unknown-spec';
    const outputDir = this.options.outputDir ?? '.';
    mkdirSync(outputDir, { recursive: true });
    writeFileSync(join(outputDir, junitArtifactFileName(specPath, runner.cid)), xml, 'utf8');
  }
}

import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { resolve } from 'node:path';
import { stripVTControlCharacters } from 'node:util';

import { productionBuildPlan, runProductionBuildSteps } from './production-build-policy.mjs';

const root = resolve(import.meta.dirname, '..');

function git(args) {
  const result = spawnSync('git', args, { cwd: root, encoding: 'utf8' });
  if (result.error || result.signal || result.status !== 0)
    throw new Error('Production Git provenance is unavailable.');
  return result.stdout.trim();
}

function cleanSource() {
  if (git(['status', '--porcelain', '--untracked-files=all']))
    throw new Error('Production build requires a clean Git worktree.');
  return git(['rev-parse', 'HEAD']);
}

function clean(text) {
  return stripVTControlCharacters(text)
    .replaceAll(root, '<workspace>')
    .replaceAll(homedir(), '<home>')
    .replaceAll(/(?:\/private)?\/var\/folders\/[^\s"'<>]+/gu, '<temporary>');
}

try {
  const plan = productionBuildPlan(root, process.argv.slice(2), process.env);
  const sourceGitSha = cleanSource();
  const startedAt = new Date().toISOString();
  const artifactRoot = resolve(root, 'artifacts/production-build');
  mkdirSync(artifactRoot, { recursive: true });
  const directory = mkdtempSync(resolve(artifactRoot, `${startedAt.replaceAll(/[:.]/gu, '-')}-`));
  const report = {
    sourceGitSha,
    startedAt,
    target: plan.target,
    artifactKind: 'unbundled-production-executables',
    passed: false,
    steps: [],
  };
  const save = () =>
    writeFileSync(resolve(directory, 'summary.json'), `${JSON.stringify(report, null, 2)}\n`);
  save();
  try {
    runProductionBuildSteps(plan, (step, environment) => {
      const started = performance.now();
      const result = spawnSync(step.command, step.args, {
        cwd: root,
        env: environment,
        encoding: 'utf8',
        maxBuffer: 32 * 1024 * 1024,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
      writeFileSync(
        resolve(directory, `${step.name}.log`),
        clean(`${result.stdout ?? ''}${result.stderr ?? ''}`),
      );
      report.steps.push({
        name: step.name,
        exitCode: result.status,
        signal: result.signal,
        launchError: Boolean(result.error),
        durationMs: performance.now() - started,
      });
      save();
      console.log(
        `Production ${step.name}: ${result.status === 0 && !result.signal && !result.error ? 'passed' : 'failed'}`,
      );
      return result;
    });
    if (cleanSource() !== sourceGitSha) throw new Error('Production source changed during the build.');
    report.sourceUnchanged = true;
    report.passed = true;
  } finally {
    report.completedAt = new Date().toISOString();
    save();
  }
  console.log(`Production evidence: ${directory.replace(root, '.')}/summary.json`);
} catch (error) {
  console.error(error instanceof Error ? clean(error.message) : 'Production build failed.');
  process.exitCode = 1;
}

import { mkdir, readFile, readdir, stat, writeFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';

import { summarizeWprEnergy } from '../wpr-energy-observation.mjs';

const MAXIMUM_CSV_FILES = 32;
const MAXIMUM_CSV_BYTES = 64 * 1024 * 1024;
const options = parseArguments(process.argv.slice(2));
const csvDirectory = resolve(requiredOption(options, 'csv-directory'));
const processSnapshotPath = resolve(requiredOption(options, 'process-snapshot'));
const benchmarkPath = resolve(requiredOption(options, 'benchmark'));
const outputPath = resolve(requiredOption(options, 'output'));
const machine = requiredOption(options, 'machine').trim();
const gitSha = requiredOption(options, 'git-sha').trim();
const recorderVersion = requiredOption(options, 'recorder-version').trim();
const recordingProfile = requiredOption(options, 'recording-profile').trim();
const recordingInstance = requiredOption(options, 'recording-instance').trim();
const traceStartedUnixMs = Number(requiredOption(options, 'trace-started-unix-ms'));

if (!/^[0-9a-f]{40}$/u.test(gitSha))
  throw new TypeError('WPR energy report requires a full lowercase git SHA.');
if (!machine) throw new TypeError('WPR energy report requires a controlled machine identity.');
if (!/^[A-Za-z0-9.() -]{1,128}$/u.test(recorderVersion))
  throw new TypeError('WPR energy report requires a sanitized recorder version.');
if (!/^[A-Za-z0-9.-]{1,128}$/u.test(recordingProfile))
  throw new TypeError('WPR energy report requires a sanitized recording profile.');
if (!/^[A-Za-z0-9.-]{1,128}$/u.test(recordingInstance))
  throw new TypeError('WPR energy report requires a sanitized recording instance.');
if (!Number.isFinite(traceStartedUnixMs)) throw new TypeError('WPR energy trace start is invalid.');

const [csvDocuments, targetProcessIds, benchmark] = await Promise.all([
  readBoundedCsvDocuments(csvDirectory),
  readProcessSnapshot(processSnapshotPath),
  readJson(benchmarkPath),
]);
const scenario = benchmark.scenarios?.find((candidate) => candidate?.name === 'native-pan-zoom-60s');
const phases = scenario?.details?.energyObservationWindows;
if (!scenario || !phases)
  throw new TypeError('Benchmark report does not expose WPR energy observation windows.');

const summary = summarizeWprEnergy({ csvDocuments, targetProcessIds, traceStartedUnixMs, phases });
const benchmarkEligible =
  benchmark.gitSha === gitSha &&
  benchmark.machine === machine &&
  benchmark.evidenceValid === true &&
  benchmark.passed === true;
const energyGateClosed = benchmarkEligible && summary.energyGateClosed;
const limitations = [];
if (!benchmarkEligible) limitations.push('benchmark evidence is not eligible for this SHA and machine');
if (!summary.process.attributionAvailable) limitations.push('process-tree energy attribution is unavailable');
if (!summary.system.measurementAvailable) limitations.push('system energy measurement is unavailable');

const report = {
  schemaVersion: 1,
  profile: 'windows-wpr-process-system-energy',
  machine,
  gitSha,
  generatedAtUnixMs: Date.now(),
  benchmark: {
    profile: benchmark.profile,
    scenario: scenario.name,
    sampleCount: scenario.sampleCount,
    measuredDurationMs: scenario.measuredDurationMs,
    passed: benchmark.passed,
    evidenceValid: benchmark.evidenceValid,
  },
  trace: {
    profile: recordingProfile,
    instanceName: recordingInstance,
    recorderVersion,
    startedUnixMs: traceStartedUnixMs,
    csvDocumentCount: csvDocuments.length,
    rawTraceRetained: false,
  },
  providerEventCounts: summary.providerEventCounts,
  process: summary.process,
  system: summary.system,
  energyGateClosed,
  limitations,
};

await mkdir(dirname(outputPath), { recursive: true });
await writeFile(outputPath, `${JSON.stringify(report, null, 2)}\n`, 'utf8');
console.log(`WPR energy report written: gate=${energyGateClosed ? 'closed' : 'open'}`);

async function readBoundedCsvDocuments(directory) {
  const entries = (await readdir(directory, { withFileTypes: true }))
    .filter((entry) => entry.isFile() && entry.name.toLowerCase().endsWith('.csv'))
    .toSorted((left, right) => left.name.localeCompare(right.name));
  if (entries.length === 0 || entries.length > MAXIMUM_CSV_FILES) {
    throw new TypeError(
      `WPA exporter produced ${entries.length} CSV files; expected 1-${MAXIMUM_CSV_FILES}.`,
    );
  }
  let totalBytes = 0;
  const documents = [];
  for (const entry of entries) {
    const path = resolve(directory, entry.name);
    // oxlint-disable-next-line no-await-in-loop -- Size validation precedes each bounded sequential read.
    totalBytes += (await stat(path)).size;
    if (totalBytes > MAXIMUM_CSV_BYTES)
      throw new RangeError('WPA CSV export exceeds the 64 MiB analysis bound.');
    // oxlint-disable-next-line no-await-in-loop -- Stable order keeps aggregation deterministic.
    documents.push(await readFile(path, 'utf8'));
  }
  return documents;
}

async function readProcessSnapshot(path) {
  const value = await readJson(path);
  if (!Array.isArray(value) || value.some((processId) => !Number.isInteger(processId) || processId <= 0)) {
    throw new TypeError('WPR process snapshot must be an array of positive process identifiers.');
  }
  return value;
}

async function readJson(path) {
  const source = (await readFile(path, 'utf8')).replace(/^\uFEFF/u, '');
  return JSON.parse(source);
}

function parseArguments(arguments_) {
  const parsed = new Map();
  for (let index = 0; index < arguments_.length; index += 2) {
    const key = arguments_[index];
    const value = arguments_[index + 1];
    if (!key?.startsWith('--') || value === undefined)
      throw new TypeError(`Invalid argument near ${key ?? '<end>'}.`);
    parsed.set(key.slice(2), value);
  }
  return parsed;
}

function requiredOption(optionsMap, name) {
  const value = optionsMap.get(name);
  if (!value) throw new TypeError(`Missing --${name}.`);
  return value;
}

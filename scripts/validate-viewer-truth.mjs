import { readFile } from 'node:fs/promises';

const paths = {
  readme: 'README.md',
  implementation: 'docs/implementation-status.md',
  baseline: 'docs/phase-0-baseline.md',
  testing: 'docs/testing-matrix.md',
  performance: 'docs/performance-budgets.md',
  execution: 'docs/execution-roadmap.md',
  package: 'package.json',
  localValidator: 'scripts/validate-local.mjs',
};
const documents = Object.fromEntries(
  await Promise.all(Object.entries(paths).map(async ([key, path]) => [key, await readFile(path, 'utf8')])),
);

for (const [key, tokens] of Object.entries({
  readme: ['État au 29 août 2026', '82b22e0', 'd319fb6', 'pas application'],
  implementation: [
    'Viewer macOS working-tree validation updated on 30 August 2026',
    'native WebView2 smoke 19/19',
    '82b22e0',
    '5baafc0',
    'd319fb6',
    'a78afe2',
    'current diagnostic process run, red',
    '3d57999',
    'production release without E2E features or WebDriver, green at 3.439%',
    'a1f173e',
    'clean native profile with the opt-in named SMB gate',
    'V04 missing/returned-file contract',
    '9bf4663',
    'clean native profile with the opt-in Windows scan-liveness gate',
    '48de411',
    'clean native profile with the opt-in catalogue-contention gate',
    '212cb0b',
    'clean native profile with the opt-in Windows blocked-scan gate',
    'native smoke also closes the Windows R11',
    'fe85625',
    'clean native R12 profile with the opt-in rename hard-kill gate',
    'f6ae31f',
    'clean R13 native profile with both rename hard-kill and Windows rename-chaos gates',
    '3d57999',
    'clean native profile with the opt-in Windows blocked-scan gate',
    '8baf8f6',
    'latest clean native profile with the opt-in Windows physical display-move gate',
  ],
  baseline: ['5cedf95', '82b22e0', 'd319fb6', 'restart 1/1 + 1/1'],
  testing: [
    'native-process.workstation.e2e.ts',
    'native-process-windows-d319fb6.json',
    'run-production-idle-benchmark.mjs',
    'native-production-idle-windows-3d57999.json',
    'catalogue migration I/O failed',
    '--with-windows-smb',
    'withWindowsSmb: true',
    '--with-windows-scan-liveness',
    'withWindowsScanLiveness: true',
    '--with-catalog-contention',
    'withCatalogContention: true',
    '--with-windows-blocked-scan',
    'withWindowsBlockedScan: true',
    '--with-windows-display-move',
    'withWindowsDisplayMove: true',
    '--with-rename-hard-kill',
    'withRenameHardKill: true',
    '--with-windows-rename-chaos',
    'withWindowsRenameChaos: true',
  ],
  performance: [
    'native-cold-start-to-usable',
    'native-action-to-visible',
    'bundleActive: false',
    'run-production-idle-benchmark.mjs',
    'postérieure à celles de la racine et de son parent',
  ],
  execution: [
    '| V16 | EN COURS',
    'vérité Windows + validateur local synchronisés',
    'natif courant `8baf8f6`',
    'Windows éligible `3d57999` : cancel/retry + abandon/takeover 1/1',
    'écran physique 1/1 `8baf8f6` + reprise synthétique',
    'Windows natif éligible `9bf4663` : même identité + métadonnées après retour',
    'Windows natif éligible `9bf4663` : lease sans lot + cancel/BUSY 3/3',
    'Windows natif éligible `48de411` : création + réouverture à 4 processus 2/2',
    'Windows natif éligible `212cb0b` : oplock + ack 1 s + takeover/fencing 1/1',
    'Windows natif éligible `212cb0b` : aperçu/exécution/Undo réel',
    'Windows natif éligible `fe85625` : rapport/Resume/startup + hard-kill 4/4',
    'Windows éligible `f6ae31f` : 1k 1/1 + kill 4/4 + tiers 3/3 + OS 112/5 1/1',
    'Windows SMB nommé + manifeste natif 5/5 `a1f173e`',
    '`3d57999` vert à 3,439 % ; worker idle 0,00 % ; bundle/macOS restants',
    'native-production-idle-windows-3d57999.json',
    'nativeProfileIsolated: true',
  ],
})) {
  for (const token of tokens) requireIncludes(documents[key], token, paths[key]);
}

for (const [key, staleClaims] of Object.entries({
  readme: [
    'État au 11 août 2026',
    'État au 21 août 2026',
    'cela ne prouve encore ni les mêmes résultats sur Windows',
    'l’interface utilisateur de renommage ne sont pas implémentées',
  ],
  implementation: [
    'Snapshot: execution baseline updated on 11 August 2026',
    'Viewer Windows truth updated on 21 August 2026',
    'Windows must still replay the exact same clean commit',
    'Reproduce the clean macOS `full` baseline locally on Windows at commit `5cedf95`',
    'Raw platform input shims are not implemented',
    'Crop manipulation is implemented but not target-validated',
    'E2E passes 9/9',
  ],
  baseline: [
    'ancienne preuve Windows hébergée historique',
    'baseline corpus Windows et mesures longue durée encore requises',
    '| renommage produit   | absent',
  ],
})) {
  for (const staleClaim of staleClaims) requireExcludes(documents[key], staleClaim, paths[key]);
}

const packageJson = JSON.parse(documents.package);
if (packageJson.scripts?.['validate:viewer-truth'] !== 'node scripts/validate-viewer-truth.mjs') {
  throw new Error('package.json is missing the canonical Viewer truth validator script');
}
requireIncludes(
  documents.localValidator,
  "['viewer-truth', 'node', ['scripts/validate-viewer-truth.mjs']]",
  paths.localValidator,
);

console.log(
  'Viewer truth validated: current Windows evidence, historical macOS boundary, physical gates and inactive bundle remain explicit.',
);

function requireIncludes(source, expected, label) {
  if (!source.includes(expected)) throw new Error(`${label} is missing ${JSON.stringify(expected)}`);
}

function requireExcludes(source, forbidden, label) {
  if (source.includes(forbidden))
    throw new Error(`${label} retains stale claim ${JSON.stringify(forbidden)}`);
}

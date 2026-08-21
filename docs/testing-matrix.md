# Testing matrix

Toutes les couches sont lancées manuellement par `npm run verify:local` sur l’hôte à valider. Le dépôt ne possède ni
GitHub Actions ni Dependabot ; un push ne déclenche rien et aucune preuve n’est téléversée automatiquement.

## Required layers

| Couche                       | Runner                              | Déclenchement local                            | Preuve locale                        |
| ---------------------------- | ----------------------------------- | ---------------------------------------------- | ------------------------------------ |
| Contrats du dépôt            | validateurs Node/Python             | profil `fast`, avant tout handoff              | manifeste + sortie sans échec        |
| Manifests/configuration TOML | format et schémas Taplo             | profil `fast`                                  | zéro échec                           |
| Format/lint/types frontend   | oxfmt, oxlint, TypeScript           | profil `fast`                                  | zéro avertissement/échec             |
| Format/check/lint Rust       | rustfmt, rustc, Clippy              | profil `quality`                               | zéro avertissement/échec             |
| Unitaires frontend           | Vitest                              | profil `fast`                                  | rapport de tests                     |
| Unitaires/intégration Rust   | Nextest                             | profil `quality`                               | JUnit local                          |
| E2E navigateur               | WebdriverIO + Chrome                | profil `quality`, avant handoff UI             | JUnit + captures d’échec locales     |
| E2E desktop natif            | WebdriverIO Tauri embarqué          | profil `native` sur chaque OS affecté          | JUnit + logs propres à la plateforme |
| Politique des dépendances    | cargo-deny                          | profils `quality`/`full`, hors ligne           | bans/licences/sources                |
| Avis de vulnérabilité        | npm audit, cargo-deny/RustSec       | flag explicite `--with-dependency-audits`      | avis locaux, résultat bloquant       |
| Benchmark smoke              | infinite-viewer-bench optimisé      | profil `performance` après changement sensible | JSON versionné sous `artifacts/`     |
| Soak core/prolongé           | smoke-core + infinite-viewer-bench  | profil `full`                                  | JSON optimisé local                  |
| Soak matériel interactif     | labs + profil workstation           | session manuelle avant jalon performance       | JSON + traces mémoire/latence        |
| Processus natif bout-en-bout | `native-process.workstation.e2e.ts` | session release sur machine contrôlée Windows  | JSON startup/action/RAM/CPU/taille   |
| Idle production Windows      | `run-production-idle-benchmark.mjs` | release sans E2E/WebDriver, profil froid isolé | JSON startup/arbre/RAM/CPU/taille    |

## Platform matrix

| Comportement            | Linux local (secondaire) |  macOS Apple Silicon |               Windows x64 |  Windows ARM64 |
| ----------------------- | -----------------------: | -------------------: | ------------------------: | -------------: |
| Cœur Rust pur           |                    utile |               requis |                    requis |       planifié |
| Shell navigateur        |                    utile |               requis |                    requis |      optionnel |
| Processus/WebView natif |        non représentatif |               requis |                    requis |       planifié |
| Gestes trackpad         |        non représentatif | matériel réel requis | Precision Touchpad requis |       planifié |
| Écran P3/HDR            |              corpus seul |    écran réel requis |       machine HDR requise |       planifié |
| Mixed DPI               |    virtuel si disponible |               requis |                    requis |       planifié |
| Packaging signé         |           hors périmètre |       hors périmètre |            hors périmètre | hors périmètre |

Une porte macOS/Windows n’est verte que si les profils requis passent localement sur les deux OS au **même SHA**. Une
VM Windows convient aux gates génériques ; le mixed-DPI, le HDR, le Precision Touchpad et les API de capture exigent le
matériel représentatif indiqué.

La preuve processus Windows courante est `artifacts/benchmarks/native-process-windows-d319fb6.json`. Elle est
`evidenceValid`, mais mesure un exécutable release non bundlé (`bundleActive: false`) et ne ferme donc ni le packaging
ni la matrice macOS.

La preuve idle production courante est `artifacts/benchmarks/native-production-idle-windows-3d57999.json`. Elle est
verte sans WebDriver ni feature E2E après 30 secondes de stabilisation et exige l'isolation réelle du catalogue natif
et du profil WebView2. Elle reste non bundlée et Windows uniquement. Les anciens rapports production dont le
`profileCold` reposait sur `APPDATA/LOCALAPPDATA`, ainsi que les rapports WebDriver rouges, restent des diagnostics.

## Commandes par plateforme

La commande est identique sur macOS et Windows ; le runner résout lui-même `infinite-viewer` ou `infinite-viewer.exe`.

Sous macOS :

```bash
export INFINITE_VIEWER_BENCH_MACHINE="iv-macos-arm64-m3-36gb"
npm run verify:local -- --profile full
```

Sous PowerShell Windows :

```powershell
$env:INFINITE_VIEWER_BENCH_MACHINE = "iv-windows-x64-r7-32gb-rtx4070"
npm run verify:local -- --profile full
```

Pour joindre la preuve SMB nommée Windows au manifeste natif, fournir une racine UNC temporairement inscriptible sur
un partage non administratif, puis activer l'option dédiée :

```powershell
$env:INFINITE_VIEWER_SMB_TEST_ROOT = "\\server\named-share\writable-fixture"
npm run verify:local -- --profile native --with-windows-smb
```

Le test refuse les chemins locaux et les partages dont le nom finit par `$`. La racine n'apparaît ni dans les
arguments de commande ni dans le manifeste ; seul `withWindowsSmb: true` est conservé.

Pour joindre la preuve V20 de vivacité du scan Windows au même manifeste natif :

```powershell
npm run verify:local -- --profile native --with-windows-scan-liveness
```

Cette option exécute uniquement les trois contrats heartbeat : renouvellement du lease sans lot, réveil immédiat de
l'attente lors du cancel et retry d'un `BEGIN IMMEDIATE` concurrent sans annuler le scan. Le manifeste conserve
`withWindowsScanLiveness: true`.

Pour joindre la preuve V23 d'ouverture/migration catalogue sérialisée :

```powershell
npm run verify:local -- --profile native --with-catalog-contention
```

Le gate lance deux scénarios, chacun avec quatre processus concurrents : création/migration d'un catalogue vide puis
réouverture d'un catalogue existant. Tous les processus doivent publier la même version, sortir avec succès et laisser
un `quick_check` vert. L'option est identique sur Windows et macOS ; le manifeste conserve
`withCatalogContention: true`.

Pour joindre la preuve V25 d'abandon borné sur une ouverture NTFS bloquée :

```powershell
npm run verify:local -- --profile native --with-windows-blocked-scan
```

Le gate pose de vrais oplocks batch sur le corpus, vérifie que `CreateFile` reste bloqué, que l'ack d'idle retourne
`false` sous une seconde, qu'un nouveau scan reprend le lease expiré et que tout lot tardif de l'ancien owner est
refusé. Le manifeste conserve `withWindowsBlockedScan: true`.

Pour joindre la preuve V12/V13 de migration physique entre deux moniteurs Windows :

```powershell
npm run verify:local -- --profile native --with-windows-display-move
```

Le gate échoue si deux moniteurs actifs ne sont pas disponibles. Il déplace la vraie fenêtre Tauri, exige que le HWND
Vulkan conserve son étendue, ses trois textures et ses trois items visibles, puis restaure les bornes initiales. Le
manifeste conserve `withWindowsDisplayMove: true` et les DPI source/cible restent explicites : 96→96 ne ferme pas le
gate mixed-DPI.

Pour joindre les quatre preuves R10/R12 de reprise après arrêt brutal :

```powershell
npm run verify:local -- --profile native --with-rename-hard-kill
```

Le gate tue un processus après les syscalls de staging et de publication, en Forward puis en Undo. Chaque recovery doit
conserver un seul exemplaire, terminer le journal et restaurer la lignée attendue. L'option est identique sur Windows et
macOS ; le manifeste conserve `withRenameHardKill: true`.

Pour joindre les preuves Windows R13 du cycle 1 000 fichiers, des conflits tiers et des erreurs stockage/permission :

```powershell
npm run verify:local -- --profile native --with-rename-hard-kill --with-windows-rename-chaos
```

Le gate Windows ajoute le cycle exact de 1 000 PNG, les trois protections contre les remplacements tiers et les
injections natives `ERROR_DISK_FULL` (112) / `ERROR_ACCESS_DENIED` (5). Le flag hard-kill reste explicite afin que le
même manifeste couvre aussi les quatre arrêts Forward/Undo. Le manifeste conserve
`withWindowsRenameChaos: true` et `withRenameHardKill: true`.

Les profils Tauri/WebView2 doivent s'exécuter dans la session interactive de l'utilisateur Windows qui possède le
profil E2E. Un compte sandbox distinct peut lancer le binaire tout en échouant sur le dossier connu du catalogue avec
`catalogue migration I/O failed` ; ce résultat est un contexte d'exécution invalide, pas une preuve de régression.

`npm run verify:local -- --profile full --plan` affiche la séquence sans l’exécuter. Les audits qui peuvent consulter
les registres réseau sont opt-in : ajoutez `--with-dependency-audits` lors de la revue manuelle dédiée. Toutes les
autres étapes sont forcées hors ligne par le runner.

## Regression placement

Use the lowest layer that proves the bug:

1. pure function or state machine;
2. crate integration test;
3. SQLite migration or worker-process smoke;
4. browser E2E;
5. native desktop E2E;
6. controlled-machine performance test.

Do not write a slow E2E test for a rule that can be proven by a deterministic unit test. Do not replace a native smoke test with a DOM-only test when the defect is in WebView, IPC, windowing or GPU surface integration.

## Failure artifacts

Un échec E2E natif ou navigateur conserve localement :

- JUnit XML;
- screenshot at failure;
- frontend console tail;
- backend log tail when the WDIO plugin is enabled;
- OS and WebView versions;
- commit SHA.

Les fichiers restent sous `artifacts/` ou `tests/e2e/artifacts/`, tous deux ignorés par Git. Le manifeste du runner est
écrit sous `artifacts/validation/local-gates-<profil>.json`. Ils doivent être assainis des tokens, chemins personnels
absolus, médias source, texte OCR, hostnames et numéros de série, puis ne sont pas téléversés automatiquement.

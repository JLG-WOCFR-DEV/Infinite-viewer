# Performance budgets

## Primary targets

| Metric                    |           Target |          Invalidating threshold |
| ------------------------- | ---------------: | ------------------------------: |
| Frame CPU p50             |           ≤ 5 ms |                          > 6 ms |
| Frame CPU p95             |        ≤ 8.33 ms |                         > 10 ms |
| Frame CPU p99             |          ≤ 12 ms |                      > 16.67 ms |
| Input-to-photon at 120 Hz |          < 16 ms |                         ≥ 24 ms |
| Idle CPU                  | approximately 0% | continuous repaint while static |
| First placeholder         |         < 100 ms |                        > 250 ms |
| Warm 1,000-item grid      |         < 500 ms |                           > 1 s |
| GPU uploads per frame     |         budgeted |           unbounded queue drain |
| Memory after stress       |   stable plateau |                monotonic growth |

## Viewport Lab scenes

- 10,000 synthetic nodes for development.
- 50,000 nodes as the default gate.
- 100,000 nodes as the stress tier.
- 1,000 selected nodes.
- 100 moving nodes.
- 2,000 visible thumbnails at minimum zoom.

## Required stress scenarios

1. Pan continuously for 60 seconds.
2. Alternate minimum and maximum zoom without pausing.
3. Move the window between 1× and 2× DPI displays.
4. Resize continuously for 30 seconds.
5. Simulate a 256 MB GPU texture budget.
6. Simulate missing assets and stale cache entries.
7. Suspend and resume the machine.
8. Recreate the surface after `Lost` or `Outdated`.
9. Run with high system RAM pressure.
10. Run from a deliberately slow external volume.

## Benchmark output

Every automated scenario emits JSON containing:

```json
{
  "scenario": "pan-50k",
  "machine": "identifier",
  "build": "git-sha",
  "frames": 7200,
  "frameCpuMs": { "p50": 4.2, "p95": 7.8, "p99": 10.5 },
  "inputLatencyMs": { "p50": 7.4, "p99": 14.1 },
  "memory": { "ramPeakMb": 810, "gpuBudgetMb": 512 },
  "droppedFrames": 3
}
```

A benchmark result without the git SHA, hardware identifier and scenario configuration is not accepted as evidence.
The machine identifier is supplied with `INFINITE_VIEWER_BENCH_MACHINE`. It must be a stable, non-personal alias describing the
relevant OS/architecture, CPU or SoC, RAM and GPU tier. Hostnames, user names and serial numbers are prohibited.
The report is accepted only alongside the matching local-run manifest with `gitDirty: false` and
`evidenceEligible: true`; a benchmark from an uncommitted tree is diagnostic data.

## Profils versionnés

Machine-readable thresholds live in `benchmarks/budgets.json`. The local `performance` profile executes the optimized
smoke and corpus gates ; `full` adds a strict core soak and an optimized extended-duration benchmark. The 60-second
interactive workstation scenarios remain a separate manual session on controlled hardware. Raw reports conform to
`benchmarks/report.schema.json` and remain under `artifacts/benchmarks/` on the machine that produced them. They are
never uploaded automatically.

Le runner B17 Windows ajoute deux scénarios release manuels : `native-cold-start-to-usable` mesure la création Win32
du processus jusqu'au chrome visible par WebDriver, et `native-action-to-visible` conserve vingt latences brutes de
bascule Grid/Canvas après deux warmups. Le même rapport garde deux snapshots de tout l'arbre Tauri/WebView2/worker sur
30 secondes d'idle, ainsi que working set, mémoire privée, CPU et taille de l'exécutable. Cette dernière n'est jamais
présentée comme un bundle : `bundleActive: false` reste obligatoire tant que B13 est bloqué.

Pendant la fenêtre idle B17, `rendererFrameIndexBeforeIdle` et `rendererFrameIndexAfterIdle` doivent rester identiques
(`idleRendererFrameDeltaBudget: 0`). Le rapport conserve aussi les deltas CPU par processus, limités au nom, PID,
parent, CPU et mémoire : aucune ligne de commande ni chemin local. Un renderer stable ne rend pas le gate CPU vert ;
le budget de 10 % continue de couvrir tout le groupe Tauri/WebView2/worker.

Le runner complémentaire `run-production-idle-benchmark.mjs` mesure l'exécutable release de production sans feature
E2E ni WebDriver, avec un profil temporaire froid et une vérification explicite de l'absence d'écoute sur le port 4445.
Il attend 30 secondes avant sa fenêtre CPU de 30 secondes et conserve les mêmes plafonds CPU, RAM, mémoire privée et
taille d'exécutable. Sous Windows, l'arbre de processus n'accepte un descendant que si sa date de création est
postérieure à celles de la racine et de son parent ; cette double clôture exclut les PID recyclés. Cette preuve
production est distincte du diagnostic WebDriver et ne peut ni le remplacer ni transformer un rapport rouge en vert.
Le profil froid ne repose pas sur `APPDATA/LOCALAPPDATA`, ignorés par le Known Folder utilisé par Tauri : un override
borné au répertoire temporaire du runner route catalogue, cache et leases, tandis que WebView2 reçoit son propre user
data folder. Le verdict exige `nativeProfileIsolated: true` et `webviewProfileIsolated: true` après vérification des
artefacts créés ; aucun chemin de profil n'est sérialisé dans le rapport.
Au repos, le worker média attend directement une commande jusqu'au prochain heartbeat à une seconde. La boucle courte
de 20 ms ne reste active que tant qu'un job est en file ou en décodage ; un heartbeat déjà échu provoque une attente
nulle. Le test unitaire verrouille ces trois états et le rapport processus conserve le delta CPU du worker séparément.

Le soak V15 peut aussi observer `nvidia-smi/power.draw` pendant dix secondes idle puis pendant les soixante secondes
actives. Il conserve les échantillons bruts et p50/p95/p99/max, mais cette télémétrie couvre toute la carte NVIDIA :
elle n'est pas attribuable à l'arbre Tauri/WebView2/worker, n'entre dans aucun verdict et doit toujours publier
`observationOnly: true` avec `energyGateClosed: false`. Une porte énergétique produit exige encore une mesure
processus/système contrôlée et le rejeu macOS ; aucune valeur NVIDIA ne peut devenir un budget portable.

Sous Windows, `npm run test:e2e:wpr-power` ajoute une porte locale fail-closed : elle exige un SHA propre, un shell
élevé, le binaire E2E release et une identité machine. Le runner associe le profil WPR borné au soak, exporte l'ETL
avec `tracerpt.exe`, supprime la trace avant le parseur puis ne conserve que des agrégats sans PID ni nom local. La
mesure système soustrait les lectures cumulatives `AbsoluteEnergy` en picowatt-heures sur les seuls canaux RAPL
`_PKG`, avec `AbsoluteTime` en pas de 100 ns ; PP0, PP1 et DRAM ne sont pas additionnés au package. Il s'agit d'une
correction de mesure, sans changement de budget. La preuve propre `040e50d` trouve 195 événements E3 et 78 Power Meter.
Le package système mesure 33,768 W sur 4,997 s idle et 78,687 W sur 55,006 s actives, soit +44,919 W ; le soak associé
est vert avec 58 032 128 octets de croissance working set sous le budget inchangé de 67 108 864. Le run rouge
`2b6a69c` à 100 749 312 octets reste conservé et n'est pas converti en succès. E3 event 37 ne fournit toutefois qu'un
nom d'application, sans PID cible exact : 11 correspondances sont diagnostiques et `sameNameIsolation` est faux.
`process.attributionAvailable` et `energyGateClosed` restent donc faux. La mesure système Windows est fermée ; une
source d'attribution exacte au processus et le rejeu macOS restent nécessaires pour fermer V15.

A threshold change requires the previous and proposed JSON evidence plus an explanation of whether the change represents noise, hardware migration, measurement correction or an accepted product regression.

## Exécution locale macOS et Windows

Le profil local `performance` compile en mode optimisé, exécute les scénarios smoke et corpus, valide les JSON puis les
assainit. Sous macOS :

```bash
export INFINITE_VIEWER_BENCH_MACHINE="iv-macos-arm64-m3-36gb"
npm run verify:local -- --profile performance
```

Sous PowerShell Windows :

```powershell
$env:INFINITE_VIEWER_BENCH_MACHINE = "iv-windows-x64-r7-32gb-rtx4070"
npm run verify:local -- --profile performance
```

Pour comparer deux commits, conservez exactement le même alias, la même machine, le même état d’alimentation et la
même configuration d’écran. Les JSON portent leur propre SHA ; ne renommez jamais un ancien rapport comme preuve d’un
nouveau commit. Le manifeste de profil reste dans `artifacts/validation/local-gates-performance.json` et les rapports
dans `artifacts/benchmarks/`, répertoires ignorés par Git.

## Corpus media

Le profil `npm run verify:local -- --profile performance` génère deux corpus éphémères puis exécute le binaire optimisé :

- `load-10k` : 10 000 JPEG/PNG pour scan froid, trois scans chauds, transaction catalogue froide/chaude et pages de 256 assets ;
- `decode-range` : 24 médias de 1 à 40 MP pour decode preview, publication atomique du cache et lecture vérifiée.

Les phases longues utilisent des échantillons exacts à rang le plus proche ; elles ne traversent pas l’histogramme 100 ms des micro-benchmarks. Chaque scénario ajoute le nombre d’assets, les octets corpus/cache, la mémoire résidente observée et la nature `peak` ou `current` de cette mesure. Les rapports restent conformes à `benchmarks/report.schema.json`.

Les premiers seuils smoke sont des garde-fous de régression, pas une promesse UX :

| Scénario                            |    p95 |    p99 | maximum |
| ----------------------------------- | -----: | -----: | ------: |
| scan corpus froid/chaud             |   30 s |   30 s |    30 s |
| application catalogue froide/chaude |   30 s |   30 s |    30 s |
| page catalogue de 256 assets        |  50 ms | 200 ms |     1 s |
| decode preview 1–40 MP              |    5 s |   10 s |    15 s |
| écriture cache atomique             |    2 s |    5 s |    10 s |
| lecture cache vérifiée              | 200 ms | 500 ms |     1 s |

Ils devront être resserrés seulement avec les anciens et nouveaux rapports macOS/Windows conservés côte à côte,
jamais en masquant une régression.

## Runtime frame telemetry

The native renderer keeps a fixed 2,048-frame histogram at 50 µs resolution. `viewport_benchmark_snapshot` exposes
recent p50, p95, p99 and maximum CPU frame preparation times. This diagnostic window is bounded and performs no
per-frame allocation; local runs on controlled hardware remain the release gate.

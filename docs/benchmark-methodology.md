# Benchmark methodology

## Percentiles

Atlas records nearest-rank p50, p95 and p99 plus the maximum observed latency.

- **p50** describes the usual operation.
- **p95** is the principal interactive regression gate.
- **p99** exposes recurring tail stalls.
- **maximum** catches singular blocking events and requires investigation even when p95 passes.

A benchmark result is invalid without an optimized build, git SHA, machine identity, profile, scenario, warmup count, total observation count, retained sample count and measured duration.

## Bounded measurement

Soak profiles may execute millions of operations. The runner therefore records:

- a monotonically increasing total observation count;
- the maximum across every observation;
- a fixed-size microsecond histogram covering the full run;
- an explicit overflow count for observations beyond the histogram range.

p50, p95 and p99 are calculated across every observation rather than a recent rolling window. The measurement system remains memory-bounded and exposes its quantile resolution in each JSON report.

## Profiles

- `smoke`: short absolute gate suitable for pull requests.
- `ci`: longer evidence run on shared hosted hardware.
- `workstation`: 60-second scenarios on a named, controlled machine.

Shared CI results must not be treated as a stable hardware baseline. Relative regression comparison is allowed only when baseline and current reports use the same machine identity and profile.

## Current scenarios

### Input replay

Deterministic pointer drag, inertial ticks, zoom oscillation and pan traffic through the Rust viewport controller.

### Spatial query 50k

A 50,000-node scene rebuilt into the production spatial hash and queried using a deterministic moving viewport.

### Media scheduler 100k

A 100,000-job latest-wins workload over 10,000 logical assets. It measures submit-path p95/p99 while verifying that superseded requests collapse to the latest representation instead of growing the effective delivery queue.

### Native corpus load and decode

The deterministic `load-10k` corpus measures cold and warm scanning, catalog application, paged browsing and search.
The `decode-range` corpus additionally measures preview decode plus cache write and read latency while reporting cache
and decoded RGBA byte counts. Both reports carry exact nearest-rank p50/p95/p99/max values, git SHA, build profile and
machine identity.

`details.residentBytesObserved` is a process-memory sample: current working set on Windows and macOS, and peak resident
set size on Linux. A current sample does not establish a sustained RAM plateau. This field does not measure GPU memory
or energy use; those require separate workstation evidence.

### Native semantic pan/zoom 60s

Le runner Windows `native-pan-zoom-60s` hydrate les trois textures incluses puis mesure des lots
`pointerDown/pointerMove/pointerUp`, `scrollPan` et `zoom` à travers la commande sémantique
`viewport_apply_input`. Chaque réponse doit appliquer tous les événements et retourner un `frameIndex` strictement
supérieur au snapshot précédent. Le rapport additionne le working set, la mémoire privée et la mémoire GPU dédiée du
process tree Tauri/WebView2, et compare le maximum ainsi que la croissance entre les deux moitiés du soak.

Cette preuve couvre caméra, rendu Vulkan, latence de la frontière Tauri et plateaux RAM/VRAM. Elle ne couvre pas
l'injection souris, roulette ou trackpad par l'OS ; `details.osInputCoverage` reste donc `false`. Les rapports de
calibration et de confirmation restent côte à côte sous `artifacts/benchmarks/` lorsqu'un seuil est modifié.

Sous Windows, la suite workstation exécute aussi `native-os-input.workstation.e2e.ts` avant le soak. Ce test emploie
Win32 `SendInput` sur le HWND réel et exige qu'une roulette, une Ctrl-roulette et un drag avancent chacun le renderer
après retour à l'idle. Il constitue une porte E2E distincte : son succès ne transforme pas rétroactivement les mesures
sémantiques du rapport en mesures de latence OS, et un run empêché par l'isolation desktop n'est pas une preuve verte.

### Processus natif bout-en-bout

Le scénario Windows `native-process.workstation.e2e.ts` reste séparé du soak. Il lit l'heure de création Win32 du
processus Tauri racine, attend que le chrome soit visible par WebDriver, puis conserve cette borne externe comme
`native-cold-start-to-usable`. Elle inclut volontairement l'attachement du driver et constitue donc une borne haute ;
`details.measurementBoundary` l'indique sans la présenter comme un timer interne pur. Le profil applicatif n'est pas
effacé par le runner et `profileCold` reste `false`.

Après deux transitions de chauffe, vingt bascules Grid/Canvas mesurent le clic jusqu'au nouvel attribut visible. Deux
snapshots Win32 bruts, pris après dix secondes de stabilisation puis espacés de trente secondes sans action, couvrent
working set, mémoire privée, temps CPU et nombre de processus pour tout l'arbre Tauri/WebView2/worker. La taille mesurée
est celle de l'exécutable release non bundlé :
`bundleActive: false` demeure explicite tant que B13 interdit d'activer le packaging.

## Required future native scenarios

- 60-second pan/zoom with real OS pointer, wheel and trackpad dispatch;
- LOD thrash from minimum to maximum zoom;
- 2,000 visible textured thumbnails;
- 1,000 selected nodes;
- 256 MiB forced GPU cache budget;
- mixed-DPI display migration;
- surface loss and recreation;
- sleep/resume;
- slow external disk and 30% missing files;
- system memory pressure and energy use.

## Quantile evidence

Each scenario reports `sampleCount` and `quantileSampleCount`. Atlas currently uses a bounded microsecond histogram, so every observation contributes to p50, p95 and p99 without retaining an unbounded vector of individual durations. `details.quantileOverflowCount` records observations beyond the histogram range, while `maxUs` preserves the global maximum.

## Catalogue transform phase probe

`board_transform_phase_bench::optimized_board_transform_phase_report` is an explicitly ignored Rust
probe. It times catalogue opening and synthetic fixture creation separately from the production
Scale/Translate, Undo and Redo APIs. Each retained operation records wall time and current-thread CPU
time. CPU time helps distinguish computation from waiting; it does not replace wall-time budgets or
measure other threads. IPC, native gesture preview, GPU frames and durable end-to-end interaction remain
outside this probe.

Build and run through Portly, from a clean committed tree. Finish compilations and native campaigns
before measuring. For an initial diagnostic, choose an unused output path below `artifacts/`:

```sh
portly status
job_id="$(portly temp 'INFINITE_VIEWER_BENCH_MACHINE=Mac16-10-macos-arm64 INFINITE_VIEWER_BOARD_PROBE_SAMPLES=3 INFINITE_VIEWER_BOARD_PROBE_WARMUP=4 INFINITE_VIEWER_BOARD_PROBE_OUTPUT="$PWD/artifacts/v1-finalisation/board-phase-scale-diagnostic.json" cargo test --release --locked -p infinite-viewer-catalog-store --lib board_transform_phase_bench::optimized_board_transform_phase_report -- --exact --ignored --nocapture --test-threads=1' --path "$PWD" --timeout 30m)"
portly wait "$job_id"
```

The machine alias must describe the actual host. Compilation precedes the measured test. Keep the
supervisor log with the report, including any timeout. The producer refuses debug builds, dirty sources,
source changes during the run, paths outside `artifacts/`, and overwriting an existing report.

| Environment variable                    | Accepted values / default                                              |
| --------------------------------------- | ---------------------------------------------------------------------- |
| `INFINITE_VIEWER_BOARD_PROBE_NODES`     | `1`, `1000`, `10000`, `50000` (default)                                |
| `INFINITE_VIEWER_BOARD_PROBE_OPERATION` | `scale` (default), `translate`                                         |
| `INFINITE_VIEWER_BOARD_PROBE_STORAGE`   | `memory` (default), `temporary-file`                                   |
| `INFINITE_VIEWER_BOARD_PROBE_SAMPLES`   | 1–512, default 128                                                     |
| `INFINITE_VIEWER_BOARD_PROBE_WARMUP`    | 0–16, default 4                                                        |
| `INFINITE_VIEWER_BENCH_HOST_CONTROLLED` | `false` (default); `true` only after external workloads are controlled |

The fixture is a deterministic horizontal row of synthetic notes with scattered fixed UUIDs. Each loop
applies a transformation, undoes it, then redoes it; transformations and bounded-history pruning accumulate.
Warmups execute the same calls but are excluded from quantiles. Raw samples remain in chronological order;
p50/p95/p99 use exact nearest rank, with maximum, retained count, total calls and duration reported explicitly.
Temporary-file mode uses the host's temporary filesystem, which may differ from the user's library volume.

The report remains diagnostic when workloads are uncontrolled, fewer than 100 samples are retained, or
fewer than four warmups run. Even otherwise, `budgetStatus` remains `not-evaluated`: no existing gate is
changed or closed. The historical 16-sample reports used different random fixture IDs and source states;
this probe starts a new comparison series rather than proving the cause of their observed difference.
Run identical binaries and settings repeatedly before making a controlled before/after comparison.

## Complete source-selection append phases

`board_source_append_bench::optimized_complete_append_phase_report` calls the production catalogue
AppendSourceSelection, Undo and Redo APIs. An opt-in observer exists only under `cfg(test)`; no observer
or timing calls are compiled into the application. It partitions validation and transaction acquisition,
capacity checks, source resolution, placement, writes (including spatial triggers and source evidence),
presence history, receipt/revision and commit. Undo/Redo spatial replay belongs to their history phase.

Each observer mode and iteration uses a freshly seeded catalogue and a fresh empty document.
The query fixture spans two roots; library and query inputs
use complete reversed selections. Opening, catalogue seeding, correctness checks, database closing and directory removal
are outside operation timings, with separate setup/cleanup samples. Every SQLite connection is new;
warmup heats process and OS caches. The probe never resets fixtures with SQL document cascades. The producer checks exact source order, occurrence identity and geometry
after Undo/Redo. It creates no source image files. This does not measure app IPC, GPU work, a large existing
composition, scanning, image decoding or installation.

For each iteration the producer alternates observer-enabled and observer-disabled order and retains both
raw wall and calling-thread CPU observations. Detailed placement timings include per-node clock overhead;
the disabled observer still has inactive test-only TLS checks. Use the disabled totals for catalogue cost
and the instrumented partition to identify expensive phases. Do not subtract percentiles to infer overhead.

Run only after compilation and native campaigns have finished, from a clean committed tree through Portly:

```sh
job_id="$(portly temp 'INFINITE_VIEWER_BENCH_MACHINE=local-darwin-27-0-0-arm64-apple-m4-24gb INFINITE_VIEWER_APPEND_SOURCE=query INFINITE_VIEWER_APPEND_COUNT=50000 INFINITE_VIEWER_APPEND_SAMPLES=6 INFINITE_VIEWER_APPEND_WARMUP=4 INFINITE_VIEWER_APPEND_STORAGE=temporary-file INFINITE_VIEWER_APPEND_OUTPUT="$PWD/artifacts/benchmarks/complete-query-50000.json" cargo test --release --locked -p infinite-viewer-catalog-store --lib board_source_append_bench::optimized_complete_append_phase_report -- --exact --ignored --nocapture --test-threads=1' --path "$PWD" --timeout 30m)"
portly wait "$job_id"
```

Use the actual host alias and a new artifact path. Counts 300, 5,001 and 50,000 and both source kinds are
supported, with memory or a temporary-file catalogue. Every report has nearest-rank p50/p95/p99/max,
sample count, warmup count, duration, source SHA and machine identity. These reports remain diagnostic:
the producer does not claim controlled host workloads or pass a product budget. Existing budgets are unchanged.

The fresh-catalogue lifecycle uses report schema 2 and profile `catalogue-append-fresh-fixture-diagnostic`.
The initial schema-1 reports reused a catalogue and removed each board through SQL cascades. A stack
sample identified that test-only cleanup as the long-running operation at 5,001 nodes. Preserve those
reports as diagnostic history; the changed fixture lifecycle prevents a direct before/after latency claim.

The write-breakdown probe uses schema 3 and profile `catalogue-append-write-breakdown-diagnostic`.
It retains all nine top-level phases and adds five nested `writePhases`: SQL setup, UUID/ordinal
preparation, node insertion, source evidence and returned-identity collection. These counters partition
`write` using the same clock intervals; do not add their durations to the parent or to the operation.
Node insertion includes bounds calculation, spatial ordering indexes and synchronous RTree triggers.
Its duration alone cannot establish the RTree-specific cost.

The extra transitions increase instrumentation overhead. Preserve schema-2 reports and compare their
scope before drawing timing conclusions. Observer-disabled samples still run the same application APIs,
with inactive test-only checks and no phase clock reads. Production compiles out every observer call.
The small-fixture test checks exact nested call counts, parent/child duration partition, absent capture
in observer-disabled samples, source order and exact Undo/Redo replay for both storage/source variants.

Schema 4 uses profile `catalogue-append-sql-cache-diagnostic`. `INFINITE_VIEWER_APPEND_CACHE` accepts
`default` (unchanged connection settings), `64mib` (`cache_size=-65536`) or `compare` (both policies).
The override is test-only, after catalogue opening/migration and before seeding. Compare mode reverses
cache-policy order each iteration and also alternates observer order. Scenarios carry the policy prefix;
paired runs have twelve scenarios and forty fresh catalogues with the usual four warmups/six samples.
Each fixture records effective cache size, page size, spill threshold, journal mode, synchronous and temp
store settings. No foreign-key, spatial-trigger, durability or history setting is disabled.

Observed appends include safe SQLite prepared-statement counters for node insertion and source evidence:
runs, VM steps, full-scan steps, sorts, automatic indexes, reprepares and statement memory. Negative counts
indicate overflow and cannot support work comparisons. Statement memory is distinct from the connection
page cache; virtual-table internals are not separately timed by these counters. Observer-disabled samples
do not collect them. Raw old reports stay available with their original schemas and profiles.

RSS is sampled outside operation timing, immediately before/after append on macOS/Linux; unavailable
values remain null. These process snapshots include other allocations and do not prove a peak or a
sustained plateau. Allocator retention across the paired fixtures limits memory attribution. Confirm
memory in fresh processes before adopting a production cache policy; the experiment does not change it.

The `runs` counter is not an application row count: in the bundled SQLite 3.53.2, node insertion
reports three runs per item while source evidence reports one. The common `OP_Init`/`OP_Trace` handler
increments this counter, including trigger-program activity. The [bundled-source check](../artifacts/v1-finalisation/board-append-sql-2026-10-17/sqlite-counter-interpretation.json) records the source hash; see also the [statement-counter definitions](https://www.sqlite.org/c3ref/c_stmtstatus_counter.html).
The [cache-size setting](https://www.sqlite.org/pragma.html#pragma_cache_size) is a connection-local,
on-demand cache target, not a process-memory limit. Its effective spill threshold can change without
an explicit `cache_spill` override. These fixtures seed and append on the same connection; native board
commands open a new connection per command. A production decision needs a reopened-catalogue comparison
as well as memory measurements in fresh processes and an assessment of concurrent connections.

## Reopened complete append in fresh processes

The test-only `board_source_append_bench::reopen_probe::optimized_reopened_append_report` separates
`INFINITE_VIEWER_APPEND_PROCESS=prepare` from `measure`. Preparation creates and closes a synthetic
catalogue, an empty document and a serialized complete selection. It refuses an existing destination.
Measurement requires the existing prepared database and supports one cache policy per invocation.
`INFINITE_VIEWER_APPEND_FIXTURE` identifies a temporary directory controlled by the diagnostic runner;
the output path must be new and remain below `artifacts/`. Use optimized builds and a clean committed tree.

The [local orchestrator](../artifacts/v1-finalisation/board-append-reopen-2026-10-17/run-diagnostics.py)
starts preparation separately, copies the pristine closed database for each observation, and starts
a fresh optimized test process for each copy. The [first campaign](../artifacts/v1-finalisation/board-append-reopen-2026-10-17/diagnostics/summary.json)
uses library and two-source query selections of 50,000 items, two whole-process warmups and twelve
retained observations per source/cache combination. Cache/source order reverses each iteration.
Both policies use copies of the same seed for each source; preparation database hashes are checked.

Append, Undo and Redo retain raw wall and calling-thread CPU timings. Every invocation checks complete
source order, exact occurrence geometry and identity, history, SQLite integrity and a final reopen.
Request decoding, catalogue opening and correctness assertions are outside append timing. The phase
observer is disabled; inactive test-only TLS checks remain. Production contains no new probe code.

RSS snapshots before/after append come from the measuring process. The separate preparation process
eliminates its allocator retention from these snapshots. Whole-process maximum RSS from macOS
`time -l` additionally includes decoding the request, Undo/Redo, verification and reopen. Neither value
is a SQLite-only allocation measurement. OS file caches are not flushed, host workloads are uncontrolled,
and simultaneous connections are not exercised. Temporary fixtures and synthetic request files are removed.

The orchestrator preserves every child report and log, binary/source identities, machine details,
chronological observations, sample and warmup counts, duration and nearest-rank p50/p95/p99/maximum.
With twelve retained observations, both p95 and p99 equal the maximum; these are diagnostic results,
not a stable tail-latency qualification. `performanceGatePassed` remains false and the production cache
policy and existing budgets remain unchanged.

## Grouped source evidence comparison

Schema 5 retains the `catalogue-append-sql-cache-diagnostic` profile and all existing fields. Production
now inserts recovery metadata once for the new visible suffix after inserting every node, inside the
same writer transaction. `sourceEvidence` is therefore one write-phase entry and one statement run per
append, rather than one per occurrence. Node inserts still execute per occurrence and keep their spatial
triggers. Old schema-4 counts remain valid for the old implementation; do not compare run counts as row
counts across these versions. Parent/child duration partitions and observer-disabled behavior are tested.

The [binary comparison](../artifacts/v1-finalisation/board-append-batch-2026-10-17/comparison/summary.json)
uses the reopened probe with identical default cache settings, independent copies of the same closed
seed per source and a fresh process per observation. Baseline and candidate alternate order; both receive
two whole-process warmups and twelve retained observations per source. Preserve unfavorable samples and
all warmups. Whole-process peak RSS includes replay and assertions; before/after snapshots do not isolate
SQLite allocations. The host workload is uncontrolled and system file caches are not flushed.

Each child dynamically records the checkout SHA at measurement time. For a preserved baseline executable,
that is not its compiled source identity. The orchestrator records and verifies separate
`binarySourceGitSha`, `binarySha256`, baseline source hashes against the Git tree, candidate input hashes
and unchanged binaries. Use that compiled identity when attributing the comparison. Its scope is a modest
catalogue optimization, not IPC/GPU qualification or proof of the unchanged 100 ms product objective.

The separate [sample analysis](../artifacts/v1-finalisation/board-append-profile-2026-10-17/analysis.json)
counts inclusive stack presence only within explicitly symbolized append frames. Nested matching frames
count once per observation, but categories overlap. These are sampled wall observations, not additive CPU
percentages. The library capture has no explicit append frame and cannot attribute its cost; absent or
inlined symbols cannot prove zero work. Sampling perturbs timings and never replaces the unprofiled runs.

## Mounted worker polling lifetime

The [production-React probe](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/benchmark/summary.json)
bundles the real preview hook and Zustand stores as minified ESM with React production. I/O ports are
synthetic, repeating timers are disabled, and each variant runs in a separate sequential Node/JSDOM
process. Each scenario retains 5,000 samples after 100 warmups, including raw microsecond wall timings,
nearest-rank p50/p95/p99/maximum, duration, machine and source identities. The explicit baseline hook blob
hash covers the build-plugin replacement even when it is absent from the compiler's watched-file list.

The scene-change case holds one diagnostic event response across a transition from 24 images to zero.
Every cycle checks the observed baseline loss with two polls and candidate delivery with one poll.
`passed` means that the harness completed and those behavior checks held; the baseline behavior remains
incorrect. `performanceGatePassed` is false. Timings compare different amounts of useful work in that
scenario. Preserve adverse quantiles and do not infer a native IPC, GPU or frame-budget result from this
coordination probe. No production performance budget is changed.

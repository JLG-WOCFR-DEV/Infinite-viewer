# Infinite Viewer quality strategy

## Exécution locale uniquement

Infinite Viewer n’utilise ni runner GitHub Actions ni Dependabot. Les mêmes commandes versionnées s’exécutent sur les
machines de développement et de validation ; un push ou une pull request n’est donc jamais une preuve en soi. Un
handoff cite le SHA exact, l’OS, l’alias matériel et les chemins locaux des rapports.

Les preuves restent sous `artifacts/`, dossier ignoré par Git. Le runner les assainit et ne les téléverse pas. Une
validation multiplateforme est la réunion de deux exécutions indépendantes au même SHA, une sous macOS et une sous
Windows.

## Tool mapping

| Frontend role        | Rust role                                         | Gate                                        |
| -------------------- | ------------------------------------------------- | ------------------------------------------- |
| `oxfmt`              | `rustfmt` / `cargo fmt`                           | no formatting diff                          |
| `oxlint`             | rustc warnings + Clippy                           | zero warnings with all targets and features |
| Vitest               | unit/integration tests + Nextest                  | no failed or flaky tests                    |
| React Doctor         | API/architecture review + Clippy pedantic/nursery | advisory locally, reviewed before release   |
| Browser E2E          | WebdriverIO browser mode                          | shell and accessibility flows               |
| Desktop E2E          | WebdriverIO Tauri service                         | real WKWebView/WebView2 smoke               |
| Vitest / V8 coverage | `cargo-llvm-cov`                                  | report first; thresholds after baseline     |
| npm audit            | `cargo-deny` + RustSec audit                      | no known critical vulnerability             |

## Test pyramid

### L0 — static and deterministic

- Oxfmt, Oxlint and TypeScript type checking.
- `cargo fmt`, `cargo check` and Clippy.
- Workspace manifest, SQLite migration, protocol and shader contract validators.
- Dependency source, license and advisory checks.

### L1 — unit tests

- Pure geometry, selection, culling, cache, scheduler, delivery and catalogue tests.
- No wall-clock sleeps unless the test explicitly validates a timeout.
- No network or user directory access.

### L2 — integration and smoke

- SQLite migrations from every published schema.
- Worker process start, heartbeat, crash and restart.
- Local delivery publication and recovery matrix.
- Viewport input replay, surface recreation and cache invalidation.
- Tauri mock-runtime tests for IPC argument contracts.

### L3 — browser E2E

Runs against the Vite application in a real browser with Tauri calls mocked or with browser fallbacks. It verifies:

- the Quiet Gallery shell appears;
- layout switching works;
- command palette keyboard navigation works;
- side panels and theme controls work;
- accessibility roles and stable selectors are present;
- no unexpected frontend console error is emitted.

### L4 — native desktop E2E

Runs the compiled application with the WebdriverIO Tauri service on macOS and Windows. It verifies:

- process and main window startup;
- WKWebView/WebView2 content readiness;
- native invoke path and worker status;
- command palette and layout controls;
- graceful shutdown without a crash report.

Le profil natif neuf est créé par fichier de spec, pas par cas de test. Un scénario qui exige un catalogue
vide doit donc avoir son propre fichier ; il ne doit pas dépendre du nettoyage des scénarios précédents.

Le scénario natif de renommage de 5 001 fichiers conserve l'erreur du parcours et celles du nettoyage
dans le même diagnostic. Le nettoyage des sources est séquentiel ; un échec n'empêche pas de tenter la
source suivante. Le dossier privé de fixture n'est supprimé qu'après réussite du nettoyage natif de
toutes les sources, afin de conserver les entrées d'une opération éventuellement encore active.

### L5 — performance and soak

- Chaque changement sensible au viewport : contrat de benchmark et profil court `smoke` sur l’hôte concerné.
- Avant un jalon : profil local `performance` et JSON conservé sur la machine de validation.
- Manuellement sur machine contrôlée : profil workstation, soak pan/zoom 60 secondes, plateau RAM/VRAM et mesures
  input-to-frame.

## Percentile policy

Atlas reports p50, p95, p99 and maximum. All measured observations feed a fixed-size, one-microsecond histogram; the report records the total count, quantile resolution, range and overflow count. p95 is the principal interactive performance gate; p99 and maximum diagnose tails.

A benchmark is invalid when:

- the sample count is below the profile minimum;
- the build is not optimized;
- the git SHA is missing;
- the machine identity is missing;
- the scenario configuration is absent;
- the process performed a first-time dependency build during measurement.

`INFINITE_VIEWER_BENCH_MACHINE` est le nom canonique du champ d’identité. `ATLAS_BENCH_MACHINE` reste accepté comme
alias de compatibilité en lecture. La valeur doit être un alias stable, non personnel
et assez précis pour empêcher une comparaison entre matériels différents, par exemple
`iv-macos-arm64-m3-36gb` ou `iv-windows-x64-r7-32gb-rtx4070`. Le rapport conserve séparément le SHA ; l’alias ne doit
contenir ni nom d’utilisateur, ni hostname, ni numéro de série.

## Flaky test policy

Nextest may retry once locally to identify nondeterminism, but `flaky-result = "fail"` keeps the run red. A known flaky
test must be quarantined with an owner, issue, expiry date and narrow filter; blanket retries are prohibited.

## Profils du runner local

| Profil        | Usage                                                                     |
| ------------- | ------------------------------------------------------------------------- |
| `fast`        | contrats, format, lint, types et tests unitaires pour la boucle courte    |
| `quality`     | gates frontend/Rust/navigateur et politiques offline ; avis réseau opt-in |
| `native`      | build debug E2E et WebView/Tauri réels de l’OS courant                    |
| `performance` | benchmarks optimisés smoke/corpus et contrats JSON                        |
| `full`        | toutes les couches précédentes + soak core et benchmark prolongé          |

Boucle locale commune :

```bash
npm run verify:local -- --profile fast
npm run verify:local -- --profile quality
```

Preuve macOS :

```bash
export INFINITE_VIEWER_BENCH_MACHINE="iv-macos-arm64-m3-36gb"
npm run verify:local -- --profile native
npm run verify:local -- --profile performance
```

Preuve Windows PowerShell :

```powershell
$env:INFINITE_VIEWER_BENCH_MACHINE = "iv-windows-x64-r7-32gb-rtx4070"
npm run verify:local -- --profile native
npm run verify:local -- --profile performance
```

Avant un jalon, lancez `npm run verify:local -- --profile full` sur les deux OS au même SHA.

Le runner force les sous-processus hors ligne par défaut. Ajoutez `--with-dependency-audits` à `quality` ou `full`
pour la revue manuelle qui peut consulter les registres npm/Rust ; sans ce flag, le manifeste signale explicitement que
les audits réseau n’ont pas été exécutés. `--plan` affiche la séquence sans lancer les gates. Chaque run écrit
`artifacts/validation/local-gates-<profil>.json`. Ce manifeste enregistre `gitDirty` et n’accorde
`evidenceEligible: true` qu’à un arbre propre rattaché à un SHA connu.

Les profils échouent au premier gate rouge. Le runner local est l’unique point d’entrée documenté afin que chaque
exécution produise un manifeste relié au commit et à la machine.

## Additional evidence

- `docs/testing-matrix.md` defines platform and layer ownership.
- `docs/e2e-strategy.md` separates browser proof from native proof.
- `docs/benchmark-methodology.md` defines p95/p99 semantics and bounded soak sampling.

## Default workspace members

`Cargo.toml` lists `default-members`: the desktop shell, the media worker, the benchmark harness, the Magika
sidecar used by the shell, and their dependencies. Commands without a package selection or `--workspace`
(`npm run cargo:check`, `cargo:clippy`, `cargo:nextest`, `cargo:test`, the `.cargo` aliases and `scripts/doctor.mjs`)
build only that closure, which keeps the development loop proportional to the V1 scope. Capture, delivery,
providers, secret storage and the three labs remain workspace members: `npm run cargo:check:deferred` checks
them on demand, and the `quality` and `full` profiles keep their explicit `--workspace --exclude` gates,
delivery smoke and HDR smoke, so their evidence contract is unchanged.

## TOML and workspace manifests

Taplo formats and validates Cargo, Nextest, rust-toolchain and repository TOML files. It complements `rustfmt`: `rustfmt` formats Rust source, while Taplo covers the configuration that controls the Rust build.

## Dependency policy

`npm run cargo:machete` et les profils `quality`/`full` utilisent le wrapper local
`scripts/cargo-machete.mjs`. Un code zéro accompagné d'une erreur d'analyse ou de métadonnées reste un
échec : Machete 0.9.2 peut sinon annoncer aucune dépendance inutilisée après avoir ignoré des manifests.
Le wrapper conserve les sorties et les codes non nuls, et refuse les lancements interrompus. Sa régression
fait partie de `validate:local`. Le cache hors ligne doit couvrir le verrou principal et celui du pilote
vendorié, dont le manifeste est indépendant ; une préparation explicite peut utiliser `cargo fetch --locked`
pour chacun. Les gates n'activent pas le réseau automatiquement.

Le pilote `third_party/tauri-plugin-wdio-webdriver` conserve deux exceptions Machete locales :
`cairo-rs` active la fonctionnalité PNG utilisée via `gtk::cairo::ImageSurface::write_to_png` dans
`src/platform/linux.rs`, et `tauri-plugin` est appelé directement par `build.rs`. La détection de Machete
0.9.2 les signale malgré ces usages. Aucun autre paquet ni dépendance n'est exclu de l'analyse.

`cargo-deny` évalue le graphe des cibles distribuées : macOS Apple Silicon/Intel et Windows x64/ARM64. Les dépendances
GTK ajoutées au lockfile par Tauri pour Linux ne font pas partie de ce graphe. Les dépendances par chemin entre crates
privées sont autorisées, tandis que les versions wildcard provenant d’un registre restent interdites.

Le 16 octobre 2026, le graphe Windows d'`arboard 3.6.1` a révélé `clipboard-win 5.4.1` et
`error-code 3.4.0`, déclarés sous BSL-1.0. Les exceptions de licence sont limitées à ces deux versions.
La revue utilise le [texte de Boost](https://www.boost.org/LICENSE_1_0.txt), les manifests publiés et les
licences aux commits enregistrés dans leurs archives Cargo :
[clipboard-win, `3b27cf2`](https://github.com/DoumanAsh/clipboard-win/blob/3b27cf2bfd1adcfa6e0264eb51c1025ddaf0f342/LICENSE)
et [error-code, `e4615e5`](https://github.com/DoumanAsh/error-code/blob/e4615e514db3ff64f5f1b328b4865b20a3dcdbc3/LICENSE).
L'archive `clipboard-win` n'inclut pas son fichier LICENSE ; le texte doit être repris depuis ce commit
pour la préparation des notices. Conserver les mentions de copyright et le texte de licence pour les
redistributions de sources. La vérification des notices du paquet réellement embarqué reste un gate distinct.

Le lockfile npm retient `source-map-js 1.2.2` et `smol-toml 1.9.1` après les avis
[GHSA-68fv-2mgg-jv7q](https://github.com/advisories/GHSA-68fv-2mgg-jv7q) et
[GHSA-r4xh-jqrq-34v2](https://github.com/squirrelchat/smol-toml/security/advisories/GHSA-r4xh-jqrq-34v2).
Ces mises à jour restent dans les plages de PostCSS, Magicast et `@wdio/native-utils`, sans nouvel override.
La lecture du vrai manifeste Tauri par `@wdio/native-utils` est vérifiée, car le nouveau parseur TOML
renvoie des objets sans prototype. Les [notes de source-map-js](https://github.com/7rulnik/source-map-js/releases/tag/v1.2.2)
et de [smol-toml](https://github.com/squirrelchat/smol-toml/releases/tag/v1.9.0) décrivent les corrections.

`cargo audit` analyse tout le lockfile et échoue sur les vulnérabilités. Ses avis informatifs restent visibles sans
faire échouer le gate local ; `cargo-deny` continue en parallèle de refuser les avis `unsound` et les versions yanked
sur les plateformes supportées. La chaîne transitive `tauri-utils` → `urlpattern` → `unic-*`, actuellement non
maintenue, doit être réévaluée lors de chaque mise à jour Tauri.

Sans Dependabot, les mises à jour sont déclenchées et revues manuellement. Les bans, licences et sources sont contrôlés
hors ligne dans `quality` et `full`. Les avis de vulnérabilité deviennent bloquants lorsque
`--with-dependency-audits` est demandé ; ils peuvent télécharger ou interroger les bases officielles, sans modifier
automatiquement les lockfiles ni publier un rapport du projet. Une porte de jalon n’est complète qu’après un run dédié
avec ces audits, sauf indisponibilité réseau consignée comme preuve manquante et jamais comme succès.

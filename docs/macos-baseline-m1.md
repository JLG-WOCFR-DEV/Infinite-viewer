# M1 — baseline macOS après la reprise Linux

Ce protocole accompagne la [roadmap macOS](macos-delivery-roadmap.md). Il vérifie les sources issues de `1ce04b7`
sur Apple Silicon avant les lots de stabilisation M2–M6. Le manifeste de chaque exécution reste la preuve de son
résultat ; un build ou un ancien résultat macOS ne suffit pas à fermer M1.

## Corrections de préparation

### Ports E2E indépendants de l'environnement des tests

Le test `browser-e2e-support.test.ts` attendait 1420 en appelant `browserE2EPort(undefined)`, alors que ce helper
lit volontairement `INFINITE_VIEWER_E2E_PORT` lorsqu'aucun argument n'est fourni. Un profil complet lancé avec un
port libre, par exemple 15420, faisait donc échouer les tests unitaires et le soak malgré une configuration valide.
Le test du port ChromeDriver présentait la même dépendance à son environnement.

La suite définit et restaure désormais ses deux variables avec les hooks Vitest. Deux cas couvrent les valeurs
héritées, leur validation, les valeurs vides et la priorité d'un argument explicite. Le comportement du lanceur est
conservé : choisir un port disponible reste nécessaire si un autre projet occupe 1420.

Reproduction avant correction : un échec sur sept tests, `expected 15420 to be 1420`. Après correction : neuf tests
verts avec les deux ports configurés, puis lint strict et types verts. Les rapports historiques du 3 septembre
restent sous `artifacts/validation/` ; ils ne sont pas requalifiés en succès.

### Version de l'outil de couverture

Le contrôle `quality:tools -- --strict-quality` exige `cargo-llvm-cov 0.8.7`. Le Mac possédait 0.9.0 dans son
environnement global. La version requise est installée sous `.cache/quality-tools`, puis sélectionnée dans le `PATH`
du job. Le contrôle de version et l'outil global restent inchangés.

### Périmètre TOML des sources

Le premier profil complet après ces corrections a terminé à 50 étapes vertes sur 51. Le contrôle TOML refusait
le fichier `.cache/quality-tools/.crates.toml`, dont le format appartient à Cargo. `.cache/**` rejoint les exclusions
des autres produits générés dans `.taplo.toml`. `test-toml-scope.mjs`, exécuté par `toml:check`, utilise le vrai CLI
Taplo dans un dossier temporaire pour vérifier que le cache est exclu et qu'un manifeste workspace mal formaté
reste refusé. Ce test reproduit l'échec avant la modification de configuration.

## Reproduire sur le Mac courant

Le dépôt fixe Rust 1.96 et Node 22.18+. Node 22.23.2/npm 10.9.2 sont disponibles sur ce Mac. Les commandes ci-dessous
sélectionnent explicitement cette installation, car les jobs Portly ne doivent pas dépendre du Node choisi par un
autre terminal. Adapter le chemin Node sur une autre machine.

Vérifier Portly, puis installer les dépendances verrouillées et l'outil local s'il manque :

```sh
portly status
job_id="$(portly temp 'export PATH=/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin:$PATH; npm ci --no-audit --no-fund && cargo fetch --locked && cargo install cargo-llvm-cov --version 0.8.7 --locked --root .cache/quality-tools' --path /Volumes/Dev/Code/Image-viewer --timeout 30m)"
portly wait "$job_id"
```

Le provisionnement peut accéder aux registres. Les gates du profil suivant sont ensuite exécutées hors ligne par
le runner. Préserver les anciens manifestes et les fichiers de benchmark avant de rejouer le même profil.

```sh
job_id="$(portly temp 'export PATH=/Volumes/Dev/Code/Image-viewer/.cache/quality-tools/bin:/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin:$PATH; npm run quality:tools -- --strict-quality && INFINITE_VIEWER_E2E_PORT=15420 npm run verify:local -- --profile full --with-catalog-contention --with-rename-hard-kill' --path /Volumes/Dev/Code/Image-viewer --timeout 30m)"
portly wait "$job_id"
```

Vérifier que 15420 est libre avant ce run. `--plan` affiche les étapes sans les exécuter ; `--keep-going` est réservé
au diagnostic pour collecter plusieurs échecs dans un même rapport. Il ne transforme aucun échec en succès.

## Contrat de fermeture M1

Le profil comprend **51 étapes** : contrats, format, lint, types, tests frontend, couverture, React Doctor,
navigateur, Rust check/Clippy/tests/documentation, politiques de dépendances, build WebView/Tauri, concurrence
SQLite, reprise du renommage après arrêt forcé, E2E natifs et benchmarks optimisés.

Le résultat de référence est [le manifeste complet local](../artifacts/validation/local-gates-full.json). Vérifier :

- `platform=darwin`, `architecture=arm64` et une identité machine expurgée ;
- `gitSha` correspondant au candidat vérifié, `gitDirty=false`, `evidenceEligible=true` ;
- `withCatalogContention=true`, `withRenameHardKill=true` ;
- `passed=true`, 51 étapes vertes, zéro échec et zéro étape sautée ;
- le résultat détaillé navigateur et les trois phases natives (seed, verify, smoke) ;
- les rapports `smoke.json`, `ci.json`, `corpus-load.json` et `corpus-decode.json` du même SHA sous
  `artifacts/benchmarks/`, avec leurs budgets et leur validité vérifiés.

React Doctor peut conserver des avertissements de structure existants : consigner son score lorsqu'il est fourni, ses erreurs et ses
avertissements dans le bilan, sans présenter un code de sortie nul comme une absence de diagnostics.

Un run sur un arbre modifié reste diagnostique. Le profil doit être rejoué sur le commit propre pour produire la
preuve finale. Les rapports restent locaux et ignorés par Git ; la branche et les sources peuvent être inspectées
indépendamment de ces artefacts.

## Limites de cette baseline

M1 prouve les gates automatisées disponibles sur ce Mac. Il ne ferme pas les gestes physiques, VoiceOver, les écrans
à DPI différents, la veille réelle, la consommation attribuée au processus ou la distribution signée. Ces preuves
restent dans M2/M5/M6/D1–D3. La présence des fondations Capture/Delivery dans les tests de cœur ne prouve pas leur
intégration produit. Aucun résultat Linux ou Windows n'est déduit du run Mac.

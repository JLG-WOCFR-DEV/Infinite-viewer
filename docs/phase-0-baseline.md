# Phase 0 — baseline reproductible

> État vérifié le 9 août 2026 sur la baseline `5cd4c94`. Ce document distingue volontairement ce qui est prouvé, ce
> qui reste à mesurer et ce qui dépend d’un système externe.

## Matrice de vérité

| Sujet             | Verdict            | Preuve disponible                                                           | Frontière                                                               |
| ----------------- | ------------------ | --------------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| dépôt             | prouvé             | dépôt GitHub privé `JLG-WOCFR-DEV/Infinite-viewer`, branche `main`          | historique antérieur au déplacement non récupéré                        |
| Rust local        | prouvé             | Rust 1.96 : fmt, check, 144 tests et Clippy `-D warnings` verts             | mesure sur corpus réel non incluse                                      |
| frontend local    | prouvé             | format, oxlint type-aware, types et tests unitaires verts                   | React Doctor conserve des avertissements non bloquants                  |
| navigateur        | prouvé             | six scénarios WebdriverIO et Axe A/AA verts                                 | ne remplace pas l’intégration Tauri native                              |
| desktop natif     | prouvé             | E2E Tauri macOS 15 et Windows 2025 verts au commit de baseline              | couvre boot/GPU/IPC/worker, pas le parcours bibliothèque 10k            |
| performance       | partiel            | micro-benchmarks et runner corpus optimisés verts sur l’hôte macOS          | baseline corpus Windows et mesures longue durée encore requises         |
| corpus média      | prouvé localement  | profils 10k/décode-range branchés à scanner/catalogue/worker/cache          | CI externe refusée par Billing ; matrice matérielle encore à exécuter   |
| Viewer            | présent, incomplet | scan JPEG/PNG, grille, Focus, classement, géométrie et cache en source/test | progression, recherche UI, erreurs et parcours restart complet manquent |
| renommage produit | absent             | roadmap et invariants seulement                                             | ne pas confondre avec les politiques de collision de livraison          |
| capture native    | absent             | contrats `capture-core` et laboratoire HDR synthétique                      | aucun ScreenCaptureKit, WGC, overlay, save ou clipboard                 |
| packaging         | absent             | checklist préparatoire                                                      | bundle désactivé, CSP et identité finale non décidés                    |
| CI du HEAD        | externe            | performance et E2E natifs verts                                             | Quality n’a pas démarré : compte GitHub/billing, aucun verdict code     |

L’[audit de reprise](audit-2026-08-09.md) est une photographie historique du début de l’intervention. Les corrections
postérieures sont décrites par le README, la roadmap produit et cette matrice ; on ne doit pas transformer les constats
initiaux de l’audit en état courant.

## Versions supportées

| Outil   | Version attendue                                  | Fichier d’autorité                        |
| ------- | ------------------------------------------------- | ----------------------------------------- |
| Rust    | 1.96                                              | `rust-toolchain.toml`                     |
| Node.js | branche LTS 22, minimum 22.18                     | `.nvmrc`, `package.json#engines`          |
| npm     | 10.9.2                                            | `package.json#packageManager`             |
| Python  | 3.12                                              | `.python-version`, `requirements-dev.txt` |
| Taplo   | version déclarée par les workflows/outils qualité | workflow Quality                          |

Node 26, le Python système 3.9 de macOS et un Cargo sans `--locked` ne sont pas des environnements de preuve.

## Reproduction depuis un clone neuf

### Commun aux deux plateformes

```bash
git clone git@github.com:JLG-WOCFR-DEV/Infinite-viewer.git
cd Infinite-viewer
nvm install 22
nvm use 22
npm ci
python3.12 -m venv .venv
```

Sous macOS/Linux :

```bash
source .venv/bin/activate
python -m pip install --requirement requirements-dev.txt
```

Sous PowerShell :

```powershell
.venv\Scripts\Activate.ps1
python -m pip install --requirement requirements-dev.txt
```

Les dépendances système Tauri restent propres à l’OS. Le diagnostic ne les installe pas implicitement :

```bash
npm run doctor:strict
```

### Gates rapides

```bash
npm run quality:fast
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets --all-features
cargo test --locked --workspace --all-features
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
```

### Gates d’intégration

```bash
npm run test:e2e:browser
npm run build:e2e:desktop
INFINITE_VIEWER_E2E_BINARY=target/debug/atlas-desktop npm run test:e2e:desktop
npm run bench:smoke
```

Le binaire Windows utilise l’extension `.exe`. Une preuve d’une autre machine doit conserver le SHA, l’OS, le CPU,
le GPU et les caractéristiques d’écran utiles, mais jamais un chemin de bibliothèque ou un contenu média utilisateur.

## Corpus synthétiques

```bash
npm run generate:corpus -- --profile smoke --output generated-corpora/smoke
npm run generate:corpus -- --profile load-10k --output generated-corpora/load-10k
npm run generate:corpus -- --profile decode-range --output generated-corpora/decode-range
npm run validate:media
npm run bench:corpus
```

Le générateur refuse un dossier non vide. `load-10k` mesure l’indexation avec de petits JPEG/PNG ; `decode-range`
isole le coût des dimensions 1–40 MP. Le manifeste contient uniquement des chemins relatifs, dimensions, résultats
attendus et hashes. Les images générées restent locales et ignorées par Git.

## Règle de verdict

- `PASS` signifie que la commande exacte a terminé sur le commit cité.
- `FAIL externe` est réservé à un job qui n’a exécuté aucune étape de code, comme le refus GitHub Billing constaté.
- `non prouvé` n’est ni un succès ni un échec ; la fonctionnalité ne franchit pas sa porte tant que la preuve manque.
- Un retry peut produire des logs supplémentaires, jamais changer le verdict d’une exécution flaky.

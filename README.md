# Infinite Viewer

Infinite Viewer est un projet d’application desktop locale pour macOS et Windows, centré sur trois usages qui doivent
finir par former un même flux de travail :

- parcourir, classer et comparer de grandes bibliothèques d’images ;
- capturer l’écran avec des outils rapides de sélection et d’annotation ;
- renommer des fichiers en masse de façon prévisible, réversible et, à terme, assistée par des modèles optionnels.

Le cap produit combine l’échelle spatiale d’un viewer comme Atlas avec la rapidité d’outils tels que Shottr ou
Flameshot. Le projet privilégie la fluidité et accepte des implémentations macOS et Windows différentes lorsqu’une
abstraction commune dégraderait les performances ou l’intégration native.

> **État au 9 août 2026 : prototype technique stabilisé localement, pas application distribuable.** Sur la machine de
> reprise macOS, le workspace compile sous Rust 1.96, les 144 tests Rust et les contrôles frontend passent, l’E2E
> navigateur ne relève aucune violation Axe A/AA automatisée et la matrice E2E Tauri valide le viewport natif sur
> macOS/Metal comme sur Windows. Un benchmark synthétique optimisé respecte aussi les budgets déclarés sur l’hôte de
> reprise ; cela ne prouve encore ni un corpus réel, ni les performances longue durée. La capture native et le renommage
> produit ne sont pas implémentés. Le renommage interne d’Atlas vers Infinite Viewer reste progressif : les noms
> `atlas-*`, `@atlas/*` et `ATLAS_*` sont conservés temporairement dans le code.

Le [bilan daté](docs/audit-2026-08-09.md) détaille cette frontière de vérité. La
[roadmap produit vivante](docs/product-roadmap.md) remplace l’ancienne roadmap Atlas comme ordre d’exécution.

## Ce qui existe aujourd’hui

### Viewer

- shell Tauri 2 et chrome React 19 en thèmes clair et sombre ;
- viewport, caméra, scène spatiale, picking et entrées haute fréquence côté Rust ;
- renderer `wgpu` et atlas de textures ;
- catalogue local SQLite avec WAL et FTS5 ;
- scan récursif JPEG/PNG, pagination de la grille et mode Focus ;
- sélection, notation, favoris, labels, rotation, crop et redressement non destructifs ;
- worker média Rust séparé, relançable, avec previews 160/640 px et cache disque ;
- socle de tests, E2E navigateur/Tauri et benchmarks synthétiques.

Ces éléments compilent et passent leurs tests sur la machine de reprise macOS. La matrice Tauri GitHub exerce aussi le
viewport GPU, l’IPC et le worker sur macOS et Windows ; les corpus réels, le mixed-DPI et les mesures prolongées restent
à établir.

### Capture

Le workspace contient des contrats Rust pour la couleur, le HDR, les surfaces partagées et les artefacts de livraison,
ainsi qu’un laboratoire HDR synthétique. Il ne contient encore ni backend ScreenCaptureKit, ni Windows Graphics
Capture, ni outil d’annotation. La capture restera isolée dans un exécutable ou processus dédié afin de ne pas étendre
les permissions du viewer.

### Renommage et IA

Le renommage d’assets n’est pas implémenté. Les occurrences actuelles de `Rename` concernent surtout la résolution de
collisions lors d’une livraison de fichiers.

[Google Magika](https://github.com/google/magika) est envisagé uniquement comme détecteur rapide du **type réel d’un
fichier** : validation à l’import, détection d’une extension incorrecte ou routage vers le bon décodeur. Magika ne
produit pas de noms sémantiques. Une assistance au nommage demanderait un pipeline distinct fondé sur les métadonnées,
l’OCR et éventuellement un modèle vision, toujours avec aperçu et validation explicite.

## Architecture

```text
React / Base UI / StyleX
        │ commandes métier et états sémantiques
        ▼
Shell Tauri
        ├── viewport + renderer wgpu (Rust)
        ├── catalogue SQLite/FTS5 (Rust)
        ├── cache de previews (Rust)
        └── worker média hors processus (Rust)

Capture macOS                    Capture Windows
ScreenCaptureKit                 Windows Graphics Capture / D3D11
        └──────── crates Rust réellement partagées ────────┘
```

React possède le chrome, pas la boucle de rendu. La caméra, le culling, le picking, les LOD et les animations spatiales
restent en Rust. Les pixels et l’état caméra par frame ne transitent pas par IPC Tauri.

## Ouvrir le workspace

Prérequis principaux : Node.js 22.18+ dans la branche LTS 22, npm 10+, Rust 1.96, Python 3.12 et les dépendances Tauri
propres au système. Python sert uniquement aux validateurs ; il ne fait pas partie de l’application distribuée. Le
fichier `.nvmrc` permet de sélectionner la branche Node testée ; Node 26 n’est pas supporté par l’outillage E2E actuel.

```bash
nvm install 22
nvm use 22
npm ci
python3.12 -m venv .venv
source .venv/bin/activate
python -m pip install -r requirements-dev.txt
npm run doctor
npm run dev
```

Sous PowerShell, activez l’environnement avec `.venv\Scripts\Activate.ps1`. Sans activation, le Python des validations
peut être choisi explicitement avec `INFINITE_VIEWER_PYTHON=/chemin/vers/python npm run validate:local`.

`npm run dev` ouvre le chrome dans le navigateur avec des réponses natives simulées lorsque Tauri est absent.

Pour le shell desktop, après installation des prérequis Tauri :

```bash
npm run tauri:dev --workspace @atlas/desktop
```

Les commandes suivantes passent sur la machine de reprise macOS. Des benchmarks sur corpus réel et matériel cible
restent nécessaires avant de parler de baseline de performance multiplateforme :

```bash
npm run quality:fast
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets --all-features
cargo test --locked --workspace --all-features
npm run test:e2e:browser
npm run build:e2e:desktop
INFINITE_VIEWER_E2E_BINARY=target/debug/atlas-desktop npm run test:e2e:desktop
npm run bench:smoke
npm run bench:corpus
```

### Générer un corpus synthétique

Les corpus de validation sont générés localement et ne contiennent aucune image utilisateur. Le générateur refuse un
dossier non vide, fixe sa seed et écrit un manifeste de hashes avec uniquement des chemins relatifs :

```bash
npm run generate:corpus -- --profile smoke --output generated-corpora/smoke
npm run generate:corpus -- --profile load-10k --output generated-corpora/load-10k
npm run generate:corpus -- --profile decode-range --output generated-corpora/decode-range
```

`load-10k` exerce l’indexation avec de petits médias ; `decode-range` couvre séparément des dimensions de 1 à 40 MP
sans imposer 10 000 images haute résolution. Les fichiers générés et les pixels de test ne doivent pas être envoyés
comme artefacts CI ; seul un rapport agrégé et assaini peut l’être.

## Structure du dépôt

```text
apps/desktop             shell Tauri et interface du viewer
apps/hdr-lab             laboratoire couleur/HDR synthétique
apps/delivery-lab        laboratoire de livraison et de reprise
crates/viewport-engine   caméra, scène, visibilité et entrées
crates/renderer-wgpu     rendu GPU, atlas et uploads
crates/catalog-store     catalogue SQLite et migrations
crates/media-worker      décodage et génération de previews
crates/capture-core      contrats de capture indépendants des OS
crates/geometry-core     transformations non destructives
crates/delivery-*        plans, file persistante et exécution
packages/contracts       contrats TypeScript du pont applicatif
packages/ui              tokens et primitives Quiet Gallery
tests/e2e                E2E navigateur et desktop natif
```

## Documentation

- [Roadmap produit vivante](docs/product-roadmap.md)
- [Roadmap d’exécution détaillée par IA et effort](docs/execution-roadmap.md)
- [Baseline reproductible de Phase 0](docs/phase-0-baseline.md)
- [Checklist packaging](docs/packaging-checklist.md)
- [Audit de reprise du 9 août 2026](docs/audit-2026-08-09.md)
- [Architecture](docs/architecture.md)
- [Statut d’implémentation historique](docs/implementation-status.md)
- [Stratégie qualité](docs/quality-strategy.md)
- [Budgets de performance](docs/performance-budgets.md)
- [Décisions d’architecture](docs/adr/)
- [Contribuer](CONTRIBUTING.md)

La licence de distribution n’est pas encore choisie. Le code reste `UNLICENSED` tant que cette décision n’a pas été
prise ; ne pas présenter le dépôt comme un projet open source avant clarification.

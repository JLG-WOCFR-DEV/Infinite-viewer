# Infinite Viewer

> État courant : [suivi V1 du 16 octobre 2026](docs/v1-status.md).
> Photo, Grille et Moodboards sont conservés ; première livraison macOS Apple Silicon par DMG signé et notarisé.
> Le [plan Sol 6.1 et Astra](docs/plans/2026-10-16-v1-execution-sol-6-1.md) donne l'ordre d'exécution.

> Bilan historique : [finalisation du 2 octobre 2026](docs/bilan-finalisation-2026-10-02.md).
> Les bilans datés ci-dessous décrivent leurs états respectifs ; le suivi V1 indique les preuves et blocages actuels.

Infinite Viewer est un projet d’application desktop locale pour macOS et Windows, centré sur trois usages qui doivent
finir par former un même flux de travail :

- parcourir, classer et comparer de grandes bibliothèques d’images ;
- capturer l’écran avec des outils rapides de sélection et d’annotation ;
- renommer des fichiers en masse de façon prévisible, réversible et, à terme, assistée par des modèles optionnels.

Le cap produit combine l’échelle spatiale d’un viewer comme Atlas avec la rapidité d’outils tels que Shottr ou
Flameshot. Le projet privilégie la fluidité et accepte des implémentations macOS et Windows différentes lorsqu’une
abstraction commune dégraderait les performances ou l’intégration native.

> **État au 2 octobre 2026 : deux défauts corrigés ; qualification complète encore ouverte.** Les 564 tests unitaires,
> 55 tests navigateur, Rustdoc et les audits de dépendances passent. La recette native complète a d’abord réussi ses
> 52 tests ; le dernier passage sous charge de compilation en réussit 51 et dépasse le budget Canvas de 5 secondes.
> Le diagnostic des couleurs fournit les valeurs attendues, mais son blocage intermittent antérieur reste ouvert.
> La distribution signée et la qualification Windows de ces sources restent à préparer ; le bundle est désactivé.
> Les modifications restent non commitées.

Historique Windows conservé :

> **État au 29 août 2026 : prototype Viewer et renommage prouvés localement sur Windows, pas application
> distribuable.** Au SHA `82b22e0`, le binaire canonique passe deux redémarrages Tauri puis le smoke WebView2 19/19,
> dont worker, catalogue, renommage/Undo et rendu des trois images sur l'overlay Vulkan. Au SHA `d319fb6`, le benchmark
> release du groupe Tauri/WebView2/worker et le navigateur 20/20 sont verts. Ces preuves Windows ne ferment ni le rejeu
> macOS au même contenu, ni les portes humaines trackpad, multi-écran, veille, accessibilité et énergie. Le bundle reste
> désactivé. Les packages npm et Rust du Viewer portent le nom canonique ; les alias Rust internes, variables
> `ATLAS_*`, binaires de compatibilité, sélecteurs E2E stables et vrais concepts d'atlas GPU restent conservés là où leur
> migration casserait un contrat existant. Les chantiers hors Viewer ne sont pas réévalués par cette mise à jour.

Le dépôt n’utilise ni GitHub Actions ni Dependabot. Un push ne lance aucun calcul et n’envoie aucun artefact : les
validations s’exécutent avec le runner local versionné, séparément sur macOS et Windows.

Le [bilan daté](docs/audit-2026-08-09.md) détaille cette frontière de vérité. La
[roadmap produit vivante](docs/product-roadmap.md) fixe la direction et la
[roadmap de livraison Viewer](docs/viewer-delivery-roadmap.md) attribue chaque lot à Luna, Terra ou Sol avec son niveau
de raisonnement et sa preuve de sortie.

## Ce qui existe aujourd’hui

### Viewer

- shell Tauri 2 et chrome React 19 en thèmes clair/sombre, avec styles persistants neutre macOS et Shadcn ;
- viewport, caméra, scène spatiale, picking et entrées haute fréquence côté Rust ;
- renderer `wgpu` et atlas de textures ;
- catalogue local SQLite avec WAL et FTS5 ;
- scan récursif des formats raster courants, composites Photoshop PSD/PSB, SVG, AVIF/AV1, JPEG XL et HEIC/HEIF natif sur macOS et Windows, pagination de la grille et modes Grid, Canvas,
  Focus et Comparaison 2–6 images ; la
  comparaison conserve le lot, distingue l’image active, la parcourt au clavier ou par boutons et revient de Focus
  sans perdre la sélection ;
- interface spatiale inspirée d’Atlas activable en option, sans remplacer le chrome Quiet Gallery classique ;
- positions libres persistantes par bibliothèque dans Canvas, déplacées directement par le moteur natif avec une
  seule écriture sémantique à la fin du geste et un contrôle pour recentrer la sélection ;
- panneau de personnalisation persistant permettant une vue `Image seule` ou le masquage indépendant de la barre
  d’outils, de l’état, des panneaux, des collections, favoris, retouches, rotations et contrôles de zoom ; le panneau
  reste récupérable par `Cmd/Ctrl+,` et permet aussi de régler le zoom et huit raccourcis du viewer ;
- rail de sources permettant de rouvrir et de basculer entre les bibliothèques locales récemment indexées ;
- collections manuelles persistantes : création depuis la sélection courante, vue isolée, navigation Focus bornée,
  ajout/retrait et suppression sans copier ni déplacer les originaux ; leurs compteurs restent propres à la
  bibliothèque active ;
- sélection, notation, favoris, labels, rotation, crop et redressement non destructifs ;
- worker média Rust séparé, relançable, avec previews 160/640 px et cache disque ;
- socle de tests, E2E navigateur/Tauri et benchmarks synthétiques.

Les formats actuellement indexés et décodés sont JPEG/JFIF, PNG/APNG, WebP, GIF, BMP, ICO, TIFF, TGA, DDS
(DXT1/3/5 et DX10 BC1/2/3), QOI, PNM/PAM/PBM/PGM/PPM, HDR/RGBE, OpenEXR, farbfeld, les composites aplatis
Photoshop PSD/PSB, JPEG 2000 JP2/J2K/J2C/JPC/JPF/JPG2, SVG/SVGZ, AVIF (image AV1), JPEG XL et les aperçus JPEG
embarqués des RAW DNG, CR2, CR3, NEF, NRW, ARW, SR2, SRF, RAF, ORF, RW2, PEF et SRW.
Le RAW Browse ne développe pas la mosaïque capteur : il sélectionne le plus grand aperçu JPEG décodable sous 100 MP,
borne le conteneur à 256 Mio et conserve le décodage dans le worker séparé. SVG et SVGZ sont rasterisés dans ce worker
avec une limite de 16 Mio appliquée à la source compressée
et décompressée, une limite de 250 MP et sans accès aux images locales référencées par le document ; ils ne sont jamais
interprétés comme contenu actif par le WebView. AVIF, JPEG 2000 et JPEG XL utilisent des décodeurs Rust dans ce même
worker et ne dépendent pas d’un codec système. JPEG 2000 accepte les conteneurs JP2 et les codestreams Part 1 bruts,
préserve l’alpha, convertit les profils ICC/CMJN vers sRGB et demande une résolution réduite avant la reconstruction ;
la source reste bornée à 256 Mio et 250 MP. Sur macOS 13+, HEIC, HEIF, HIF et la
première image des séquences HEICS passent par ImageIO dans le worker séparé. Sur Windows, ces extensions passent par
WIC avec détection explicite du codec ; l’extension Microsoft HEIF Image Extensions et le codec HEVC requis doivent être
installés. Dans les deux cas, les pixels restent hors de l’IPC Tauri. Les PSD/PSB sont bornés à 256 Mio et 50 MP : le
worker lit uniquement leur composite de compatibilité bitmap, niveaux de gris, indexé, RGB(A) ou CMJN en 1/8/16 bits,
avec compression brute, PackBits/RLE, ZIP ou prédiction ZIP 8 bits. Il ne reconstruit jamais les calques. Les documents
sans composite aplati, Lab/Duotone/multicanal, 32 bits ou prédiction ZIP 16 bits restent donc explicitement non pris en
charge. Les formats animés sont ouverts comme images fixes dans cette tranche. Les autres variantes DDS, les RAW sans
aperçu JPEG compatible, le développement des pixels capteur, PDF et les images encodées en AV2 restent hors de la
matrice validée ; les compositions JPX/multiples et HTJ2K ne sont pas revendiquées non plus. L’application ne prétend
pas les décoder.

Ces éléments compilent et passent leurs tests sur la machine de reprise macOS. Le viewport GPU, l’IPC et le worker
doivent également passer le profil natif local sur Windows au même commit, y compris le nouveau scénario HEIC/WIC ; les
corpus réels, le mixed-DPI et les mesures prolongées restent à établir.

### Capture

Le workspace contient des contrats Rust pour la couleur, le HDR, les surfaces partagées et les artefacts de livraison,
ainsi qu’un laboratoire HDR synthétique. Il ne contient encore ni backend ScreenCaptureKit, ni Windows Graphics
Capture, ni outil d’annotation. La capture restera isolée dans un exécutable ou processus dédié afin de ne pas étendre
les permissions du viewer.

### Renommage et IA

Le socle Rust sait produire un plan déterministe, détecter collisions/cycles, journaliser jusqu’à 10 000 entrées,
publier par staging sibling sans écrasement, reprendre une interruption par empreinte native exacte puis mettre à jour
localisations, FTS et journal dans une transaction SQLite. Les UUID d’asset/localisation, transformations, classements,
tags, notes et caches sont conservés. Undo est un nouveau plan inverse vérifié : un fichier remplacé par un tiers le
bloque avant toute mutation. La reprise d'un Undo interrompu est idempotente. Au démarrage, le shell termine les
opérations cohérentes avant d'exposer le Viewer et conserve les conflits pour intervention sans les deviner. Un
rollback pré-achèvement remet d'abord les publications en staging, puis restaure les noms sources sans écraser
d'occupant tiers ; une interruption du rollback est elle aussi reprise au démarrage. Les commandes Tauri
d’aperçu/exécution gardent les chemins privés dans Rust, l’aperçu est un token mémoire borné confirmé par le hash exact
du plan, et un retry relit le journal terminal. L’inspecteur Base UI couvre aperçu, confirmation, exécution, Undo,
Resume et rafraîchissement du catalogue. Les preuves natives macOS et Windows couvrent le flux de base ; les
diagnostics détaillés par ligne, Magika et l’assistance sémantique IA restent à construire.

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
cargo fetch --locked
python3.12 -m venv .venv
source .venv/bin/activate
python -m pip install -r requirements-dev.txt
npm run doctor
npm run dev
```

Le profil `quality` requiert les versions contrôlées de `taplo-cli`, `cargo-nextest`, `cargo-deny`, `cargo-llvm-cov`
et `cargo-machete`. Les audits réseau ajoutent `cargo-audit`; la couverture requiert aussi le composant Rust LLVM :

```bash
rustup component add llvm-tools-preview
npm run quality:tools
```

Sur macOS, les cinq binaires Cargo sont disponibles via Homebrew, sauf `cargo-machete` qui s’installe avec Cargo. Sous
Windows, installez les versions indiquées par `npm run quality:tools`; le runner n’installe jamais un outil ou une
dépendance implicitement.

Sous PowerShell, activez l’environnement avec `.venv\Scripts\Activate.ps1`. Sans activation, le Python des validations
peut être choisi explicitement avec
`INFINITE_VIEWER_PYTHON=/chemin/vers/python npm run verify:local -- --profile fast`.

`npm run dev` ouvre le chrome dans le navigateur avec des réponses natives simulées lorsque Tauri est absent.

Pour le shell desktop, après installation des prérequis Tauri :

```bash
npm run tauri:dev --workspace @infinite-viewer/desktop
```

## Validation locale sans crédit GitHub

Le runner local expose cinq profils : `fast`, `quality`, `native`, `performance` et `full`. Il échoue au premier gate
rouge, assainit les rapports et écrit son manifeste dans `artifacts/validation/local-gates-<profil>.json`, dossier
ignoré par Git. Le manifeste distingue `passed` de `evidenceEligible` : un arbre Git sale peut servir au diagnostic,
jamais à prouver un jalon. Aucun profil ne pousse de code, ne publie de rapport et ne déclenche de service hébergé.

Pour une boucle courte puis une revue complète hors ligne de la qualité statique et des tests :

```bash
npm run verify:local -- --profile fast
npm run verify:local -- --profile quality
```

Les preuves natives et de performance sont propres à l’OS. Choisissez un alias de machine stable et non personnel,
par exemple le modèle CPU/GPU et la quantité de RAM, puis gardez le même alias pour comparer deux commits.

Sous macOS :

```bash
export INFINITE_VIEWER_BENCH_MACHINE="iv-macos-arm64-m3-36gb"
npm run verify:local -- --profile native
npm run verify:local -- --profile performance
```

Sous PowerShell Windows :

```powershell
$env:INFINITE_VIEWER_BENCH_MACHINE = "iv-windows-x64-r7-32gb-rtx4070"
npm run verify:local -- --profile native
npm run verify:local -- --profile performance
```

Avant un jalon, `npm run verify:local -- --profile full` exécute toutes les couches sur l’hôte courant. Une livraison
macOS **et** Windows exige deux exécutions `full` au même SHA ; le résultat d’un OS ne prouve jamais l’autre.

Le runner force ses sous-processus hors ligne par défaut. La commande suivante ajoute explicitement les audits npm/Rust
susceptibles de consulter les registres ; ils ne publient aucun artefact.

```bash
npm run verify:local -- --profile quality --with-dependency-audits
```

`npm run verify:local -- --profile full --plan` affiche la séquence sans l’exécuter.

### Générer un corpus synthétique

Les corpus de validation sont générés localement et ne contiennent aucune image utilisateur. Le générateur refuse un
dossier non vide, fixe sa seed et écrit un manifeste de hashes avec uniquement des chemins relatifs :

```bash
npm run generate:corpus -- --profile smoke --output generated-corpora/smoke
npm run generate:corpus -- --profile load-10k --output generated-corpora/load-10k
npm run generate:corpus -- --profile decode-range --output generated-corpora/decode-range
```

`load-10k` exerce l’indexation avec de petits médias ; `decode-range` couvre séparément des dimensions de 1 à 40 MP
sans imposer 10 000 images haute résolution. Les fichiers générés, les pixels de test et les rapports restent sur la
machine qui les a produits. Les rapports agrégés et assainis sont conservés sous `artifacts/` pour comparaison locale.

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

Le workspace Cargo déclare des `default-members` : sans `-p` ni `--workspace`, `cargo check`, `cargo clippy`,
`cargo test` et `cargo nextest run` ne compilent que la fermeture V1 (shell, worker média, harnais de benchmark,
sidecar Magika et leurs dépendances). Les crates de capture, de livraison, de providers, de secrets et les
trois laboratoires restent membres : `npm run cargo:check:deferred` les vérifie, et les profils `quality` et
`full` continuent de les prouver explicitement.

## Documentation

- [Plan Photo, Grille et Moodboards — recentrage sur les dossiers](docs/plans/2026-09-08-folder-viewer-plan.md)
- [Matrice de validation du nouveau parcours](docs/plans/2026-09-08-folder-viewer-tests.md)
- [Dossier de transmission à Grok](docs/handoffs/grok-folder-viewer.md)
- [Roadmap produit vivante](docs/product-roadmap.md)
- [Roadmap macOS — reprise après Linux, IA et effort](docs/macos-delivery-roadmap.md)
- [Roadmap de livraison Viewer détaillée par IA et effort](docs/viewer-delivery-roadmap.md)
- [Registre d’exécution technique et preuves historiques](docs/execution-roadmap.md)
- [Baseline reproductible de Phase 0](docs/phase-0-baseline.md)
- [Checklist packaging](docs/packaging-checklist.md)
- [Audit de reprise du 9 août 2026](docs/audit-2026-08-09.md)
- [Architecture](docs/architecture.md)
- [Statut d’implémentation historique](docs/implementation-status.md)
- [Stratégie qualité](docs/quality-strategy.md)
- [Budgets de performance](docs/performance-budgets.md)
- [Décisions d’architecture](docs/adr/)
- [Contribuer](CONTRIBUTING.md)

Le code d’Infinite Viewer est distribué sous [licence MIT](LICENSE), choisie le 16 octobre 2026.
Les dépendances et le code tiers conservent leurs propres licences et notices. La qualification du paquet
de distribution reste suivie dans le [tableau V1](docs/v1-status.md).

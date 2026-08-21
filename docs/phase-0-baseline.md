# Phase 0 — baseline reproductible

> Baseline historique vérifiée le 9 août 2026 au commit `5cd4c94`, puis vérité Viewer Windows rafraîchie le 21 août 2026. Ce document distingue volontairement les SHA prouvés sur chaque hôte de ce qui reste à rejouer au même contenu.

## Matrice de vérité

| Sujet               | Verdict            | Preuve disponible                                                             | Frontière                                                                    |
| ------------------- | ------------------ | ----------------------------------------------------------------------------- | ---------------------------------------------------------------------------- |
| dépôt               | prouvé             | dépôt GitHub privé `JLG-WOCFR-DEV/Infinite-viewer`, branche `main`            | historique antérieur au déplacement non récupéré                             |
| Rust local          | prouvé séparément  | macOS `full` historique `5cedf95` ; packages Viewer Windows verts à `82b22e0` | même profil `full` au même SHA courant reste requis                          |
| frontend local      | prouvé sur Windows | format, oxlint type-aware, types, 185 tests et Chrome 20/20                   | React Doctor conserve une dette préexistante ; rejeu macOS courant requis    |
| navigateur          | prouvé sur Windows | WebdriverIO Chrome 151 et Axe A/AA 20/20 à contenu `d319fb6`                  | ne remplace pas l’intégration Tauri native ni le rejeu macOS                 |
| desktop natif       | prouvé sur Windows | restart 1/1 + 1/1 et smoke WebView2 19/19 à `82b22e0`                         | macOS courant et portes humaines matérielles restent                         |
| performance         | prouvé sur Windows | V15 soak/input `5baafc0` et process B17 `d319fb6`                             | énergie, bundle réel et même protocole macOS restent                         |
| corpus média        | prouvé sur Windows | 10k Grid→Focus, worker/cache et trois textures Vulkan dans le smoke natif     | corpus optimisé au même SHA macOS/Windows reste requis                       |
| Viewer              | présent, incomplet | scan, grille/Canvas/Focus, classement, géométrie, recherche, cache et restart | trackpad/écrans/veille/AT humains et macOS courant restent                   |
| renommage produit   | prouvé sur Windows | preview, mutation, journal, recovery, Resume et Undo dans le smoke Tauri      | preuve macOS au même SHA et revue humaine restent                            |
| capture native      | absent             | contrats `capture-core` et laboratoire HDR synthétique                        | aucun ScreenCaptureKit, WGC, overlay, save ou clipboard                      |
| packaging           | absent             | checklist préparatoire                                                        | bundle désactivé, CSP et identité finale non décidés                         |
| automation hébergée | désactivée         | aucun workflow GitHub Actions ni configuration Dependabot                     | un push ne constitue aucune preuve ; les profils locaux sont seuls autorisés |

L’[audit de reprise](audit-2026-08-09.md) est une photographie historique du début de l’intervention. Les corrections
postérieures sont décrites par le README, la roadmap produit et cette matrice ; on ne doit pas transformer les constats
initiaux de l’audit en état courant.

## Versions supportées

| Outil   | Version attendue                       | Fichier d’autorité                        |
| ------- | -------------------------------------- | ----------------------------------------- |
| Rust    | 1.96                                   | `rust-toolchain.toml`                     |
| Node.js | branche LTS 22, minimum 22.18          | `.nvmrc`, `package.json#engines`          |
| npm     | 10.9.2                                 | `package.json#packageManager`             |
| Python  | 3.12                                   | `.python-version`, `requirements-dev.txt` |
| Taplo   | installation locale vérifiée au départ | `.taplo.toml`, `npm run quality:tools`    |

Node 26, le Python système 3.9 de macOS et un Cargo sans `--locked` ne sont pas des environnements de preuve.

## Reproduction depuis un clone neuf

### Commun aux deux plateformes

```bash
git clone git@github.com:JLG-WOCFR-DEV/Infinite-viewer.git
cd Infinite-viewer
nvm install 22
nvm use 22
npm ci
cargo fetch --locked
python3.12 -m venv .venv
```

Sous macOS/Linux :

```bash
source .venv/bin/activate
python -m pip install --requirement requirements-dev.txt
```

Installez ensuite les versions exactes annoncées par `npm run quality:tools` et le composant de couverture :

```bash
rustup component add llvm-tools-preview
npm run quality:tools
```

Le diagnostic sans argument liste les outils absents. Les profils `quality` et `full` les traitent comme bloquants ;
aucune installation réseau n’est lancée implicitement.

Sous PowerShell :

```powershell
.venv\Scripts\Activate.ps1
python -m pip install --requirement requirements-dev.txt
```

Les dépendances système Tauri restent propres à l’OS. Le diagnostic ne les installe pas implicitement :

```bash
npm run doctor:strict
```

### Gates locales

```bash
npm run verify:local -- --profile fast
npm run verify:local -- --profile quality
```

Le profil `quality` est le point d’entrée de preuve : son manifeste relie les commandes au commit et à l’hôte courants.

Le runner force ses sous-processus hors ligne. Pour la revue de dépendances manuelle, exécutez séparément :

```bash
npm run verify:local -- --profile quality --with-dependency-audits
```

Ce flag autorise les audits à consulter les registres npm/Rust ; il n’autorise aucun upload d’artefact. `--plan`
permet d’inspecter la séquence avant exécution.

### Gates natives et performance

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

Le binaire Windows utilise l’extension `.exe`, gérée par le runner. Avant un jalon, le profil `full` doit passer sur les
deux plateformes au même SHA :

```bash
npm run verify:local -- --profile full
```

## Identité machine et conservation

Une preuve conserve le SHA, l’OS, l’architecture, le CPU, le GPU, la RAM, les caractéristiques d’écran utiles et les
versions des outils. `INFINITE_VIEWER_BENCH_MACHINE` fournit un alias stable et non personnel ; il ne doit contenir ni hostname,
ni nom d’utilisateur, ni numéro de série. Les commandes suivantes permettent de contrôler les données avant le run.

Sous macOS :

```bash
git rev-parse HEAD
sw_vers
uname -m
sysctl -n machdep.cpu.brand_string
sysctl -n hw.memsize
system_profiler SPDisplaysDataType | awk -F': ' '/Chipset Model|Resolution|Metal Support/ { print $1 ": " $2 }'
node --version && npm --version && rustc --version
```

Sous PowerShell Windows :

```powershell
git rev-parse HEAD
Get-ComputerInfo | Select-Object WindowsProductName, WindowsVersion, OsArchitecture
Get-CimInstance Win32_Processor | Select-Object Name
Get-CimInstance Win32_PhysicalMemory | Measure-Object Capacity -Sum
Get-CimInstance Win32_VideoController | Select-Object Name
node --version; npm --version; rustc --version
```

Les manifestes (`artifacts/validation/local-gates-<profil>.json`), logs, captures d’échec et JSON restent sous
`artifacts/`, répertoire ignoré par Git. Ils sont assainis localement et ne sont jamais envoyés automatiquement. Ne
copiez pas dans ces preuves un chemin de bibliothèque, un contenu média utilisateur ou les identifiants matériels
exclus ci-dessus.

## Corpus synthétiques

```bash
npm run generate:corpus -- --profile smoke --output generated-corpora/smoke
npm run generate:corpus -- --profile load-10k --output generated-corpora/load-10k
npm run generate:corpus -- --profile decode-range --output generated-corpora/decode-range
npm run verify:local -- --profile performance
```

Le générateur refuse un dossier non vide. `load-10k` mesure l’indexation avec de petits JPEG/PNG ; `decode-range`
isole le coût des dimensions 1–40 MP. Le manifeste contient uniquement des chemins relatifs, dimensions, résultats
attendus et hashes. Les images générées restent locales et ignorées par Git.

## Règle de verdict

- `PASS local` signifie que le profil exact a terminé sur le commit, l’OS et la machine cités.
- `FAIL` signifie qu’au moins un gate exécuté a échoué ; le run reste rouge après tout retry de diagnostic.
- `non prouvé` n’est ni un succès ni un échec ; la fonctionnalité ne franchit pas sa porte tant que la preuve manque.
- Un retry peut produire des logs supplémentaires, jamais changer le verdict d’une exécution flaky.
- Un résultat macOS ne peut pas être extrapolé à Windows, et réciproquement.

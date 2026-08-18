# Atlas — Roadmap de développement ultra détaillée

> [!IMPORTANT]
> **Document historique.** Cette vision Atlas conserve les recherches et décisions préparatoires du projet d’origine,
> mais ses statuts, son périmètre et son calendrier ne décrivent plus l’exécution courante d’Infinite Viewer. Utiliser
> la [roadmap produit vivante](product-roadmap.md) comme source de vérité et l’[audit du 9 août
> 2026](audit-2026-08-09.md) pour l’état observé lors de la reprise.

> Statut : architecture validée, prête à entrer en exécution
>
> Cible : application desktop créative cross-platform, locale-first, dédiée à la consultation, l’organisation et la composition spatiale de grandes bibliothèques d’images.
>
> Architecture privilégiée : **Tauri 2 + React + Base UI + styleX pour le chrome ; Rust + wgpu pour le viewport, la caméra, les entrées haute fréquence, le scene graph, le picking et le cache GPU ; worker média Rust hors-processus ; SQLite/FTS5 pour le catalogue.**

---

## 0. Décisions fermes

### 0.1 Renderer et viewport

- Le viewport V1 est construit directement en **Rust + wgpu**.
- Il n’existe pas de version Skia provisoire destinée à être remplacée plus tard.
- La caméra, le pan, le zoom, l’inertie, le culling, les LOD, le picking, les sélections, le lasso et les animations spatiales appartiennent au moteur Rust.
- Aucun aller-retour React ↔ Rust ne doit être requis à chaque frame.
- React reçoit des états sémantiques et envoie des commandes métier ; il ne pilote pas la boucle de rendu.

### 0.2 UI

- React est responsable du chrome : sidebar, toolbar, inspector, dialogs, menus, command palette, onboarding, préférences et états de progression.
- Base UI fournit les primitives accessibles.
- styleX porte les tokens, variantes et styles applicatifs.
- L’interface suit la direction **Quiet Gallery** : image-first, densité professionnelle, pas de gradient décoratif, pas de glassmorphism, pas de violet, dark/light, accent jaune pastel réservé aux états interactifs.

### 0.3 Média

- Les codecs et traitements lourds sont isolés dans un worker Rust distinct.
- Le worker peut être relancé après crash sans fermer l’application.
- Les buffers décodés volumineux transitent par mémoire partagée ou fichier mappé ; seuls les descripteurs et métadonnées passent par le canal de contrôle.
- Le GPU effectue encore un upload : « zero-copy » désigne ici l’IPC, pas un transfert magique CPU → VRAM sans copie.

### 0.4 Données

- SQLite + WAL + FTS5 constitue la source locale de vérité.
- Les originaux ne sont jamais modifiés automatiquement.
- Rotation, recadrage et redressement sont non destructifs et versionnés.
- Les sidecars sont optionnels et servent à la portabilité, pas à remplacer la base locale.

### 0.5 Produit V1

La V1 doit au minimum fournir :

- import de dossiers ;
- indexation incrémentale ;
- grille fluide ;
- mode Focus ;
- filmstrip ;
- navigation clavier et trackpad ;
- favoris, notes, labels et tags ;
- recherche ;
- collections ;
- rotation 90° ;
- crop libre et ratios ;
- redressement fin ;
- annulation/rétablissement ;
- boards Canvas ;
- sélection multiple et lasso ;
- comparaison ;
- plein écran ;
- export d’une version transformée ;
- packaging signé macOS et Windows.

Le mode Infinity peut être livré en bêta dans la V1 ou stabilisé en V1.1 selon les résultats du Viewport Lab.

---

# 1. Architecture cible

```mermaid
flowchart LR
    subgraph React["Chrome React"]
        Sidebar
        Toolbar
        Inspector
        Dialogs
        Palette["Command Palette"]
    end

    subgraph RustApp["Processus principal Rust"]
        Commands["Command Bus"]
        Viewport["Viewport Engine"]
        Renderer["Renderer wgpu"]
        Catalog["Catalog Store"]
        A11y["Virtual Accessibility Tree"]
    end

    subgraph Worker["Media Worker Rust"]
        Scan["Scanner / Metadata"]
        Decode["Decode / RAW preview"]
        Lod["LOD Builder"]
        Color["ICC / LUT preparation"]
    end

    subgraph Storage["Stockage"]
        DB["SQLite + FTS5 + WAL"]
        Cache["Cache disque content-addressed"]
        Originals["Originaux"]
    end

    React -->|Commandes haut niveau| Commands
    Commands --> Viewport
    Commands --> Catalog
    Viewport --> Renderer
    Viewport --> A11y
    Catalog --> DB
    Catalog --> Worker
    Worker --> Originals
    Worker --> Cache
    Worker -->|Mémoire partagée + événements| Renderer
    Viewport -->|État sémantique| React
    Catalog -->|Résultats / progression| React
```

## 1.1 Frontière React ↔ Rust

### Commandes React → Rust

```text
OpenRoot
OpenCollection
SetLayoutMode
SetSelection
RevealAsset
EnterFocus
ExitFocus
EnterCropMode
SetCropRatio
RotateSelection
ApplyRating
ApplyTag
CreateBoard
MoveBoardNodes
Undo
Redo
ExportSelection
```

### Événements Rust → React

```text
CatalogProgressChanged
VisibleAssetRangeChanged
SelectionChanged
FocusedAssetChanged
HoverChanged
GeometryEditChanged
UndoStateChanged
WorkerHealthChanged
PerformanceWarning
ExportProgressChanged
```

### Interdits dans le chemin critique

- envoyer la position de caméra en JSON 120 fois par seconde ;
- demander à React de recalculer les rectangles visibles ;
- demander à Rust de décoder une miniature à chaque événement de molette ;
- renvoyer une image encodée base64 dans une commande Tauri ;
- allouer des milliers d’objets JS ou Rust dans la boucle de frame.

---

# 2. Structure du monorepo

```text
atlas/
├── Cargo.toml
├── package.json
├── package-lock.json
├── apps/
│   └── desktop/
│       ├── package.json
│       ├── vite.config.ts
│       ├── src/
│       │   ├── app/
│       │   ├── components/
│       │   ├── features/
│       │   ├── stores/
│       │   ├── services/
│       │   ├── styles/
│       │   └── main.tsx
│       └── src-tauri/
│           ├── Cargo.toml
│           ├── tauri.conf.json
│           └── src/
├── crates/
│   ├── atlas-app/              # orchestration du processus principal
│   ├── viewport-engine/        # caméra, scène, culling, picking, animations
│   ├── renderer-wgpu/          # pipelines, atlas, uploads, texte, passes
│   ├── geometry-core/          # crop, rotation, matrices, espaces de coordonnées
│   ├── catalog-store/          # SQLite, FTS5, migrations, requêtes
│   ├── media-protocol/         # contrats worker, identifiants, erreurs
│   ├── media-worker/           # scanner, decode, LOD, métadonnées
│   ├── cache-store/            # cache disque content-addressed
│   ├── platform-integration/   # fenêtre, DnD, corbeille, menus, DPI, veille
│   ├── accessibility-bridge/   # arbre virtuel et focus OS
│   ├── atlas-bench/            # scénarios reproductibles
│   └── test-corpus/            # génération et descripteurs de corpus
├── packages/
│   ├── ui/                     # design system React
│   ├── contracts/              # types TS et décodeurs des événements
│   ├── icons/
│   └── test-utils/
├── docs/
│   ├── roadmap.md
│   ├── architecture.md
│   ├── performance-budgets.md
│   ├── data-model.md
│   ├── ux-spec.md
│   └── adr/
├── scripts/
│   ├── generate-corpus.ts
│   ├── run-benchmarks.ts
│   ├── package-macos.sh
│   └── package-windows.ps1
└── .github/
    └── workflows/
```

---

# 3. ADR obligatoires avant le premier développement produit

| ADR     | Sujet                     | Décision attendue                                         |
| ------- | ------------------------- | --------------------------------------------------------- |
| ADR-001 | Renderer                  | wgpu natif dès V1                                         |
| ADR-002 | Frontière UI              | React = chrome, Rust = viewport haute fréquence           |
| ADR-003 | Hébergement de la surface | wgpu derrière WebView transparent ou child surface native |
| ADR-004 | Entrées                   | caméra et gestes capturés côté Rust                       |
| ADR-005 | Média                     | worker hors-processus relançable                          |
| ADR-006 | IPC volumineux            | mémoire partagée / mmap + canal de contrôle               |
| ADR-007 | Catalogue                 | SQLite WAL + FTS5 + actor DB                              |
| ADR-008 | Cache                     | LOD content-addressed + CPU LRU + GPU atlas LRU           |
| ADR-009 | Géométrie                 | transformations non destructives, ordre canonique         |
| ADR-010 | Colorimétrie              | profil source → transform préparée CPU → application GPU  |
| ADR-011 | Accessibilité             | arbre virtuel limité au viewport et au focus logique      |
| ADR-012 | Packaging                 | macOS/Windows testés dès la phase fondation               |

---

# 4. Budgets de performance

## 4.1 Frame et interaction

| Mesure                     |                       Cible |             Seuil d’échec du lab |
| -------------------------- | --------------------------: | -------------------------------: |
| Frame time p50             |                      ≤ 5 ms |                        > 8,33 ms |
| Frame time p95             |                   ≤ 8,33 ms |                          > 12 ms |
| Frame time p99             |                     ≤ 12 ms |                          > 20 ms |
| Input-to-photon            |                     < 16 ms |                          > 25 ms |
| Pan/zoom continu           | 120 Hz sur écran compatible |          chutes répétées < 90 Hz |
| Allocation boucle de frame |              proche de zéro | croissance continue / GC visible |

## 4.2 Chargement

| Mesure                                                          |                               Cible |
| --------------------------------------------------------------- | ----------------------------------: |
| Premier rendu grille, collection déjà indexée de 1 000 éléments |                            < 500 ms |
| Affichage d’un placeholder après ouverture                      |                            < 100 ms |
| Passage image suivante déjà préchargée                          |         perceptuellement instantané |
| Apparition de la LOD exacte après fin de geste                  |                    < 150 ms médiane |
| Recherche FTS sur 100 000 assets                                | < 100 ms pour les requêtes usuelles |

## 4.3 Mémoire

Politique adaptative proposée :

```text
Profil Low Memory
- GPU / mémoire unifiée : 256 MB
- CPU decoded cache : 512 MB
- Worker : 512 MB

Profil Standard
- GPU / mémoire unifiée : 512 MB
- CPU decoded cache : 1 GB
- Worker : 1 GB

Profil High
- GPU / mémoire unifiée : 1 GB
- CPU decoded cache : 2 GB
- Worker : 2 GB
```

Le budget n’est jamais un nombre d’images ; il est exprimé en octets et tient compte du coût de reconstruction.

## 4.4 Énergie

- pause du rendu continu lorsque la fenêtre est masquée ;
- réduction de fréquence en état idle ;
- pas de polling permanent du filesystem ;
- benchmark énergétique sur portable ;
- cible indicative : rester sous 15 W lors d’une navigation soutenue sur MacBook récent.

---

# 5. Moteur spatial

## 5.1 Coordonnées

```rust
pub struct Camera {
    pub world_center: glam::DVec2,
    pub log2_zoom: f64,
    pub viewport_px: glam::Vec2,
    pub dpi_scale: f32,
}
```

- monde en `f64` ;
- conversion GPU relative à l’origine caméra en `f32` ;
- zoom stocké en `log2` ;
- origine recentrée lorsque la caméra s’éloigne ;
- aucune coordonnée de layout dépendante du DPI.

## 5.2 Layout providers

```rust
pub trait LayoutProvider {
    fn update(&mut self, input: LayoutInput) -> LayoutDelta;
    fn query_visible(&self, world_rect: WorldRect, overscan: f64) -> VisibleSet;
    fn hit_test(&self, world_point: DVec2) -> HitResult;
    fn navigation_target(&self, from: NodeId, direction: Direction) -> Option<NodeId>;
}
```

Implémentations :

- `GridLayout` : calcul direct par lignes/colonnes, sans R-tree pour les cas réguliers ;
- `CanvasLayout` : R-tree ou spatial hash pour les nœuds libres ;
- `InfinityLayout` : index hiérarchique + politique de densité/LOD ;
- `FocusLayout` : une image centrale + filmstrip virtuel ;
- `CompareLayout` : 2 à 6 images synchronisées.

## 5.3 Scene graph minimal

```rust
pub struct SceneNode {
    pub id: NodeId,
    pub asset_id: AssetId,
    pub bounds: WorldRect,
    pub z_index: i32,
    pub opacity: f32,
    pub geometry_revision: u64,
    pub style_flags: NodeStyleFlags,
}
```

Le scene graph ne contient pas de widgets UI. Les badges, bordures et overlays sont des passes ou instances de rendu.

## 5.4 Picking

V1 :

- index spatial CPU ;
- test précis après filtre grossier ;
- support des nœuds tournés par matrice inverse ;
- priorité au plus haut `z_index` ;
- lasso par requête rectangle puis test géométrique.

Escalade possible :

- render target d’ID pour les scènes très superposées ;
- lecture asynchrone d’un pixel de picking ;
- jamais de lecture GPU synchrone dans le chemin du pointeur.

## 5.5 Animations

- springs analytiques, pas d’intégration instable dépendante du framerate ;
- animations interrompables ;
- conservation de vitesse lors d’une nouvelle impulsion ;
- mode `prefers-reduced-motion` ;
- suppression automatique des animations lorsque trop d’éléments sont concernés.

---

# 6. Renderer wgpu

## 6.1 Passes de rendu

```text
1. Clear / canvas background
2. Image instances
3. Shadows and stack depth
4. Selection and hover outlines
5. Crop / transform overlay
6. Labels and badges
7. Debug / performance HUD
```

## 6.2 Batching

- quads instanciés ;
- un buffer d’instances par frame avec ring buffer ;
- regroupement par atlas page et sampler ;
- texture atlases par LOD ;
- limitation du nombre de bind-group changes ;
- pas d’une texture/bind group par image visible.

## 6.3 Atlas de textures

Proposition initiale :

```text
LOD-160  : atlas 4096², tuiles 192² avec padding
LOD-320  : atlas 4096², tuiles 352² avec padding
LOD-640  : atlas 4096² ou 8192² selon limite device
LOD-1280 : textures individuelles ou pages dédiées
LOD-Focus: texture dédiée, éviction pondérée
```

Chaque entrée stocke :

```rust
pub struct TextureResidency {
    pub atlas_page: AtlasPageId,
    pub uv: [f32; 4],
    pub byte_cost: u64,
    pub last_used_frame: u64,
    pub rebuild_cost: RebuildCost,
}
```

## 6.4 Uploads

- decode en worker ;
- réception dans un buffer partagé ;
- copie vers staging buffer ;
- upload plafonné par frame ;
- priorité : Focus > visible > overscan > voisin temporel > background ;
- aucune rafale d’uploads non bornée ;
- métriques séparées decode / attente / upload / première utilisation.

## 6.5 LOD

- seuils avec hystérésis ;
- préchargement de la LOD suivante pendant un zoom lent ;
- `latest-wins` lors d’un zoom rapide ;
- cross-fade court seulement lorsque la texture supérieure est disponible ;
- ne jamais dégrader une texture déjà suffisante pendant un geste.

## 6.6 Texte

- texte du viewport via atlas de glyphes GPU ;
- shaping Unicode hors boucle critique ;
- labels absents aux faibles niveaux de zoom ;
- labels React uniquement pour menus/popovers, pas pour des milliers de nœuds.

---

# 7. Worker média

## 7.1 États

```text
Stopped
Starting
Ready
Busy
Degraded
Crashed
Restarting
```

## 7.2 Priorités

| Priorité | Requête                                    |
| -------: | ------------------------------------------ |
|       P0 | image Focus ou crop actif                  |
|       P1 | images visibles                            |
|       P2 | overscan autour du viewport                |
|       P3 | voisins du filmstrip / navigation probable |
|       P4 | génération de cache arrière-plan           |
|       P5 | enrichissement métadonnées non urgent      |

## 7.3 Déduplication et backpressure

Clé de job :

```text
(asset_id, representation_kind, lod, geometry_revision, color_target)
```

Règles :

- une seule requête en vol par clé ;
- plusieurs consommateurs s’abonnent au même job ;
- les requêtes obsolètes sont annulées ;
- la file est bornée ;
- une requête récente P1 remplace une ancienne P2/P3 ;
- les résultats arrivés après invalidation sont rejetés par numéro de génération.

## 7.4 Formats par étape

### Phase initiale

- JPEG ;
- PNG ;
- WebP ;
- TIFF de base ;
- GIF statique pour la miniature ;
- extraction d’orientation EXIF.

### Phase avancée

- RAW via aperçu embarqué en Browse ;
- développement RAW uniquement en Focus/export ;
- HEIC/AVIF/JXL après audit codecs et packaging ;
- vidéo par codecs système avant d’envisager FFmpeg embarqué.

## 7.5 Cache disque

Clé :

```text
content_hash / geometry_revision / decoder_revision / color_target / lod
```

Exemple :

```text
cache/7b/dc/<hash>/g0004/decoder-3/srgb/lod-640.webp
```

Le cache doit supporter :

- nettoyage LRU ;
- limite disque configurable ;
- validation atomique ;
- fichiers temporaires puis rename ;
- reconstruction après corruption ;
- statistiques par représentation.

---

# 8. Catalogue et modèle de données

## 8.1 Tables principales

```text
roots
assets
asset_locations
asset_metadata
collections
collection_items
boards
board_nodes
tags
asset_tags
ratings
labels
geometry_edits
cache_entries
import_jobs
saved_searches
recent_actions
```

## 8.2 Asset identity

- `asset_id` interne stable ;
- identité initiale : file ID OS + taille + mtime lorsque disponible ;
- hash BLAKE3 calculé en arrière-plan ;
- détection de déplacement sans perdre notes/tags ;
- chemin traité comme une localisation, pas comme l’identité définitive.

## 8.3 SQLite actor

- un writer dédié ;
- WAL activé ;
- lectures via connexions séparées ;
- migrations versionnées ;
- batch d’insertions ;
- pas de requêtes SQLite dans la boucle de frame ;
- résultats paginés ou streamés vers le viewport.

## 8.4 FTS5

Indexation :

- nom de fichier ;
- chemin ;
- tags ;
- notes textuelles ;
- appareil ;
- objectif ;
- date ;
- dimensions ;
- type de fichier.

Filtres structurés hors FTS :

```text
rating >= 4
favorite = true
label = yellow
width > 4000
captured_at between ...
missing = false
```

---

# 9. Géométrie non destructive

## 9.1 Modèle

```rust
pub struct GeometryEdit {
    pub quarter_turns: u8,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub straighten_degrees: f32,
    pub crop: Option<NormalizedRect>,
    pub revision: u64,
}
```

## 9.2 Ordre canonique

```text
Pixels source
→ orientation EXIF
→ rotation 90° / miroir
→ redressement fin
→ recadrage
→ transformation du nœud dans le board
→ caméra
→ écran
```

Tous les sous-systèmes réutilisent les mêmes matrices :

- rendu ;
- crop handles ;
- hit-testing ;
- export ;
- masques futurs ;
- comparaison ;
- miniature.

## 9.3 Crop V1

- libre ;
- original ;
- 1:1 ;
- 4:5 ;
- 5:4 ;
- 3:2 ;
- 4:3 ;
- 16:9 ;
- ratio personnalisé ;
- bascule portrait/paysage ;
- grille des tiers ;
- redressement -45°/+45° ;
- calcul du plus grand rectangle valide sans bord vide ;
- annulation de la session ;
- validation dans l’historique global.

## 9.4 Réactivité

Pendant le drag :

- transformation appliquée directement par UV/matrice à la texture en mémoire ;
- aucune régénération de miniature par mouvement ;
- commit unique à la fin ;
- nouvelle miniature générée en arrière-plan ;
- ancienne miniature conservée jusqu’au remplacement.

---

# 10. Design system Quiet Gallery

## 10.1 Tokens

```text
--canvas
--chrome
--surface
--surface-raised
--surface-active
--border
--text
--text-muted
--accent
--accent-contrast
--danger
--warning
--success
```

## 10.2 Règles

- aucun gradient décoratif ;
- ombres courtes et faibles ;
- rayons 6 / 8 / 12 px ;
- espaces sur grille de 4 px ;
- transitions principales 120–180 ms ;
- animations longues réservées aux changements de mode ;
- accent jaune pastel jamais utilisé comme texte fin sur fond clair ;
- focus clavier distinct de la sélection ;
- dark et light dès la première alpha ;
- Geist / Geist Mono si le rendu Windows est validé ;
- adaptations de densité macOS et Windows.

## 10.3 Shell initial

```text
Titlebar / toolbar : 44 px
Sidebar : 248 px redimensionnable
Inspector : 300 px redimensionnable
Filmstrip : 116–160 px
Status bar : 26 px
```

## 10.4 Modes d’espace de travail

- Browse ;
- Organize ;
- Focus ;
- Compare ;
- Board.

Les panneaux sont masquables et redimensionnables en V1. Le docking arbitraire reste hors V1 sauf besoin confirmé.

## 10.5 Découvrabilité

- Command Palette `Cmd/Ctrl+K` ;
- menus contextuels complets ;
- tooltips ;
- raccourcis visibles dans les menus ;
- onboarding léger ;
- « mode découverte » temporaire pour les premières sessions ;
- toasts d’opérations asynchrones ;
- panneau d’activité pour indexation/export.

---

# 11. Accessibilité

## 11.1 Arbre virtuel

L’arbre OS contient :

- le viewport ;
- les éléments visibles ;
- l’élément focalisé ;
- les éléments sélectionnés ;
- un petit overscan logique ;
- les actions disponibles.

Il ne contient jamais les 100 000 assets simultanément.

## 11.2 Clavier

- navigation directionnelle ;
- sélection avec Shift/Cmd/Ctrl ;
- entrée en Focus ;
- retour ;
- renommage ;
- notation ;
- rotation ;
- crop ;
- suppression vers la corbeille ;
- command palette ;
- focus visible.

## 11.3 Réduction de mouvement et contraste

- respect du réglage OS ;
- simulation protanopie/deutéranopie ;
- audit WCAG des composants React ;
- contraste séparé pour texte, bordure de sélection et focus clavier.

---

# 12. Observabilité et outils de debug

## 12.1 Overlay développeur

Affiche :

- FPS ;
- frame p50/p95/p99 ;
- CPU render time ;
- GPU time si disponible ;
- nombre de nœuds visibles ;
- draw calls ;
- atlas pages ;
- VRAM estimée ;
- CPU decoded cache ;
- jobs worker en vol ;
- uploads en attente ;
- LOD hits/misses ;
- input latency estimée.

## 12.2 Vues debug

- bounds de culling ;
- overscan ;
- cellules de l’index spatial ;
- résidences atlas ;
- état des caches ;
- picking IDs ;
- invalidations ;
- timeline des jobs média.

## 12.3 Tracing

- `tracing` structuré en Rust ;
- correlation ID par action utilisateur ;
- logs worker séparés ;
- export de diagnostic anonymisable ;
- aucun chemin utilisateur envoyé sans consentement.

---

# 13. Stratégie de tests

## 13.1 Unitaires

- matrices et espaces de coordonnées ;
- caméra ;
- zoom autour du curseur ;
- culling ;
- LOD et hystérésis ;
- R-tree/spatial hash ;
- crop ;
- rotation ;
- undo/redo ;
- requêtes catalogue ;
- clés de cache ;
- ordonnanceur de jobs.

## 13.2 Property-based

- crop toujours dans les limites après rotation ;
- aller-retour world → screen → world stable ;
- aucune taille négative ;
- sélection/lasso déterministe ;
- éviction respecte le budget ;
- invalidation rejette les résultats obsolètes.

## 13.3 Rendu

- rendu offscreen de scènes déterministes ;
- comparaison par image avec tolérance ;
- corpus sRGB/P3/ICC ;
- multi-DPI ;
- crop/rotation ;
- textures manquantes ;
- récupération après device lost.

## 13.4 Intégration

- import de 100 000 entrées synthétiques ;
- fichiers déplacés ;
- fichiers supprimés ;
- worker tué en plein decode ;
- base verrouillée puis récupérée ;
- arrêt/reprise ;
- mise en veille ;
- disque externe débranché ;
- cache corrompu.

## 13.5 Performance

Scénarios obligatoires :

1. 50 000 nœuds synthétiques avec textures placeholder ;
2. 2 000 miniatures visibles ;
3. « Rambo scroll » sur 100 000 assets ;
4. zoom 10 % → 400 % → 10 % en boucle ;
5. sélection de 1 000 éléments ;
6. déplacement de 100 éléments ;
7. pression mémoire système ;
8. limite GPU 256 MB ;
9. disque externe lent ;
10. fenêtre déplacée entre DPI 1× et 2× ;
11. veille/reprise ;
12. perte/recréation device GPU ;
13. crop/redressement en continu ;
14. comparaison de 6 images ;
15. worker crash/restart.

---

# 14. CI/CD

## 14.1 À chaque pull request

Frontend :

```text
npm ci
oxlint
oxfmt --check
tsc --noEmit
unit tests
React Doctor
```

Rust :

```text
cargo fmt --check
cargo clippy --all-targets --all-features
cargo test --workspace
cargo deny check
```

## 14.2 Nightly

- builds macOS/Windows/Linux ;
- benchmark smoke ;
- rendu offscreen ;
- migrations SQLite depuis anciennes versions ;
- audit licences ;
- génération SBOM ;
- packaging non signé.

## 14.3 Release candidate

- notarisation macOS ;
- signature Windows ;
- installation propre et mise à jour ;
- désinstallation sans supprimer le catalogue utilisateur ;
- rollback ;
- test ARM64 lorsque la cible est activée ;
- matrice GPU Intel/AMD/NVIDIA/Apple.

---

# 15. Roadmap temporelle

> Estimation de référence pour une V1 solide : **26 à 30 semaines de chemin critique**, avec certains lots parallélisables. Elle n’est pas contractuelle ; les portes de sortie techniques sont plus importantes que le calendrier.

## Phase 0 — Fondation et décisions exécutables

**Durée : semaine 1**

### Objectifs

- créer le monorepo ;
- verrouiller les frontières ;
- installer les outils qualité ;
- produire les ADR ;
- mettre en place la CI ;
- lancer un shell Tauri minimal.

### Tâches

- FND-001 : initialiser workspace npm ;
- FND-002 : initialiser workspace Cargo ;
- FND-003 : créer app React/Vite/Tauri ;
- FND-004 : TypeScript strict ;
- FND-005 : oxlint/oxfmt ;
- FND-006 : React Doctor ;
- FND-007 : tracing Rust ;
- FND-008 : format d’erreurs partagé ;
- FND-009 : CI macOS/Windows/Linux ;
- FND-010 : ADR-001 à ADR-012 ;
- FND-011 : feature flags `devtools`, `bench`, `raw`, `video` ;
- FND-012 : règles de contribution et conventions de commits.

### Critères de sortie

- build local macOS et Windows ;
- fenêtre Tauri avec chrome React minimal ;
- crate wgpu compilée ;
- tests et lints exécutés par CI ;
- aucun choix fondamental laissé implicite.

---

## Phase 1 — Viewport Lab natif

**Durée : semaines 2 à 5**

### Lot 1.1 — Surface et composition

- créer une surface wgpu attachée à la fenêtre ;
- tester WebView transparent ;
- tester clipping sous sidebar/inspector ;
- tester popovers React au-dessus ;
- mesurer resize et multi-DPI ;
- tester si les événements pointeur bruts arrivent côté Rust malgré le WebView ;
- prévoir fallback child surface native si nécessaire.

### Porte de décision Tauri

Tauri est conservé si :

- aucun artefact de z-order ;
- popovers et menus fiables ;
- input haute fréquence capturable sans IPC JSON par frame ;
- resize continu fluide ;
- DPI mixte correct ;
- accessibilité du chrome intacte.

Sinon :

- conserver les crates Rust ;
- remplacer uniquement le shell par Slint ou egui ;
- ne pas changer le viewport, le catalogue ou le worker.

GPUI / GPUI Component a été évalué le 18 août 2026 et n’est **pas** ce fallback : c’est un second
renderer GPU, pas un chrome substituable. Voir [gpui-vs-react-chrome.md](gpui-vs-react-chrome.md).

### Lot 1.2 — Caméra et input

- pan souris ;
- pan trackpad ;
- zoom centré curseur ;
- pinch ;
- inertie ;
- rubber band limité ;
- double-clic Fit/100 % ;
- 60/120 Hz ;
- perte de focus ;
- capture pointeur.

### Lot 1.3 — Scène synthétique

- 50 000 puis 100 000 nœuds ;
- Grid/Canvas simulés ;
- culling + overscan ;
- instances GPU ;
- placeholder procedural ;
- sélection/hover ;
- debug overlay.

### Lot 1.4 — Atlas et LOD synthétiques

- atlas pages ;
- résidences ;
- éviction ;
- upload budget ;
- LOD cross-fade ;
- thrashing test ;
- perte/recréation de device.

### Lot 1.5 — Benchmark harness

- scénario automatisé dans la vraie fenêtre ;
- injection de gestes synthétiques ;
- sortie JSON ;
- comparaison avec baseline ;
- échec CI sur régression majeure.

### Critères de sortie

- 50 000 nœuds à 120 Hz sur machine cible haut de gamme ;
- 100 000 nœuds utilisables à 60 Hz ;
- 2 000 miniatures simulées visibles sans explosion des draw calls ;
- p95 conforme ;
- budget mémoire respecté ;
- décision ferme sur l’hébergement Tauri.

---

## Phase 2 — Catalogue et worker média

**Durée : semaines 3 à 8, en parallèle partiel avec Phase 1**

### Lot 2.1 — Base de données

- migrations ;
- roots/assets/locations ;
- FTS5 ;
- actor DB ;
- requêtes paginées ;
- tests de migration ;
- sauvegarde et recovery.

### Lot 2.2 — Scanner

- scan récursif ;
- exclusions ;
- liens symboliques ;
- hidden files ;
- annulation ;
- reprise ;
- batch inserts ;
- progression ;
- watcher incrémental.

### Lot 2.3 — Worker

- protocole ;
- spawn/restart ;
- heartbeat ;
- job queue ;
- priorités ;
- déduplication ;
- cancellation ;
- mémoire partagée ;
- limite mémoire ;
- crash simulation.

### Lot 2.4 — Miniatures

- orientation EXIF ;
- LOD 160/320/640/1280/2560 ;
- cache atomique ;
- validation ;
- placeholders ;
- embedded preview lorsqu’utile ;
- mesure decode/resize/encode.

### Critères de sortie

- indexation de 100 000 entrées sans freeze UI ;
- worker tuable et relançable ;
- demandes visibles prioritaires ;
- cache réutilisé après redémarrage ;
- fichiers invalides isolés ;
- progression et annulation fonctionnelles.

---

## Phase 3 — Vertical slice Browse

**Durée : semaines 7 à 11**

### Fonctionnalités

- écran d’accueil ;
- ajout de dossier ;
- sidebar collections ;
- grille native ;
- sélection simple/multiple ;
- navigation clavier ;
- context menu ;
- favoris ;
- étoiles ;
- labels couleur ;
- métadonnées essentielles ;
- filmstrip ;
- Focus ;
- plein écran ;
- suppression vers corbeille ;
- undo des actions réversibles ;
- command palette.

### Travail UI

- tokens light/dark ;
- composants Base UI ;
- sidebar ;
- toolbar ;
- inspector ;
- status bar ;
- activity panel ;
- empty/loading/error states ;
- raccourcis affichés ;
- reduced motion.

### Critères de sortie

- parcours complet dossier → grille → Focus → notation ;
- aucune image DOM dans la grille native ;
- navigation instantanée sur cache chaud ;
- UI utilisable sans souris ;
- état restauré après redémarrage ;
- comportement correct avec fichiers manquants.

---

## Phase 4 — Focus, rotate et crop

**Durée : semaines 11 à 14**

### Lot 4.1 — Geometry core

- matrices ;
- espaces source/orienté/crop/board/screen ;
- tests property-based ;
- historique ;
- sérialisation.

### Lot 4.2 — Rotation

- orientation EXIF ;
- rotation gauche/droite ;
- batch rotate ;
- ratio mis à jour ;
- centre du nœud stable ;
- miniature différée.

### Lot 4.3 — Crop

- handles ;
- presets ;
- ratio custom ;
- grid thirds ;
- déplacement ;
- zoom pendant crop ;
- validation/annulation ;
- redressement ;
- plus grand rectangle valide ;
- export.

### Critères de sortie

- aucune réécriture de l’original ;
- crop/rotation cohérents après undo/redo ;
- rotation après crop et crop après rotation corrects ;
- preview temps réel sans job média par frame ;
- export pixel-correct sur corpus de test.

---

## Phase 5 — Canvas Boards

**Durée : semaines 15 à 19**

### Fonctionnalités

- création de board ;
- placement libre ;
- déplacement multi-sélection ;
- resize ;
- rotation du nœud ;
- z-order ;
- lasso ;
- duplication ;
- align/distribute ;
- snap léger ;
- groupes ;
- stacks ;
- collapse/expand ;
- verrouillage ;
- board fit ;
- sauvegarde incrémentale.

### Performance

- index spatial ;
- scene deltas ;
- pas de sérialisation complète du board après chaque mouvement ;
- commit coalescé en fin de drag ;
- animation interrompable ;
- sélection de 1 000 nœuds.

### Critères de sortie

- 10 000 nœuds persistés ;
- déplacement de 100 nœuds fluide ;
- lasso déterministe ;
- undo/redo robuste ;
- récupération après fermeture forcée ;
- aucun décalage entre picking et rendu.

---

## Phase 6 — Recherche, organisation et comparaison

**Durée : semaines 20 à 22**

### Fonctionnalités

- recherche texte ;
- filtres structurés ;
- saved searches ;
- smart collections ;
- tags hiérarchiques simples ;
- bulk edit ;
- compare 2 images ;
- compare jusqu’à 6 images ;
- zoom/pan synchronisés optionnels ;
- métadonnées comparées ;
- raccourcis de culling.

### Critères de sortie

- recherche 100k < 100 ms sur cas usuels ;
- bulk update transactionnel ;
- compare sans copies inutiles ;
- navigation continue et notation au clavier.

---

## Phase 7 — Infinity Layout bêta

**Durée : semaines 23 à 25**

### Objectifs

- layout spatial dense ;
- zoom sémantique ;
- LOD agressif ;
- navigation à très grande échelle ;
- groupes/collections représentés à distance ;
- labels dépendants du niveau de zoom ;
- index spatial hiérarchique.

### Porte de sortie

Le mode passe en V1 uniquement si :

- performance conforme sur 50 000 éléments réels ;
- modèle mental utilisateur validé ;
- interactions de sélection et recherche compréhensibles ;
- pas de dette majeure dans le cache/atlas.

Sinon il reste derrière feature flag pour V1.1.

---

## Phase 8 — Stabilisation et release

**Durée : semaines 25 à 30**

### Lots

- device lost ;
- veille/reprise ;
- multi-DPI ;
- external drive ;
- fichiers manquants ;
- corruption DB/cache ;
- accessibilité ;
- colorimétrie ;
- audit de sécurité ;
- audit licences ;
- crash reporting local/opt-in ;
- packaging ;
- notarisation/signature ;
- mise à jour ;
- documentation ;
- onboarding ;
- optimisation énergétique.

### Critères de sortie RC

- aucune régression bloquante P0/P1 ;
- installation propre macOS/Windows ;
- base migrable ;
- worker recoverable ;
- corpus de 100k stable ;
- budgets p95/p99 tenus ;
- accessibilité minimale vérifiée ;
- licence de chaque dépendance documentée ;
- crash-free session satisfaisante sur bêta interne.

---

# 16. Post-V1

## V1.1

- Infinity stable ;
- RAW avancé ;
- embedded preview améliorée ;
- sidecars exportables ;
- duplicate detection ;
- meilleure gestion NAS/external drives ;
- profils d’espace de travail.

## V1.2

- vidéo via codecs système ;
- hover preview ;
- extraction de frames ;
- JXL/AVIF/HEIC selon audit ;
- export batch ;
- comparaison avancée.

## V2

- HDR ;
- wide-gamut complet ;
- outils d’annotation ;
- plugins ;
- synchronisation optionnelle ;
- fonctions IA locales clairement isolées du cœur viewer.

---

# 17. Backlog GitHub recommandé

## Labels

```text
area/viewport
area/renderer
area/media
area/catalog
area/ui
area/geometry
area/platform
area/accessibility
area/packaging
area/performance

type/feature
type/bug
type/benchmark
type/adr
type/refactor
type/security

priority/p0
priority/p1
priority/p2
priority/p3

status/blocked
status/needs-design
status/needs-benchmark
status/ready
```

## Milestones

```text
M0 Foundation
M1 Viewport Lab
M2 Media + Catalog
M3 Browse Alpha
M4 Focus Alpha
M5 Canvas Alpha
M6 Beta
M7 Release Candidate
M8 V1.0
```

---

# 18. Dix premiers commits

```text
1. chore: initialize npm and Rust workspaces
2. docs: add architecture decision records
3. ci: add frontend and Rust quality gates
4. feat(shell): create minimal Tauri + React Quiet Gallery shell
5. feat(viewport): create native wgpu surface host
6. feat(camera): add pan, zoom and coordinate transforms
7. feat(bench): render 50k synthetic instances with metrics
8. feat(renderer): add atlas page abstraction and upload budget
9. feat(ipc): add typed semantic command/event bridge
10. test(viewport): add deterministic input and frame benchmark scenario
```

---

# 19. Premier incrément vertical codable

Le premier incrément ne doit pas être une sidebar complète. Il doit démontrer le risque central.

## Démo « Atlas Viewport 0.0.1 »

Écran unique :

- toolbar React minimale ;
- sidebar opaque ;
- viewport wgpu visible dans le reste de la fenêtre ;
- 50 000 rectangles texturés procéduralement ;
- pan trackpad ;
- zoom curseur ;
- sélection ;
- hover ;
- changement Grid/Canvas synthétique ;
- overlay FPS/mémoire ;
- bouton pour tuer/recréer le device ;
- bouton pour simuler une pression mémoire ;
- benchmark automatique exporté en JSON.

## Définition de réussite

- aucune dérive entre UI et viewport ;
- menus React au-dessus de wgpu ;
- input Rust haute fréquence ;
- p95 conforme ;
- resize et DPI corrects ;
- architecture réutilisable sans réécrire le moteur.

---

# 20. Definition of Done globale

Une feature n’est terminée que si :

- comportement nominal implémenté ;
- erreurs et états vides traités ;
- raccourci et accessibilité évalués ;
- tests unitaires présents ;
- test d’intégration présent si frontière Rust/React/worker ;
- métriques ajoutées si chemin de performance ;
- pas de nouvelle allocation non bornée ;
- documentation utilisateur ou ADR mise à jour ;
- dark/light validés ;
- macOS et Windows testés ;
- aucune dette critique cachée derrière un TODO silencieux.

---

# 21. Risques principaux et déclencheurs

| Risque                          | Signal d’alerte                               | Réponse                                                      |
| ------------------------------- | --------------------------------------------- | ------------------------------------------------------------ |
| Composition Tauri/wgpu instable | z-order, input perdu, resize incorrect        | fallback shell Slint/egui sans changer le moteur             |
| Atlas fragmenté                 | évictions fréquentes malgré budget disponible | compaction hors frame, pages par classe de taille            |
| Thrashing LOD                   | jobs annulés/recréés en boucle                | hystérésis, latest-wins, cooldown                            |
| Worker trop gourmand            | OS pressure / swap                            | quotas, profils mémoire, pause background                    |
| SQLite writer saturé            | import bloque les actions                     | actor, batches, priorités, checkpoints WAL                   |
| Colorimétrie incohérente        | P3/sRGB différents selon OS                   | corpus couleur, pipeline explicite, version wgpu verrouillée |
| Accessibilité tardive           | viewport opaque au lecteur d’écran            | arbre virtuel dès Browse Alpha                               |
| Packaging codecs                | build non reproductible                       | limiter formats V1, audit dynamique/statique tôt             |
| Fichiers déplacés               | perte tags/boards                             | identité stable + reconciliation                             |
| Scope creep                     | RAW/vidéo/IA ralentissent le cœur             | feature flags et portes de phase                             |

---

# 22. Ordre de priorité absolu

```text
1. Surface et input natifs
2. Frame loop et scene graph
3. Atlas, LOD et budgets mémoire
4. Worker média et catalogue
5. Browse vertical slice
6. Geometry / rotate / crop
7. Canvas boards
8. Recherche et compare
9. Infinity
10. Formats avancés et polish final
```

Le principe directeur reste : **aucun embellissement du chrome ne doit masquer un viewport insuffisamment validé.**

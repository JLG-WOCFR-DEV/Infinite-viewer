# Refonte v2 : gel de la V1 et phase 1 « fondations »

Date : 24 octobre 2026. Référence : commit `4dff8e4` sur `codex/v1-finalisation-sol-6-1`. La suite (phases 2 à 7, ordre macOS d'abord) est dans la [roadmap v2](2026-10-27-v2-roadmap.md).

Sources :

- le plan de refonte HDR + GPUI (phases 0 à 7) ;
- les trois rapports de la phase 0, sur des branches non fusionnées :
  - `refs/heads/claude/spike-hdr-surface-80b845`, `spikes/hdr-surface/REPORT.md` ;
  - `refs/heads/claude/spike-gpui-chrome-2c2096`, `spikes/gpui-chrome/REPORT.md` ;
  - `refs/heads/claude/spike-hdr-fidelity-4f74ad`, `spikes/hdr-fidelity/REPORT.md`.

La liste des vérifications humaines qui restent après la phase 0 est dans
[2026-10-24-phase-0-verifications-manuelles.md](2026-10-24-phase-0-verifications-manuelles.md).

## 1. Décision du 24 octobre 2026

**Les nouveaux lots de la V1 Tauri sont gelés.** Seuls des correctifs continuent, et uniquement dans les crates
Rust que la v2 réutilisera. L'app Tauri reste la référence fonctionnelle jusqu'à la parité de la phase 5. Elle doit
continuer à compiler et à passer ses gates `fast`, sans recevoir de nouvelle fonctionnalité.

### 1.1 Ce qui continue

- Les correctifs dans les crates sans Tauri : `catalog-store`, `library-scanner`, `native-file-id`,
  `native-path-key`, `reconciliation-core`, `rename-*`, `geometry-core`, `viewer-session`, `board-text`,
  `file-type-*`, les codecs (`avif-codec`, `jpeg2000-codec`, `psd-codec`, `svg-codec`, `raw-preview-codec`,
  `platform-image-codec`), `color-core`, `media-protocol`, `media-worker`, `cache-store`.
- Chaque correctif garde sa régression au niveau le plus bas utile (`AGENTS.md`).
- Si un correctif de crate demande une retouche minimale du shell pour continuer à compiler, elle est
  autorisée. Elle ne doit pas changer le comportement.

### 1.2 Ce qui s'arrête

| Lot                  | État au 24 octobre                                  | Décision                                                                                                                                                                                                                                                                               |
| -------------------- | --------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| S0 session native    | 29 fichiers non commités dans le checkout principal | Gelé. À ranger sur sa branche par un commit « parqué », sans fusion (décision D3)                                                                                                                                                                                                      |
| L1 boucle courte     | Terminé (`codex/l1-short-loop`, `7fa7a26`)          | Rien à faire ; fusion à décider par l'humain                                                                                                                                                                                                                                           |
| L2 transport mémoire | Arrêté pour une décision humaine sur S0 (`37d3f48`) | **Réduit à la partie crate** : variant mémoire partagée dans `media-protocol` et `media-worker`, avec ses tests de crash, de troncature et de génération. On abandonne la requalification native Tauri, la question APNG/S0 et le rebuild final. La v2 reprend ce transport en phase 2 |
| L3 paquet macOS      | Non commencé                                        | Gelé. Le runbook de signature sera écrit en phase 7 pour la v2                                                                                                                                                                                                                         |
| L4 nuit `native`     | Non commencé                                        | Gelé. Le profil `native` vise le Tauri ; l'automatisation locale de la v2 est le lot P1.8                                                                                                                                                                                              |
| L5 état V1           | Non commencé                                        | Remplacé par un bandeau « V1 gelée » en tête de `docs/v1-status.md`, à poser au commit de S0                                                                                                                                                                                           |
| L6 Rust mécanique    | Non commencé                                        | **Repris en phase 1 (lot P1.7)**, limité à `crates/`. Le shell Tauri n'est pas renommé                                                                                                                                                                                                 |
| L7 frontend          | Non commencé                                        | Abandonné : le chrome React disparaît en v2                                                                                                                                                                                                                                            |
| L8 LOD natif         | Non commencé                                        | Abandonné sous sa forme Tauri. L'idée (ordonnanceur natif piloté par la visibilité, plus de polling) devient la phase 4 dans `viewport-engine`                                                                                                                                         |
| L9 erreurs IPC       | Non commencé                                        | La partie IPC est abandonnée. `tracing` et les erreurs typées dans les crates passent dans P1.7                                                                                                                                                                                        |

Correctifs déjà identifiés, autorisés pendant le gel :

1. **Robustesse AVIF et JPEG XL à 24 MP.** `avif-rust` 0.0.6 et `jxl-oxide` 0.12 rejettent des fichiers
   valides qu'ImageIO décode. La V1 utilise les mêmes décodeurs.
   - Commencer par une reproduction rouge dans `crates/avif-codec` et `crates/media-worker`, avec les fixtures
     synthétiques du spike 3 (`examples/avif_large`, `examples/jxl_large`).
   - Correction : en amont, ou par un repli `dav1d` / libjxl / codec de l'OS derrière le même wrapper.
2. **`scripts/validate-sqlite.py`** attend le schéma 26 alors que le catalogue est au schéma 28. Ce rouge des gates
   `fast` est connu.

### 1.3 Consigne à coller dans Codex

« La V1 Tauri est gelée depuis le 24 octobre 2026 : lis `docs/plans/2026-10-24-phase-1-fondations.md`,
section 1. Ne commence aucun nouveau lot V1.

- Pour S0, range le travail non commité sur sa branche par un commit marqué "parqué", sans le fusionner.
- Pour L2, termine uniquement la partie crate (`crates/media-protocol`, `crates/media-worker`) avec ses tests,
  puis arrête-toi. Ne fais ni requalification native, ni APNG, ni rebuild Tauri.
- Les seuls autres travaux autorisés sont des correctifs dans les crates listées en 1.1, chacun avec sa
  régression rouge avant / verte après. »

## 2. Ce que la phase 0 change au plan

| Constat de la phase 0                                                                                                                 | Conséquence pour la v2                                                                                            |
| ------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| Couche native sous une fenêtre GPUI transparente : 236/236 frames atomiques au redimensionnement, entrée à 100 % vers GPUI, sans fork | Architecture retenue. Le fork (5 à 7 semaines-ingénieur) est écarté                                               |
| 0/98 frame atomique quand seule la mise en page change                                                                                | Deux modes de présentation dès P1.4. Le patch GPUI de présentation transactionnelle (environ 50 lignes) attend M3 |
| `AnchoredPopup` absent sur macOS                                                                                                      | Tous les popovers passent par `WindowKind::PopUp`, enveloppés dans `ui-kit`                                       |
| AccessKit intégré à GPUI depuis zed#56065                                                                                             | Pas d'adaptateur maison. Le coût restant est dans les composants (table, texte, focus)                            |
| L'API GPUI casse chaque semaine                                                                                                       | Version figée (`gpui-kit =0.8.0`, `gpui-pre =0.3.9`, zed `93d7456`) et une couche `ui-kit` obligatoire            |
| `cx.set_menus` ne crée pas de barre de menus sous Windows ni Linux                                                                    | `AppMenuBar` de gpui-component sur ces deux OS, derrière `ui-kit`                                                 |
| Pipeline f16 linéaire Rec.2020 : ΔE ≤ 0,69 et PQ ≤ 0,82 %                                                                             | Contrat `DecodedImage` adopté (P1.3), mathématiques couleur reprises dans `color-core` (P1.2)                     |
| `moxcms` écrête au gamut de destination                                                                                               | Chemin TRC + matrice pour les profils matrix-shaper, en phase 2                                                   |
| Les wrappers de codecs passent tous par `to_rgba8()`                                                                                  | Phase 2 inchangée ; correctifs de robustesse pendant le gel (1.2)                                                 |
| GPUI sous Linux utilise `wgpu =30.0.1`                                                                                                | La v2 fige exactement la même version, pour garder possible le repli X11 sur un device partagé                    |

Le seul résultat encore attendu qui pourrait remettre en cause l'architecture est **M7** : il faut voir l'EDR
traverser une fenêtre GPUI non opaque. La phase 1 peut commencer sans l'attendre, à une condition : M7 doit être
fait avant la fin de P1.4. Les lots P1.0 à P1.3 et P1.7 n'en dépendent pas.

## 3. Objectif et sortie de la phase 1

**Objectif.** Poser le socle sur lequel les phases 2 à 6 construisent, sans rien prendre au V1 :

- une app `apps/viewer-gpui` qui s'ouvre ;
- un chrome Quiet Gallery minimal par `ui-kit` ;
- une couche viewport HDR native en dessous ;
- le cœur Rust appelé directement, sans IPC ;
- les contrats couleur et décodage figés.

**Critères de sortie** (tous requis) :

1. L'ADR 0035 est acceptée et `AGENTS.md` a sa section v2 (P1.0).
2. `apps/viewer-gpui` s'ouvre sur macOS :
   - chrome GPUI (barre d'outils, barre latérale, barre d'état, popover) ;
   - mire HDR de `viewport-surface` sous le chrome ;
   - nombre de photos d'un catalogue existant ouvert **en lecture seule**.
3. Le rapport JSON automatique de la couche viewport sur macOS montre :
   - 100 % de frames atomiques au redimensionnement ;
   - 0 événement reçu par la couche ;
   - le taux de frames atomiques sur un changement de mise en page seul, mesuré et publié (cible > 95 % si le
     patch est retenu).
4. M1 à M7 passent sur un écran HDR ou XDR, et sur un écran SDR.
5. Windows 11 et Linux Wayland (GNOME 48 ou plus, ou KDE Plasma 6) :
   - l'app compile, se lance et montre le chrome avec la mire ;
   - W1, W3, L1 et L3 sont consignés ;
   - les tests des crates v2 passent.
6. Tests sans fenêtre (`TestAppContext`) : au moins les 11 tests du spike 2 sont portés et verts. L'instantané de
   l'arbre AccessKit (`--dump-ax` sur macOS) est versionné, et le test échoue en cas de diff.
7. Le benchmark JSON de démarrage, mémoire et taille est publié sous `artifacts/v2/phase1-<date>/` avec p50, p95,
   p99, max, nombre d'échantillons, durée, SHA et machine. Budgets provisoires :

   | Mesure               | Budget   | Valeur du spike 2 |
   | -------------------- | -------- | ----------------- |
   | Première frame (p50) | ≤ 250 ms | 174 ms            |
   | Première frame (p95) | ≤ 600 ms | 480 ms            |
   | Mémoire au repos     | ≤ 64 Mio | 41,6 Mio          |
   | Binaire release      | ≤ 25 Mo  | 19,3 Mo           |

8. Le V1 n'a pas régressé : les gates `fast` gardent le même résultat qu'avant la phase, et le build par défaut du
   workspace est inchangé.

**Hors périmètre** : décodage f16, nouveau cache, renderer v2, caméra et entrée vers le moteur, Grille, Photo et
inspecteur réels. Ils appartiennent aux phases 2 à 5.

## 4. Lots

Les règles des ordres de travail du 20 octobre restent valables :

- un lot = un worktree = un commit ou une petite série ;
- les zones sont disjointes ;
- une seule campagne Cargo lourde à la fois ;
- Portly pour tout build, test ou benchmark ;
- un paragraphe de rapport par lot.

Les estimations sont en jours de travail d'un agent, revue comprise.

### P1.0 Gouvernance v2 — 1 j — avant tout code

1. **`docs/adr/0035-gpui-chrome-native-hdr-viewport.md`**. Contenu :
   - le chrome GPUI en SDR et une couche viewport native par OS sous la fenêtre transparente ;
   - deux modes de présentation ;
   - les popovers en `WindowKind::PopUp` ;
   - l'espace de travail f16 linéaire Rec.2020, avec 1.0 = 203 cd/m² ;
   - les gain maps appliquées dans la passe de sortie.

   Elle remplace l'ADR 0002 pour la v2 et amende l'ADR 0001, qui restent valables pour le V1. Elle cite les trois
   rapports de spike et leurs SHA.

2. **`AGENTS.md`, section « v2 (apps/viewer-gpui et crates v2) »**. Les règles React, StyleX, Base UI, Zustand,
   Effect, oxlint et React Doctor ne s'appliquent qu'à `apps/desktop`. Règles v2 :
   - le chrome n'importe que `ui-kit`, jamais `gpui_component` directement ;
   - tout contrôle a un nom accessible ;
   - tout texte visible passe par `ui-kit::text()` / `label()` ;
   - les identifiants d'élément sont des contrats de test publics, comme `data-testid` ;
   - caméra, culling, picking et LOD restent dans `viewport-engine`, jamais dans une vue GPUI ;
   - aucun pixel ne transite par l'état du chrome ;
   - les noms de fichiers Rust sont en `snake_case` ;
   - la montée de version GPUI est une tâche planifiée (section 6).
3. Ajouter au glossaire de `docs/architecture.md` : « couche viewport », « présentation transactionnelle »,
   « espace de travail ».

**Fin :** ADR et section relues et acceptées par l'humain (décision D1).

### P1.1 Workspace et versions figées — 1 j

1. Ajouter au workspace racine les nouveaux membres `apps/viewer-gpui`, `crates/ui-kit`, `crates/viewport-surface`
   et `crates/decoded-image`, **hors `default-members`**. Les commandes V1 ne compilent donc pas GPUI.
2. Ajouter dans `[workspace.dependencies]` :
   - `gpui-kit = "=0.8.0"`, `gpui = { package = "gpui-pre", version = "=0.3.9" }` et `gpui-pre-platform` ;
   - `wgpu-v2 = { package = "wgpu", version = "=30.0.1" }`. Le V1 reste sur `wgpu 29.0.3` : deux versions
     majeures distinctes cohabitent dans `Cargo.lock`, et le renderer V1 n'est pas touché.
   - Commentaire avec le SHA zed `93d745668805029476e6d7fbb19652116fed51de` et la procédure de repli en
     dépendance git (`[patch.crates-io]`, rapport du spike 2, section 4).
3. Alias Cargo `v2-check`, `v2-test`, `v2-clippy` limités aux membres v2. Lancement uniquement par
   `portly temp … ; portly wait`.
4. Vérifier que `rust-version = "1.96"` suffit à `gpui-pre 0.3.9`, sinon proposer la montée.
5. Windows : documenter l'hôte MSVC (recommandé) ou `windres` MinGW. Le stub du spike sert seulement à
   `cargo check`.
6. Notices de distribution : vérifier que les dépendances de GPUI (environ 840 crates) passent par
   `collect-macos-notices.mjs` sans le casser pour le V1.

**Fin :** `cargo v2-check` vert sur macOS ; `cargo check` des membres par défaut inchangé et mesuré
avant / après ; `Cargo.lock` commité.

**Résultat (25 octobre 2026).** Terminé, à une réserve près : la vérification croisée Linux (point 6 ci-dessous).

1. **Squelettes.** `infinite-viewer-gpui` (binaire), `infinite-viewer-ui-kit` (`ui_kit`),
   `infinite-viewer-viewport-surface` (`viewport_surface`) et `infinite-viewer-decoded-image` (`decoded_image`). Ils
   suivent les lints du workspace.
   - `ui_kit` réexporte seulement les types GPUI utilisés.
   - `viewport_surface` réexporte `wgpu` 30.0.1 et fixe `WORKING_FORMAT = Rgba16Float`.
   - L'app ouvre une fenêtre vide ; elle est restée active au bout de 6 s, sans erreur.
   - `tracing-subscriber` 0.3.23 est ajouté pour le journal de l'app.
2. **Alias.** `cargo v2-check`, `v2-clippy`, `v2-test` et `v2-build`. Clippy strict et les tests passent. Avec
   `v2-clippy`, ne rien ajouter après l'alias : les arguments iraient après son `--`.
3. **Effet sur la V1.**
   - Pour les cibles macOS et Windows, le graphe résolu de la V1 (`cargo tree --all-features`, dépendances normales,
     de build et de dev) est identique avant et après.
   - Pour Linux seulement, la chaîne GTK change de version : `proc-macro-crate` 2.0.2 → 2.0.0, `toml` 0.8.2 →
     0.8.23, `toml_datetime` 0.6.3 → 0.6.11, `toml_edit` 0.20.2 → 0.22.27.
   - `cargo check --all-targets --all-features` des membres par défaut, à froid, en alternant avant et après, deux
     mesures de chaque côté : médiane 81 s avant, 69 s après. Le graphe compilé étant identique, l'écart est du
     bruit. Sans rien à recompiler, la commande prend moins d'une seconde dans les deux cas.
4. **Politique de dépendances.**
   - `cargo deny check bans licenses sources` passe avec deux exceptions de licence limitées à leur version
     exacte : `enum-iterator@2.3.0` et `enum-iterator-derive@1.5.0`, en 0BSD, tirées par gpui-component.
   - `cargo deny check advisories` reste rouge, avec exactement les deux mêmes constats qu'avant : RUSTSEC-2026-0386
     (`tokio`, `AsyncFd`) et `clipboard-win` retiré du registre. Ce sont des correctifs V1 autorisés par le gel.
5. **`rust-version = "1.96"`** suffit : gpui-pre 0.3.9 ne déclare pas de minimum et compile avec 1.96.0.
6. **Windows et Linux.**
   - Windows : un build réel demande un hôte MSVC avec les Build Tools et le SDK Windows (`rc.exe`), ou MinGW avec
     `x86_64-w64-mingw32-windres`. En effet, gpui-pre-platform impose sa feature `windows-manifest`, qui embarque
     le manifeste par `embed-resource`.
   - Depuis macOS, `RC_x86_64_pc_windows_gnu=$PWD/scripts/v2-stub-windres.sh cargo v2-check --target
x86_64-pc-windows-gnu` passe. Ce stub sert uniquement à la vérification de types, jamais à un build.
   - Linux : la vérification croisée échoue faute de compilateur C pour la cible : le build script de
     `wayland-backend` cherche `x86_64-linux-gnu-gcc`. À vérifier sur une vraie machine Linux en P1.9.
7. **Notices de distribution.**
   - `collect-macos-notices.mjs` part de `infinite-viewer-desktop`, `infinite-viewer-media-worker` et
     `atlas-file-type-worker` ; les crates v2 n'y entrent pas.
   - En revanche, les trois fichiers d'entrée de `third_party/distribution-notices` portent l'empreinte de
     `Cargo.lock`, qui a changé. Avant tout paquet V1, il faudra mettre à jour `cargoLockSha256` après relecture. Le
     contenu des notices V1 ne change pas, puisque le graphe macOS est identique.

Mesures brutes sous `artifacts/v2/phase1-p1.1/` (non versionné) : `v1-check-before.json`, `v1-check-after.json`
et `v1-check-abab.json`.

### P1.2 `color-core` : mathématiques couleur — 2 j

1. Reprendre `spikes/hdr-fidelity/src/color.rs` (environ 300 lignes) dans `crates/color-core` :
   - matrices de primaires et conversions ;
   - EOTF et inverses pour sRGB, PQ et HLG, OOTF HLG ;
   - correspondance des points de code CICP ;
   - EETF BT.2390 ;
   - CIELAB et ΔE2000, en `cfg(test)` ou derrière une feature `reference`.
2. Garder `ToneMapParameters` et `tone_map_channel` comme référence V1, sans changer leur comportement. L'EETF est
   ajoutée à côté.
3. Tests repris du spike : données CIEDE2000 de Sharma, points d'ancrage BT.2408, aller-retour PQ et HLG.
4. `ColorDescription` n'est pas élargie. CICP, matrice, plage et provenance ICC vont dans `SourceEncoding` (P1.3).

**Fin :** tests verts et Clippy strict. Le V1 compile sans changement de comportement (le crate est partagé).

**Résultat (25 octobre 2026).** Terminé.

1. **Cinq modules ajoutés** à `crates/color-core`, sans dépendance nouvelle :

   | Module      | Contenu                                                                                                                                    |
   | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
   | `matrix`    | `Mat3`, produit, inverse (`None` si singulière)                                                                                            |
   | `primaries` | type `Primaries`, `rgb_to_xyz`, `xyz_to_rgb`, `luminance`, `conversion` non écrêtée, `from_cicp`                                           |
   | `transfer`  | sRGB étendu, PQ, HLG et OOTF, constantes 203, 80 et 1 000 cd/m², `SignalTransfer` (CICP 1/6/14/15 → BT.1886, 8, 13, 16, 18) et `to_linear` |
   | `eetf`      | `Bt2390Eetf` (constructeur validé, identité si la cible a plus de marge, version relative qui préserve la teinte), `soft_clip`             |
   | `lab`       | CIELAB, ΔE2000                                                                                                                             |

2. **Les types V1 ne changent pas.** `ColorPrimaries`, `TransferFunction`, `ColorDescription`, `ToneMapParameters`,
   `tone_map_channel` et `linear_to_srgb` restent identiques ; `lib.rs` ne gagne que les déclarations de modules.
   - Pour éviter d'ajouter des variantes à des enums sérialisés existants, le calcul utilise deux types séparés :
     `Primaries`, sans `Unknown`, convertible avec `TryFrom<ColorPrimaries>`, et `SignalTransfer`, qui ajoute BT.1886.
   - Aucun membre par défaut de la V1 ne dépend de `color-core` (`cargo tree -i`). Seuls `capture-core` et `hdr-lab`
     l'utilisent ; leurs tests et Clippy restent verts.
3. **Tests.** Ils sont dans `crates/color-core/tests/reference_math.rs` : 17 tests, plus les 3 tests unitaires
   existants inchangés. Ils couvrent :
   - la matrice sRGB de l'IEC 61966-2-1, le blanc D65 et les inverses ;
   - la régression du rouge Display P3, dont la composante bleue en Rec.2020 vaut −0,0012 et n'est pas écrêtée ;
   - les allers-retours sRGB, PQ et HLG ;
   - 203 cd/m² ≈ 58 % en PQ, et HLG 75 % → 203 cd/m² ;
   - la correspondance CICP ;
   - le blanc de référence à 1.0 pour PQ et HLG, quelles que soient les primaires ;
   - sept paires CIEDE2000 de Sharma (1, 2, 3, 7, 17, 25, 34), avec la symétrie ;
   - l'EETF : identité sous le genou, valeur bornée, monotonie, teinte préservée ;
   - `soft_clip`.
4. **Écart avec le point 1 du lot :** CIELAB et ΔE2000 sont compilés en permanence, sans `cfg(test)` ni feature, pour
   que les tests des codecs de la phase 2 et le banc couleur s'en servent sans activer de feature. Le coût est
   d'environ 100 lignes sans dépendance.
5. **Lint.** `clippy::suboptimal_flops` (groupe nursery) est autorisé dans ces cinq modules seulement, avec une
   raison écrite : les formules gardent l'ordre des normes pour pouvoir les relire contre elles. Aucun autre lint
   n'est assoupli.

### P1.3 `decoded-image` : contrat de décodage — 1 j

1. Nouveau crate `crates/decoded-image`, sans dépendance de codec. Il contient `DecodedImage`, `SourceEncoding`,
   `ColorSignal`, `GainMap` et `GainMapMetadata`, repris de `spikes/hdr-fidelity/src/contract.rs`.
2. Invariants vérifiés à la construction :
   - taille des tampons ;
   - espace de travail toujours Rec.2020 linéaire ;
   - métadonnées de gain map cohérentes (min ≤ max, marges en log2).
3. La sérialisation n'est pas encore utile : elle est réservée au transport mémoire de la phase 2.

**Fin :** contrat documenté, tests d'invariants, aucun codec modifié.

**Résultat (25 octobre 2026).** Terminé.

1. **Types.** `crates/decoded-image` dépend seulement de `color-core`, `half` (nouvelle dépendance de workspace, déjà
   dans le lockfile en 2.7.1), `blake3` et `thiserror`. Tous les champs sont privés : chaque type se construit par
   un `new` qui vérifie ses invariants et renvoie `ContractError`.

   | Type              | Invariants vérifiés                                                                                                                                                               |
   | ----------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
   | `DecodedImage`    | dimensions non nulles ; `largeur × hauteur × 4` sans débordement et égal au nombre d'échantillons ; description de travail valide, en Rec.2020 linéaire avec un blanc à 203 cd/m² |
   | `SourceEncoding`  | codec non vide ; entiers de 1 à 16 bits, flottants de 16 ou 32 bits ; pic de contenu fini et positif                                                                              |
   | `ColorSignal`     | `Cicp`, `Icc(IccSummary)` ou `Assumed(AssumedColor)`                                                                                                                              |
   | `GainMapChannel`  | valeurs finies, gamma > 0, minimum ≤ maximum                                                                                                                                      |
   | `GainMapMetadata` | marges finies, 1 ou 3 canaux                                                                                                                                                      |
   | `GainMap`         | 1 ou 3 canaux, nombre d'échantillons exact, échantillons dans [0, 1] (NaN refusé)                                                                                                 |
   - `IccSummary` ne garde que la longueur et l'empreinte BLAKE3 du profil, jamais ses octets.
   - `ColorSignal` lit les codes CICP avec `Primaries::from_cicp` et `SignalTransfer::from_cicp` de `color-core`.

2. **Pixels.** Ils ne sont pas parcourus à la construction : parcourir 100 MP coûterait plus que la garantie
   apportée. Le contrat documente que les décodeurs n'émettent pas de NaN.
3. **Gain map.**
   - `GainMapMetadata::weight` suit l'ISO 21496-1, y compris avec une base HDR ; des marges égales donnent 0, et une
     marge d'écran non finie donne 0.
   - `apply_pixel` est la référence CPU de la formule. Le moteur de rendu l'appliquera dans la passe de sortie.
4. **Tests.** 14 tests d'intégration dans `crates/decoded-image/tests/contract.rs` :
   - acceptations et refus de chaque constructeur ;
   - valeurs étendues conservées (> 1 et < 0) ;
   - débordement `u32::MAX²` ;
   - pondération dans les deux sens ;
   - formule de gain avec décalages, gamma et écrêtage de l'échantillon ;
   - empreinte ICC sans les octets du profil.
5. **Gates.** Clippy strict, rustfmt, `cargo doc`, `cargo deny check bans licenses sources` et `cargo machete`
   passent. Dans `Cargo.lock`, seule l'entrée du crate change. Aucun codec n'est modifié, et la V1 n'en dépend pas.
6. **Hors périmètre, comme prévu :** la sérialisation, réservée au transport mémoire de la phase 2, et la lecture des
   conteneurs de gain map (JPEG MPF, AVIF `tmap`, XMP `hdrgm`), qui appartient aux codecs.

### P1.4 `viewport-surface` : couche viewport native — 5 j

1. Nouveau crate `crates/viewport-surface`, indépendant de GPUI : il reçoit un `raw-window-handle`.
2. Reprendre de `spikes/hdr-surface/src/hdr/` la négociation de l'espace couleur, dans l'ordre
   ExtendedSrgbLinear → ExtendedDisplayP3 → ExtendedSrgb → Bt2100Pq → `Rgb10a2Unorm` + PQ → SDR, et la marge
   `tone_map_headroom`.
3. Reprendre les couches par OS :
   - macOS : `NSView` et `CAMetalLayer` sœurs, sous la vue GPUI ;
   - Windows : cible DirectComposition non-topmost ;
   - Wayland : `wl_subsurface` sous le parent, avec une région d'entrée vide ;
   - X11 : erreur explicite, qui déclenche le repli SDR.
4. Comparer avec `apps/desktop/src-tauri/src/macos_viewport.rs` (branche `codex/v1-finalisation-sol-6-1`) et
   reprendre ce qu'il gère déjà : changements d'écran, `contentsScale`, occlusion.
5. API à deux modes : `present_async()` pour le contenu, piloté par le moteur hors de la boucle GPUI ;
   `present_transactional()` pour les frames qui changent la géométrie, appelée depuis le paint de l'élément
   viewport.
6. Harnais automatique repris du spike (`SPIKE_AUTOTEST`, désormais `VIEWPORT_SURFACE_AUTOTEST`) : rapport JSON par
   frame (atomicité, tailles, hit-tests, événements reçus) et relecture des valeurs dans le drawable.
7. Décision sur le patch GPUI de présentation transactionnelle, après M3 (D5). Si M3 montre une couture, le patch
   est porté dans un `[patch.crates-io]` local de moins de 100 lignes, avec un test.

**Fin :** critères de sortie 3 et 4 tenus sur macOS. Windows et Wayland compilent ; leur lancement est vérifié en
P1.9.

**Résultat (25 octobre 2026).** Code livré en `c218b34`. Le lot n'est pas clos : il attend M1 à M7 (critère 4)
et la décision D5, et le critère 3 est tenu à 99,95 % au lieu de 100 % (point 5).

1. **`crates/viewport-surface`** (indépendant de GPUI) :
   - `negotiate`, fonction pure, testée sans GPU : ordre ExtendedSrgbLinear → ExtendedDisplayP3 → ExtendedSrgb →
     Bt2100Pq sur `Rgba16Float`, puis `Rgb10a2Unorm` + PQ, puis SDR sur un format non sRGB ;
   - `DisplayHeadroom` et sa marge effective (≥ 1) ;
   - `ViewportSurface`, avec deux modes :
     - `present_transactional(rect, scale, force, draw)`, appelé depuis le paint GPUI ;
     - `present_async(draw)`, piloté par le moteur ;
   - le contenu se dessine par un callback (`DrawFrame`), ce qui laisse la place au renderer de la phase 3 ;
   - `CalibrationPattern` (la mire du spike) et l'analyse par relecture ;
   - `FrameRecord`, `summarise` et `distribution` pour les rapports.
2. **Couches par OS.**

   | OS               | Couche                                                                                                 |
   | ---------------- | ------------------------------------------------------------------------------------------------------ |
   | macOS            | `NSView` sœur sans entrée, avec un `CAMetalLayer` EDR, placée sous la vue GPUI                         |
   | Windows          | visuel `DirectComposition` sur une cible non-topmost                                                   |
   | Wayland          | `wl_subsurface` sous le parent, région d'entrée vide, sync pendant les présentations transactionnelles |
   | X11 et autres OS | `SurfaceError::Unsupported`                                                                            |
   - Le crate a sa propre table de lints : `unsafe_code = "deny"`, et chaque `unsafe` porte une autorisation
     locale avec sa raison, comme dans les autres crates qui appellent des API système.
   - Le pilote d'automatisation est derrière la feature `autotest`, jamais active dans un build produit.
   - Rien n'était à reprendre de `macos_viewport.rs` (V1) : il ne fait que l'alignement sous la WebView.

3. **`ui-kit` et l'app.**
   - `ui-kit` gagne `open_viewport_window`. Le `Root` de gpui-component peint le fond du thème sur toute la fenêtre,
     ce qui cacherait la couche : son style propre est donc rendu transparent, et le chrome peint ses propres fonds.
     `ui-kit` gagne aussi un module `prelude`.
   - `apps/viewer-gpui` héberge la couche dans un shell de calibration (`shell.rs`, `viewport_host.rs`). Ce shell
     sert aussi aux vérifications manuelles M1 à M7, avec les touches `s`, `a`, `p`, `r` et `d`. P1.6 remplacera son
     chrome.
   - Le scénario `VIEWPORT_SURFACE_AUTOTEST=1` (`autotest.rs`) écrit `autotest.json` et `autotest-frames.json`.
4. **Gates.**
   - Clippy strict (avec et sans `autotest`) et rustfmt passent.
   - 13 tests dans `viewport-surface`, dont un rendu GPU réel de la mire hors écran : les valeurs relues sont
     identiques à celles du spike.
   - Vérification croisée Clippy :

     | Cible                            | Résultat                                                                                                                                                         |
     | -------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
     | Windows GNU, membres v2 complets | vert                                                                                                                                                             |
     | Linux, `viewport-surface` seul   | vert, avec `CC_x86_64_unknown_linux_gnu="clang --target=x86_64-unknown-linux-gnu"`                                                                               |
     | Linux, app complète              | non vérifiable d'ici : la feature `log` de `wayland-backend`, activée par GPUI, compile un fichier C qui demande une sysroot Linux (`stdio.h`) ; renvoyé en P1.9 |

   - `cargo deny` (bans, licenses, sources), `cargo machete`, taplo et les validateurs du dépôt passent.
   - Avec `cargo tree --all-features`, le graphe de la V1 est identique à celui de `HEAD`, features comprises, pour
     macOS et Windows.
   - **Piège des alias :** `cargo v2-clippy --target …` place `--target` après le `--` de l'alias, donc chez rustc.
     Pour une cible croisée, utiliser la commande explicite.
5. **Autotest macOS**, 8 passages en release sur `c218b34` (arbre propre, Mac16,10, Apple M4, macOS 27.0.1, écran SDR
   BenQ, marge 1.0). Format négocié : `Rgba16Float` + `ExtendedSrgbLinear`, EDR activé sur la couche.

   | Mesure                                                                                   | Résultat                                                                                                      |
   | ---------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
   | Redimensionnement de fenêtre, frames atomiques                                           | **1887/1888 (99,95 %)**, aucun écart de taille. 7 passages à 236/236, 1 à 235/236 (voir ci-dessous)           |
   | Changement de mise en page seul (barre latérale)                                         | **0/755**, comme dans le spike                                                                                |
   | Entrée                                                                                   | hit-test GPUI 400/400 à chaque passage, 0 événement reçu par la couche                                        |
   | Animation asynchrone                                                                     | 178 à 180 présentations en 3 s, intervalle p50 16,7 ms, p99 17,6 ms (médianes), 1 paint GPUI pendant ce temps |
   | Relecture du drawable                                                                    | rampe max 3,98, paliers 0,5 à 16 exacts, vert P3 étendu (−0,22 ; 1,04 ; −0,08)                                |
   | Coût sur le thread principal, présentation transactionnelle pendant le redimensionnement | p50 0,74 ms, p99 1,57 ms (médianes)                                                                           |
   | Idem, pendant le balayage de la barre latérale                                           | p50 3,5 ms, p99 jusqu'à 11,7 ms                                                                               |
   - **La frame non atomique :** frame 189 sur 237 du 3e passage, au milieu du balayage. GPUI a présenté hors de la
     transaction Core Animation (`presentsWithTransaction = NO` côté hôte).
   - Le spike avait 708/708 sans le `Root` de gpui-kit. Hypothèse non vérifiée : une frame GPUI déclenchée par le
     display link au lieu de `displayLayer:`.
   - Le patch de présentation transactionnelle de D5 couvrirait aussi ce cas.
   - Le seuil du gate P1.8 doit être fixé en connaissance de cause. Ce n'est pas un test vert « à une frame près ».
   - **Non exercé :** le vrai drag de redimensionnement en direct, faute de permission d'envoi d'événements
     (`CGPreflightPostEventAccess = false`), comme pour le spike. Il est couvert par M2.
   - Rapports bruts (non versionnés) : `artifacts/v2/phase1-p1.4/run{1..8}/autotest.json` et `-frames.json`.

6. **Reste à faire pour clore P1.4 :**
   - M1 à M7, dont M7 sur un écran HDR ;
   - D5 : décidée le 26 octobre 2026, patch gardé (point 3 du recentrage sur macOS) ;
   - lancement réel sous Windows et Wayland (P1.9).

### P1.5 `ui-kit` : couche maison au-dessus de gpui-kit — 4 j

1. Nouveau crate `crates/ui-kit`, qui réexporte uniquement les types GPUI utilisés.
2. Tokens Quiet Gallery :
   - thèmes clair et sombre ;
   - densité compacte ;
   - jaune pastel réservé à l'état actif, au focus et à la sélection ;
   - ni dégradé, ni effet de verre, ni violet.

   Les valeurs viennent de `spikes/gpui-chrome/assets/quiet-gallery.json` et des tokens StyleX actuels, qui
   servent de spécification.

3. Constructeurs qui imposent les règles d'accessibilité : `button(id, label)`, `toggle`, `text()`, `label()`
   (toujours des nœuds `text!`), `popover()` (en `WindowKind::PopUp`), `menu_bar()` (`set_menus` sur macOS,
   `AppMenuBar` ailleurs), `.test_support()` sur les conteneurs.
4. Table accessible :
   - conteneur `Role::Grid` avec le nombre de lignes, focus par descendant actif, sortie par Tab ;
   - corrige la lacune 1 du spike 2 (3 à 5 j, dont 2 j dans ce lot ; le reste en phase 5 avec la Grille) ;
   - point de départ `gpui-base::table` si la PR amont n'avance pas.
5. Focus de l'`Input` remonté comme focus AccessKit (lacune 3), en amont si possible, sinon dans `ui-kit`.
6. Garde-fou : un test (lint `disallowed-types` ou recherche dans les sources) échoue si `gpui_component::` apparaît
   hors de `crates/ui-kit`.

**Fin :** tests sans fenêtre des constructeurs, instantané AX, garde-fou vert.

**Résultat (25 octobre 2026).** Terminé, avec deux points renvoyés à des lots suivants (point 6).

1. **Thèmes.**
   - `ui_kit::theme` installe Quiet Gallery clair et sombre (`assets/quiet-gallery.json`, repris du spike à
     partir de `packages/ui/src/theme-colors.ts`).
   - API : `Mode`, `install`, `set_mode`, `toggle`, et `palette()`, une palette sémantique pour le chrome qui
     dessine ses propres fonds.
   - `ui_kit::init(mode, cx)` installe le thème et les raccourcis de la table.
   - **Trois écarts avec le fichier du spike, imposés par les tests :**
     - La surface d'une ligne sélectionnée (`table.active`, `list.active`, `sidebar.accent`) revient au neutre de
       la V1, `surfaceSelected`. Le jaune translucide du spike ne laissait au texte atténué que 3,28:1 en sombre ; la
       V1 vérifie déjà ce cas. La sélection est marquée par une barre de 2 px dans la couleur de
       `table.active.border` : l'or foncé en clair, le jaune pastel en sombre, au moins 3:1 sur la ligne.
     - En sombre, la surbrillance de sélection de texte passe de 50 % à 38 % d'opacité (`#e8d87960`), pour garder
       le texte à 4,5:1 (5,39:1 au lieu de 3,83:1).
     - En sombre, `link.*`, `success.background`, `chart.bullish` et `base.green*` quittent le jaune pastel pour les
       neutres du thème, puisque ce jaune est réservé à l'état actif, au focus et à la sélection. `warning.*`, ambre
       d'état, reste une exception documentée dans le test.
2. **Constructeurs accessibles.**
   - Boutons : `button(id, label)`, `icon_button(id, glyphe, nom accessible)` et `toggle_button(id, label, état)`,
     sous un type `ui_kit::Button` qui enveloppe le bouton de gpui-component (styles `Standard`, `Primary`,
     `Quiet`).
   - Texte : `text()`, dont l'identifiant d'accessibilité est dérivé de l'emplacement de l'appel, comme `text!` ;
     `text_with_id()`, qui sert de contrat de test ; `decorative_text()`.
   - Menus : `install_menus` alimente la barre native sur macOS et l'`AppMenuBar` dessiné ailleurs ; `menu_bar()`
     renvoie un `MenuBar` à placer sous Windows et Linux.
   - Popovers : `popover_options`, `anchored_origin` et `open_popover`, avec `WindowKind::PopUp`.
   - `open_window` renvoie maintenant aussi le handle de fenêtre.
3. **Table accessible (`ui_kit::Table`)**, construite sur des primitives GPUI et non sur le `DataTable` de
   gpui-component :
   - le conteneur est une `Grid` nommée, avec le nombre de lignes et de colonnes, et un seul arrêt de Tab ;
   - l'en-tête contient des `ColumnHeader` ; chaque ligne est une `Row` avec son index, un nom qui résume ses
     cellules, son état sélectionné et des `Cell` ;
   - la ligne sélectionnée est annoncée comme descendant actif ;
   - clavier : flèches, Début/Fin, ⌘↑/⌘↓, Page haut/bas ;
   - un clic sélectionne la ligne et donne le focus à la grille ;
   - la liste est virtualisée (`uniform_list`) ;
   - la lacune 1 du spike (lignes sans nom, ni conteneur, ni sélection, et Tab bloqué) est corrigée.
4. **Garde-fou.** `tests/component_boundary.rs` échoue si `gpui_kit` ou `gpui_component` apparaît dans le code, ou
   `gpui-kit` / `gpui-component` dans le manifeste, d'un membre v2 autre que `ui-kit`. Les commentaires sont exclus,
   et un membre déplacé fait aussi échouer le test.
5. **Tests.** 14 tests dans `ui-kit`, tous verts :
   - thème : clés identiques, contrastes WCAG AA, jaune réservé, pas de violet, bascule clair/sombre ;
   - table : sémantique de la grille, virtualisation sur 100 000 lignes, clavier, clic, sortie au Tab ;
   - contrôles : noms, nom accessible du bouton à icône, désactivé, état du toggle, identité du texte ;
   - garde-fou.

   Il y a aussi un **instantané d'accessibilité versionné** (`tests/snapshots/library_surface.ax.txt`), régénéré
   par `UPDATE_AX_SNAPSHOT=1`.
   - Le contexte de test de GPUI n'a pas d'adaptateur AccessKit : l'arbre réel n'y est jamais construit
     (`is_a11y_active() == false`). L'instantané lit donc la couche d'observation de gpui-kit : rôle, nom et états.
   - L'arbre `NSAccessibility` réel est comparé par la sonde `--dump-ax`, à porter en P1.8.
   - Avec les autres membres v2, 41 tests au total. Clippy strict passe sur macOS et en croisé Windows ; rustfmt,
     `cargo deny`, `cargo machete` et taplo passent aussi.

6. **Reste ouvert :**
   - **Focus AccessKit de l'`Input`** (lacune 3 du spike) : non traité. Il sera corrigé avec le premier champ réel
     (la recherche, en P1.6), en amont si possible.
   - **Contrôle visuel de la couche sous le chrome thématisé** : l'autotest relancé après ce lot n'était pas
     valable, car l'écran était verrouillé (`CGSSessionScreenIsLocked`), la fenêtre masquée et aucun drawable
     disponible. Il a quand même montré 400/400 en hit-test, aucun événement reçu par la couche et une relecture
     hors écran correcte. À relancer session déverrouillée, avant de clore P1.4.

### P1.6 `apps/viewer-gpui` : squelette — 3 j

1. Fenêtre GPUI à fond transparent, avec barre d'outils, barre latérale, barre d'état et un viewport vide qui
   héberge `viewport-surface`. Popover de démonstration au-dessus du viewport.
2. Menus : Infinite Viewer, Fichier, Présentation, Aller, Aide. Raccourcis repris du registre V1
   (`shortcut-registry.ts`, qui sert de spécification), dans un module `keymap`.
3. Appel direct au cœur : ouvrir le catalogue du dossier de données **en lecture seule** par `catalog-store` et
   afficher le nombre de photos et de sources. Aucune écriture. Le schéma reste au niveau 28.
4. `tracing` et `tracing-subscriber`, avec un journal tournant sous le dossier de données de la v2, distinct de
   celui du V1. Aucun chemin de bibliothèque dans les lignes de journal.
5. Erreurs typées (`thiserror`) aux frontières du cœur, et un message humain dans la barre d'état.
6. Le bundle ID et le dossier de données sont distincts du V1, pour que les deux apps tournent côte à côte (D2).

**Fin :** critère de sortie 2 tenu, et 11 tests sans fenêtre portés ou plus.

**Résultat (25 octobre 2026).** Terminé pour ce qui se vérifie d'ici. Le critère de sortie 2 est tenu sur macOS, sauf
le contrôle visuel humain ; les points ouverts sont au point 9. Commits `1e9e820` (code) et `51c3797` (correctif du
journal de l'autotest).

1. **Chrome `ui-kit` autour du viewport** (`apps/viewer-gpui/src/shell.rs`) :
   - barre d'outils : barre latérale, champ « Filtrer les sources », commandes de la mire (Animation, Popover,
     Relecture, « Blanc UI » pour M7), palette, thème ;
   - barre latérale : les sources récentes du catalogue dans la `Table` accessible, filtrées sans tenir compte de
     la casse ni des accents ;
   - viewport : la région ne peint rien et la couche native se voit dessous ; un clic lui donne le focus ;
   - barre d'état : l'état du catalogue, ou une phrase d'erreur, la dernière commande et l'état de la mire ;
   - popover de démonstration en `WindowKind::PopUp` au-dessus du viewport ; dialogues À propos, Journal de
     diagnostic et Aide des raccourcis (une `Table` dans un dialogue) ; palette de commandes.
2. **Menus** (`menus.rs`) : Infinite Viewer Preview, Fichier, Présentation, Aller, Aide. Barre native sur macOS,
   barre dessinée ailleurs ; seules les actions qui existent y figurent.
3. **Raccourcis** (`keymap.rs`) :
   - le registre V1 est recopié entrée par entrée, dans sa propre syntaxe. Un test relit `shortcut-registry.ts` et
     échoue au moindre écart : 45 entrées, libellés, portées, sections, touches, alias et variantes par OS ;
   - une fonction convertit la syntaxe V1 en syntaxe GPUI (`primary+shift+o` donne `secondary-shift-o`, `primary++`
     donne `secondary-+`), une autre l'affiche (`⇧⌘O`, `Ctrl+Maj+O`) ;
   - la préversion lie ce qu'elle implémente : rechercher (⌘F), palette (⌘K), aide (`?`), fermer (Échap), plein
     écran, journal, plus trois entrées propres (barre latérale ⌘B, thème ⇧⌘L, quitter ⌘Q) et les touches de la mire
     (`s`, `a`, `p`, `r`, `d`). Les autres entrées V1 restent listées, sans liaison, jusqu'à leur phase ;
   - **deux contextes de touches** : les accords (⌘, Ctrl, Alt, touches de fonction) valent pour toute la fenêtre ;
     les touches simples (`?`, Échap, lettres de la mire) ne valent que dans la barre latérale et le viewport. Un
     test vérifie qu'en tapant `?s` dans le champ de recherche, ni l'aide ni la barre latérale ne réagissent.
4. **Catalogue en lecture seule, sans IPC** :
   - `catalog-store` gagne `CatalogStore::open_read_only` et `library_root_count`, dans un nouveau module
     (`src/read_only_open.rs`, déjà en `snake_case`), plus une variante `CatalogError::ReadOnlyCatalogNotCurrent`.
     L'ouverture se fait sans migration, sans bail de propriété, sans changer le mode de journal, avec
     `query_only` : toute écriture échoue ;
   - le schéma reste au niveau 28. Un catalogue plus ancien est refusé (la V1 doit le migrer), un plus récent aussi ;
   - **SQLite crée `-shm` et un `-wal` vide** quand la V1 est fermée : un lecteur WAL en a besoin et une connexion en
     lecture seule ne peut pas les supprimer. Le fichier de la base reste identique à l'octet près, et le test le
     vérifie. La V1 rouvre ensuite normalement ;
   - 6 tests dans `crates/catalog-store/tests/read_only_open.rs`, dont la lecture pendant que la V1 écrit ;
   - l'app lit le catalogue hors du fil d'interface au démarrage et affiche « N photos · M sources · catalogue en
     lecture seule ».
5. **Journal** (`logging.rs`) : `tracing` vers un fichier tournant sous le dossier de données de la préversion,
   distinct de celui de la V1. Chaque lancement ouvre un nouveau fichier et garde les 4 précédents ; un fichier de
   8 Mio tourne aussi. Aucune ligne n'écrit de chemin : en plus, le répertoire personnel est remplacé par `~`. Un
   test journalise de vraies erreurs de catalogue, sur des chemins marqués, et vérifie qu'aucun chemin n'apparaît.
   L'autotest écrivait le chemin de son rapport ; il n'écrit plus que le nom du fichier (`51c3797`, avec son test).
6. **Erreurs typées** (`error.rs`) : `ViewerError` (`thiserror`), avec une phrase française pour la barre d'état
   (`user_message`) et un `Display` de diagnostic pour le journal, sans chemin ni l'un ni l'autre. Les erreurs de
   schéma du catalogue ont leurs propres variantes.
7. **Identité (D2)** : la proposition est appliquée à titre provisoire, à confirmer.
   - Nom : `Infinite Viewer Preview`.
   - Identifiant `fr.jlgwocfr.infinite-viewer.preview`, qui nomme aussi le dossier de données. Celui de la V1 est
     `fr.jlgwocfr.infinite-viewer`.
   - Seul le catalogue est partagé, et en lecture seule.
   - Le bundle macOS signé, qui porte réellement l'identifiant, viendra avec le packaging.
   - `INFINITE_VIEWER_PREVIEW_DATA_DIR` et `INFINITE_VIEWER_PREVIEW_CATALOG` redirigent les deux, pour les tests et
     les fixtures.
8. **Tests.** Les 11 tests du spike 2 sont portés. Les tests v2 passent de 41 à 76, tous verts.

   | Test du spike 2                  | Test v2                                                                     |
   | -------------------------------- | --------------------------------------------------------------------------- |
   | Table virtualisée, clavier       | `ui-kit/tests/table.rs` (P1.5)                                              |
   | Recherche qui filtre             | `shell.rs::search_field_filters_the_sources`                                |
   | Palette sans accents, exécution  | `shell.rs::palette_ranks_accent_insensitively_and_runs_the_command`         |
   | Renommage modal, Unicode         | `ui-kit/tests/dialogs.rs::prompt_dialog_is_modal_and_accepts_unicode_names` |
   | Menu contextuel et confirmation  | `ui-kit/tests/dialogs.rs::context_menu_action_confirms_through_a_dialog`    |
   | État des contrôles de formulaire | `ui-kit/tests/forms.rs::switches_and_sliders_expose_name_and_state`         |
   | IME et touches mortes            | `ui-kit/tests/forms.rs::dead_keys_and_ime_composition_reach_the_field`      |
   | Raccourcis : panneaux et thème   | `shell.rs::shortcuts_toggle_the_sidebar_and_the_theme`                      |
   | Tab piégé dans la table (lacune) | inversé : `ui-kit/tests/table.rs::tab_leaves_the_grid` (P1.5)               |
   | Dialogue ouvert par raccourci    | `shell.rs::question_mark_opens_the_shortcut_help`                           |
   | Noms accessibles                 | `shell.rs::chrome_regions_and_controls_have_accessible_names`               |

   Il y a aussi un instantané AX du shell (`apps/viewer-gpui/tests/snapshots/shell.ax.txt`), et des tests du
   registre, du journal, de l'identité et des erreurs.
   - `ui-kit` gagne de quoi les écrire :
     - un champ texte ;
     - des dialogues (message, confirmation, saisie) ;
     - la palette et son classement sans accents ;
     - un menu contextuel, un interrupteur et un curseur ;
     - une feature `test-support`, qui expose `ui_kit::testing` aux autres crates.
   - La couche d'observation de gpui-kit ne voit que les éléments enregistrés par `.test_support()`, et jamais les
     nœuds `Text`. Les régions du chrome sont donc enregistrées, et chaque élément de la barre d'état est un seul
     nœud `Label` nommé par son texte.
   - Gates : rustfmt, Clippy strict sur les membres v2 et sur `catalog-store`, `cargo check --workspace`, la suite de
     tests de `catalog-store`, taplo et machete passent. `cargo deny` ne remonte que les deux avis connus d'avant
     (RUSTSEC tokio `AsyncFd`, `clipboard-win` retiré).
   - Contrôle croisé Windows : `ui-kit`, `viewport-surface` et `decoded-image` passent. L'app ne passe pas : le
     SQLite embarqué de `catalog-store` compile du C et demande une sysroot MinGW (`stdio.h`). Renvoyé en P1.9, comme
     pour Linux.

9. **Autotest de la couche, session déverrouillée** (relance demandée en P1.4 et P1.5). Trois exécutions release,
   avec le nouveau chrome, sous `artifacts/v2/phase1-p1.6/` :

   | Mesure                                                   | Run 1 (`1e9e820`) | Runs 2 et 3 (`51c3797`) |
   | -------------------------------------------------------- | ----------------- | ----------------------- |
   | Redimensionnement : frames dans la transaction de l'hôte | 234 / 236         | 236 / 236 et 236 / 236  |
   | Taille de drawable fausse                                | 0                 | 0                       |
   | Mise en page seule (barre latérale) : transactionnelles  | 0 / 110           | 0 / 106 et 0 / 114      |
   | Hit-test sur une grille 20 × 20 du viewport              | GPUI 400 / 400    | GPUI 400 / 400          |
   | Événements reçus par la couche                           | 0                 | 0                       |
   - Relecture : `Rgba16Float`, `ExtendedSrgbLinear`, rampe jusqu'à 3,98, 954 paliers f16 contre 80 en 8 bits.
   - L'animation asynchrone a produit 178 frames pour une seule peinture GPUI. Le popover s'affiche.
   - Au redimensionnement, 706 frames sur 708 sont dans la transaction. Les deux autres viennent du run 1. Le
     critère 3 demande 100 % : il reste ouvert avec D5. La mise en page seule n'est jamais transactionnelle : c'est le
     comportement attendu sans le patch GPUI (D5).
   - **Le glissement réel du coin n'a pas eu lieu** : ce terminal n'a pas le droit de poster des événements
     (`event posting allowed: false`). Pour le refaire, donner l'accès Accessibilité au terminal, ou faire M2 à la
     main.
   - Les rapports indiquent `git_dirty: true` : seul ce document était modifié pendant les runs.

10. **Reste ouvert :**
    - **Contrôle visuel humain** du critère 2 : chrome, mire sous le chrome, popover, nombre de photos d'un vrai
      catalogue. Je n'ai ni regardé l'écran ni ouvert le vrai catalogue. Les vérifications manuelles indiquent comment
      le faire sans toucher au catalogue.
    - **Focus AccessKit de l'`Input`** (lacune 3) : non corrigé. Le cadre du champ porte le nœud d'accessibilité,
      mais le focus clavier va à l'élément de texte interne, qui n'en a pas. Le correctif est dans gpui-component, et
      seule la sonde `--dump-ax` (P1.8) peut le vérifier : la plateforme de test ne construit pas d'arbre AccessKit.
    - **Contrôle croisé Windows de l'app** (sysroot MinGW) et Linux, en P1.9.
    - D2 à confirmer ; D5 et M1–M7 inchangés.

### P1.7 Hygiène des crates réutilisées — 4 j — lot repris de L6, en parallèle de P1.2 à P1.6

1. Renommer en `snake_case` les 83 fichiers `.rs` à tirets sous `crates/` et retirer leurs `#[path]`. Le shell
   Tauri n'est pas touché.
2. Déplacer les modules `*-tests.rs`, `*-bench.rs` et `*-probe.rs` des crates vers `tests/` et `benches/`, avec le
   même nombre de tests avant et après.
3. Découper `crates/catalog-store/src/lib.rs` (environ 39 000 lignes) en modules `schema`, `browse`, `board`,
   `session`, `rename`, `trash` et `search`. Un tableau de migrations explicite remplace la dérivation de
   `CURRENT_SCHEMA_VERSION`. Aucune scission en crates.
4. `tracing` à la place de `eprintln!` / `println!` dans les crates (hors tests). Erreurs typées là où
   `Result<_, String>` traverse une API publique de crate.

**Fin :** rustfmt, Clippy strict, Nextest au même nombre de tests, temps de `cargo check` mesuré avant et après.
Comme le V1 compile ces crates, les gates `fast` du V1 restent au même résultat.

**Zone :** `crates/**` sauf `color-core`, que P1.2 possède pendant sa durée. Ce lot n'est jamais actif en même
temps qu'un correctif de crate sur le même fichier.

**Résultat (26 octobre 2026).** Terminé, avec un écart assumé au point 2. Commits `8d65b38` (noms et chemins),
`4640c41` (erreurs typées et `tracing`) et `b6a63fd` (découpage de `catalog-store`). Preuves sous
`artifacts/v2/phase1-p1.7/`.

1. **Noms en `snake_case`, sans `#[path]`.**
   - Les 82 modules de `crates/` qui portaient un tiret ou un `#[path]` sont à l'emplacement que rustc résout par
     défaut, et les 82 attributs ont disparu.
   - Un module déclaré dans `foo.rs` vit dans `foo/` : les modules de test et de bench sont donc rangés à côté du
     code qu'ils couvrent (`board_operations/tests.rs`, `viewer_session/tests/bench.rs`).
   - Deux fichiers gardent leur tiret : `media-worker/src/bin/infinite-viewer-media-worker.rs` et
     `psd-codec/examples/audit-corpus.rs`. Leur nom est celui de la cible que le shell V1 et les scripts appellent.
   - Les `include_str!` relatifs et les listes de fichiers que les benchs hachent pour leur provenance suivent les
     déplacements. Cela touche six benchs ignorés du shell gelé, pour des chaînes de chemin seulement.
2. **Tests et benchs : écart au plan.** Aucun module n'est parti dans `tests/` ou `benches/`.
   - Les 57 modules concernés sont tous des tests boîte blanche : ils lisent la connexion SQLite privée
     (`store.connection`), des fonctions internes, ou les aides GPU du module de test du renderer. Les sortir aurait
     exposé ces internes dans l'API publique.
   - Depuis le point 1, chacun est un module enfant `tests` ou `bench` du code qu'il couvre, dans son dossier. Plus
     aucun fichier `*-tests.rs` ne reste à la racine d'un `src/`. La règle d'`AGENTS.md` est précisée dans ce sens.
   - Même nombre de tests, comparé par paquet et par nom : 1 148 listés avant (38 ignorés), 1 150 après
     (38 ignorés). Les deux ajouts sont les tests de régression des points 3 et 4.
3. **`catalog-store` découpé.**
   - `lib.rs` passe de 17 485 lignes à environ 400 : le magasin, sa configuration, `CatalogError`, `CanvasRect` et
     l'arbre des modules.
   - Le reste a été déplacé tel quel, par un outil qui découpe le fichier en éléments et en méthodes. Chaque module
     ajoute des blocs `impl CatalogStore` à côté des enregistrements qu'il lit et écrit : `schema` (ouverture,
     verrou, migrations, intégrité), `assets`, `scan`, `browse`, `search`, `collections`, `geometry`, `cache`,
     `file_type`, `rename`, `canvas` et `storage` (conversions vers SQLite). Les tests en ligne sont dans
     `src/tests.rs`.
   - Les modules `board_*`, `viewer_session` (la session) et `trash_*` existaient déjà. Pas de scission en crates.
   - **L'API publique ne change pas** : tout élément public est ré-exporté à la racine. Le shell et toutes les
     crates qui dépendent du catalogue compilent sans retouche.
   - **Tableau des migrations** : `MIGRATIONS` liste chaque version avec son script, ou son étape Rust pour les
     versions 7 et 8. `CURRENT_SCHEMA_VERSION` est la version de la dernière entrée. Un test compare le tableau au
     dossier `migrations/` : versions contiguës, un fichier par entrée, texte identique. Les fixtures des anciennes
     versions passent par le même tableau (`open_fixture_at`).
   - Quatre validateurs V1 cherchaient leurs contrats dans `lib.rs` : `validate-geometry.py`,
     `validate-cache-maintenance.py`, `validate-batch-mutations.py` et `validate-focus-mode.mjs`. Ils lisent
     maintenant toute la crate.
   - Les benchs qui hachaient `lib.rs` pour leur provenance hachent `lib.rs` et les douze modules qui portent son
     ancien code.
   - Non fait, volontairement : regrouper `board_*`, `trash_*` et `rename_*` dans des dossiers. Le gain serait de
     navigation seulement, et cela retoucherait encore les benchs du shell gelé.
4. **`tracing` et erreurs typées.**
   - Des erreurs typées remplacent `Result<_, String>` dans les API publiques :
     - `RenderError` dans `renderer-wgpu`, pour 9 fonctions ;
     - `ConflictingContentContext` dans `atlas-app` ;
     - `ReadbackError` dans `viewport-surface`.
   - Les messages restent les anciennes chaînes. `From<_> for String` laisse le shell V1 compiler avec `?`. Seuls
     ses deux retours directs dans `board-gesture.rs` prennent un `.map_err(String::from)`.
   - `tracing` remplace `eprintln!` dans `library-scanner` (échecs du watcher au démarrage et à l'arrêt) et dans
     `media-worker` (profil ICC JPEG conservé).
   - Le shell V1 lit chaque ligne du stderr du worker média comme son dernier diagnostic. Le binaire installe donc
     une couche qui n'écrit que les avertissements de sa crate, réduits au message : la ligne est identique à
     l'octet près. Un test le vérifie, et vérifie qu'un événement d'une dépendance n'y passe pas.
   - Le V1 n'installe pas d'abonné `tracing` : les quatre messages du watcher n'y sortent plus. Les paniques restent
     visibles par le hook de panique.
   - Impressions conservées : le rapport et l'aide d'`atlas-bench`, qui sont la sortie du programme, l'erreur de
     sortie de `file-type-worker`, et la directive `cargo:` du `build.rs`.
5. **Fin du lot** (macOS, Apple M4, alias `local-darwin-27-0-0-arm64-apple-m4-24gb`) :

   | Gate                                                            | Résultat                                                                                                                                                                                                                                                                                                                                                                              |
   | --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
   | rustfmt                                                         | propre                                                                                                                                                                                                                                                                                                                                                                                |
   | Clippy strict, workspace hors shell, plus le shell              | 0 avertissement                                                                                                                                                                                                                                                                                                                                                                       |
   | Nextest, workspace hors shell                                   | 1 112 passés, 38 ignorés (1 150) ; 1 148 listés avant le lot                                                                                                                                                                                                                                                                                                                          |
   | `cargo doc`, `-D warnings`, crates modifiées                    | propre                                                                                                                                                                                                                                                                                                                                                                                |
   | `cargo check` après `cargo clean -p` du catalogue, médiane de 3 | catalogue, toutes cibles : 3,28 s → 3,25 s                                                                                                                                                                                                                                                                                                                                            |
   |                                                                 | membres par défaut : 2,37 s → 2,30 s                                                                                                                                                                                                                                                                                                                                                  |
   | Gates `fast` V1, avant (`eddf00c`) et après                     | même verdict. Contrats du dépôt : rouges sur `sqlite` seul dans les deux cas (schéma 26 attendu, rouge connu), les 41 autres verts. TOML et lint verts. Formatage : rouge avant sur ce document, vert après. Typecheck et tests unitaires : non exécutables dans un worktree (`vitest` et les types Node introuvables), identiques avant et après ; le lot ne change aucun TypeScript |

   Le découpage ne change pas le temps de check : rustc compile la crate comme une seule unité, quel que soit le
   nombre de fichiers. Le gain est pour la lecture et la revue.

6. **Pour la suite.**
   - Le lot S0 parqué, toujours non commité dans le checkout principal, cite
     `crates/catalog-store/src/board-documents.rs` et `board-operations.rs` dans un bench ignoré
     (`board-session-refresh-bench.rs`). S'il revient, ces chaînes devront suivre les nouveaux chemins.
   - La partie crate de L2 (`media-protocol`, `media-worker`) partira d'un `media-worker` qui a gagné
     `src/diagnostics.rs` et dont `color_convert.rs` a changé d'une ligne.

### P1.8 Gates de qualité v2, en local — 2 j

1. Profil `verify:local -- --profile v2` : rustfmt, Clippy strict et Nextest sur les membres v2, tests sans fenêtre
   GPUI, diff de l'instantané AX (macOS), autotest `viewport-surface` (macOS, session ouverte).
2. Benchmark de démarrage, mémoire et taille (harnais `tools/measure.py` du spike 2, porté) au format exigé par
   `AGENTS.md`.
3. Aucune automatisation hébergée (ADR 0023). Une exécution planifiée locale reste une décision humaine.

**Fin :** profil vert sur macOS et rapport JSON publié (critère 7).

**Résultat (26 octobre 2026).** Terminé : le profil `v2` est vert sur macOS depuis un commit propre (`21884d5`, 9 étapes sur 9), et le
rapport JSON est publié sous `artifacts/v2/phase1-2026-10-26/` (critère 7). Le critère 6 est tenu : l'instantané
`NSAccessibility` est versionné et le gate échoue au moindre écart.

1. **Profil `v2`** de `verify:local` (`npm run quality:v2`), hors ligne, sans automatisation hébergée :
   - sur les trois OS : auto-test des scripts de gate, rustfmt, Clippy strict et Nextest sur les quatre membres v2.
     Nextest exécute les tests sans fenêtre GPUI et l'instantané AX sans fenêtre (`tests/ax_snapshot.rs`) ;
   - sur macOS en plus, dans cet ordre : build release avec la feature `autotest`, autotest de la couche,
     instantané `NSAccessibility`, build release du produit, puis le benchmark ;
   - les étapes macOS ouvrent l'app à l'écran pendant quelques minutes et demandent une session déverrouillée ;
   - Windows et Linux recevront les étapes qui pilotent l'app en P1.9 ;
   - `validate-local-automation.mjs` fige le profil : six profils, aucune étape V1 dans `v2`, étapes de l'app sur
     macOS seulement, benchmark sur le build produit construit après les autotests, alias de machine non personnel.
2. **Gate de l'autotest** (`scripts/v2-gates.py autotest`). L'app lit un dossier de données neuf, sans catalogue.
   Le rapport gagne deux champs structurés : `hit_test` et `window` (visible, clé).

   | Contrôle                                       | Seuil                                        |
   | ---------------------------------------------- | -------------------------------------------- |
   | Fenêtre visible et clé                         | oui, sinon « session verrouillée » explicite |
   | Couche native                                  | créée, sans erreur                           |
   | Redimensionnement : frames                     | au moins 200                                 |
   | Redimensionnement : frames dans la transaction | au moins 99 %                                |
   | Redimensionnement : écarts de taille           | 0                                            |
   | Événements reçus par la couche                 | 0                                            |
   | Hit-test de la grille 20 × 20                  | GPUI 400, couche 0, autre 0                  |
   | Relecture                                      | plus de paliers f16 qu'en 8 bits, rampe > 1  |
   | Présentations asynchrones en 3 s               | au moins 120                                 |
   - **Seuil de 99 %** : P1.4 a mesuré 1887/1888 et P1.6 234/236 au pire passage. GPUI présente parfois une frame hors
     de la transaction (D5). Le seuil tolère cette frame rare, pas une couture systématique.
   - Le changement de mise en page seul est publié, pas bloquant : il attend D5.

3. **Instantané `NSAccessibility`** (`scripts/v2-gates.py ax-snapshot`, critère 6) :
   - `viewport-surface` gagne une sonde en processus (`platform/macos_accessibility.rs`, feature `autotest`). Elle
     envoie les messages qu'un client d'assistance envoie, sans la permission TCC qu'il faudrait de l'extérieur ;
   - l'app gagne `--dump-ax <fichier>` (builds `autotest`) et `--theme light|dark`, pour que l'instantané ne dépende
     pas de l'apparence du système ;
   - l'instantané versionné est `apps/viewer-gpui/tests/snapshots/shell.macos-ax.txt` (27 nœuds). La ligne de
     diagnostic de la surface (format, marge de l'écran, frames, temps) est remplacée par un repère : elle change
     d'un passage et d'un écran à l'autre. Le gate échoue au moindre écart et affiche le diff ; `--update` le régénère ;
   - trois passages consécutifs donnent le même arbre.
   - L'arbre montre la barre d'outils, la navigation « Sources », l'image du viewport (focalisée), la barre d'état
     et les boutons de la fenêtre. Les bascules de la barre d'outils sont des `CheckBox/Toggle` nommés par leur
     `title`.
   - Non couvert : le parcours au clavier (Tab) et le focus `AccessKit` du champ de recherche, point resté ouvert
     en P1.6, ainsi que l'écoute réelle avec `VoiceOver` (A1 à A11, manuel).
4. **Benchmark de démarrage, mémoire et taille** (`scripts/v2-gates.py measure`), porté du spike 2 :
   - `--measure-startup` dans l'app : temps de `main` à la première frame de la fenêtre, imprimé en JSON, puis sortie ;
   - 20 lancements pour le démarrage, 5 pour la mémoire au repos (6 s après le lancement), taille du binaire tel
     que construit et d'une copie strippée. Le budget porte sur la copie strippée, ce que le paquet livrera ;
   - le rapport donne p50, p95, p99, max, nombre d'échantillons, durée, SHA et machine (alias non personnel) ;
   - le gate échoue si un budget est dépassé.

   | Mesure                           | Budget   | Spike 2  | v2, `21884d5` |
   | -------------------------------- | -------- | -------- | ------------- |
   | Première frame, p50              | ≤ 250 ms | 174 ms   | 163,6 ms      |
   | Première frame, p95              | ≤ 600 ms | 480 ms   | 206,4 ms      |
   | Empreinte physique au repos, p50 | ≤ 64 Mio | 41,6 Mio | 57,2 Mio      |
   | Binaire strippé                  | ≤ 25 Mo  | 19,3 Mo  | 24,4 Mo       |
   - Première frame : p99 229 ms, max 235 ms sur 20 lancements ; du lancement du processus à sa sortie, p50 245 ms.
   - Mémoire : un échantillon sur cinq monte à 107 Mio, au niveau du RSS, dans les deux exécutions. Ce n'est pas
     expliqué.
   - **Marges faibles** : 2,4 % sur le binaire, 11 % sur la mémoire. Le binaire porte 5 Mo de plus que le spike (SQLite
     embarqué par `catalog-store`, wgpu de la couche), la mémoire 15 Mio de plus (la couche native et son device).
     La phase 2, avec les codecs, dépassera ces budgets. Réviser un budget demande les rapports bruts et une décision
     humaine (`AGENTS.md`) ; l'autre voie est un profil release v2 plus serré (LTO, une unité de codegen).

5. **Exécutions.** Deux exécutions complètes du profil.
   - La première, sur un arbre modifié, a eu deux rouges : rustfmt (un oubli, corrigé) et l'autotest, à 185/236.
   - L'autotest seul a ensuite donné 201, 180 et 166/236. Un autre projet faisait alors tourner sur la machine un
     Chrome headless à 399 % de CPU et ffmpeg. Dans ces passages, presque chaque frame hors transaction suit une frame
     sautée (intervalle de plus de 25 ms) : 35 pour 37, 56 pour 52, 70 pour 73.
   - Des passages isolés ont ensuite varié de 165 à 236/236, sans lien avec le thème ni le catalogue.
   - La seconde exécution, sur `21884d5` : 9 étapes vertes, autotest à 236/236, avec une charge moyenne de 28 sur 10
     cœurs. La charge moyenne seule ne prédit donc pas ces glissements. Le rapport l'enregistre quand même et signale
     une machine chargée en cas d'échec.
   - Le seuil reste à 99 % : un rouge sous charge reste un rouge, à refaire sur une machine au repos.
   - Aucune automatisation hébergée n'est ajoutée. Une exécution planifiée en local reste une décision humaine.
6. **Correction de P1.7** : les preuves de P1.7 citaient le nom d'hôte de la machine comme identité. Elles portent
   maintenant l'alias du runner, et le résultat de P1.7 ci-dessus aussi.

### P1.9 Windows et Linux — 3 j d'agent plus des sessions humaines

1. Windows 11 avec hôte MSVC : build, lancement, tests des crates v2, puis W1 et W3 (voir la liste manuelle).
2. Linux Wayland (GNOME 48+ ou Plasma 6) et une session X11 : build, lancement, tests, puis L1, L3 et L7.
3. Corriger ce qui casse, au niveau de la crate concernée.

**Fin :** critère de sortie 5. Les écarts HDR propres à chaque OS (W6, L6) peuvent rester ouverts : ils sont
attendus en phase 3.

**Préparation (26 octobre 2026).** Tout ce qui se fait depuis le Mac est fait. Les sessions sur les machines restent
à faire : la procédure par machine est dans [P1.9 : sessions Windows 11 et Linux Wayland](2026-10-26-p1-9-windows-linux.md).

1. **Contrôle croisé de l'app complète.** `scripts/v2-cross-clippy.sh linux|windows` passe Clippy strict sur les
   quatre membres v2, pour `x86_64-unknown-linux-gnu` et `x86_64-pc-windows-gnu`.
   - Le compilateur C (`v2-stub-cc.sh`), pkg-config (`v2-stub-pkg-config.sh`) et windres y sont des stubs. Ils
     lèvent le blocage noté en P1.4 et P1.5 (SQLite embarqué, shim de `wayland-backend`, fontconfig) pour la
     vérification de types seulement.
   - Le contrôle a trouvé un import inutilisé hors macOS, venu de P1.8 (`autotest.rs`). Corrigé.
2. **Profil `v2` sur les trois OS.** Windows et Linux gagnent le build `autotest`, l'autotest, le build produit et le
   benchmark. L'instantané `NSAccessibility` reste propre à macOS ; Narrator et Orca restent manuels (A1 à A11).
3. **Seuils par plateforme** dans `scripts/v2-gates.py` : macOS, Windows, Wayland et X11. La table est dans le
   document de procédure.
   - Windows : l'atomicité du redimensionnement est publiée, pas bloquante. `DirectComposition` ne partage aucune
     transaction avec GPUI ; W2 la vérifie.
   - Wayland : pas de pilote automatique (aucune API client pour redimensionner, faire un hit-test ou injecter une
     entrée). Restent bloquants : la couche créée, aucun événement reçu, la relecture f16 et les présentations
     asynchrones.
   - X11 : la couche doit être refusée avec la raison « X11 session », et la fenêtre doit s'ouvrir (part
     automatique de L7). La passe tourne aussi sous XWayland : `env -u WAYLAND_DISPLAY`.
   - La relecture n'est bloquante hors macOS que sur une surface f16 copiable. Sur une surface SDR, l'écart reste
     ouvert (W6, L6).
   - Les budgets de P1.8 ne bloquent que macOS. Ailleurs, ils sont publiés (décision D9), et chaque lancement et
     chaque échantillon de mémoire doivent aboutir. Mémoire comparée : `PrivateUsage` sous Windows, USS sous Linux.
   - Les rapports portent le nom de leur plateforme (`autotest-gate-wayland.json`), et l'auto-test des scripts couvre
     les quatre plateformes.
4. **App.**
   - L'autotest lit l'état de la fenêtre par GPUI sous Wayland et X11, et l'enregistre aussi quand la couche manque.
   - L'identité de machine décrit Windows et Linux (OS, noyau, processeur, serveur d'affichage, bureau), sans nom
     d'hôte.
   - **Repli sans couche :** sous X11, ou si la couche est refusée, le viewport peint le fond de la fenêtre au lieu
     de rester transparent. Il s'annonce « Viewport : couche HDR indisponible ». Test de régression sans fenêtre :
     `a_refused_layer_leaves_an_opaque_viewport_that_says_so`.
5. **Gates sur macOS.** rustfmt, Clippy strict, Nextest (77 tests), l'auto-test des scripts et
   `validate-local-automation` passent. Le profil `v2` complet n'est **pas vert** sur `6934d87`. Pendant les trois
   passages, un Chrome headless d'un autre projet tournait à 300–350 % de CPU, avec une charge moyenne de 15 à 19.
   - **Passage 1, profil complet :** autotest rouge.
     - Après la 3e frame, plus aucune présentation n'aboutit : 0 sur 180 en animation asynchrone, et pas de
       relecture de la surface. Les phases d'entrée, de relecture et de barre latérale n'ont enregistré aucune
       frame.
     - Le redimensionnement reste à 236/236, avec la fenêtre visible et clé.
     - Cause non établie. Le Mac était utilisé au même moment (0 s d'inactivité), ce qui pourrait sortir la fenêtre
       de l'écran. Ce rouge est nouveau : il n'est pas apparu en P1.8.
     - Journal : `artifacts/v2/phase1-p1.9/macos-run1-red/` (le rapport brut a été écrasé par le passage suivant).
   - **Passage 2, autotest seul :** 9 contrôles sur 9, redimensionnement à 236/236, 178 présentations asynchrones.
   - **Passage 3, profil complet :** autotest rouge à 215/236 frames dans la transaction. C'est le glissement sous
     charge déjà vu en P1.8. Le benchmark n'a pas tourné.
   - Les seuils ne bougent pas. Les étapes macOS du scénario n'ont changé que par la lecture de l'état de la fenêtre :
     mêmes appels au pilote. Il faut refaire le profil sur une machine au repos, et rouvrir l'enquête si le passage 1
     se reproduit.
6. **Reste à faire sur les machines :** build, lancement, tests, W1 et W3, puis L1, L3 et L7 ; corriger ce qui casse.

**Recentrage sur macOS (26 octobre 2026, décision de l'utilisateur).** Les sessions Windows et Linux sont reportées.
La préparation ci-dessus reste valable : le contrôle croisé et les gates par plateforme, la procédure, et le bundle
`~/phase1-plan.bundle` à refaire après chaque commit. Le critère de sortie 5 reste donc ouvert. La phase 1 vise
d'abord une app irréprochable sur macOS. Points ouverts, dans l'ordre proposé :

| #   | Point                                                                                                                                                                   | Qui                  | Critère |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------- | ------- |
| 1   | ~~Autotest : plus aucune présentation après la 3e frame (passage 1 de P1.9), puis profil `v2` vert sur une machine au repos~~ fait, `61568e9`                           | agent                | 3, 7    |
| 2   | ~~Focus AccessKit du champ de recherche (lacune 3) et navigation Tab, vérifiés par `--dump-ax`~~ fait, `4a5b7fe`                                                        | agent                | 6       |
| 3   | ~~D5 : présentation transactionnelle par un patch GPUI local, pour 100 % au redimensionnement et sur la mise en page seule ~~ fait, `61eb8d1`, D5 décidée (patch gardé) | agent, puis décision | 3       |
| 4   | ~~Marges du benchmark : profil release v2 plus serré (LTO, `codegen-units = 1`), mesuré avant et après ~~ fait : `release-v2-thin`                                      | agent, puis décision | 7       |
| 5   | Contrôle visuel du critère 2 sur le vrai catalogue, en lecture seule                                                                                                    | humain               | 2       |
| 6   | M1 à M7 (M7 sur un écran HDR ou XDR) et passes VoiceOver A1 à A11                                                                                                       | humain               | 4       |
| 7   | D2 : nom, bundle ID et dossier de données de la preview                                                                                                                 | humain               | —       |

**Point 1 : autotest qui ne présente plus rien (26 octobre 2026).** Diagnostiqué et corrigé côté test (`469ece2`).
Le profil n'est pas encore vert : il faut une machine au repos.

1. **Cause.** Un autre processus ôtait la fenêtre de l'écran pendant le scénario.
   - Le scénario relève maintenant l'état AppKit toutes les 100 ms. Ce relevé a montré l'app passer au second plan,
     puis sa fenêtre réduite dans le Dock environ 4 s plus tard.
   - Une fenêtre réduite ne reçoit plus de drawable (wgpu 30 renvoie `Occluded`), donc rien ne se présentait.
   - Le premier plan est pris par `com.google.chrome.for.testing` (le Chrome de Playwright d'un autre projet, ici à
     l'écran), `com.google.Chrome` et `com.openai.codex`. L'auteur de la réduction n'est pas identifié ; un agent
     qui pilote le bureau (Codex Computer Use tournait) est le suspect probable.
   - L'app se comporte correctement : elle reprend dès que la fenêtre revient.
2. **Défaut du gate, corrigé.** Le résumé comptait chaque changement de géométrie comme atomique même sans
   présentation. Le passage 1 affichait ainsi 236/236 pour un balayage qui n'avait rien montré.
   - Un changement non présenté est maintenant compté à part (`geometry_change_not_presented`) et n'est plus
     atomique. Test de régression : `geometry_changes_that_never_presented_are_not_atomic`.
   - Le gate bloque « resize frames presented » sous macOS et Windows.
   - En cas de rouge, il nomme les phases commencées fenêtre hors écran, et donne l'heure de la perte du premier plan
     et de la réduction, avec l'app alors au premier plan.
3. **Isolation.** Pendant le scénario scripté seulement, la fenêtre refuse d'être réduite, comme `float_above_others`
   la garde au-dessus des autres. Le dump AX garde la fenêtre normale, et son instantané ne change pas.
4. **Piste écartée.** Un passage a montré 3 s sans aucune frame d'animation, l'app étant au second plan. Une activité
   `NSProcessInfo` contre App Nap a été essayée, puis retirée : sans elle, l'animation garde sa cadence, même l'app
   désactivée exprès 2,5 s plus tôt. L'arrêt n'est donc pas reproduit, et sa cause reste ouverte. Le relevé de
   fenêtre le datera s'il revient.
5. **Profil sur `469ece2`.** 5 étapes vertes, puis l'autotest rouge, avec 218/236 frames dans la transaction au
   redimensionnement.
   - Toutes les frames ont été présentées, la fenêtre était visible et aucune réduction n'a eu lieu.
   - Les frames hors transaction commencent avant la perte du premier plan, avec une charge moyenne de 22 sur
     10 cœurs (Playwright, bun et un émulateur d'autres projets). C'est le glissement sous charge de P1.8.
   - Preuves : `artifacts/v2/phase1-p1.9/469ece2-red/` et `quality-v2-469ece2.log`. Le seuil reste à 99 %.
6. **Profil sur `367a9d5`**, après la mise en pause de Playwright, Codex et l'émulateur : toujours rouge, à 230/236 au
   redimensionnement. Tout le reste passe : frames présentées 236/236, hit-test, relecture, 177 présentations
   asynchrones.
   - Charge moyenne de 29 : `node` dans un autre projet à environ 290 %, l'émulateur, un Chrome headless et `bun`
     tournaient encore.
   - L'app Claude et Google Chrome ont pris le premier plan pendant le balayage.
   - Preuves : `artifacts/v2/phase1-p1.9/367a9d5-red/` et `quality-v2-367a9d5.log`.
7. **Profil sur `9257559`**, Branding, l'émulateur, Holocloth et react-doctor arrêtés, Mac laissé intact : 10 étapes
   vertes sur 11.
   - **Autotest vert :** 236/236 frames dans la transaction et présentées, 0 écart, hit-test 400/400, relecture
     plus fine que 8 bits, 176 présentations asynchrones. La mise en page seule reste à 0/113 (publiée, D5).
   - **Instantané `NSAccessibility` vert :** 27 nœuds identiques.
   - **Benchmark rouge sur la première frame :** p50 525 ms et p95 864 ms, pour des budgets de 250 et 600 ms
     (20 échantillons entre 278 et 1 414 ms ; 163,6 ms au repos en P1.8). Mémoire 57,5 Mio, binaire 24,4 Mo :
     dans les budgets.
   - La charge moyenne est montée de 14 à 46 pendant le passage. D'autres sessions avaient relancé un Chrome
     headless dans `ChatGPT_Holocloth` (126 %), un `vite` dans `Grok-Aria` et un Chrome dans `Jelly-text`. Le
     démarrage mesuré dépend directement de cette charge.
   - Preuves : `artifacts/v2/phase1-p1.9/9257559/` et `quality-v2-9257559.log`. Les budgets ne bougent pas.
8. **Profil sur `e309e6a`**, après l'arrêt des sessions qui relançaient Holocloth, Grok-Aria et Jelly-text (charge
   moyenne de 9 à 10) : rouge sur un seul contrôle de l'autotest, « window visible and key ».
   - À 116 ms, `com.google.chrome.for.testing` a pris le premier plan : c'est le Chrome de Playwright de
     `Water2D-Linux`, encore actif.
   - Tout le reste de l'autotest passe. GPUI a reçu les touches synthétiques (4 sur 4), qui sont envoyées à la
     fenêtre directement.
   - Les étapes suivantes (instantané AX, build produit, benchmark) n'ont pas tourné.
   - Le contrôle du focus reste bloquant : le relâcher serait une décision humaine, et un vert obtenu ainsi ne
     compterait pas.
   - Preuves : `artifacts/v2/phase1-p1.9/e309e6a-red/` et `quality-v2-e309e6a.log`.
9. **Profil vert sur `61568e9`** (arbre propre), après l'arrêt de Water2D-Linux et de ses tests Playwright : 11 étapes
   sur 11, avec une charge moyenne de 8 à 9.

   | Contrôle                               | Résultat                                                 |
   | -------------------------------------- | -------------------------------------------------------- |
   | Autotest : fenêtre                     | visible et clé                                           |
   | Redimensionnement                      | 236/236 présentées et dans la transaction, 0 écart       |
   | Hit-test, événements de la couche      | GPUI 400/400, 0                                          |
   | Relecture                              | rampe 3,98, 954 paliers f16 contre 80 en 8 bits          |
   | Présentations asynchrones en 3 s       | 178                                                      |
   | Mise en page seule (publiée, D5)       | 0/112                                                    |
   | Instantané `NSAccessibility`           | 27 nœuds identiques                                      |
   | Première frame p50, p95, p99, max (20) | 161,9 ; 184,9 ; 197,4 ; 200,5 ms (budgets 250 et 600 ms) |
   | Mémoire au repos, p50 (5)              | 55,2 Mio, de 54,9 à 55,8 (budget 64)                     |
   | Binaire strippé                        | 24 396 232 octets (budget 25 000 000)                    |
   - L'app a perdu le premier plan à 1,15 s, sans effet sur les mesures.
   - L'échantillon de mémoire vers 107 Mio, vu en P1.8, n'est pas réapparu.
   - Les marges restent minces : 2,4 % sur le binaire, 14 % sur la mémoire (point 4).
   - Preuves : `artifacts/v2/phase1-p1.9/61568e9-green/` (rapports des gates, benchmark, `local-gates-v2.json`) et
     `quality-v2-61568e9.log`. Les chemins locaux des journaux sont remplacés par `<repo>`.
   - **Conditions d'un vert :** aucune automatisation d'un autre projet (navigateurs de test, agents qui pilotent le
     bureau, builds lourds), et le Mac laissé intact pendant les quelques minutes du profil. Le patch D5 (point 3)
     rendrait le redimensionnement atomique même sous charge.

**Point 2 : focus annoncé par VoiceOver et navigation Tab (26 octobre 2026).** Fait (`4a5b7fe`, `96a974d`), profil
`v2` vert sur 12 étapes.

1. **Nouvelle sonde.** `--dump-ax-focus <fichier>` (builds `autotest`, macOS) relève ce que l'application déclare
   focalisé, comme `VoiceOver` le demande (`accessibilityFocusedUIElement`). Elle le fait au départ, après ⌘F, après
   14 Tab, puis après deux Maj+Tab.
   - Chaque étape donne l'élément, ses ancêtres, le premier répondeur et ce que dit la vue de contenu de GPUI.
   - Si une autre app a pris le premier plan, la sonde ramène la fenêtre avant la touche et le note dans l'étape.
2. **Mesure avant correction.** L'application déclarait **la fenêtre** à chaque étape. Ce n'était pas seulement le
   champ : c'était le cas pour tous les contrôles.
   - La vue de GPUI, elle, connaissait le bon nœud, sauf après ⌘F.
   - La navigation Tab elle-même était correcte : barre latérale, champ, Animation, Popover, Relecture, Commandes,
     Thème sombre, viewport, puis retour au début. Maj+Tab inverse le sens.
3. **Deux causes, deux correctifs.**
   - **Champ de recherche (lacune 3).** GPUI annonce le nœud de l'élément qui suit le handle focalisé. GPUI
     Component donnait le nœud au cadre du champ, qui suit son propre handle, alors que le focus va à l'éditeur
     intérieur, qui n'a pas de nœud.
     - Le champ de `ui-kit` est maintenant un conteneur qui porte le nœud : rôle, nom, valeur, placeholder, actions
       `Focus` et `SetValue`. Il suit le handle de l'éditeur, et le cadre devient présentationnel.
     - La saisie, l'IME et les raccourcis ne changent pas : les 78 tests passent.
   - **Tous les contrôles.** `AppKit` demande l'élément focalisé à la fenêtre clé, et les classes de fenêtre de
     GPUI répondaient avec elles-mêmes.
     - Le correctif d'AccessKit lui-même, `add_focus_forwarder_to_window_class`, est installé au démarrage sur
       `GPUIWindow` et `GPUIPanel`.
     - Il est appelé depuis `viewport-surface` (`forward_accessibility_focus`, `unsafe` autorisé localement), et
       c'est `ui-kit` qui nomme les classes.
4. **Après correction.** L'application annonce le contrôle nommé à chaque étape, avec ses ancêtres (par exemple
   `Toolbar "Barre d’outils"`, groupe, fenêtre), et ⌘F donne `TextField "Filtrer les sources"`.
5. **Tests.**
   - Gate `v2-gates.py ax-focus`, étape `v2-ax-focus` du profil sur macOS. Il exige :
     - une fenêtre clé ;
     - un contrôle nommé, jamais la fenêtre ;
     - l'accord entre l'application et la vue de contenu ;
     - le champ après ⌘F ;
     - le parcours versionné `apps/viewer-gpui/tests/snapshots/shell.macos-focus.txt`.
   - `--update` refuse d'écrire un parcours dont un contrôle échoue.
   - L'auto-test des scripts couvre la lacune 3, la fenêtre non transférée et l'absence de fenêtre clé.
   - L'instantané `NSAccessibility` perd une seule marque `FOCUSED`, celle de la fenêtre : c'est le contrôle qui la
     porte désormais.
   - L'instantané sans fenêtre ne garde que les nœuds qui ont un rôle, comme GPUI. Il ne change pas.
   - Un test sans fenêtre du focus du champ a été essayé puis retiré : la couche de test déduit le focus d'un
     cadre de ses descendants, et ce test passait déjà avant la correction.
6. **Profil vert sur `96a974d`** (arbre propre, charge moyenne de 6 à 9) : 12 étapes sur 12.
   - Autotest : 236/236, 179 présentations asynchrones.
   - Instantané AX : 27 nœuds. Parcours de focus : 18 étapes.
   - Première frame : p50 183,9 ms, p95 224,0 ms, max 225,6 ms. Mémoire au repos : p50 55,9 Mio.
   - **Binaire strippé : 24 463 240 octets.** L'adaptateur AccessKit ajoute 67 Ko, et il ne reste que 2,1 % de marge
     sous le budget (point 4).
   - Preuves : `artifacts/v2/phase1-p1.9/96a974d-green/`.
7. **Non vérifié.** Un vrai passage `VoiceOver` (parole, rotor, touches VO), qui reste manuel (A1 à A11). La requête
   de `VoiceOver` depuis un autre processus n'est pas reproduite non plus : ce terminal n'a pas la permission
   Accessibilité. La sonde pose la même question depuis l'app.

**Point 3 : D5, présentation transactionnelle (26 octobre 2026).** Patch en place (`61eb8d1`, gate `dadd0c9`).
**D5 est décidée : le patch est gardé.** Restent la vérification visuelle M3 et un profil vert sur une machine au
repos.

1. **Cause.** GPUI ne présente dans la transaction Core Animation que les frames dessinées par `displayLayer:`,
   c'est-à-dire pendant un redimensionnement de fenêtre. Les frames de la display link partent hors transaction,
   et c'est le cas de tout changement de mise en page, comme le déplacement de la barre latérale. La couche
   viewport, elle, présente dans la transaction. Le chrome et le viewport arrivaient donc à l'écran dans deux
   commits différents. Cela donnait 0 % sur la mise en page seule, et les frames ratées du redimensionnement
   chaque fois que GPUI passait par la display link.
2. **Patch GPUI** (`third_party/gpui-pre-apple`, raccordé par `[patch.crates-io]`, avec un `PATCH.md`).
   - C'est le crate publié 0.3.9, avec un seul changement dans `MetalRenderer::draw` : une frame est aussi
     présentée dans la transaction quand la `CAMetalLayer` du moteur de rendu a `presentsWithTransaction`.
   - Sans ce drapeau, le comportement est celui d'origine. Un test unitaire couvre la règle.
   - Le crate copié est exclu du workspace. Le lockfile ne change que par la source de ce crate.
3. **Côté viewport** (`viewport-surface`, feature `transactional-host`, activée par l'app seulement).
   - Quand la géométrie du viewport change dans une frame que GPUI présenterait hors transaction, la couche met ce
     drapeau sur la layer de GPUI.
   - Elle l'efface sur la file principale, une fois la passe terminée. Une frame `displayLayer:` le met et l'efface
     elle-même.
   - Les relevés indiquent les frames demandées (`host_transaction_requested`). Dans les builds de test,
     `VIEWPORT_SURFACE_HOST_TRANSACTION=off` coupe la demande, pour comparer le même binaire avec et sans.
   - Vérifié dans les relevés : les frames sans changement de géométrie, et celles du popover, retrouvent le
     drapeau à « non ».
4. **Mesure avant et après.** Un seul binaire, 4 paires alternées sans et avec la demande, pour une charge moyenne
   de 32 à 62.

   | Mesure                                     | Sans demande (= GPUI d'origine) | Avec demande       |
   | ------------------------------------------ | ------------------------------- | ------------------ |
   | Mise en page seule, dans la transaction    | 0/112, 0/114, 0/111, 0/114      | 112/112 à 113/113  |
   | Redimensionnement, dans la transaction     | 165, 179, 156, 229 sur 236      | 236/236 ×4         |
   | Autotest                                   | 4 rouges                        | 4 verts            |
   | Coût de notre présentation, barre latérale | p50 1,8 à 4,4 ms                | p50 1,2 à 4,2 ms   |
   | Intervalle entre frames, barre latérale    | p50 16,7 ms                     | p50 16,7 à 18,0 ms |
   - Référence avant le patch (ancien binaire, charge de 9 à 23) : mise en page seule 0/114 ×3, redimensionnement
     227, 236 et 236 sur 236.
   - Premiers passages après le patch, sous une charge de 72 à 95 : 114/114, 111/111 et 113/113 ; redimensionnement
     236/236 ×3, dont 60 à 86 frames demandées.
   - Aucun surcoût n'est mesurable à charge égale : l'écart entre passages vient de la charge. Le temps que GPUI
     passe dans `waitUntilScheduled` n'est pas mesuré par ce relevé.
   - Rapports bruts : `artifacts/v2/phase1-d5/` (non versionnés).

5. **Gate.** « layout-only frames in the host transaction » devient bloquant sous macOS, au même seuil de 99 % ; il
   reste publié ailleurs. L'auto-test des scripts couvre le cas sans D5.
6. **Profil sur `dadd0c9`** : rouge sur un seul contrôle, « window visible and key ».
   - Google Chrome, puis une app Electron, ont pris le premier plan à 109 ms. Charge moyenne de 40.
   - Tous les contrôles d'atomicité passent : 236/236 et 113/113.
   - Les étapes suivantes (AX, focus, benchmark) n'ont pas tourné.
   - Preuves : `artifacts/v2/phase1-p1.9/dadd0c9-red/`.
7. **Non vérifié.**
   - Ce que l'œil voit à l'écran (M3) : ce relevé lit le drapeau de transaction au moment de notre présentation,
     pas la composition finale. Il faut un enregistrement d'écran image par image, ou la vérification M3 à la main.
   - Le profil vert sur une machine au repos.
   - La taille du binaire avec le patch, puisque le benchmark n'a pas tourné.

**Point 4 : profil release v2 plus serré (27 octobre 2026).** Le build produit du profil `v2` passe en
`release-v2-thin`.

1. **Profils.** Deux candidats sont ajoutés au workspace : `release-v2-thin` (LTO thin, une unité de compilation)
   et `release-v2-fat` (LTO fat, une unité). `release` ne change pas, parce que le V1 gelé se construit avec. Le
   script des gates vise un profil par `INFINITE_VIEWER_V2_PROFILE`, et le rapport du benchmark le cite
   (`cargo_profile`).
2. **Mesures** sur le binaire produit, patch D5 compris, deux mesures par profil en alternance :

   | Profil            | Binaire strippé | Marge sous 25 Mo | Build complet | Recompilation après un petit changement |
   | ----------------- | --------------- | ---------------- | ------------- | --------------------------------------- |
   | `release`         | 24 463 384 o    | 2,1 %            | —             | 8 s                                     |
   | `release-v2-thin` | 21 538 072 o    | 13,8 %           | 3 min 43      | 3 min 51                                |
   | `release-v2-fat`  | 19 615 880 o    | 21,5 %           | 12 min 31     | 16 min 13                               |
   - Mémoire au repos, p50 : de 53,7 à 57,4 Mio pour les trois profils, donc sans écart visible.
   - Première frame : les mesures, prises sous une charge moyenne de 30 à 56, vont de 202 à 339 ms au p50 sans
     ordre stable entre les profils. Elles ne permettent pas de conclure. Le profil vert au repos donnera les
     chiffres de `release-v2-thin`.
   - Les temps de build ont été pris sous une charge de 37 à 55 ; au repos, ils devraient être plus courts.

3. **Choix.** `release-v2-thin` devient le build produit mesuré par `v2-measure`. Il donne 13,8 % de marge, pour
   environ 4 min par passage du profil. `release-v2-fat` gagne encore 1,9 Mo mais coûte 16 min par recompilation :
   il est gardé pour le packaging de la phase 7. L'autotest reste construit en `release`.
   `validate-local-automation` vérifie que le benchmark mesure le build `release-v2-thin` qu'il vient de produire.
4. **Budgets.** Ils ne changent pas. C'est le build mesuré qui change, et il est plus proche de ce qui sera livré.
   La phase 2 ajoutera les codecs : il faudra mesurer leur poids avant de décider s'il faut réviser le budget de
   taille.
5. **Preuves :** `artifacts/v2/phase1-point4/` (non versionné) : builds, recompilations et six rapports de
   benchmark.
6. **Révision du 29 décembre 2026.** `release-v2-fat` devient le build produit mesuré. Le budget reste à 25 Mo.

   Au commit `029292d`, l'app strippée pesait 27 315 864 o avec `release-v2-thin`, soit 9,3 % au-dessus du budget. La
   cause probable, non vérifiée, est le passage à GPUI Kit 0.12 et GPUI Fast (`62ed9ac`). Tailles strippées :

   | Configuration                                 | App          | Marge sous 25 Mo | Worker      |
   | --------------------------------------------- | ------------ | ---------------- | ----------- |
   | thin                                          | 27 315 864 o | −9,3 %           | 8 648 040 o |
   | thin, tables de déroulement réduites          | 26 407 920 o | −5,6 %           | 8 367 568 o |
   | fat                                           | 25 031 360 o | −0,1 %           | 7 922 624 o |
   | **fat, tables de déroulement réduites**       | 24 238 880 o | 3,0 %            | 7 708 048 o |
   | fat, tables réduites, UI en `opt-level = "s"` | 22 291 792 o | 10,8 %           | 7 708 048 o |

   - **Tables de déroulement.** `-Zuse-sync-unwind=yes` les rend exactes aux seuls appels de fonction, ce qui suffit
     aux panics. Un profileur qui interrompt le code au milieu d'une fonction peut y perdre une pile. L'option demande
     `profile-rustflags`, donc la chaîne nightly déjà épinglée.
   - **Coût.** Le build complet a pris 16 min sur une machine chargée, et l'édition de liens jusqu'à 5,8 Go. C'est ce
     coût qui avait réservé fat LTO au packaging ; `release-v2-thin` reste disponible pour itérer.
   - **Réserve.** `opt-level = "s"` sur les dépendances d'interface gagne 1,9 Mo de plus. Il n'est pas retenu tant que
     son effet sur la vitesse d'affichage n'est pas mesuré, session déverrouillée.

## 5. Ordre et parallélisme

```text
P1.0 ──▶ P1.1 ──┬─▶ P1.2 ──▶ P1.3 ─────────────┐
                ├─▶ P1.4 (M7 avant sa fin) ────┼─▶ P1.6 ──▶ P1.8 ──▶ P1.9
                ├─▶ P1.5 ──────────────────────┘
                └─▶ P1.7 (en continu, zone crates/)
```

- P1.2, P1.4, P1.5 et P1.7 ont des zones disjointes et peuvent courir en parallèle, avec une seule campagne Cargo
  lourde à la fois.
- Chemin critique : P1.0 → P1.1 → P1.4 → P1.6 → P1.8 → P1.9, soit environ 15 jours d'agent, plus les sessions
  humaines.
- Total des lots : environ 26 jours d'agent. Le total sur le calendrier dépend des machines Windows, Linux et de
  l'écran HDR disponibles.

## 6. Montées de version GPUI

- Au plus une fois par mois, une version mineure de gpui-kit à la fois.
- Une montée n'est acceptée que si :
  - les tests sans fenêtre passent ;
  - l'instantané AX ne change pas, ou chaque différence est expliquée ;
  - l'autotest `viewport-surface` montre les mêmes taux d'atomicité ;
  - une courte passe manuelle VoiceOver est faite (A1, A3, A5).
- Le patch D5 (`third_party/gpui-pre-apple`) est réappliqué sur la nouvelle version de `gpui-pre-apple`, ou retiré si
  GPUI permet enfin de présenter une frame dans la transaction. Son test unitaire et le contrôle « layout-only frames
  in the host transaction » doivent rester verts.
- Les trois points d'appui de la couche viewport sont revérifiés à chaque montée :
  - les handles bruts NSView, HWND et `wl_surface` ;
  - le fond transparent effacé en alpha 0 ;
  - la présentation par `displayLayer:` pendant le redimensionnement.

## 7. Risques propres à la phase 1

| Risque                                                    | Parade                                                                                                                                                |
| --------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| M7 échoue (pas d'EDR à travers une fenêtre non opaque)    | Faire M7 en premier. Repli : le viewport occupe une fenêtre opaque séparée et le chrome est en fenêtres popup. Coût à chiffrer seulement si M7 échoue |
| Deux wgpu dans `Cargo.lock` allongent les builds complets | La v2 est hors `default-members` ; mesurer le `cargo check` V1 avant et après (P1.1)                                                                  |
| Le découpage de `catalog-store` casse le V1               | Zéro changement de comportement, gates `fast` V1 et Nextest au même nombre de tests (P1.7)                                                            |
| `gpui-pre` est publié par une seule personne              | Repli en dépendance git au même SHA zed, documenté en P1.1                                                                                            |
| L'accessibilité n'est pas validée par un humain           | Passes A1 à A11 avant la fin de P1.5, sur macOS puis sur les deux autres OS en P1.9                                                                   |
| Un correctif V1 et P1.7 touchent le même fichier          | Zones déclarées ; P1.7 attend la fin du correctif                                                                                                     |

## 8. Décisions humaines attendues

| #   | Décision                                                                                    | Bloque                                                                                                                                                                      | Proposition                                                                                                                                   |
| --- | ------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| D1  | Accepter l'ADR 0035 et la section v2 d'`AGENTS.md`                                          | Tout                                                                                                                                                                        | Oui, après relecture                                                                                                                          |
| D2  | Nom affiché, bundle ID et dossier de données de la v2                                       | P1.6                                                                                                                                                                        | `Infinite Viewer` avec un suffixe « Preview » et un bundle ID distinct, jusqu'à la parité                                                     |
| D3  | Sort du lot S0 non commité                                                                  | Checkout principal, L2                                                                                                                                                      | Commit « parqué » sur sa branche, sans fusion ; la logique de session sera reprise en phase 6                                                 |
| D4  | Qui exécute les lots : Codex, sessions Claude, ou mélange                                   | Tout                                                                                                                                                                        | Codex pour P1.7 (suite de L6) ; Claude pour P1.0 à P1.6                                                                                       |
| D5  | Patch GPUI de présentation transactionnelle                                                 | P1.4                                                                                                                                                                        | **Décidé le 26 octobre 2026 : le patch est gardé** (`third_party/gpui-pre-apple`, `61eb8d1`, point 3) ; M3 confirmera à l'œil                 |
| D6  | Machines : écran HDR ou XDR, PC Windows 11 avec écran HDR, poste Linux Wayland              | Critères 4 et 5                                                                                                                                                             | À indiquer ; à défaut, une VM pour W1/W3 et L1/L3 (sans HDR)                                                                                  |
| D7  | Fichiers réels pour la phase 2 (photos de l'utilisateur, ou téléchargement de jeux publics) | **Décidée le 27 octobre 2026** : R1 = 2 ou 3 HEIC que tu copies dans un dossier dédié ; R2 à R6 = jeux de conformance publics, proposés un par un avant tout téléchargement | Voir la liste manuelle, section R                                                                                                             |
| D8  | Fusion des branches de spike                                                                | P1.0                                                                                                                                                                        | Ne pas fusionner. Citer leurs SHA dans l'ADR et copier le code utile dans les nouveaux crates ; supprimer les branches à la fin de la phase 1 |
| D9  | Budgets de démarrage, de mémoire et de taille propres à Windows et à Linux                  | Gates P1.9 hors macOS                                                                                                                                                       | Après les premiers rapports bruts : la mesure plus environ 25 % ; d'ici là, publiés sans bloquer                                              |

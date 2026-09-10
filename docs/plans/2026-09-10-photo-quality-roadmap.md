# Infinite Viewer — roadmap qualité Photo (post-H1)

Date : 10 septembre 2026.
Complète le [plan Photo / Grille / Moodboards](2026-09-08-folder-viewer-plan.md) et la
[matrice](2026-09-08-folder-viewer-tests.md). Ne les remplace pas.

**Périmètre :** raffiner le geste Photo déjà livré (ouvrir, parcourir les frères, zoom molette,
previews 160→4096). Lots G (grille multi-sources) et B (moodboards) restent **hors chantier**.

**Origine :** comparaison OSS (qView, qimgv, nomacs, ImageGlass, oculante, PhotoQt, Geeqie,
Gwenview, BeeRef) + journal H1 + file GPU déjà écrite dans `crates/renderer-wgpu/src/lib.rs`.

**Décisions du 8 septembre toujours valables :** pas de wrap par défaut ; zoom revient à Ajuster
sauf option explicite ; pas de scan Pictures/Downloads/Home ; originaux inchangés ; plafond preview
4096 annoncé jusqu’au tuilage.

## Ordre d’exécution

Exécuter **un lot à la fois**, portes vertes, puis le suivant. Premier lot : **Q0** (déjà codé,
non commité).

| Lot | Thème                         | Pourquoi maintenant                                      | Effort |
| --- | ------------------------------ | -------------------------------------------------------- | ------ |
| Q0  | File d’upload GPU              | Un 4096 ne doit plus attendre un 640 voisin             | heures |
| Q1  | LOD écran (F5.4)               | Le flou vient du saut 160→4096                          | 1–2 j  |
| Q2  | Première peinture EXIF/RAW    | Première frame sans attendre un decode 160              | 1–2 j  |
| Q3  | Navigation Photo               | keep zoom, wrap optionnel, compteur n/N                | 1 j    |
| Q4  | Accueil sans rescan surprise   | Restauration dernière biblio vs décision « pas de grande racine » | 0.5–1 j |
| Q5  | Prefs cache / volumes réseau   | Budget 2 GiB invisible ; NAS = piège                    | 1 j    |

Après Q1, le geste Photo doit être rejoué à l’œil (F8.3) avant d’enchaîner Q2+. Ne pas enchaîner
Q3–Q5 pour « faire de la surface » si Q1 n’a pas rendu Ajuster net sur Retina.

## Invariants

- Caméra, culling, picking, LOD, animation : Rust. Pas d’état caméra par frame via IPC Tauri.
- Pas de pixels / base64 dans les commandes Tauri.
- Worker média hors process. Le palier écran est un `max_edge` de job, pas un decode dans React.
- Tests de régression au plus bas niveau utile. E2E navigateur avant handoff. Tauri E2E local
  sur macOS pour tout lot qui touche IPC / WebView / worker.
- Jobs bornés via Portly. Pas de GitHub Actions.
- Ne pas desserrer un budget perf sans anciens et nouveaux rapports bruts.

## Q0 — File d’upload GPU (en cours dans le working tree)

**But :** un LOD plus fin de l’actif passe devant les uploads voisins et **éjecte** un 640/1280
pas encore commencé ; un 160 déjà en cours d’upload peut finir.

**Déjà dans** `crates/renderer-wgpu/src/lib.rs` :
`enqueue_resident_preview_upload`, `replace_deferred_preview_upload`, `keep_queued_preview`.
Test `higher_lod_upload_drops_unstarted_inspect_and_jumps_ahead_of_neighbours`.

**Porte :**

- `cargo test -p infinite-viewer-renderer-wgpu higher_lod_upload_drops_unstarted_inspect_and_jumps_ahead_of_neighbours`
- Clippy lib renderer `-D warnings`
- Ne pas élargir le budget 2 uploads / 8 MiB / frame

**Hors Q0 :** changer le scheduler worker (déjà FIFO Focus). Commit seulement si demandé.

## Q1 — LOD dimensionné à l’écran (F5.4)

**But :** en Photo / Ajuster, demander un `max_edge` ≈ grand côté **physique** de l’image affichée
(`css * dpi`, borné par la source et 4096), **après** le 160, **avant** le 4096. Le 4096 reste pour
Inspect 100 % ou quand l’écran le justifie.

**Règle de demande (Focus, inspect = Fit) :**

1. Toujours 160 Focus (première peinture).
2. `screen_edge = min(source_long_edge, PHOTO_DETAIL_MAX_EDGE, ceil(fitted_css_long_edge * dpi_scale))`.
3. Si `screen_edge ≤ 160`, s’arrêter. Sinon enfiler `screen_edge` en Focus **après** le 160 (plus ancien d’abord).
4. Inspect Actual / vecteur : 4096 comme aujourd’hui.
5. Voisins : rester 160 + 640 `predicted`. Ne pas précharger 4096.

Ne pas réintroduire 640/1280 sur l’actif « parce que la pyramide existe ». Le protocole accepte déjà
un `max_edge` arbitraire ≤ 4096.

**Fichiers :** `preview-scheduling.ts` (+ tests), session Rust / viewport host (DPI + rect fit),
diagnostics `displayed-preview` (verdict `sous-échantillonné` vs palier écran), éventuellement
`crates/viewport-engine/src/focus_inspect.rs` (`displayed_source_pixels`).

**Porte :**

- Vitest : actif Fit Retina 1800 CSS @2× demande ~3600, pas 4096 si la source tient ; 800 CSS @1×
  ne demande pas 4096.
- Worker : 160 toujours enfilé avant le palier écran (même priorité Focus).
- E2E navigateur journal : `diagnostic-displayed-preview` reflète le palier demandé.
- Ne pas toucher au budget upload.

**Hors Q1 :** tuilage source > 4096 (reste F5.5, parqué).

## Q2 — Première peinture depuis thumb embarqué

**But :** JPEG/HEIC/RAW avec vignette embarquée **assez grande** (seuil min, ex. 160 px grand côté)
publient une preview utilisable avant le decode 160. En dessous du seuil : ignorer (vignette 160×120
EXIF trop petite = flou pire).

**Fichiers :** worker / codecs JPEG (et RAW existants si aperçu déjà lu), contrat preview,
test fixture avec EXIF thumb connu.

**Porte :** fixture avec thumb ≥ seuil → origin `cache` ou équivalent avant decode ; fixture sans
thumb / trop petite → chemin 160 inchangé. Pas de pixels dans IPC.

## Q3 — Navigation Photo (prefs explicites)

**But :** livrer les deux options déjà prévues par le plan, plus le compteur.

| Réglage                         | Défaut | Référence          |
| ------------------------------- | ------ | ------------------ |
| Conserver le zoom (`keep_view`) | off    | plan §1.3, oculante |
| Boucler le dossier (`wrap`)     | off    | plan §1.3, F1      |
| Compteur n/N                    | on     | qView              |

**Fichiers :** `crates/viewer-session` (wrap optionnel, tests clamp vs wrap), `use-ui-store` /
`preferences-panel`, overlays Focus, chrome compteur (`data-testid` stable).

**Porte :** session Rust wrap off = clamp (régression F1) ; wrap on = dernier→premier. Prefs
persistées. Échap / champs texte inchangés. E2E chrome compteur en Focus.

## Q4 — Accueil : récents visibles, pas de rescan surprise

**But :** aligner `useLastLibraryRestore` sur la décision §1.3 : accueil + récents, **sans**
rescanner automatiquement une ancienne grande racine.

**Règle :** au lancement idle, ne pas appeler le reopen/scan. Afficher les récents. Reopen seulement
sur clic. Si une restauration auto est conservée, la borner (ex. dernier root < N fichiers **et**
scan précédent rapide) — le défaut recommandé est **pas d’auto-restore**.

**Fichiers :** `use-last-library-restore.ts` (+ tests), `app.tsx`, empty state / sidebar récents.

**Porte :** test : idle + last library → `load()` non appelé, ou appelé seulement sous le seuil
documenté. Empty state inchangé (pas Pictures). E2E accueil sans dossier ouvert.

## Q5 — Prefs cache et volumes réseau

**But :** le budget 2 GiB n’est plus un secret ; un share réseau n’est pas traité comme un SSD.

- Préférence budget cache disque ( palier : 512 MiB / 2 GiB / 8 GiB ), défaut 2 GiB.
- Détecter volume non local (macOS) ; **ne pas écrire** le cache preview pour ces chemins.
  Windows : même contrat, stub honnête si non branché.
- Pas de scan Pictures.

**Fichiers :** `preview_cache.rs`, prefs, éventuellement capability native « volume local ».

**Porte :** test LRU respecte le budget injecté ; chemin réseau (fixture / flag) → pas d’écriture
cache. Prefs UI + reset. Aucun secret dans `artifacts/`.

## Parqué (ne pas commencer dans cette tranche)

| Sujet                         | Pourquoi plus tard                                      |
| ----------------------------- | ------------------------------------------------------- |
| F5.5 tuilage 100 % > 4096     | Nouveau contrat de représentation, pas un bump de LOD   |
| G1–G2 grille multi-sources    | Attente validation humaine du geste Photo              |
| B moodboards                  | Idem ; BeeRef copies ≠ notre défaut                     |
| Copy/move 1–9 (qimgv)         | Tri de fichiers, pas netteté                            |
| Booster voisin full-res      | RAM bomb / leçon qView #476                             |
| Cache Freedesktop partagé     | Linux ; pas le jalon macOS                             |
| Settings manager type PhotoQt | Surface prefs ≠ produit                                  |
| Benches qView/ApolloOne        | F8.2 ; seulement si on revendique une latence           |
| Tauri E2E macOS / Windows      | Gate F8, pas une feature ; à rejouer après Q1           |

## Preuves par lot

Toujours : test unitaire du contrat + Clippy/fmt du crate touché. E2E navigateur si chrome.
Portly `temp` + `wait` pour jobs. Artifacts sous `artifacts/` sans pixels source ni secrets.

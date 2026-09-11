# Journal d’exécution — jalon H1 Photo

Date : 8 septembre 2026.
HEAD de référence : `7622abb01bc7a949e00fb35f3f43e329cb1c2911` (inchangé ; travail local non commité).
Outils : Node `v22.23.2`, rustc/clippy 1.96, Portly pour les jobs bornés.
Lots G (grille multi-sources) et B (moodboards / `BoardNodeId` durable) : **non commencés**, volontairement.

Les documents de plan déjà présents (`docs/plans/2026-09-08-folder-viewer-plan.md`,
`docs/plans/2026-09-08-folder-viewer-tests.md`, `docs/handoffs/grok-folder-viewer.md`, liens de roadmap)
sont conservés. Ce journal complète F0.5 / F8.4.

## Décisions d’identité (inchangées)

1. Session temporaire Rust : ouvrir une image ne crée pas de ligne catalogue ni de favori.
2. Scan direct : réconciliation limitée aux frères directs ; descendants d’un scan récursif conservés.
3. Navigation, LOD, caméra et rendu restent Rust ; React reçoit des snapshots sémantiques.
4. Le polling JS 350 ms n’ingère plus les leases ; un dispatcher natif possède le résultat preview.
5. Un seul consommateur de lease côté host ; `requested` / `prepared` / `presented` distincts.
6. Chemin HR : bandes d’atlas dans le budget 2 uploads / 8 MiB ; constante `PHOTO_DETAIL_MAX_EDGE = 4096`
   annoncée ; pas de texture dédiée 4096 ni vrai 100 % source > 2048.
7. `BoardNodeId` existe dans le crate de session mais les lots B ne l’utilisent pas encore.
8. Migration append-only `0016_scan_scope.sql` ; schéma courant 16.
9. Testids publics conservés ; nouveaux : `atlas-empty-open-image`, `open-image`, `command-open-image`.

## Lots

### F0 — baseline, lint smoke, reporter JUnit

**Fichiers :** `tests/e2e/specs/desktop/smoke.e2e.ts`, `tests/e2e/junit-per-spec-reporter.ts`,
`tests/e2e/browser-e2e-support.mjs`, `tests/e2e/browser-e2e-support.test.ts`,
`tests/e2e/scripts/run-browser-e2e.mjs`, `tests/e2e/wdio.browser.conf.ts`, `tests/e2e/wdio.desktop.conf.ts`.

**Décision :** corriger les 4 lints smoke sans désactiver les règles ; un XML JUnit par spec.

**Preuve F8 :** 33 tests navigateur (29+4) rejoués, Chrome 152.0.7977.83, exit 0.

### F1 — session, ordre naturel, énumération directe

**Fichiers :** `crates/viewer-session/**`, `Cargo.toml`, `scripts/validate-rebranding-inventory.mjs`,
`crates/native-path-key/src/lib.rs`, `packages/contracts/src/viewer.ts`,
`packages/contracts/src/viewer.test.ts`.

**Décision :** crate `infinite-viewer-viewer-session` (lib `atlas_viewer_session`) ; total inconnu = `None` /
`null`, jamais 0 ; pas de wrap premier↔dernier.

**Tests :** `cargo test -p infinite-viewer-viewer-session` → 13 passed, exit 0.
`parent_and_file_name_use_native_payload_not_display` et
`relative_component_count_distinguishes_direct_children` → 1+1 passed, exit 0.
Clippy crate : OK.

### F2 — portée de scan et sources temporaires

**Fichiers :** `crates/catalog-store/migrations/0016_scan_scope.sql`, `crates/catalog-store/src/lib.rs`,
`crates/library-scanner/src/lib.rs`, `crates/atlas-bench/src/corpus.rs`, `scripts/validate-sqlite.py`.

**Décision :** `ScanDepth::{Direct, Recursive}` ; `ScanOptions::default()` reste récursif pour les appelants
historiques ; scan dossier utilisateur = direct ; clé de chemin illisible exclue de la réconciliation directe.

**Tests :** `direct_rescan_preserves_recursive_descendants_and_notes`,
`direct_rescan_reconciles_only_missing_direct_siblings`,
`scan_completion_rejects_a_mismatched_filesystem_scope` — 3/3 OK lors de l’implémentation.
Clippy `infinite-viewer-catalog-store` : OK après remplacement de `expect_err`.
Validateur SQLite aligné sur le schéma 16 (defaults `direct` / `recursive`, CHECK).

### F3 — ouverture OS, menus, dépôt

**Fichiers :** `apps/desktop/src-tauri/src/viewer_commands.rs`, `apps/desktop/src-tauri/src/lib.rs`,
`apps/desktop/src-tauri/src/library_commands.rs`, `apps/desktop/src-tauri/Cargo.toml`.

**Décision :** dernière intention gagne ; dépôt mixte ouvre la dernière image et émet `mixedDropPartial` ;
fichiers non-image seuls → `folderRequired` ; listing chrome borné à 256 items autour de l’actif ;
`location_key` de session = UUID d’item, pas une fausse localisation SQLite.

**Tests :** `drop_intent_separates_folders_from_images`,
`snapshot_window_keeps_the_requested_item_without_sending_the_whole_folder`.
Clippy `infinite-viewer-desktop --all-targets --all-features -D warnings` : **exit 0** (job `tmp_b74c50af`).
`cargo fmt --all -- --check` : exit 0.

**Non rejoué ici :** OS01–OS03 Finder/Explorer à froid/chaud, bundle Tauri.

### F4 — dispatcher natif

**Fichiers :** `apps/desktop/src-tauri/src/media_worker_host.rs`,
`apps/desktop/src/hooks/use-media-preview-pipeline.ts`.

**Décision :** `drain_worker_into_diagnostics` + boucle ~8 333 µs tant que le viewport host existe ;
`jobFinished` preview côté JS ne relâche plus la lease. Le poll 350 ms reste pour le bookkeeping des jobs
soumis par React (chemin catalogue). Double soumission session Rust + pipeline JS possible (limite H1).

### F5 — préchargement et HR bornée

**Fichiers :** `crates/renderer-wgpu/src/upload_budget.rs`, `crates/renderer-wgpu/src/lib.rs`,
`apps/desktop/src/hooks/preview-scheduling.ts`, `crates/media-worker/src/scheduler.rs`.

**Décision :** bandes d’atlas sous le budget de frame existant ; texture photo-detail dédiée jusqu’à 4096.
Le worker pop les jobs Focus **les plus anciens d’abord** : un 640 Focus enfilé avant le 4096 volait le
décodage. Focus actif soumet maintenant **160 puis 4096** (tous deux Focus), sans 640/1280.
Session Rust : `PHOTO_DETAIL_MAX_EDGE` pour l’actif, 640 Predicted pour les voisins.

**Tests :** `atlas_strips_fit_the_frame_budget_instead_of_raising_it` ;
`older_focus_job_runs_before_a_newer_focus_job` ; Vitest scheduling 160/4096.

### F6 — molette zoom / trackpad

**Fichiers :** `apps/desktop/src/hooks/use-viewport-input.ts`,
`apps/desktop/src/hooks/use-viewport-input.test.ts`, `scripts/validate-viewport-input.mjs`,
`tests/e2e/specs/workstation/native-os-input.workstation.e2e.ts`.

**Décision :** souris → zoom ancré sans Ctrl ; trackpad → pan sauf Ctrl/pinch ; mode `auto` heuristique.
Label E2E Windows « wheel pan » → « wheel zoom » (le spec ne vérifie qu’une frame). Porte Windows **non exécutée**.

**Tests Vitest :** classification molette OK lors de l’implémentation. `validate-viewport-input.mjs` : exit 0.

### F7 — chrome Photo / Dossiers

**Fichiers :** `apps/desktop/src/app.tsx`, toolbar, sidebar, palette, `use-viewer-session.ts`,
`use-viewer-store.ts`, `viewer-service.ts`, `packages/contracts/src/index.ts`.

**Décision :** accueil conserve « Déposez un dossier d’images » ; bouton Image ajouté ; Dossiers avant collections ;
compteur « Toutes les images » = `—` sans `rootId` ; `useBrowsePageWindow` / `useManualCollections` inactifs
pendant une session viewer. Chemin privé non affiché (`rootPath: 'Dossier ouvert'`).

### F8 — gates de clôture (cette passe)

| Gate                                                      | Résultat                                                                                                          |
| --------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------- |
| Clippy desktop `--all-features`                           | exit 0 (`tmp_b74c50af`)                                                                                           |
| Clippy renderer lib                                       | exit 0                                                                                                            |
| Clippy renderer `--all-targets`                           | exit 101 : `float_cmp` / `expect_used` dans des tests canvas **préexistants** (`lib.rs` ~1799–1905), hors diff HR |
| Clippy library-scanner                                    | exit 0                                                                                                            |
| `cargo fmt --check`                                       | exit 0                                                                                                            |
| `cargo test -p infinite-viewer-viewer-session`            | 13 passed                                                                                                         |
| native-path-key parent/relative                           | 2 passed                                                                                                          |
| catalogue `direct_rescan*` + `scan_completion_rejects*`   | 3 passed (`tmp_a24d7eb4`)                                                                                         |
| `atlas_strips_fit_the_frame_budget_instead_of_raising_it` | 1 passed                                                                                                          |
| desktop `drop_intent_*` + `snapshot_window_*`             | 2 passed                                                                                                          |
| `validate-sqlite.py` schéma 16                            | exit 0                                                                                                            |
| `npm run quality:fast`                                    | exit 0 (`h1-quality-fast-6`, Node 22.23.2)                                                                        |
| E2E navigateur                                            | **33 tests, 2 specs, Chrome 152.0.7977.83, exit 0** (`h1-browser-e2e-2`) ; JUnit par spec exigé par le runner     |
| Tauri E2E macOS                                           | **non exécuté** (build WebView trop long pour cette clôture)                                                      |
| Benches release perc.                                     | **non exécutés**                                                                                                  |
| Windows natif                                             | **non disponible**                                                                                                |
| qView / ApolloOne                                         | **non mesurés**                                                                                                   |

Portly CLI a parfois perdu l’app (`Cannot reach Portly`) sous charge parallèle d’autres projets. Les jobs utiles ont été relancés ; les codes ci-dessus viennent des runs qui ont abouti.

## Matrice Photo — état utile

| ID                           | Couche obtenue        | Statut                                                               |
| ---------------------------- | --------------------- | -------------------------------------------------------------------- |
| FS01, FS02, FS03, FS05, FS14 | Rust pur / I/O        | Implémenté + tests crate                                             |
| DB01, DB02, DB04             | SQLite                | Tests catalogue verts à l’implémentation                             |
| NV01, NV02, NV05             | Session Rust          | Tests crate                                                          |
| PX03                         | Renderer déterministe | Bandes atlas, budget inchangé                                        |
| IN01                         | Heuristique JS        | Vitest ; geste physique souris **à valider par Jérôme**              |
| OS05, OS06                   | Drop natif            | Unitaires drop ; E2E chrome conserve « Déposez un dossier d’images » |
| PX01, PX02, PX04             | HR                    | **Partiel** : pas de 4096 dédié                                      |
| OS01–OS03, IN02, IN03        | OS / périphérique     | **Non exécuté**                                                      |

## Limites H1 (honnêtes)

1. Chemin haute résolution : photo-detail 4096 après un 160 ; le 100 % source > 4096 n’est pas tuilé.
2. Polling 350 ms retiré de l’ingest, pas de la file de jobs JS ; duplication possible avec les preloads Rust.
3. Listing chrome ≤ 256 items ; l’ordre complet reste dans la session Rust.
4. Dépôt mixte : ouvre l’image, n’ajoute pas le dossier.
5. Cache preview session : premier décodage worker ; lookup catalogue inchangé pour le cache disque historique.
6. Échap / Ajuster à chaque photo / filmstrip : partiels (enterFocus + reset inspect existants).
7. Tauri E2E macOS, benches perc. et `quality:rust --all-targets` renderer : **pas verts dans cette clôture**.
8. Windows, trackpad physique, VoiceOver, qView/ApolloOne : **non validés**.

## Présentation H1

| Critère          | État                                                                           |
| ---------------- | ------------------------------------------------------------------------------ |
| Conçu            | Oui (plan + ce journal)                                                        |
| Implémenté       | Oui pour ouvrir une image, parcourir les frères, molette zoom JS, chrome Photo |
| Testé navigateur | **Oui** : 33/33, Chrome 152, Node 22.23.2 ; ce n’est pas un parcours Finder    |
| Testé nativement | Unitaires + clippy desktop ; **pas** de WebView/IPC E2E                        |
| Mesuré           | Non (aucun JSON perc. SHA/machine)                                             |

## Geste humain demandé avant les boards

Ouvrir une photo au milieu d’un dossier, tenir droite, inverser, zoomer à la molette sans Ctrl, fermer et rouvrir.
Ne pas traiter G/B comme chantier principal tant que ce geste n’est pas accepté.

## Q1 — LOD écran (11 septembre 2026)

**Décision :** en Photo / Ajuster, 160 puis `max_edge` = pixels physiques de l’image ajustée (`css × dpi`, marge Fit 48 px). Plus de 4096 systématique. Inspect 100 % / SVG restent à 4096. Voisins 160+640. Session Rust soumet 160 pour l’actif (le palier écran vient du pipeline une fois le viewport connu).

**Preuve (cette passe) :** `fit_display_lod_*` viewport-engine ; Vitest scheduling (Retina 2944, 800 CSS → 672) ; `validate:focus` ; contrat visibilité + taille CSS.

**Non rejoué :** Tauri E2E macOS, benches perc., geste humain Retina.

## Q2 — Première peinture EXIF/RAW (11 septembre 2026)

**Décision :** seuil min 256 px grand côté. JPEG : IFD1 JPEG (compression 6) uniquement, scan borné à 1 MiB, metadata = SOF principal. RAW : decode 160 choisit le plus petit JPEG ≥ max(max_edge, 256), inspect reste le plus grand. En dessous du seuil : chemin 160 inchangé. `ExtractEmbeddedPreview` échoue au lieu de décoder le fichier. HEIC non branché.

**Preuve (cette passe) :** `cargo test` raw-preview-codec 4 + media-worker 37, Clippy `-D warnings` (`tmp_912daae3`). E2E navigateur `INFINITE_VIEWER_E2E_PORT=15421` : 2 specs, 33 tests, Chrome 152 (`tmp_21513ae0`).

## Q3 — Wrap, keep zoom, compteur (11 septembre 2026)

**Décision :** `keepView` et `wrapFolder` **off** par défaut. Off = Ajuster à chaque photo et clamp F1. On = conserver `log2_zoom` + centre normalisé dans le rectangle world (Rust, pas de caméra par frame via IPC) ; wrap last→first / first→last sur session Rust **et** catalogue Focus (pas Compare). Compteur n/N Focus **on**, `data-testid="focus-photo-counter"`. Totaux inconnus restent `None`. First/Last ignorent le wrap. Prefs persistées hors presets chrome.

**Preuve (cette passe) :** `cargo test` viewer-session 21 + viewport-engine 54 (`tmp_a0cd42d2`). Clippy `-D warnings` viewer-session (all-targets), viewport-engine (lib), desktop all-targets/all-features (`tmp_c4591afc`). Vitest contracts + ui-store + focus-nav 30. E2E navigateur `INFINITE_VIEWER_E2E_PORT=15421` : 2 specs, 33 tests, Chrome 152 (`tmp_2153211a`).

**Non rejoué :** Tauri E2E macOS, benches perc., geste humain keep-zoom / wrap.

## Q4 — Accueil sans auto-restore (11 septembre 2026)

**Décision :** pas d’auto-restore. `restoreLastLibrary` n’appelle plus `load()` au lancement idle. Les récents s’affichent dès l’accueil (`idle` / `ready` / `error`) ; réouverture uniquement au clic. Empty state inchangé (pas Pictures). `library_open_last_library` reste disponible pour un clic / IPC desktop, pas pour le boot.

**Preuve (cette passe) :** Vitest restore + switcher 6 (`tmp_c25c846c`). E2E navigateur `INFINITE_VIEWER_E2E_PORT=15421` : 2 specs, 34 tests, Chrome 152 (`tmp_e1f15c72`), dont accueil vide + récents cliquables sans hydrate. React Doctor 79, mêmes warnings hors Q4.

**Non rejoué :** Tauri E2E macOS, benches perc.

1. Vérification humaine du geste Photo : Ajuster net sur Retina ; optionnellement keep-zoom et wrap.
2. Tauri E2E macOS (`test:e2e:desktop`) pour IPC/WebView/worker.
3. Benches release seulement si une latence est revendiquée.
4. Q5 (prefs cache / volumes réseau) ensuite. Ne pas commencer G/B.

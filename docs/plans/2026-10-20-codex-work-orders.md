# Ordres de travail Codex — suite de l'audit du 19 octobre 2026

Date : 20 octobre 2026. Référence : commit `4dff8e4` sur `codex/v1-finalisation-sol-6-1`
(membres par défaut du workspace limités à la fermeture V1). Source : [bilan du 19 octobre](../audit-2026-10-19.md),
section 12. Ce plan complète le [plan Sol 6.1 / Astra](2026-10-16-v1-execution-sol-6-1.md) ; il ne remplace
ni ses lots P0–P9, ni ses règles d'escalade, ni sa discipline commune, qui s'appliquent intégralement ici.

## 1. Situation de départ

- Le lot **S0 « session native »** est en cours et non commité : 29 fichiers (`board-session-*`,
  `viewport-session-*`, `lib.rs`, `app.tsx`, `viewport-region.tsx`, `e2e-bridge.ts`, `use-viewport-input.ts`,
  `use-board-documents.ts`, `board-documents.tsx`, `application-toolbar.tsx`, `contracts/board-session.ts`,
  specs `board-session*`). Il possède ces fichiers jusqu'à son commit. Aucun autre lot ne les touche.
- Les gates `fast` sont verts sur l'arbre courant : typecheck, oxlint, oxfmt, validateurs, 1 255 tests npm.
- `cargo check --all-targets --all-features` sur les membres par défaut passe en 16 min 38 s, dont la
  quasi-totalité pour le shell desktop. `taplo fmt` met une quinzaine de minutes. `target/` pèse 244 Go.
- Codex est le seul rédacteur de ce checkout. Claude n'y modifie plus de fichier tant que ces lots courent.

## 2. Règles d'orchestration

1. **Un lot = un worktree = un commit** (ou une petite série cohérente). Pas de travail de deux lots dans le
   même worktree. Le lot S0 reste dans le checkout principal jusqu'à son commit.
2. **Zones disjointes.** Chaque lot déclare les fichiers qu'il peut modifier. Deux lots actifs ne partagent
   aucun fichier. Un besoin hors zone s'écrit dans le rapport du lot, il ne se réalise pas « en passant ».
3. **Vagues.** La vague 0 s'exécute maintenant, en parallèle de S0. La vague 1 commence après le commit
   de S0. La vague 2 commence après les lots qu'elle cite. À l'intérieur d'une vague, les lots sont
   indépendants et peuvent courir en parallèle, chacun dans son worktree, sauf mention contraire.
4. **Compilation et mesures.** Une seule campagne Cargo lourde à la fois sur la machine ; Portly
   (`portly temp` puis `portly wait`) pour tout build, test ou benchmark ; aucune compilation pendant une
   mesure de performance. Les lots qui ne touchent pas au Rust n'exécutent pas de gate Rust.
5. **Preuves.** Les règles de `AGENTS.md` et de `CONTRIBUTING.md` s'appliquent : régression au niveau le
   plus bas utile, E2E navigateur avant handoff, benchmark optimisé avec p50/p95/p99/max, échantillons,
   durée, SHA et machine pour tout changement viewport, cache, ordonnanceur ou rendu.
6. **Rapport.** Chaque lot termine par **un paragraphe** dans `docs/v1-journal.md` (créé par L5 ; avant L5,
   dans le rapport du lot sous `artifacts/v1-finalisation/<lot>-<date>/report.md`) : SHA, commandes, chemins
   des preuves, critères de fin tenus ou non, blocages. `v1-status.md` ne reçoit plus de paragraphe par lot.
7. **Escalade Astra** selon les déclencheurs du plan du 16 octobre. Les lots L2 et L8 demandent une
   revue Astra de leur conception **avant** la première ligne de code, sur un dossier d'une page.
8. **Décisions humaines.** La section 6 liste ce que Codex ne décide pas. Un lot bloqué par une décision
   humaine s'arrête proprement et le dit ; il ne choisit pas à la place de l'humain.

## 3. Carte des zones

| Zone                  | Fichiers                                                                                                                                                          | Propriétaire |
| --------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------ |
| S0 session            | liste de la section 1                                                                                                                                             | S0           |
| Outillage             | `.taplo.toml`, `apps/desktop/vite.config.ts`, `application-deferred-surfaces.tsx`, `application-inspector.tsx`                                                    | L1           |
| Transport aperçus     | `crates/media-protocol`, `crates/media-worker/src/lease.rs`, `media_worker_host.rs`, `preview_cache.rs`                                                           | L2           |
| Paquet                | `tauri.conf.json`, `scripts/build-production-desktop.mjs`, `scripts/collect-macos-notices.mjs`, `third_party/distribution-notices`, `docs/packaging-checklist.md` | L3           |
| Automatisation locale | `scripts/launchd/**`, `scripts/run-nightly-native.mjs`, `docs/quality-strategy.md` (section dédiée)                                                               | L4           |
| Documentation d'état  | `docs/v1-status.md`, `docs/v1-journal.md`, `docs/handoffs/**`, `README.md` (en-tête), `scripts/prune-artifacts.mjs`                                               | L5           |
| Rust mécanique        | tout `.rs` hors zone L2 et hors S0 (après commit de S0 : S0 inclus)                                                                                               | L6           |
| Frontend structure    | `apps/desktop/src/**` hors zone L1 (après commit de S0 : S0 inclus)                                                                                               | L7           |
| Ordonnanceur natif    | `viewport_host.rs`, `media_worker_host.rs`, `use-media-preview-pipeline.ts`, `media-worker-poll-scheduling.ts`, contrats `media.ts`                               | L8           |
| Observabilité         | `apps/desktop/src-tauri/src/**` (erreurs), `packages/contracts` (erreurs), `app_paths.rs`                                                                         | L9           |

## 4. Vague 0 — maintenant, en parallèle de S0

### L1 Outillage de boucle courte — `gpt-6.1-sol`, `medium`

1. `.taplo.toml` : remplacer `include = ["**/*.toml"]` par des chemins explicites (`*.toml`, `.cargo/*.toml`,
   `.config/*.toml`, `apps/**/*.toml`, `crates/**/*.toml`, `benchmarks/**/*.toml`, `tests/**/*.toml`) et
   vérifier que `scripts/test-toml-scope.mjs` reste vert. Mesurer `npm run toml:check` avant et après.
2. `apps/desktop/vite.config.ts`, bloc `test` : `isolate: false`, `pool: 'threads'`, et ne charger `jsdom`
   que pour les fichiers qui l'exigent (`environmentMatchGlobs` ou commentaire `@vitest-environment`).
   Si un test dépend de l'isolation, le corriger, pas la rétablir globalement. Mesurer la durée avant et après.
3. `application-deferred-surfaces.tsx` et `application-inspector.tsx` : précharger les chunks de la palette,
   des préférences et de l'aide raccourcis après le premier rendu (`requestIdleCallback`, repli `setTimeout`),
   sans retirer `lazy`. L'état « Chargement… / Annuler » ne doit plus apparaître sur `Cmd+K` ni `Cmd+,`
   en build de production.

**Fin :** `toml:check` sous 30 s, Vitest desktop sous 30 s avec le même nombre de tests, 109 cas navigateur
verts, aucune régression React Doctor. Un commit par point.

### L2 Transport mémoire des aperçus — `gpt-6.1-sol`, `xhigh`, revue Astra préalable

Aujourd'hui `LeaseManager::publish` écrit chaque aperçu RGBA sur disque avec `sync_all` puis `rename`, et
`media_worker_host.rs` relit le fichier entier et recalcule un BLAKE3 avant l'upload GPU. Objectif : les
pixels décodés ne passent plus par le disque sur le chemin visible.

1. Dossier Astra d'une page : choix entre mémoire partagée nommée (`shm_open`/`mmap` sur macOS, section
   mappée sur Windows) et canal dédié hors `stdout` ; propriété et libération des segments après crash du
   worker ; bornes de taille ; comportement si le segment manque. Décision écrite avant le code.
2. Ajouter un second variant à `LeaseTransport` ; conserver `File` comme repli. Retirer `sync_all` du chemin
   temporaire. Garder le checksum uniquement pour le cache disque persistant (`preview_cache.rs`).
3. Benchmarks optimisés avant/après sur le même corpus : latence publication → résident GPU, p50/p95/p99/max,
   100 et 1 000 aperçus 160 px et 640 px ; rapport sous `artifacts/v1-finalisation/lease-transport-<date>/`.
4. Tests : crash du worker avec segments ouverts, segment tronqué, lease périmée, deux générations de worker.
   ADR courte amendant l'ADR 0003 (le pixel ne traverse ni l'IPC Tauri ni le disque).
5. Windows : conception et squelette compilable derrière `cfg(windows)`, qualification reportée à P9.

**Fin :** rapport avant/après, suites Rust et navigateur vertes, scénario Tauri `shared-media.e2e.ts`
rejoué, aucune régression du budget `corpus-preview-decode`. Le repli `File` reste testé.

### L3 Préparation du paquet macOS — `gpt-6.1-sol`, `xhigh`

Préparer tout ce qui précède la signature, sans la signature.

1. `tauri.conf.json` : profil de bundle macOS (DMG), `minimumSystemVersion` explicite et justifié,
   icône, identifiant, catégorie. Garder `bundle.active` cohérent avec `scripts/build-production-desktop.mjs`
   et `scripts/production-build-policy.mjs`.
2. Intégrer les notices collectées (`collect-macos-notices.mjs`, `third_party/distribution-notices`) dans le
   paquet ; vérifier que les 492 paquets sont couverts et que `distribution-notices.test.mjs` reste vert.
3. Produire un `.app` **non signé** reproductible avec worker média et sidecar Magika embarqués ; vérifier
   lancement, ouverture d'un dossier, Grille, Photo, Moodboard, fermeture ; empreintes sous
   `artifacts/v1-finalisation/unsigned-app-<date>/`.
4. Écrire `docs/packaging-checklist.md` : étapes de signature et notarisation, variables attendues
   (identité, équipe, mot de passe d'application via trousseau), commandes exactes, vérifications
   `codesign --verify` et `spctl`. Aucun secret dans le dépôt ni dans `artifacts/`.

**Fin :** `.app` non signé assemblé et testé à la main, runbook de signature complet, liste précise de ce
qui attend l'humain (section 6).

### L4 Exécution planifiée locale du profil `native` — `gpt-6.1-sol`, `medium`

L'ADR 0023 interdit les runners hébergés, pas une automatisation locale.

1. `scripts/run-nightly-native.mjs` : vérifie l'absence d'une autre campagne Cargo, l'état de session
   (`IOConsoleLocked` comme le harnais), lance `npm run verify:local -- --profile native`, puis `sanitize`,
   et dépose le manifeste sous `artifacts/validation/nightly/<date>/`. Un échec reste un échec ; aucun retry.
2. `scripts/launchd/fr.jlgwocfr.infinite-viewer.nightly.plist` et un script d'installation/désinstallation
   documenté ; horaire proposé 03:00 ; l'installation reste une action humaine.
3. Section « Automatisation locale » dans `docs/quality-strategy.md`.

**Fin :** une exécution manuelle du script produit un manifeste conforme ; l'agent launchd est prêt, non
installé.

## 5. Vague 1 — après le commit de S0

### L5 État V1 en une page et journal — `gpt-6.1-sol`, `medium`, premier lot de la vague

1. `docs/v1-status.md` devient un tableau court : exigence F0–F8 et lot P0–P9, acquis, reste, défaut
   bloquant, prochaine action, dernier SHA, chemin de preuve. Une page.
2. `docs/v1-journal.md` : append-only, daté ; y déplacer le contenu actuel de `v1-status.md` et des deux
   historiques, sans perte de liens.
3. Archiver `docs/handoffs/` et les bilans datés sous `docs/archive/` avec un index ; le README pointe
   vers l'état, le journal et l'audit.
4. `scripts/prune-artifacts.mjs` : rétention de 30 jours ou dernier jalon sous `artifacts/`, mode
   `--dry-run` par défaut, exclusions pour les preuves citées par `v1-status.md`.

**Fin :** état lisible en moins de deux minutes, journal complet, aucune preuve citée supprimée.

### L6 Rust mécanique — `gpt-6.1-sol`, `high`, seul rédacteur Rust de la vague

Zéro changement de comportement ; chaque étape est un commit relisible et compile seul.

1. Renommer les 167 fichiers `.rs` à tirets en `snake_case` et supprimer les `#[path]` correspondants.
   Conserver les `data-testid` et les noms de tests Nextest ; documenter tout changement d'identifiant.
2. Déplacer les modules `*-tests.rs`, `*-bench.rs` et `*-probe.rs` de `src/` vers `tests/` et `benches/`
   des crates concernés ; retirer les `#[cfg(test)] mod` associés. Même nombre de tests avant/après.
3. Découper `crates/catalog-store/src/lib.rs` en modules par domaine (`schema`, `browse`, `board`,
   `session`, `rename`, `trash`, `search`), avec un tableau de migrations explicite (version, nom, fonction)
   remplaçant la dérivation de `CURRENT_SCHEMA_VERSION`. Pas de scission en crates dans ce lot.
4. Retirer le code Linux (`linux_viewport_overlay.rs`, `linux_window.rs`, dépendances GTK) derrière une
   feature `linux-overlay` non activée par défaut, ou le supprimer si aucun ADR ne le réclame.

**Fin :** rustfmt, Clippy strict, Nextest au même compte de tests, `cargo:check:deferred` vert, temps de
`cargo check` desktop mesuré avant/après.

### L7 Structure du frontend — `gpt-6.1-sol`, `high`, seul rédacteur TypeScript de la vague

1. Découper `app.tsx` en racines de domaine : `features/library`, `features/boards`, `features/photo`,
   `features/rename`, `features/sources`, chacune avec son provider et ses hooks ; `app.tsx` n'assemble
   plus que les providers et le cadre. Cible : moins de 300 lignes.
2. Séparer `use-ui-store.ts` en modèle de préférences, persistance/migration et sélecteurs.
3. Aucun changement de `data-testid`, de contrat ni de comportement. React Doctor sans nouvelle alerte ;
   ne pas poursuivre un score.

**Fin :** 109 cas navigateur verts, tests unitaires au même compte, `app.tsx` sous 300 lignes.

## 6. Vague 2 — après les lots cités

### L8 Ordonnanceur de LOD natif et événements poussés — `gpt-6.1-sol`, `xhigh`, revue Astra préalable ; après L2 et L7

`use-media-preview-pipeline.ts` calcule aujourd'hui les candidats et leurs priorités, soumet les jobs un par
un et interroge le worker toutes les 350 ms. `AGENTS.md` interdit la sélection LOD dans React.

1. Dossier Astra : où vit l'ordonnanceur (host viewport ou host worker), format des événements
   (`preview-ready`, `preview-failed`, `worker-health`), gestion des générations de renderer et de worker.
2. Ordonnanceur natif alimenté par la visibilité du viewport ; événements Tauri poussés au chrome ;
   suppression du polling. Le hook frontend devient un consommateur de « aperçu prêt ».
3. Benchmarks : délai visibilité → résident GPU, nombre de messages IPC par seconde en défilement,
   avant/après ; rapport sous `artifacts/v1-finalisation/native-lod-<date>/`.
4. `preview-presentation.e2e.ts` et `shared-media.e2e.ts` rejoués ; diagnostic `displayed-preview` conservé.

**Fin :** aucun calcul de candidats côté React, zéro polling, rapports avant/après, suites vertes.

### L9 Erreurs IPC typées et journalisation — `gpt-6.1-sol`, `high` ; après L6

1. Remplacer `Result<_, String>` des commandes par des enums d'erreur sérialisés par domaine, avec un
   `reason` stable et un message humain ; les contrats TypeScript décodent les enums.
2. `tracing` + `tracing-subscriber` avec fichier journal tournant sous le dossier de données de
   l'application, niveau configurable, aucun chemin de bibliothèque ni secret dans les lignes ;
   suppression des `eprintln!`/`println!` hors tests.
3. Le chrome distingue au moins « verrou refusé », « source disparue », « disque plein », « indisponible ».

**Fin :** zéro `Result<_, String>` dans les commandes, journal produit par une session réelle et joint
assaini aux preuves, suites vertes.

## 7. Décisions humaines attendues

| Décision                                                       | Bloque | Proposition de l'audit                                    |
| -------------------------------------------------------------- | ------ | --------------------------------------------------------- |
| Signature : identité Apple, équipe, mot de passe d'application | L3 fin | fournir hors dépôt, via trousseau                         |
| Minimum macOS (14 provisoire)                                  | L3     | 14 si la composition l'exige, sinon 13                    |
| Magika dans la V1 ou hors bundle                               | L3, L6 | hors bundle tant que le routage décodeur ne l'utilise pas |
| Geler les options de chrome (styles, compositions, polices)    | L7     | clair/sombre, une composition, taille système             |
| Interface en français seulement, ou couche de messages         | L7     | l'écrire explicitement, pas d'i18n avant V1               |
| Installer l'agent launchd nocturne                             | L4 fin | oui, 03:00, Mac de validation                             |

## 8. Consigne à coller dans Codex

« Lis `docs/plans/2026-10-20-codex-work-orders.md` et `docs/audit-2026-10-19.md`. Exécute le lot **Lx** avec
le modèle et l'effort indiqués, dans un worktree dédié, sans toucher aux fichiers hors de sa zone ni à ceux du
lot S0 tant qu'il n'est pas commité. Commence par vérifier l'état réel (`git status`, gates `fast`), réalise
le résultat et ses preuves, puis écris le paragraphe de rapport demandé. Si un déclencheur Astra ou une
décision humaine apparaît, arrête-toi et formule la question. Ne déclare le lot terminé que lorsque ses
critères de fin sont établis. »

Ordre recommandé : terminer et commiter **S0** ; lancer **L1**, **L2**, **L3** et **L4** en parallèle
(un worktree chacun, une seule campagne Cargo à la fois) ; puis **L5**, et **L6** et **L7** en parallèle ;
enfin **L8** puis **L9**.

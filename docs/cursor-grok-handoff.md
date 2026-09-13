# Passation — Infinite Viewer après G0–G8

13 septembre 2026. Cette passation **remplace celle du 12 septembre** (préparation Grok) et celle du
6 septembre. G0 à G8 ont été exécutés dans ce checkout. La tranche n’est **pas** entièrement close :
la netteté Photo Retina n’est pas prouvée visuellement, et un E2E natif overlay reste rouge.

## État du checkout

- Branche : `codex/macos-theme-u1` ; HEAD : `69d1570357f16072bbc5f1f3ff7ce4f06ab7cde8`.
- Working tree sale, non commité. Aucun push. Les preuves portent sur ce working tree.
- Ne pas attribuer tout le diff au dernier lot. Origines mélangées : Q5/NAS préexistant,
  bumps de dépendances, G0 Codex, puis G1–G8 Grok.
- `volume_locality.rs` et `tests/e2e/specs/desktop/photo-quality.e2e.ts` sont nouveaux et non suivis.

## Ce qui est fait

| Lot                    | Statut                                                                                             |
| ---------------------- | -------------------------------------------------------------------------------------------------- |
| G0 clavier             | Conservé. Un propriétaire viewport. 19 unitaires. E2E navigateur et natif 3/3.                     |
| G1 runtime / preuves   | `listen` derrière `hasTauriRuntime`. Shell isolé. Redémarrage = accueil vide puis clic récent.     |
| G2 prefs / contraste   | Focus Apparence. `textMuted` ≥ 4,5:1 sur sélection. E2E thème 5/5.                                 |
| G3 état visible        | Bandeau `atlas-context-status` indépendant de la barre. Minimal : scan / Annuler / erreur.         |
| G4 palette             | Autocomplete Base UI. 4 suggestions au repos. Diagnostics dans Avancé. Raccourcis du registre.     |
| G5 vides / vocabulaire | Accueil / dossier vide / collection vide / aucun résultat. Photo, pas Focus. Moodboard non exposé. |
| G6 qualité             | Oxlint 75→0. Clippy `-D warnings` vert. Rustdoc vert. React Doctor 13 triés. Audits explicites.    |
| G7 Photo               | Q0–Q5 présents et rejoués en contrats. Qualification native **avec limites**.                      |
| G8 revue               | Portes vertes rejouées le 13 septembre. Overlay non relancé. Passation ci-dessous.                 |

Quiet Gallery conservé. Caméra / culling / picking / LOD / animation en Rust. Pas de pixels/base64 IPC.
Pas de tuilage >4096, capture, cloud, IA, moodboards.

## Vérification G8 (13 septembre 2026)

| Contrôle                              | Résultat                                                                                                                                     |
| ------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `git diff --check`                    | exit 0                                                                                                                                       |
| Format oxfmt                          | exit 0                                                                                                                                       |
| Oxlint `--type-aware --deny-warnings` | exit 0                                                                                                                                       |
| Typecheck desktop                     | exit 0                                                                                                                                       |
| Vitest desktop                        | **300/300**, 52 fichiers                                                                                                                     |
| rustfmt `--check`                     | exit 0                                                                                                                                       |
| Clippy / rustdoc                      | Verts en G6 ; non rejoués en G8                                                                                                              |
| E2E navigateur                        | **43/43** (clavier 3, shell 35, thème 5), Chrome 152, port 1432, exit 0                                                                      |
| E2E natif macOS                       | Photo 1/1, thème 1/1, clavier 3/3, redémarrage seed+verify 1+1                                                                               |
| E2E natif overlay                     | **Rouge G7 conservé** : pipeline Metal 3 instances OK, `previewCachePath` null 30 s. Non relancé.                                            |
| E2E natif Windows                     | Non exécuté. Non vert par analogie.                                                                                                          |
| Bench smoke release                   | 6/6, `Mac16,10-Apple M4`, SHA `69d1570`, p50/p95/p99/max. Horloge CPU. Ancien rapport : `artifacts/validation/grok/g7/benchmark-smoke.json`. |
| `cargo audit`                         | Indisponible : doublon amont `RUSTSEC-2026-0244`. Pas « aucune faille ».                                                                     |
| npm audit                             | 0 haute/critique ; 3 faibles mocha/diff. Pas de `audit fix --force`.                                                                         |
| Artefacts                             | sanitize 0 changé / 763 ; safety 763 texte + 444 binaires exclus.                                                                            |

Preuves : `artifacts/validation/grok/g1` … `g8/`.

## Limites — ne pas les convertir en vert

1. **Netteté Photo Retina.** Les PNG WebView sont noirs : Metal est sous le WebView. Un `instanceCount=1`
   et « Renderer Metal » ne prouvent pas Ajuster net. Le smoke CPU non plus.
2. **`viewport-overlay` cache.** Après un rendu Metal de 3 échantillons, le catalogue n’expose pas
   `previewCachePath` string. Échec conservé. À diagnostiquer (persist Q5 vs mise à jour browse).
3. **Windows.** `GetDriveTypeW`, E2E natif, combinaisons Ctrl. Non vérifiés.
4. **HEIC** première peinture : non branché (Q2).
5. **Trackpad** pinch/molette : non exercé en G7/G8.
6. **Smoke desktop 10k**, production-idle GPU : non rejoués.
7. **React Doctor** changed-scope : 13 avertissements classés (complexité chrome, sondes native,
   sélections petites). Pas des bugs utilisateur à eux seuls.
8. Collection vide : unitaire seulement, pas d’E2E dédié.

Ne pas commencer tuilage >4096 ni G/B multi-sources/moodboards tant que la porte Photo visuelle
n’est pas vraiment close.

## Suite possible (si Jérôme le demande)

1. Diagnostiquer `previewCachePath` null après ingest local (G7 overlay rouge).
2. Preuve visuelle Metal réelle (surface snapshot / capture OS), pas un PNG WebView.
3. E2E natif Windows sur la machine Windows.
4. HEIC first-paint si le codec le permet sans pixels IPC.
5. Commit uniquement sur instruction explicite.

## Prompt si une autre session reprend

> Reprends Infinite Viewer dans ce checkout, sans recloner. Lis AGENTS.md, docs/cursor-grok-handoff.md
> et docs/plans/2026-09-12-grok-ux-reliability-roadmap.md. G0 à G8 sont faits dans le working tree
> sale, HEAD 69d1570, branche codex/macos-theme-u1. Ne relance pas G1–G6. Ne committe pas sans Jérôme.
> Les limites G7/G8 restent ouvertes : overlay cache path rouge, netteté Retina non visuelle, Windows
> non exécuté. Quiet Gallery. Caméra/LOD en Rust. Portly. Un lot à la fois, rouge avant vert, pas de
> retry-as-stability.

## Exécution locale

Node **22.23.2**. Portly `temp` / `wait`. Serveur Infinite Viewer `15420` : rester arrêté pendant un
build debug. Un seul producteur Cargo debug à la fois. `INFINITE_VIEWER_E2E_PORT` pour le navigateur.
`INFINITE_VIEWER_E2E_BINARY=target/debug/infinite-viewer` pour le natif. Le harness desktop transmet
`--spec` ; `test:e2e:desktop` commence par le redémarrage et s’arrête s’il échoue.

```sh
job_id="$(portly temp 'export PATH=/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin:$PATH; npm run lint && npm run typecheck --workspace @infinite-viewer/desktop' --path /Volumes/Dev/Code/Image-viewer --timeout 15m)"
portly wait "$job_id"
```

## Journal G8

Rejoué le 13 septembre sans corriger l’overlay. Format/lint/types/300 unitaires/rustfmt verts. E2E
navigateur 43/43. Natif macOS Photo/thème/clavier/redémarrage verts. Overlay non relancé. Bench G7
copié, pas réécrit. Artefacts expurgés. Commit non demandé.

Preuves : `artifacts/validation/grok/g8/`.

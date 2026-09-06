# Passation — Cursor / Grok 4.6

6 septembre 2026. Jérôme demande que Cursor / Grok 4.6 prenne la suite. Le développement de nouvelles
fonctionnalités s’arrête à ce point ; les vérifications ci-dessous servent à qualifier le brouillon existant.

## Prompt à donner à Cursor

> Reprends Infinite Viewer dans ce dossier local avec Grok 4.6, sans recloner le dépôt. Lis AGENTS.md, puis
> docs/cursor-grok-handoff.md, docs/display-behavior-implementation-roadmap.md et
> docs/atlas-display-behavior-analysis.md. Inspecte le working tree avant de modifier quoi que ce soit :
> il contient déjà la géométrie Rust D1 et un branchement D2 non commité. Ne repars pas du thème U1.
> Commence par D2.1, en traitant d’abord les points rouges/non vérifiés indiqués dans la passation ;
> termine ensuite D2 et D3 ensemble pour obtenir une grille de viewer classique réellement utilisable
> au clavier. Puis poursuis D4 et D5 dans l’ordre de la roadmap. Le Canvas doit réorganiser les voisins
> et garder une marge après le dépôt, y compris en déplacement multiple et après undo/redo.
> Garde caméra, placement, picking, culling, LOD et animations dans Rust. Utilise Portly pour toute
> exécution, respecte les contrats de test existants et ajoute des preuves du comportement demandé.
> Après chaque tâche, mets à jour la roadmap avec les fichiers modifiés, les commandes exécutées,
> les résultats et les limites restantes. Ne présente pas un lot incomplet comme livré. Ne publie
> et ne pousse rien sur GitHub sans instruction de Jérôme.

## Checkout et fichiers à préserver

- Projet : `/Volumes/Dev/Code/Image-viewer`.
- Branche : `codex/macos-theme-u1` ; base : `b43b8ca68f28056298704e23295f738acce62773`.
- U1 déjà commité : thème simplifié, transparence du WebView macOS au-dessus de Metal et correction
  sRGB du fond. Ne pas revenir sur ces corrections pour masquer un problème de placement.
- D1/D2 et les trois documents de cette passation sont **non commités**. Pas de push effectué.
- Les instructions de dépôt restent dans `AGENTS.md` ; elles priment sur les raccourcis proposés ici.

| Zone             | Fichiers / changements existants                                                                                                                                 |
| ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Grille pure      | `crates/viewport-engine/src/grid.rs` et export dans `lib.rs` : rangées, visibilité, ancre, reveal et navigation                                                  |
| Catalogue        | `crates/catalog-store/src/lib.rs` : `BrowseLayoutAsset`, `display_aspect`, `list_browse_layout`, tests de concordance des pages/collections                      |
| Chargement natif | `apps/desktop/src-tauri/src/viewport_catalog.rs` : lecture hors thread de rendu ; `lib.rs` : génération de requête et contexte du catalogue                      |
| Intégration      | `apps/desktop/src-tauri/src/viewport_host/grid.rs`, `viewport_host.rs` : index complet, mise à jour géométrique, page window, densité, contraintes de caméra     |
| Rendu            | `crates/renderer-wgpu/src/lib.rs` : rectangle Grid fourni par le layout partagé, utilisé aussi pour picking et index spatial                                     |
| Contrats / React | `crates/atlas-app/src/lib.rs`, `packages/contracts/src/{viewport,index}.ts`, `app.tsx`, `viewport-region.tsx` : contexte bibliothèque/collection/filtre/révision |
| Performance      | `crates/atlas-bench/src/main.rs`, `benchmarks/budgets.json` : deux nouveaux scénarios Grid ; anciens budgets inchangés                                           |

Les helpers historiques de grille fixe et de Canvas radial existent encore pour les chemins synthétiques
et le Canvas non corrigé. Ne pas confondre leur présence avec l’achèvement des comportements cible.

## État de vérification

Les détails de passation sont consignés dans `artifacts/validation/cursor-grok-handoff/`.
Une ligne « non vérifié » reste une tâche à exécuter, même si un contrôle voisin passe.

| Contrôle                   | Résultat au dernier relevé                                                                                      |
| -------------------------- | --------------------------------------------------------------------------------------------------------------- |
| D1 : moteur viewport       | 21 tests passés, dont 9 nouveaux tests Grid ; Clippy du moteur passé                                            |
| Catalogue                  | 96 tests passés, dont assertions supplémentaires ordre/filtre/collection pour l’index natif                     |
| Renderer                   | 24 tests passés, dont concordance du rectangle Grid pour rendu et picking                                       |
| Compilation native + TS    | `cargo check` desktop/e2e et typecheck workspaces passés pendant l’intégration                                  |
| Frontend unitaires         | 271 tests passés : desktop 198, contrats 36, UI 3, support E2E 34                                               |
| oxlint                     | Passé                                                                                                           |
| React Doctor               | 77/100, 21 avertissements, même score et même nombre qu’avant ce chantier                                       |
| Clippy desktop + benchmark | Passé avant le build natif (aucune règle désactivée)                                                            |
| E2E navigateur             | ROUGE sur 15421 : 17 passés, 13 échecs ; deux specs en échec. Voir le journal complet                           |
| Build / E2E natif macOS    | Build macOS passé ; E2E natif ciblé viewport-overlay.e2e.ts : 1 test passé ; suite native complète non relancée |
| Benchmarks optimisés       | Smoke et CI verts, 6 scénarios chacun, release ; mesures du working tree modifié, pas d’un commit livré         |
| Conformité D3/D4/D5        | Non vérifiée : ces fonctionnalités ne sont pas implémentées                                                     |

Les premiers diagnostics Clippy ont été corrigés sans désactiver les règles. L’échec initial navigateur
venait d’un lancement sur le port 1420 utilisé par un autre projet. Ne pas arrêter ce projet et ne pas
qualifier cette tentative de test produit passé. Utiliser **INFINITE_VIEWER_E2E_PORT**, nom exact.

## Exécution locale

Node requis ici : `/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin`.
Rust : `/Users/legoussejerome/.cargo/bin`. Machine benchmark observée :
`local-darwin-25-6-0-arm64-apple-m4-24gb` ; renseigner l’identité réelle si la reprise change de machine.

Commencer par :

```sh
portly status
git status --short
git diff --check
```

Serveur de l’app : `Infinite Viewer/macos`, port **15420**. Réutiliser ce serveur s’il est sain. Arrêter
uniquement celui-ci avant les builds/tests natifs pour éviter que le watcher et les tests remplacent le
même binaire ; le relancer lorsque les tests sont finis. Le port 1420 appartient à un autre projet.

```sh
portly stop 'Infinite Viewer/macos' --json
portly start 'Infinite Viewer/macos' --json
```

Toutes les commandes de build, tests et génération doivent être des jobs Portly. Exemple à adapter en
remplaçant la dernière commande du job :

```sh
job_id="$(portly temp 'cd /Volumes/Dev/Code/Image-viewer && export PATH=/Users/legoussejerome/.cargo/bin:/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin:$PATH; npm run typecheck' --path /private/tmp --timeout 30m)"
portly wait "$job_id"
```

Le passage par `/private/tmp` évite un blocage `getcwd` observé au démarrage de certains jobs directement
sur le volume Dev. `portly logs "$job_id" --tail 60` permet de lire l’avancement. `temp` renvoie un ID,
pas le succès de la commande : attendre son code de sortie avec `wait`.

Commandes à exécuter **à l’intérieur** de ces jobs, selon le lot :

```sh
npm run format:check
npm run lint
npm run typecheck
npm test
npm run react:doctor
cargo fmt --all -- --check
cargo test --locked -p infinite-viewer-viewport-engine -p infinite-viewer-renderer-wgpu -p infinite-viewer-catalog-store
cargo clippy --locked -p infinite-viewer-desktop -p infinite-viewer-bench --all-targets --features e2e -- -D warnings
INFINITE_VIEWER_E2E_PORT=15421 npm run test:e2e:browser
npm run build:e2e:desktop
INFINITE_VIEWER_E2E_BINARY=/Volumes/Dev/Code/Image-viewer/target/debug/infinite-viewer npm run test:e2e:desktop
INFINITE_VIEWER_BENCH_MACHINE=local-darwin-25-6-0-arm64-apple-m4-24gb npm run bench:smoke
INFINITE_VIEWER_BENCH_MACHINE=local-darwin-25-6-0-arm64-apple-m4-24gb npm run bench:ci
INFINITE_VIEWER_BENCH_MACHINE=local-darwin-25-6-0-arm64-apple-m4-24gb npm run bench:corpus
npm run validate:artifact-safety
```

Conserver les rapports précédents avant les commandes qui réutilisent un chemin de sortie. Les E2E
écrivent dans `tests/e2e/artifacts/`, les benchmarks dans `artifacts/benchmarks/`. Copier les preuves
utiles dans un dossier de validation daté et les assainir ; ne jamais copier une bibliothèque personnelle.

Pour la revue visuelle macOS, utiliser les E2E WDIO et une capture de la fenêtre native : une capture
WebView peut omettre le sous-calque Metal. La capture d’écran doit rester pilotée par l’outil de capture
autorisé de l’agent ; ne pas demander une nouvelle permission de capture à Portly pour cela. Éviter CUA
sur cette machine : les appels de sélection d’app ont déjà connu de très longs blocages.

## Premiers points de revue pour D2.1

1. Traiter la recette navigateur rouge : 13 échecs, avec dépassements de délai et erreurs d’interaction/visibilité. La cause n’est pas établie ; aucune relance ne les a transformés en succès. Le log complet fait foi : le JUnit existant ne conserve ici que la dernière spec.
2. Relire les modifications non commitées ; ne pas supposer qu’une étape « branchée » est entièrement testée.
3. Traduire les ancres par identité lors d’un changement d’ordre, pas seulement par index de rangée.
4. Vérifier ancien filtre/nouvelle page, scène sans contexte et recréation du renderer.
5. Vérifier l’ancre sur un resize vertical et les bookmarks entre Grid, Canvas et Focus.
6. Ajouter les E2E comportementaux manquants ; ceux de U1 portent principalement sur le chrome et le rendu.
7. Remplacer ensuite les raccourcis Haut/Bas ±1 par D3, puis résoudre réellement la sélection globale.

La roadmap fournit la suite, les critères d’acceptation A1–A12 et les limites de périmètre. L’analyse
contient les captures et repères temporels des vidéos. Il n’est pas nécessaire de refaire une exploration
de thème ou de demander de nouveau à Jérôme s’il souhaite une grille classique.

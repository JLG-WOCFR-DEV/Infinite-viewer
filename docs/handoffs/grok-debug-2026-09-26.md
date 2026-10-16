# Reprise Grok — débogage Infinite Viewer

**Passation close :** Jérôme a ensuite demandé « continue sans grok ». Codex a repris
le débogage localement. Le contenu ci-dessous conserve l'historique de la transmission ;
il ne constitue plus une consigne de relance. Voir le bilan du 26 septembre pour les corrections suivantes.

Transmission effectuée et accusée réception par Grok, code de sortie 0, session
`ff67e2f3-582c-4b25-b119-0f977bbfe6d9`. Preuve :
`artifacts/audit-2026-09-26/grok-receipt.txt`. Envoi en lecture seule uniquement : l'exécution
autonome avec approbation automatique a été refusée par le contrôle de sécurité Codex.
Pour reprendre interactivement : `grok --resume ff67e2f3-582c-4b25-b119-0f977bbfe6d9 --permission-mode default`.

Jérôme autorise explicitement la transmission et la reprise par Grok le 26 septembre 2026,
car le budget Codex est presque épuisé. Continuer le débogage dans ce checkout, avec les outils
locaux, sans commit/push/publication automatiques. Aucun besoin de redemander cette autorisation.

## Lire et préserver

- `AGENTS.md`, puis `docs/audit-viewer-2026-09-26.md` : bilan actuel et résultats de cette passe.
- `docs/cursor-grok-handoff.md` et `docs/viewer-polish-execution.md` : historique utile, mais
  leurs anciennes consignes d'arrêt et leurs résultats verts ne qualifient pas le code actuel.
- HEAD : `0091fa58ab0a508e0ac30a0a1aee6aed6bbe2c8f`, branche `codex/macos-theme-u1`.
- Checkout largement modifié AVANT cette passe, avec de nombreux fichiers non suivis importants.
  Ne pas repartir de HEAD, ne pas stasher/reset, ne pas supprimer les fichiers non suivis.
  Préserver notamment le travail couleur, comparaison liée, molette et vignettes déjà présent.
- Ne pas relancer les anciennes roadmaps comme si rien n'avait été implémenté.

## Corrections réalisées pendant cette passe

1. `apps/desktop/src/hooks/use-application-store-bindings.ts` : exposer `compareLinked` oublié.
   Avant : deux erreurs TypeScript et préférence native undefined. Après : typecheck vert.
   Nouveau test réel React/store : `use-application-store-bindings.test.ts`, rouge puis vert.
2. `crates/media-worker/src/color_convert.rs` : coefficient vert→vert Display P3→sRGB
   corrigé de 1 à 1.0420569. Le gris 15 devenait [15,14,15]. Nouveau test des 256 gris et alpha,
   rouge avant, vert après. Ne pas réécrire tout le pipeline ICC pour ce correctif.
3. `scripts/validate-crop-session.mjs` : contrôle désormais le brouillon associé à la localisation.
4. `scripts/validate-quality-gates.mjs` : contrôle le serveur Vite possédé par le runner (API),
   son écoute locale, port réel, fermeture et transmission au navigateur, au lieu de l'ancienne CLI.
   Les quatre tests de `browser-e2e-server.test.ts` passent. Pas de seuil ni lint relâché.
5. Bilan neuf et liens dans README, implementation-status et ancienne passation.

## Preuves disponibles

Toutes sous `artifacts/audit-2026-09-26/`, générées localement via Portly :

- `typecheck.log` rouge avant ; `typecheck-after.log` vert.
- `compare-binding-before.log` rouge ; `compare-binding-after.log` vert.
- `test.log` : 513 tests npm initiaux verts (420 + 47 + 7 + 39).
- `frontend-regressions-final.log` : 7 tests ciblés verts, dont nouvelle régression.
- `validator-fixes-after.log` : validateurs corrigés, quatre tests serveur, lint et format verts.
- `browser-after.log` : 55/55 verts. Le premier `browser.log` a été invalidé par une modification
  du hook pendant le run/HMR ; conserver ce rouge, il ne représente pas le binaire installé.
- `rust-tests.log` : workspace all-features 778 réussis, 4 ignorés préexistants, AVANT correctif couleur.
- `color-before.log` : régression grise rouge ; `color-after.log` : 41 tests worker verts après correction.
- `rustfmt-final.log`, `clippy.log` : verts, Clippy workspace all-targets/all-features avec -D warnings.
- `native-build-final.log` : binaire et worker reconstruits avec frontend e2e.
- `native-e2e.log` : 11/12 verts, 3/4 specs. Aperçu/refinement, Photo et menus passent.
  Clavier 7/8 : échec à `tests/e2e/keyboard-ownership-support.ts:211`, double-clic reste fit.
- `react-doctor-after.log` : 81/100, 22 avertissements, aucune erreur, score stable.
  `react-doctor-latest.log` : scope changed, 84/100, 15 avertissements, périmètre différent.
- `release-baseline.json` et `release-after.json` : six scénarios optimisés verts, budgets inchangés.
  Machine vérifiée M4, 24 Gio, Darwin 27.0.0. Le premier `release-before.json` porte un ancien
  libellé Darwin 25 et ne sert plus de référence. Microbenchmarks, pas entrée→photon ni couleur.
- Journaux et benchmarks sur checkout sale : preuves diagnostiques, pas validation de release.

## Priorités de reprise, concrètes

1. **Double-clic WebDriver.** Reproduction native ci-dessus. Le vrai geste système a été vérifié
   sur le bundle reconstruit via Computer Use à 00:36 UTC : image horizon réellement visible,
   Ajuster → 100 % immersif → Ajuster. `tauri-plugin-wdio-webdriver` 1.4.0, fichier installé
   `src/server/handlers/actions.rs`, PointerUp émet Click, aucune synthèse DoubleClick dans ce fichier.
   Réparer/qualifier le transport en conservant une régression ; ne pas remplacer par un faux
   `dispatchEvent(dblclick)` et ne pas modifier le comportement produit pour ce pilote.
2. **Annulation de scène affichée comme erreur.** Pendant ce geste réel, le journal contient
   « Viewport synchronization failed viewport scene was superseded by a newer request ».
   Frontend : `components/viewport-region.tsx:652`. Backend : `src-tauri/src/lib.rs:844`.
   Image visible, source/GPU 512×384, cinq décodages réussis, zéro échec worker. Construire un test
   rouge de concurrence/annulation puis distinguer précisément abandon normal et vraie panne.
3. **Vignettes Photo.** La recette montre encore les noms des trois images malgré les previews
   résidentes. Vérifier `photo-filmstrip-model.ts`, `photo-filmstrip.tsx`, protocole `ivthumb`
   de `filmstrip_thumbnail.rs` et formes des chemins de cache ; ne pas prétendre que le rail est qualifié.
4. **Comparaison liée.** Le binding est réparé, l'E2E navigateur teste le bouton. Compléter la
   preuve native du vrai comportement « Même détail / Détail libre », en gardant caméra/rendu Rust.
5. Puis couleurs/alpha/orientations, grandes images, rapidité et repos, gestes physiques, Windows.
   Aucun hôte Windows utilisé ici. Capture/IA/packaging ne sont pas à élargir pendant ce débogage.

## Exécution et nettoyage

Portly obligatoire pour tous tests/builds/serveurs. Commencer par `portly status`. Ne pas toucher
aux autres projets. Node testé : `/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin`.
Un seul producteur Cargo debug à la fois. Le bundle de recette isolé `tmp_e21d6253` est arrêté.
Les jobs de cette passe sont terminés avant la transmission.

Contrôle de passation `tmp_4cdfc49e` : expurgation, 36/36 validateurs locaux, oxfmt et diff-check verts.
Le rouge natif 11/12 reste ouvert ; ces contrôles ne l'annulent pas.

Commandes à placer dans `portly temp '…' --path /Volumes/Dev/Code/Image-viewer --timeout 30m`,
puis `portly wait <id>` :

```sh
npm run typecheck && npm run lint && npm run format:check && npm test
npm run test:e2e:browser
npm run build:e2e:desktop
INFINITE_VIEWER_E2E_BINARY=target/debug/infinite-viewer npm run test:desktop --workspace @infinite-viewer/e2e -- --spec specs/desktop/keyboard-ownership.e2e.ts
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
INFINITE_VIEWER_BENCH_MACHINE=local-darwin-27-0-0-arm64-apple-m4-24gb npm run bench:smoke
npm run sanitize:artifacts && npm run validate:local
```

Ne pas lancer le sanitizer pendant qu'un autre job écrit dans les artefacts : il réécrit les logs
et peut y créer des trous NUL. L'E2E appelle lui-même ce sanitizer à sa terminaison ; capturer les
jobs concurrents dans un fichier temporaire puis copier leur journal terminé sous artifacts.
Conserver rouges et verts séparés ; aucune relance seule ne clôt un défaut intermittent.
À chaque lot, actualiser ce bilan avec tests exacts, résultat, limite et prochaine étape.

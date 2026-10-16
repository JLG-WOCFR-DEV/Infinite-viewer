# Plan de finalisation Infinite Viewer — passation à Grok

Document préparé le 28 septembre 2026 pour transmission par Jérôme.
Aucun lancement de Grok, envoi externe, commit ou push n'est effectué par la rédaction de ce plan.

## 1. Mission et résultat attendu

Reprendre le checkout existant, terminer la stabilisation du Viewer et préparer une version
candidate traçable. Fermer les défauts par reproduction, correction minimale et preuve de
non-régression. Ne pas relancer une refonte ni ajouter des fonctionnalités hors périmètre.

Deux jalons distincts :

- **RC interne du Viewer** : parcours essentiels fiables, limites connues documentées,
  tests et mesures rattachés à un état source précis. Ce jalon ne vaut pas distribution publique.
- **Version distribuable** : RC qualifiée sur les OS annoncés, configuration de production,
  identité et licence décidées, artefacts signés selon le canal retenu, installation et mise à niveau testées.

Continuer les travaux locaux qui ne dépendent pas d'une décision utilisateur. Regrouper les
questions réellement bloquantes au lieu de redemander une approbation à chaque correction.
Ne pas confondre préparation du livrable avec autorisation de publication.

## 2. Point de départ à préserver

- Dépôt local : `/Volumes/Dev/Code/Image-viewer`.
- Branche inspectée : `codex/macos-theme-u1`.
- HEAD : `0091fa58ab0a508e0ac30a0a1aee6aed6bbe2c8f`.
- Environ 94 chemins modifiés ou non suivis avant création de ce plan. Refaire l'inventaire :
  le nombre évolue et ne désigne pas uniquement les modifications du dernier agent.
- Une partie essentielle du code est non suivie. Un clone de HEAD perdrait les corrections.
  Ne pas nettoyer, réinitialiser, stasher ou remplacer ce checkout pour commencer.
- Ne pas éditer directement les caches Cargo/npm pour conserver un correctif : toute modification
  d'une dépendance doit être reproductible depuis les fichiers versionnés du projet.
- En cas de transfert de machine, préserver aussi les sources non suivies et les preuves expurgées ;
  HEAD seul n'est pas une passation complète.

Lire dans cet ordre :

1. `AGENTS.md`.
2. `docs/bilan-finalisation-2026-09-28.md`.
3. `docs/audit-viewer-2026-09-26.md`, en privilégiant la section « Reprise locale sans Grok ».
4. Ce plan, puis `docs/packaging-checklist.md` pour la distribution.
5. Les anciennes roadmaps seulement pour retrouver le contexte d'un comportement précis.

Les documents `docs/cursor-grok-handoff.md`, `docs/viewer-polish-execution.md` et
`docs/handoffs/grok-debug-2026-09-26.md` contiennent des étapes historiques dépassées.
Ne pas reprendre leurs anciennes priorités comme si les derniers correctifs n'existaient pas.
Les anciennes consignes de choix d'agent ne remplacent pas la demande que Jérôme transmet avec ce plan.

## 3. Acquis et limites des preuves

### Corrections à conserver

| Sujet                    | État acquis                                                                                                   | Entrées utiles                                                                                            |
| ------------------------ | ------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| Comparaison liée         | Préférence `compareLinked` exposée au consommateur                                                            | `hooks/use-application-store-bindings.ts` et son test                                                     |
| Gris JPEG P3             | Coefficient vert corrigé ; les 256 gris conservent leur neutralité et leur alpha                              | `crates/media-worker/src/color_convert.rs`                                                                |
| Synchronisation          | Retours périmés ignorés ; erreurs courantes toujours signalées                                                | `hooks/viewport-sync-runner.ts`, son test et `components/viewport-region.tsx`                             |
| Vignettes Photo          | Métadonnées de cache transmises après ingestion ; identités et révisions vérifiées                            | `hooks/preview-cache-notifications.ts`, son test, `use-media-preview-pipeline.ts`, `src-tauri/src/lib.rs` |
| Photo à froid            | Vignettes du rail demandées à 160 px, rayon borné, priorité `cache`, sans doublons                            | `hooks/preview-scheduling.ts`, `hooks/scheduling.test.ts`                                                 |
| Chargement des vignettes | Protocole `ivthumb`, sans pixels/base64 par commande Tauri                                                    | `src-tauri/src/filmstrip_thumbnail.rs`, `photo-filmstrip-model.ts`                                        |
| Validation locale        | Serveur navigateur possédé par le runner ; validateurs adaptés aux vrais imports et au brouillon de recadrage | `tests/e2e/browser-e2e-server.*`, `scripts/validate-*.mjs`                                                |

Les chemins frontend abrégés dans ce tableau sont relatifs à `apps/desktop/src/` ;
`src-tauri/` est relatif à `apps/desktop/`.

### Derniers résultats, obtenus le 26 septembre

- 527 tests npm : 434 desktop, 47 contrats, 7 UI, 39 infrastructure E2E.
- 55 E2E navigateur verts.
- Tests natifs ciblés aperçu/Photo/menus verts ; Photo isolé à froid vert après correction
  supplémentaire de la planification. Un succès en suite avec cache réchauffé n'avait pas suffi.
- Rust desktop all-features : 114 réussis, 1 ignoré préexistant ; worker après correctif couleur : 41 réussis.
- Le workspace Rust complet avait passé 778 tests, avec 4 ignorés, avant les derniers correctifs.
  Ne pas présenter ce résultat ancien comme un rejeu complet du code final.
- TypeScript, oxlint, oxfmt, rustfmt, Clippy workspace et 36 validateurs locaux verts dans les journaux.
- React Doctor changed : 84/100, 15 avertissements. Le scan complet utilise un autre périmètre.
- Microbenchmarks release verts, budgets inchangés. Benchmark JS de planification compilé/minifié disponible.
- Recette système macOS : image Metal et vignettes visibles ; Ajuster → 100 % → Ajuster par
  double-clic réel ; zéro erreur observée dans le journal lors de cette recette.

**Reste rouge :** le double-clic du pilote WebDriver natif. Le vrai geste système et le transport
du pilote sont deux vérifications différentes. L'ensemble de la suite native n'est pas qualifié.

Preuves : `artifacts/audit-2026-09-26/`, notamment `test-final.log`, `final-validation.log`,
`debug-native.log`, `rail-cold-after.log`, `rail-browser-bench.log`, `debug-rust.log`,
`release-debug-after.json` et `photo-scheduling.json`. Conserver les rouges initiaux.

Ces résultats portent sur un checkout non commité. Ils aident au diagnostic mais ne prouvent
pas la conformité d'un futur installeur ni la validité Windows du code actuel.

### Contrôle de passation du 28 septembre

Les 55 E2E navigateur ont été rejoués et passent (8 clavier, 42 shell, 5 accessibilité),
via Portly `tmp_235f926f`, code de sortie 0. Preuve :
`artifacts/handoff-2026-09-28/browser.log`. Aucun code applicatif n'a été modifié pour préparer
ce plan. Les suites Rust et natives n'ont pas été rejouées pendant sa rédaction ; leurs limites
ci-dessus restent inchangées.

## 4. Règles d'exécution

- Respecter les frontières de `AGENTS.md` : caméra, culling, picking, LOD et animation dans Rust ;
  aucune caméra par frame dans l'IPC ; aucun pixel/base64 via les commandes Tauri.
- Préserver TypeScript strict, Base UI, StyleX, Effect aux frontières I/O et le chrome Quiet Gallery.
- Ne pas renommer globalement les identifiants Atlas : certains sont des contrats, d'autres
  désignent réellement les atlas GPU.
- Un défaut confirmé exige un test de régression au niveau utile. Ne pas adapter le produit
  à une faiblesse du pilote de test, désactiver une assertion ou masquer une erreur générale.
- Tests instables : conserver l'échec ; une relance sert au diagnostic, pas à obtenir artificiellement du vert.
- Toutes les automatisations restent locales. Pas de GitHub Actions, de Dependabot ni de runner hébergé.
- Portly pour builds, tests et serveurs. Commencer par `portly status`, ne pas toucher aux autres projets.
- Un seul producteur Cargo debug à la fois ; éviter les alternances inutiles entre jeux de features,
  qui recompilent une grande partie de Tauri/wgpu.
- Ne pas éditer le frontend pendant un E2E navigateur : un HMR a déjà invalidé une exécution.
- Ne pas lancer le sanitizer pendant l'écriture d'autres artefacts. Les runners E2E peuvent
  l'appeler eux-mêmes à la fin : capturer les jobs concurrents dans des fichiers temporaires,
  puis copier leurs journaux terminés sous `artifacts/`.
- Aucune publication, suppression de données utilisateur, signature avec des secrets non fournis,
  ou modification des préférences globales du poste sans autorisation adaptée.

## 5. Décisions à demander tôt, sans bloquer les lots indépendants

Présenter à Jérôme les choix suivants en une fois ; continuer les lots 0 à 4 pendant sa réponse.

1. Première livraison : macOS seul ou macOS + Windows ? En attendant, travailler sur macOS
   et garder Windows explicitement non qualifié ; ne pas modifier la promesse produit.
2. Canal : test interne, téléchargement direct signé, ou autre distribution ?
3. OS minimaux et architectures à supporter ; accès au matériel Windows et multi-écran nécessaire.
4. Licence/notices, identité éditeur, icônes définitives et certificats disponibles ?
5. Acceptation, pour cette première version, des limites RAW embarqué et détail à 4096 pixels ?

L'absence d'une réponse ne vaut pas accord. Préparer les options et les artefacts de revue ;
ne pas choisir implicitement une licence, une migration de données ou un canal public.

## 6. Lots de travail et dépendances

Ordre recommandé : **0 → 1 → 2 → 3 → 4 → 5 → 6 → 7 → 8**.
La préparation documentaire du lot 6 peut avancer pendant les autres lots. Ne pas lancer
plusieurs agents modifiant les mêmes fichiers ou plusieurs sessions natives sur le même profil.
Si un matériel/certificat manque, clôturer les travaux indépendants et décrire précisément ce
qui reste non vérifié ; ne pas déclarer la release terminée.

### Lot 0 — Établir une référence de reprise

**Travail**

1. Inventorier branche, HEAD, fichiers modifiés/non suivis, outils et jobs Portly.
2. Vérifier les binaires Node/Rust réellement disponibles. Node utilisé auparavant :
   `/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin` ; ne pas supposer ce chemin universel.
3. Créer `artifacts/finalisation/<date>/<lot>/` et un journal de progression documentaire.
   Noter les versions, l'identité machine, le SHA et le caractère non commité sans exposer de secrets.
4. Rejouer les régressions ciblées ci-dessous, puis les contrôles frontend avant toute modification.
5. Classer les défauts reproductibles, limites connues et simples avertissements dans une liste unique.

**Sortie** : référence de départ documentée ; travail existant intact ; chaque échec a une commande
de reproduction et une priorité. Ne pas attendre la disparition d'un rouge connu pour commencer son lot.

### Lot 1 — Réparer et qualifier le double-clic du pilote natif

**Point de départ** : `tests/e2e/keyboard-ownership-support.ts`,
`tests/e2e/specs/desktop/keyboard-ownership.e2e.ts`, `tests/e2e/desktop-e2e-support.ts`,
`apps/desktop/src-tauri/src/macos_e2e.rs`, configuration WebDriver et Cargo.

**Travail**

1. Reproduire le test isolé sur un binaire fraîchement construit et un profil jetable.
2. Vérifier la version réellement résolue du pilote. Dans la version 1.4.0 inspectée,
   `src/server/handlers/actions.rs` émettait `Click` dans `PointerUp`, sans synthèse de `DoubleClick`.
3. Tracer seulement le transport nécessaire : down/up/click/dblclick, cible et compteur de clics.
   Confirmer à nouveau le geste système dans la vraie fenêtre, séparément du pilote.
4. Choisir le correctif maintenable le plus petit : pilote corrigé ou transport natif de test
   capable de produire le vrai geste. Toute dépendance modifiée doit être verrouillée et reproductible.
5. Ajouter une régression du transport et conserver la vérification fonctionnelle Ajuster/100 %.
   Retirer l'instrumentation temporaire.

**Interdit** : injecter simplement `dispatchEvent(new MouseEvent('dblclick'))` pour verdir la spec,
changer le comportement produit afin de reconnaître deux clics artificiels, ou modifier uniquement
un fichier du cache Cargo qui disparaîtrait à la prochaine installation.

**Sortie** : test isolé puis suite clavier verte sur le vrai chemin natif ; geste système confirmé ;
aucun déclenchement double des raccourcis ou menus. Les répétitions sont des essais indépendants
documentés, pas un mécanisme de retry qui absorbe les échecs.

### Lot 2 — Fermer les parcours fonctionnels natifs essentiels

**Entrées** : specs `smoke`, `preview-presentation`, `photo-quality`, `native-menu`,
`keyboard-ownership`, `restart-persistence`, `viewport-device-recovery`, `theme` et `viewport-overlay`
dans `tests/e2e/specs/desktop/`. Étendre les tests existants avant d'en recréer d'équivalents.

**Matrice à couvrir**

- Ouverture d'une image et d'un dossier ; cache vide puis plein ; sélection pendant le décodage.
- Photo : première image, raffinement, rail, aller/retour rapide, extrémités de dossier, boucle activée
  et désactivée ; passage Grille/Canvas/Photo sans perte de sélection ni résultat périmé.
- Comparaison de 2 à 6 images de tailles/orientations différentes : détail lié puis libre,
  image active, navigation clavier, entrée/sortie Photo. Vérifier l'effet visuel des caméras Rust,
  pas uniquement la valeur d'un bouton. Entrées : `viewport_host/compare.rs`,
  `crates/viewport-engine/src/compare_detail.rs` et `use-application-store-bindings.ts`.
- Menus/raccourcis : une exécution par action ; champs texte et dialogues conservent leurs commandes.
- Rotation, redressement et recadrage : appliquer/annuler, changer d'image pendant l'édition,
  réouvrir le catalogue et vérifier les valeurs persistées.
- Renommage/Undo : aperçu fidèle, conflits, annulation, reprise après interruption ; uniquement
  sur copies jetables. Vérifier l'intégrité des sources après retour arrière.
- Reprise du worker et du renderer, changement de bibliothèque, fermeture/réouverture.

**Méthode** : profils isolés ; Photo à froid doit passer seul avant la suite entière.
Ne pas hydrater artificiellement la texture lorsque l'objectif est de tester la vraie ingestion.

**Sortie** : suite native macOS complète et navigateur verts sur le même état source ; aucune
erreur non expliquée dans les diagnostics ; catalogue, géométrie et préférences persistent.
Toute anomalie découverte repart dans une boucle rouge → correction → régression.

### Lot 3 — Qualifier les images et la composition à l'écran

**Entrées** : `crates/media-worker/src/codec.rs`, `color_convert.rs`,
`crates/renderer-wgpu/src/lib.rs`, `apps/desktop/src-tauri/src/viewport_host.rs`,
`filmstrip_thumbnail.rs`, `components/photo-filmstrip.tsx` et `photo-filmstrip-model.ts`.

**Travail**

1. Constituer un corpus synthétique ou redistribuable : gris, primaires, aplats, détails fins,
   alpha progressif, orientations EXIF, profils sRGB/P3 et autres profils représentatifs,
   images petites/très grandes, formats annoncés et fichiers corrompus.
2. Comparer séparément les pixels décodés avec une référence maîtrisée et les images réellement
   présentées dans la fenêtre. Documenter le contexte écran/profil ; un aperçu GPU résident
   ou une capture WebDriver noire ne valide pas les couleurs à l'écran.
3. Vérifier thèmes clair/sombre, fonds Photo, zoom ajusté/100 %, différence aperçu/détail et
   information utilisateur quand le détail disponible est insuffisant.
4. Examiner le bord inférieur du rail : les rectangles DOM restent contenus, mais les captures
   ont montré un aspect rogné. Distinguer clipping CSS, superposition/composition native et
   défaut de capture avant tout déplacement de l'interface. Vérifier clic et focus clavier.
5. Corriger les défauts prouvés ; pour une limite structurelle, expliciter le compromis accepté
   plutôt que présenter le convertisseur actuel comme un moteur ICC général.

**Sortie** : corpus décrit, défauts reproduits corrigés avec régressions, recette visuelle native
en clair/sombre, limites RAW/4096 et profils réellement pris en charge documentés.
Ne pas archiver d'images privées de la bibliothèque utilisateur dans les preuves.

### Lot 4 — Mesurer les performances, l'endurance et les reprises

**Entrées** : `benchmarks/budgets.json`, `crates/atlas-bench`,
`tests/e2e/process-benchmark.ts`, `tests/e2e/wdio.process-benchmark.conf.ts`,
`tests/e2e/scripts/run-production-idle-benchmark.mjs`, `scripts/run-corpus-benchmarks.mjs`,
`hooks/use-media-preview-pipeline.ts` et `src-tauri/src/media_worker_host.rs`.

**Travail**

1. Construire un binaire optimisé. Mesurer avant modification, puis après, sur la même machine
   avec une charge comparable. Relever le jeu de features et l'état non commité.
2. Mesurer lancement, première image, raffinement et navigation cache vide/plein ; distinguer
   fin du décodage, upload GPU et présentation visible. Ne pas appeler une mesure IPC « entrée→photon ».
3. Utiliser les corpus/outils existants pour plusieurs tailles de bibliothèque, dont 10 000 images.
4. Ajouter une recette d'endurance initiale d'au moins 30 minutes : navigation répétée,
   changements de modes, retour au repos, worker interrompu, reprise du renderer et veille réelle.
   Cette durée est une proposition de recette, pas un budget existant à modifier silencieusement.
5. Suivre le groupe de processus complet : application, WebView et worker. Vérifier que mémoire,
   handles, leases, textures et tâches en file reviennent vers un plateau après stabilisation.
6. Produire JSON avec p50/p95/p99/max, nombre d'échantillons, durée, SHA, machine, conditions
   et limites de mesure. Garder les budgets actuels ; justifier toute nouvelle métrique ou seuil.

**Attention** : les runners existants de benchmark du groupe de processus et de repos production
exigent Windows. Pour macOS, construire une mesure équivalente adaptée au poste ; ne pas annoncer
que ces commandes fonctionnent telles quelles.
Le benchmark JS `photo-scheduling.json` mesure les candidats, pas les décodages supplémentaires.

**Sortie** : budgets existants respectés, absence de croissance anormale démontrée, reprises sans
perte de données ni relance complète nécessaire. Les mesures sur checkout sale restent diagnostiques ;
la preuve finale sera reprise sur le commit candidat au lot 8.

### Lot 5 — Qualification OS et matériel

**Travail**

1. Rejouer Windows avec exactement les sources retenues pour macOS. Les résultats Windows
   historiques ne qualifient pas les modifications du 26 septembre.
2. Vérifier raccourcis propres à l'OS, menus, dialogs, protocole de vignettes, WebView2/Vulkan,
   chemins et identité des fichiers, recadrage, Undo et reprises.
3. Tester macOS Retina/non-Retina et Windows 100/150/200 %, déplacement entre écrans de DPI différents,
   redimensionnement, plein écran, souris, trackpad et veille/réveil.
4. Compléter les tests automatisés d'accessibilité par clavier réel, VoiceOver et NVDA/Narrator
   selon l'OS : focus, annonces, sélection, dialogues, palette, rail et restauration du chrome.
5. Sur chaque poste, vérifier le mode de supervision autorisé. Si Portly n'est pas disponible sur
   l'hôte Windows, faire résoudre ce point d'outillage avec Jérôme avant d'improviser un autre
   superviseur ; ne pas compenser avec une CI hébergée non autorisée.

**Sortie** : matrice OS/matériel avec résultat, date, source testée et preuve. Les cas indisponibles
restent « non vérifiés ». Une sortie macOS seule nécessite une décision explicite de périmètre.

### Lot 6 — Préparer la production et les décisions de distribution

**Entrées** : `docs/packaging-checklist.md`, `apps/desktop/src-tauri/tauri.conf.json`,
`apps/desktop/src-tauri/Cargo.toml`, capabilities Tauri, scripts de build et chemins de données.

**Travail préparatoire, sans publication**

1. Inventorier les décisions manquantes : licence/notices, identité, version, icônes, OS,
   architectures, canal, mises à jour et conservation des données.
2. Préparer une configuration de release séparée. Actuellement `bundle.active` est faux,
   la version vaut `0.0.1`, la CSP est nulle et `macOSPrivateApi` est actif. Examiner la compatibilité
   du canal retenu avec ces choix ; ne pas en déduire une compatibilité magasin non vérifiée.
3. Préparer une CSP minimale et les capabilities nécessaires ; tester styles, assets, `ivthumb`,
   dialogues et IPC. Ne pas élargir les permissions pour faire disparaître une erreur de test.
4. Vérifier l'absence des features, ports, mocks et commandes E2E dans le build production.
   Auditer le worker et les éventuels sidecars livrés, les notices et les dépendances.
5. Préparer la stratégie de migration catalogue/préférences/cache et de retour arrière.
   Tester sur copies, sans déplacer automatiquement les données personnelles existantes.
6. Documenter signature Apple/Windows et notarisation selon le canal ; ne placer aucun secret
   dans le dépôt, les commandes enregistrées ou les journaux.

**Sortie** : dossier de release concret et revue des décisions avec Jérôme. N'activer la
distribution qu'une fois les prérequis de la checklist remplis. Un binaire interne non signé
reste identifié comme tel ; ce n'est pas une version publique finalisée.

### Lot 7 — Installer, mettre à niveau et revenir en arrière

**Dépendance** : décisions du lot 6 et artefacts correspondant au périmètre OS retenu.

**Travail**

- Tester l'installeur sur une machine/profil propre : premier lancement, worker, ouverture
  de fichiers et gestion des erreurs sans environnement de développement.
- Tester la mise à niveau depuis une version de référence définie, la migration et la
  conservation du catalogue, des préférences, des classements et de l'historique attendu.
- Tester un retour arrière compatible ou son refus explicite si le schéma ne le permet pas.
- Vérifier signature/notarisation et comportement Gatekeeper/SmartScreen selon la plateforme.
- Vérifier désinstallation, politique de conservation des données et absence de worker ou de
  verrou SQLite résiduel. Manipuler uniquement les profils jetables de cette recette.

**Sortie** : checklist d'installation/migration signée par les résultats, checksums des artefacts,
versions et environnement consignés. Aucune distribution publique automatique.

### Lot 8 — Figer la RC et produire la preuve finale

**Travail**

1. Relire le diff complet et la liste des fichiers non suivis : séparer sources nécessaires,
   preuves locales et expériences ; ne supprimer aucun fichier utilisateur par déduction.
2. Réconcilier README, bilan, implementation-status et checklist. Marquer clairement les sections
   historiques ; trier les avertissements React Doctor par impact, sans viser artificiellement 100/100.
3. Préparer la liste de changements et le découpage des commits. Créer les commits uniquement
   si Jérôme l'autorise ; aucun push, merge ou publication implicite.
4. Sur le commit candidat, rejouer les portes finales applicables : frontend, Rust, navigateur,
   natif, dépendances, benchmarks et installation. Certains rapports exigent un checkout propre :
   ne pas changer leurs critères pour accepter un état sale.
5. Archiver les preuves expurgées, reconstruire les artefacts depuis cette source, relever leurs
   checksums et publier un compte rendu de qualification local.

**Sortie** : un état source identifié, des résultats complets sur les OS annoncés, un artefact
reproductible et les limites restantes explicitement acceptées. Si un lot reste bloqué,
livrer une passation exacte et conserver le statut RC incomplète.

## 7. Commandes de référence

Ces commandes sont vérifiées dans les scripts du dépôt lors de la préparation du plan.
Seul le rejeu navigateur décrit ci-dessus est une nouvelle preuve du 28 septembre. Exemples POSIX/macOS ;
adapter les chemins et variables au poste réel, notamment sous Windows.

### Supervision

```sh
cd /Volumes/Dev/Code/Image-viewer
portly status
job_id="$(portly temp 'npm run typecheck && npm run lint && npm test' --name viewer-baseline --path /Volumes/Dev/Code/Image-viewer --timeout 30m)"
portly wait "$job_id"
```

Placer de la même façon les commandes suivantes dans des jobs Portly bornés.
Vérifier le PATH Node/Cargo hérité par Portly ; ne jamais remplacer HOME ou CODEX_HOME.

### Régressions et frontend

```sh
npm run test --workspace @infinite-viewer/desktop -- src/hooks/viewport-sync-runner.test.ts src/hooks/preview-cache-notifications.test.ts src/hooks/scheduling.test.ts src/hooks/use-application-store-bindings.test.ts
npm run typecheck
npm run lint
npm run format:check
npm test
npm run react:doctor
npx react-doctor@latest apps/desktop --verbose --scope changed
npm run test:e2e:browser
```

Consigner la version réellement utilisée par `@latest` et comparer des scopes identiques.

### Natif macOS : diagnostic ciblé, puis couverture complète

```sh
npm run build:e2e:desktop
INFINITE_VIEWER_E2E_BINARY=target/debug/infinite-viewer npm run test:desktop --workspace @infinite-viewer/e2e -- --spec specs/desktop/keyboard-ownership.e2e.ts
INFINITE_VIEWER_E2E_BINARY=target/debug/infinite-viewer npm run test:desktop --workspace @infinite-viewer/e2e -- --spec specs/desktop/photo-quality.e2e.ts
INFINITE_VIEWER_E2E_BINARY=target/debug/infinite-viewer npm run test:e2e:desktop
```

Le script racine `test:e2e:desktop` inclut la recette de redémarrage avant la suite native.
Vérifier l'isolation des profils et les prérequis des specs ; ne pas contourner leurs gardes.

### Rust, qualité et dépendances

```sh
cargo test --locked --workspace --all-features
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
npm run quality:tools
npm run quality:full
```

Le profil full peut nécessiter des outils locaux supplémentaires. Lire
`scripts/run-local-gates.mjs`, identifier le prérequis absent et le signaler ; ne pas désactiver
la porte correspondante. Éviter de rejouer tous les contrôles après chaque changement mineur :
tests ciblés pendant le travail, suite complète à la qualification du candidat.

Le profil full reste hors ligne par défaut. Les audits de dépendances avec accès réseau sont
une étape distincte : `npm run quality:deps`, ou le runner avec `--with-dependency-audits`
si cet accès est autorisé. Ne pas prétendre qu'un full hors ligne inclut ces audits actualisés.

### Mesures optimisées

```sh
npm run build:e2e:desktop:release
INFINITE_VIEWER_BENCH_MACHINE=<identite-machine-verifiee> npm run bench:smoke
npm run build:production:desktop
```

Remplacer les marqueurs `<...>` avant exécution ; les chevrons ne sont pas une syntaxe shell.
Le build production actuel ne produit pas à lui seul un installeur puisque le bundle est désactivé.
Sous Windows, `npm run test:e2e:process-benchmark` requiert `INFINITE_VIEWER_E2E_BINARY`
pointant sur le binaire E2E release `.exe`, `INFINITE_VIEWER_BENCH_MACHINE` et
`INFINITE_VIEWER_PROCESS_BENCH_OUTPUT` sous `artifacts/finalisation/`.
Le benchmark de repos Windows (`npm run test:e2e:production-idle`) requiert `INFINITE_VIEWER_PRODUCTION_BINARY`,
`INFINITE_VIEWER_BENCH_MACHINE` et `INFINITE_VIEWER_PRODUCTION_IDLE_OUTPUT` ; lire le script
avant de le lancer. Ne pas réutiliser l'identité M4 du 26 septembre sur une autre machine.

### Fin de lot, après arrêt des écritures concurrentes

```sh
npm run sanitize:artifacts
npm run validate:local
npm run format:check
git diff --check
```

## 8. Format de suivi imposé à chaque lot

Tenir un journal court dans `docs/`, avec les preuves volumineuses sous `artifacts/` :

```text
Lot : numéro et titre
Statut : à faire / en cours / validé / bloqué
Défaut ou objectif : comportement observable
Reproduction : commande, environnement, résultat initial
Cause confirmée : explication et preuves
Correction : fichiers, comportement final, limites
Régression : test qui échouait avant et passe après
Validation : commandes, versions, codes de sortie, preuves relatives
Performance : avant/après si applicable, budgets inchangés ou décision explicite
Risques et cas non vérifiés : liste précise
Prochaine action : tâche concrète ; décision attendue seulement si nécessaire
```

Un lot n'est pas « validé » parce que le code existe ou compile. Pour chaque test ignoré,
indiquer la raison et l'impact. Pour chaque blocage, préciser l'accès, le matériel ou la décision
qui manque, et terminer les tâches indépendantes avant de rendre la main.

## 9. Hors périmètre de cette finalisation

Pas de refonte graphique, capture système, annotation, livraison cloud, assistance IA,
développement RAW complet ni moteur de tuiles pleine résolution sans nouvelle décision produit.
Ne pas confondre ces fonctionnalités futures avec des bugs du Viewer actuel.

La première action attendue de Grok est **le lot 0, puis le diagnostic du double-clic natif**.
Ne pas commencer par le packaging, réécrire le pipeline couleur ou refaire les vignettes déjà corrigées.

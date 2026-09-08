# Affichage — roadmap de reprise pour Cursor / Grok 4.6

6 septembre 2026 · Infinite Viewer · macOS en priorité.

**Mission :** terminer les comportements de consultation montrés dans les vidéos Atlas : une grille
justifiée de viewer classique, entièrement utilisable au clavier, et un Canvas qui réorganise les
images en conservant une marge après le dépôt. Le thème seul ne répond pas à cette demande.

**Point d’entrée pour Cursor :** lire `AGENTS.md`, puis `docs/cursor-grok-handoff.md`, ce document et
`docs/atlas-display-behavior-analysis.md`. Le rapport d’analyse sépare observations, demandes explicites
et propositions. Il constitue la référence fonctionnelle ; les tests historiques seuls ne suffisent pas.

## 1. État de départ réel

Branche locale : `codex/macos-theme-u1`, suivi de `origin/codex/macos-theme-u1`. Base U1 : `b43b8ca`.
D1–D4 : `0e6c577`. D5 : `53938f4`. D6 partiel sur la branche (`6d6c7d9` + pages Grid A3 + densité A2).

| Lot                    | État au 6 sept. 2026 (Grok 4.6)                                                                                    | Ce qui existe réellement                                                                                                                                                                                                                             |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D0 — analyse           | Rédigé                                                                                                             | Analyse des deux vidéos et contrat Grid / Canvas / aperçu                                                                                                                                                                                            |
| D1 — géométrie Grid    | Implémenté, tests unitaires verts                                                                                  | `GridLayout` Rust : rangées justifiées, ratios, plages visibles, ancre, reveal minimal, navigation géométrique                                                                                                                                       |
| D2 — intégration Grid  | Code + preuves moteur/frontend/E2E navigateur ; E2E natif smoke **22/22**                                          | Catalogue natif, densité « Taille des vignettes », ancre par identité, zoom Grid ≠ zoom Canvas                                                                                                                                                       |
| D3 — clavier/sélection | Code + E2E navigateur verts ; Focus next 10k natif **vert** ; held-keys A4 + pages/rangées A3 + Cmd+A A5 **verts** | Navigation géométrique native, Cmd+A via pont (y compris hors page et résultat filtré), classement de toute la sélection, flèches Compare Left/Right, file held-keys Grid, PageDown/Home/End et ArrowUp/Down de rangée natifs                        |
| D4 — Canvas assisté    | Code + unitaires + smoke natif pack, lasso, undo, persist-fail, dépôt A8                                           | Solveur de marge 24, pack d’import, dépôt avec voisins, compactage d’origine, lasso, undo/redo atomique UI                                                                                                                                           |
| D5 — consultation      | Code + unitaires/E2E chrome. Pas A6 damier Metal                                                                   | Aperçu Espace, Focus Entrée, 100 % Retina caméra, Échap en couches, transitions interruptibles. LOD inspect 1280                                                                                                                                     |
| D6 — recette finale    | **Matrice exécutée, pas entièrement verte.**                                                                       | Preuves A1–A12. Benches `53938f4`. E2E lasso + undo + persist-fail A10 + held-keys A4 + dépôt A8 + pages/rangées A3 + densité A2 + Cmd+A/classement A5 + restore Canvas A9 + pan/zoom A11 verts. Readback A1/A6 verts. Capture fenêtre Metal absente |

**Ne pas annoncer D6 livré :** la matrice mélange des verts unitaires/E2E chrome, un E2E natif smoke
lasso, undo Canvas, persist-fail, held-keys A4, dépôt A8, pages/rangées Grid A3, densité/sidebar A2, Cmd+A/classement A5, restore Canvas A9 et pan/zoom A11, un readback GPU A1/A6,
et l’absence de capture fenêtre Metal. Un contrôle non exécuté reste non passé.

## 2. IA / effort et ordre de travail

Toute la suite est prévue pour **Grok 4.6 dans Cursor**, choisi par Jérôme. La profondeur ci-dessous
exprime le travail de raisonnement attendu ; ce ne sont pas des noms de paramètres API ni une garantie
sur les réglages disponibles dans Cursor. Faire une tâche bornée à la fois et mettre à jour son état
avec sa preuve. Ne pas supposer qu’un autre agent traite les dépendances.

Effort indicatif d’ingénierie, vérification comprise : S = 2–4 h ; M = 0,5–1 j ; L = 1–2 j ; XL = 2–3 j.
Ces fourchettes servent à dimensionner les tâches, pas à prédire la durée d’exécution de l’IA.

| Ordre | Tâche                                        | Dépend de                           | Profondeur IA | Effort restant | Sortie observable                                                                  |
| ----- | -------------------------------------------- | ----------------------------------- | ------------- | -------------- | ---------------------------------------------------------------------------------- |
| 1     | D2.1 — fiabiliser l’index et les ancres      | D1 existant                         | Élevée        | M              | Aucun saut lié aux pages, filtres, renommages, révisions ou changements de fenêtre |
| 2     | D2.2 — rendre la densité explicite           | D2.1                                | Modérée       | S–M            | Contrôle nommé « Taille des vignettes », état distinct du zoom et persistant       |
| 3     | D3.1 — connecter la navigation géométrique   | D2.1                                | Élevée        | M              | Flèches, pages et limites parcourent tout le résultat                              |
| 4     | D3.2 — sélection globale et concurrence      | D3.1                                | Très élevée   | L              | Maj/Cmd et touches maintenues restent corrects au-delà de la page chargée          |
| 5     | D3.3 — focus clavier et surfaces temporaires | D3.2                                | Élevée        | S–M            | Menus, recherche, renommage et viewport ne se volent pas les touches               |
| 6     | D4.1 — solveur de placement Canvas           | D1 ; D3 stabilisé avant intégration | Très élevée   | L              | Import, restauration et dépôt occupé donnent des rectangles espacés                |
| 7     | D4.2 — sélection et manipulation des amas    | D4.1                                | Très élevée   | M–L            | Lasso et déplacement multiple, insertion et compactage local compréhensibles       |
| 8     | D4.3 — transaction et undo/redo              | D4.2                                | Élevée        | M              | Une annulation restaure la sélection déplacée et tous les voisins réorganisés      |
| 9     | D5.1 — états de consultation et Retina       | D3.3 + D4.3                         | Élevée        | M–L            | Espace/Entrée/Échap, ajustement et 100 % sans perdre le contexte                   |
| 10    | D5.2 — transitions depuis l’image source     | D5.1                                | Élevée        | M              | Entrée/sortie réversibles, interruptibles, mouvement réduit respecté               |
| 11    | D6 — recette de conformité et performance    | Tous                                | Élevée        | L              | Matrice complète verte, revue visuelle native et rapports optimisés                |

Premier jalon : D2 + D3. Deuxième : D4. Troisième : D5 + D6. Les tâches de tests accompagnent chaque
modification ; D6 est la vérification transversale, pas le moment de commencer à tester.

## 3. Tâches directement exécutables

### D2.1 — achever et éprouver le branchement natif

**Priorité de reprise (traitée) :** la recette navigateur de passation était rouge (17 passés, 13
échecs). Relancée ensuite : 2 specs, 32 tests, 0 échec sur le port `INFINITE_VIEWER_E2E_PORT=15421`.
Les tests Rust et benchmarks verts ne compensent pas un E2E natif non relancé.

**Entrées :** `crates/viewport-engine/src/grid.rs`, `crates/catalog-store/src/lib.rs`,
`apps/desktop/src-tauri/src/viewport_catalog.rs`, `apps/desktop/src-tauri/src/viewport_host/grid.rs`,
`apps/desktop/src-tauri/src/viewport_host.rs`, `crates/renderer-wgpu/src/lib.rs`.

- Garder un seul calcul des rectangles pour rendu, picking, visibilité, pagination et navigation.
  L’index connaît les métadonnées de tout le résultat ; les textures et décodages restent bornés.
- Vérifier que l’ordre de `list_browse_layout` est identique à celui des pages filtrées et des collections,
  y compris les locations distinctes d’un même contenu. Ne pas remplacer `locationKey` par `assetId`.
- Vérifier l’invalidation des réponses asynchrones : changement de filtre, bibliothèque, collection,
  nouvelle révision pendant un chargement, perte/recréation du renderer. Un ancien résultat ne revient pas.
- **Point à finir :** l’ancre D1 porte un index. Lors d’un renommage ou d’un changement d’ordre, traduire
  l’ancienne ancre par son identité vers son nouvel index avant de restaurer le scroll.
- Préserver l’ancre au masquage d’un panneau, resize et changement de densité. Si l’actif est hors écran,
  ancrer le premier élément visible ; borner seulement quand le début ou la fin du résultat l’exige.
- Tester un changement de taille de viewport sans modification de largeur, les valeurs minimales, le
  passage d’un écran Retina à un autre et les transitions entre bibliothèque vide et remplie.

**Acceptation :** 50 000 métadonnées avec rapports mixtes ; franchir plusieurs pages ne déplace aucun
rectangle ; changer la largeur recompose les rangées et retrouve l’ancre à son décalage précédent,
à la tolérance de rendu près. Un index incomplet ou provenant de l’ancien filtre ne s’affiche pas.

### D2.2 — contrôle de densité

**Entrées :** `application-toolbar.tsx`, `spatial-view-dock.tsx`, `viewport-region.tsx` dans
`apps/desktop/src/components/`, store et persistance des préférences existants, contrats viewport.

- Les commandes actuelles sont encore nommées « Zoom ». En Grid, afficher « Taille des vignettes » et
  une valeur de densité. Les identifiants de test existants restent compatibles ou migrent explicitement.
- Exposer une commande sémantique de densité vers Rust ; ne pas transférer la caméra image par image.
- Conserver séparément densité Grid, caméra Canvas et zoom Focus. Réinitialiser la densité à une valeur
  lisible, sans imposer le retour au début de la collection. Préserver le choix entre les sessions.

**Acceptation :** même densité avec ou sans sidebar ; nombre d’images par rangée adapté à la largeur ;
aucun recadrage carré ; ni les commandes ni leur valeur ne font croire qu’on zoome le Canvas.

### D3.1 — navigation dans une grille à rangées inégales

**Entrées :** `GridLayout::navigate`, `use-application-shortcuts.ts`, `use-focus-navigation.ts`,
`use-browse-page-window.ts`, `viewport-service.ts`, contrats Rust/TypeScript et commandes Tauri.

- Appeler la navigation géométrique native via une intention clavier, pas une géométrie dupliquée en JS.
- Gauche/droite suivent l’ordre ; haut/bas choisissent la rangée voisine près de l’abscisse d’intention.
  Conserver cette abscisse sur les mouvements verticaux successifs ; la réinitialiser après clic ou mouvement horizontal.
- Page Up/Down déplacent d’environ une hauteur visible ; Home/End et Cmd+haut/bas atteignent les limites.
  Documenter Fn+flèches sur les claviers compacts sans intercepter les raccourcis d’un champ de texte.
- Résoudre une destination au-delà des éléments chargés, charger sa page puis révéler l’actif au minimum.
  L’identité active et le focus d’accessibilité doivent correspondre au même élément.

**Acceptation :** parcours haut/bas sans zigzag artificiel sur portrait/panorama ; début/fin atteints sur
un résultat supérieur à 1 024 éléments ; aucune limitation à `state.assets.length`.

### D3.2 — sélection complète et touches maintenues

**Entrées :** `stores/library-selection.ts`, `stores/use-library-store.ts`,
`hooks/use-library-selection-view.ts`, contrôleurs asynchrones de navigation, mutations par lot.

- Maj+flèches et Maj+clic étendent depuis une ancre stable dans le résultat complet. Cmd+clic ajoute/retire.
  Cmd+A sélectionne tout le résultat filtré, même non résident. Sélection, actif et focus sont distincts.
- Définir explicitement la représentation d’une sélection globale/plage avant de modifier le store.
  Éviter de charger toutes les images pour sélectionner tout ; ne pas perdre les identifiants non résidents.
- **Piège existant :** `createLibrarySelectionView` ne résout que les actifs présents dans `assets`.
  Ajouter des milliers d’identifiants à `selectedLocationKeys` ne suffit donc pas : classification,
  géométrie, collections et autres actions doivent viser toute la sélection ou annoncer leur limite,
  jamais appliquer silencieusement l’action à la page visible.
- Maintenir une destination demandée indépendante de l’actif encore affiché. Ordonner les intentions,
  invalider les réponses dépassées et ne pas réinitialiser une touche maintenue à une ancienne sélection.
- Tester les échecs de chargement et les changements de contexte pendant une extension de plage.

**Acceptation :** maintenir Bas sur une frontière de page, revenir avec Haut et étendre avec Maj donne
un résultat déterministe ; Cmd+A filtré et une mutation contrôlée touchent exactement le résultat prévu.

### D3.3 — propriété des touches

**Entrées :** `use-application-shortcuts.ts`, `keyboard-shortcuts.ts`, `shortcut-bindings.ts`,
menus Base UI, palette, renommage, arbre d’accessibilité du viewport.

**Acceptation :** flèches et Cmd+A fonctionnent dans la recherche comme dans un champ natif ; ouvrir un
menu puis Échap ferme uniquement le menu ; fermer un aperçu restaure le focus du viewport et l’actif ;
aucun raccourci ne traverse une modale ou une session de renommage. Ajouter les régressions à la bonne couche.

### D4.1 — placement Canvas sans chevauchement stabilisé

**Entrées :** nouveau module pur dans `crates/viewport-engine/src/`, `scene.rs` et son index spatial,
branche Canvas de `scene_rect`, `CanvasInteraction` et `apply_canvas_input` dans `viewport_host.rs`.

- Partir des rectangles affichés, après orientation et crop ; préserver les rapports extrêmes.
  Une distance entre centres seule n’est pas une garantie.
- Marge initiale proposée : **24 unités Canvas**, paramètre central à calibrer visuellement. Ce n’est
  pas une mesure CSS de la vidéo. Vérifier les rectangles dilatés de `g/2`, avec une tolérance numérique.
- Remplacer le placement radial initial par une composition organisée. Au dépôt dans un espace occupé,
  chercher une insertion et déplacer les voisins concernés. Un refus systématique n’est pas une solution.
- Choisir et documenter un algorithme déterministe et fini. Restreindre la réorganisation au voisinage ;
  ne pas faire dériver les amas distants. Réutiliser l’index spatial pour éviter un O(n²) global à chaque mouvement.
- Appliquer la même règle à l’import, à une restauration déjà chevauchante et aux changements de dimensions.
  Une caméra qui bouge ne doit pas provoquer de nouveau rangement.

**Acceptation :** dépôt sur une image, insertion entre deux rangées, très grand panorama, portrait étroit,
restauration ancienne et déplacement multiple aboutissent à des rectangles avec la marge prévue.
**Les superpositions pendant le glisser et la transition sont permises** : la référence en montre.

### D4.2 — lasso, amas et manipulation directe

**Entrées :** événements natifs/WebView, `use-viewport-input.ts`, `viewport_host.rs`, géométrie D4.1.

- Distinguer glisser une sélection, tracer un rectangle de sélection et déplacer la caméra. Respecter
  le point de prise et un seuil de glisser ; traiter annulation, capture perdue et sortie de fenêtre.
- Le rectangle de sélection sélectionne les images ; les groupes conservent leurs identités. La composition
  interne peut se réorganiser : une distance rigide entre toutes les images n’est pas exigée par les vidéos.
- Après extraction, compacter le groupe d’origine ; après insertion, stabiliser le groupe de destination.
  Fournir un retour visuel continu et ne pas bloquer les entrées pendant une animation.

**Acceptation :** reproduire A 16–21 s puis A 25–27 s sur un petit corpus mixte ; aucun trou permanent
imposé par l’ancien placement, aucun amas distant modifié sans raison, aucune image perdue ou dupliquée.

### D4.3 — persistance et annulation atomique

**Entrées :** `library_set_canvas_positions`, `CatalogStore::set_canvas_positions`,
`handleCanvasPositionChange` dans `app.tsx`, contrats des positions et services de bibliothèque.

- Capturer avant/après pour **tous** les rectangles modifiés, y compris les voisins automatiques.
- Enregistrer en une transaction et en une seule entrée d’historique. Undo et redo restituent la composition entière.
- **Piège existant :** le callback de `viewport-region.tsx` filtre les positions via les assets chargés.
  Une réorganisation native peut inclure un voisin non résident : conserver ses capacités/identifiants
  et les valider côté Rust, au lieu d’abandonner tout le commit ou d’enregistrer seulement une partie.
- Définir le rollback en cas d’échec de persistance ; séparer les changements de caméra de l’historique du contenu.

**Acceptation :** déplacement multiple + voisins, undo, redo, redémarrage : mêmes identités, mêmes
rectangles et même marge ; une erreur d’écriture ne laisse pas l’UI et le catalogue diverger.

### D5.1 — aperçu rapide, Focus et inspection 100 %

**Entrées :** store UI des modes, `use-focus-navigation.ts`, raccourcis, `ViewportHost::set_scene`,
`reset_camera`, `camera_bookmarks`, pipeline d’aperçus et LOD.

- Espace ouvre/ferme un aperçu rapide ; Entrée/double-clic ouvrent un Focus persistant. Harmoniser
  explicitement Entrée avec le renommage. Échap ferme la surface supérieure avant toute désélection.
- Conserver séparément mode de retour, actif, sélection, caméra et ancre. Le contrat retenu pour notre
  app est un retour au contexte sauvegardé, avec l’actif révélé si nécessaire ; la vidéo ne prouve pas
  une restauration exacte de la caméra éloignée d’Atlas.
- Distinguer « Ajuster » et « 100 % ». À 100 %, un pixel source correspond à un pixel physique, compte
  tenu du facteur Retina et des transformations. Tester avec un damier de pixels connu. Utiliser la
  résolution source adéquate ; agrandir une miniature ne constitue pas une inspection 100 %.
- Masquer le chrome pour l’inspection tout en conservant un moyen visible/clavier de revenir. Ne pas
  imposer un Space plein écran macOS. Éviter que chaque mise à jour de scène refasse un fit et perde le zoom.

**Acceptation :** Grid → aperçu → 100 % → aperçu → Grid ; même scénario depuis Canvas ; déplacements
2D du détail ; bonne identité, bonne échelle et contexte de retour intact à chaque étape.

### D5.2 — transitions ancrées et interruptibles

**Entrées :** contrôleur/animation Rust et renderer ; préférence de mouvement réduit transmise
sémantiquement depuis le chrome. Le skill Apple Design est une aide, pas une autorisation de déplacer
la caméra ou l’animation dans React ni d’ajouter du verre décoratif.

**Acceptation :** l’animation part du rectangle de l’image et y revient, les autres images s’atténuent,
une entrée inverse repart de l’état effectivement affiché, aucune entrée n’est verrouillée. Avec
mouvement réduit : réponse statique ou fondu bref, sans grand déplacement imposé.

## 4. Matrice de recette D6

SHA des benches : `53938f4` (working tree D6 modifié). Machine :
`local-darwin-25-6-0-arm64-apple-m4-24gb`. Preuves benches :
`artifacts/benchmarks/smoke.json`, `artifacts/benchmarks/ci.json`, copies
`artifacts/validation/d6-2026-09-06/`. Ancien U1 conservé :
`artifacts/benchmarks/smoke-b43b8ca-u1.json` et `ci-b43b8ca-u1.json`.

Commandes D6 : `cargo test --locked -p infinite-viewer-viewport-engine --lib` (45 verts) ;
`cargo test --locked -p infinite-viewer-renderer-wgpu --lib` (28 verts, damier A6 + rangée A1) ;
`npm test --workspace @infinite-viewer/desktop` (208 verts) ;
`INFINITE_VIEWER_E2E_BINARY=… npm run test:e2e:desktop` (restart 2/2 ; smoke **22/22** + lasso + undo + persist-fail A10 + held-keys A4 + dépôt A8 + pages/rangées A3 + densité/sidebar A2 + Cmd+A A5 ;
tauri-bridge, theme, viewport-device-recovery, viewport-overlay verts) ;
`INFINITE_VIEWER_BENCH_MACHINE=… npm run bench:smoke` / `bench:ci` (6 scénarios, dont
`grid-reflow-50k` / `grid-navigation-50k`, gate verte) ; `npm run validate:artifact-safety`.
E2E navigateur `INFINITE_VIEWER_E2E_PORT=15421` : **2 specs, 33 tests, 0 échec**.

| ID  | Scénario                           | Preuve min.            | Test / commande                                                                                                                       | Résultat                                                                                                                                               | SHA / chemin                                                    |
| --- | ---------------------------------- | ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------- |
| A1  | Rangées justifiées, ratios         | Rust + capture native  | `justified_rows_cover_portrait…` ; readback wgpu 4 ratios (portrait/carré/paysage/panorama)                                           | **Moteur + readback GPU vert** (`tmp_db62fb1e`). Capture fenêtre Metal absente                                                                         | `grid.rs` ; `renderer-wgpu` justified-row                       |
| A2  | Densité, sidebar, resize, ancre    | Intégration native     | `grid_view` resize/reflow ; overlay natif 3 samples ; smoke densité/sidebar 80 images                                                 | **Partiel.** Overlay vert. Densité + sidebar + ancre E2E **verts** (`tmp_11fdbf41`). Resize fenêtre non isolé                                          | `smoke.e2e.ts` grid-density ; `viewport-overlay.e2e.ts`         |
| A3  | Haut/bas, pages, début/fin         | Rust + E2E clavier     | Rust nav ; smoke PageDown/Home/End 80 images ; ArrowUp/Down de rangée ; Focus next 10k                                                | **Unitaire + E2E natif verts** (`tmp_fc5f38cd`, `tmp_bafded3e`)                                                                                        | `grid.rs` ; `smoke.e2e.ts` grid-page / grid-row-arrow / 10k     |
| A4  | Touches maintenues, filtre, tardif | Concurrence + E2E      | `createGridNavigationQueue` ; smoke 8× ArrowRight → `image-00008.png`                                                                 | **Unitaire + E2E natif verts** (`tmp_0f0cda29`, `tmp_51c98487`)                                                                                        | `grid-navigation-queue.test.ts` ; `smoke.e2e.ts` held-arrow     |
| A5  | Cmd+A, plages, action globale      | Store + E2E            | `selectAllAssets` ; `resolveClassificationTargets` ; smoke Cmd+A 80 hors page ; classement note 3 hors page ; Cmd+A filtré favoris    | **Unitaire + E2E natif verts** (`tmp_211822df`, `tmp_a76b6161`, `tmp_4ccd1d79`, `tmp_a2e18a5f`). Géométrie/renommage encore bornés à la page résidente | `resolve-classification-targets.ts` ; `smoke.e2e.ts` select-all |
| A6  | Aperçu/100 %/retour Retina         | Natif + damier         | `eight_by_eight_checkerboard_on_retina…` (caméra) ; readback wgpu 8×8 à 100 %                                                         | **Moteur + readback GPU vert.** Pas de capture fenêtre / pan 2D filmé                                                                                  | `focus_inspect.rs` ; `renderer-wgpu` readback                   |
| A7  | Lasso / multi-move                 | E2E natif + capture    | Unitaires `canvas_pack` ; smoke lasso cluster vs distant ; 10k groupe pack                                                            | **Partiel.** Lasso natif **vert** (2 proches, 1 distant hors). Pas de capture Metal                                                                    | `canvas_pack.rs` ; `smoke.e2e.ts` lasso / 10k                   |
| A8  | Dépôt voisinage occupé             | Solveur + E2E          | `dropping_onto_an_occupied_rect…` ; smoke overlap → marge 24, distant inchangé                                                        | **Solveur + E2E natif verts** (`tmp_9d58d573`, régression restore `tmp_8a66a564`)                                                                      | `canvas_pack.rs` ; `smoke.e2e.ts` occupied drop                 |
| A9  | Ratios extrêmes, crop, restore     | Géométrie + catalogue  | `extreme_aspects…` ; `flow_pack…extreme_ratios` ; crop `displayed_source_pixels` ; restore overlap + distant ; smoke restore 4 images | **Unitaire + E2E natif verts** (`tmp_02540989`, `tmp_8a66a564`). Catalogue SQLite encore chevauchant ; affichage séparé                                | `canvas_pack.rs` ; `smoke.e2e.ts` canvas-restore                |
| A10 | Undo/redo + erreur persist         | Transaction + E2E      | `canvas-history` undo atomique ; smoke undo/redo ; persist-fail rollback                                                              | **Undo + persist-fail E2E verts** (`tmp_dcadd277`, `tmp_f7dce4d4`)                                                                                     | `canvas-history.test.ts` ; `smoke.e2e.ts` undo / persist-fail   |
| A11 | Pan/zoom sans reflow               | Tests natifs           | `a_gapped_persisted_board…` ; `packing_the_same_catalog_twice…` ; smoke pan/zoom sans commit                                          | **Unitaire + E2E natif verts** (`tmp_9f9a782a`, `tmp_cde5df78`). Rects catalogue inchangés ; caméra seule bouge                                        | `canvas_pack.rs` ; `smoke.e2e.ts` canvas-pan                    |
| A12 | Recherche, menu, rename, Échap     | E2E navigateur + macOS | smoke search/rename/palette ; restart persistence ; overlay ; navigateur 15421                                                        | **Partiel.** Navigateur **33 verts**. Natif restart **2/2**, smoke **22/22** + lasso + undo + persist-fail                                             | specs desktop + `shell.e2e.ts` / `theme.e2e.ts`                 |

Le smoke 10k conserve l’assertion `image-00512.png` : Focus next charge une page hors fenêtre
hydratée (512) et étend `orderedLocationKeys` sans toucher à `catalogTotal` (filtre `1/3` intact).
Le p95 8,34 ms est mesuré sur des frames Focus idle après `viewport_e2e_reset_benchmark`, pas sur la
fenêtre mixte Grid/Canvas. Le test Canvas exige un groupe packé et la marge 24, plus une spirale d’or.
Capture WebView ≠ composition Metal.

## 5. Contraintes et vérifications

Les règles complètes sont dans `AGENTS.md`. Points décisifs : Rust garde caméra/culling/picking/LOD/animation ;
pas d’IPC caméra par frame ni de pixels/base64 via commandes Tauri ; Base UI, StyleX, TS strict ;
Zustand pour le chrome ; Effect aux frontières I/O. Les noms internes `atlas-*` ne sont pas à renommer en masse.

Tout est local via Portly, tests et builds compris. Ne pas toucher les serveurs d’autres projets.
La passation donne les commandes exactes et les particularités macOS. Après chaque lot, exécuter les
contrôles pertinents ; avant handoff/push : E2E navigateur et natif macOS, oxlint, oxfmt, TypeScript,
React Doctor, tests Rust, rustfmt et Clippy. Les changements partagés doivent conserver les contrats
Linux/Windows ; ne pas prétendre avoir testé ces OS sans une exécution sur leur machine.

Les changements viewport/rendu exigent des **JSON optimisés** avec p50/p95/p99/max, échantillons, durée,
SHA et identité machine. Deux scénarios sont ajoutés au brouillon : `grid-reflow-50k` et
`grid-navigation-50k`. Les seuils des anciens scénarios n’ont pas été changés. Ces nouveaux budgets
sont des plafonds initiaux explicites, pas une permission de détendre les budgets existants.

Conserver les preuves brutes antérieures : `artifacts/validation/u1-macos-final/` et
`artifacts/validation/m1-clean-6bdf9f5-green/`. Nouveaux résultats sous `artifacts/validation/`, sans
secrets, chemins des bibliothèques utilisateur ni pixels des images sources. Une mesure sur un working
tree modifié doit être identifiée comme telle et ne remplace pas la preuve finale sur le commit livré.

## 6. Hors périmètre de cette reprise

Infinity est une troisième vue d’Atlas, distincte du Canvas éditable ; son ajout reste un chantier séparé.
Ne pas ajouter automatiquement wallpaper macOS, fournisseurs externes, refonte de marque, CI hébergée,
fonctions IA de classement ou toute la roadmap de distribution macOS. Garder Quiet Gallery, clair/sombre
et jaune pastel réservé à l’état actif/focus/sélection. Aucune autorisation de push ou publication n’est
ajoutée par ce document.

## 7. Journal de reprise Grok 4.6 — 6 septembre 2026

Machine observée : `local-darwin-25-6-0-arm64-apple-m4-24gb`. Exécution via Portly (`portly temp` /
`portly wait`). Port 1420 = autre projet, non touché. E2E navigateur : `INFINITE_VIEWER_E2E_PORT=15421`.

### D2 + D3 (grille clavier)

Fichiers principaux : `crates/viewport-engine/src/grid.rs`, `grid_view.rs`,
`apps/desktop/src-tauri/src/viewport_host/grid.rs`, `apps/desktop/src/hooks/use-grid-navigation.ts`,
`use-application-shortcuts.ts`, `apps/desktop/src/app.tsx`, `e2e-bridge.ts`.

Commandes : `cargo test --locked -p infinite-viewer-viewport-engine` (33 puis 36 tests) ; Clippy
desktop+bench `-D warnings` ; `npm test` workspaces (desktop 202→204, contrats 37, UI 3, e2e unit 34) ;
E2E navigateur 15421 : 32 tests, 0 échec (session précédente).

Limites restantes : E2E natif macOS (resize, bookmarks, recréation renderer) non relancé ; touches
maintenues / concurrence native non prouvées ; pas d’annonce UI si sélection non résidente.

### D4 (Canvas)

Fichiers : `crates/viewport-engine/src/canvas_pack.rs` (`layout_canvas_items`, `resolve_canvas_drop`,
marge 24) ; `crates/renderer-wgpu/src/lib.rs` (plus de spirale d’or pour le fallback Canvas) ;
`apps/desktop/src-tauri/src/viewport_host/canvas.rs` (dépôt, lasso, pagination catalogue) ;
`apps/desktop/src/stores/canvas-history.ts` ; `viewport-region.tsx` (voisins non résidents conservés,
rectangle de sélection) ; `use-application-shortcuts.ts` (⌘Z / ⇧⌘Z en Canvas hors champs).

Commandes exécutées dans cette session :

- `cargo test --locked -p infinite-viewer-viewport-engine -p infinite-viewer-renderer-wgpu` — **36 + 25
  verts** (dont import occupé, extraction/compactage, multi-move, flow pack, page window Canvas).
- `cargo clippy --locked -p infinite-viewer-desktop -p infinite-viewer-bench --all-targets --features e2e -- -D warnings` — **passé**.
- `npm test --workspaces` — desktop 204, contrats 37, UI 3, e2e unit 34.
- `npx oxlint` et `npx oxfmt --check` — passés après formatage.
- `npm run typecheck` workspaces — passé (desktop après correction d’import `useLibraryStore`).
- React Doctor `--scope changed` : **non obtenu** (installation `npx react-doctor@latest` bloquée ;
  dernier score de passation 77/100, 21 avertissements).
- E2E navigateur et E2E natif **non relancés après D4**.

Limites restantes, donc **D4 n’est pas une recette livrée** :

- Pas de preuve visuelle native A 16–21 s / 25–27 s.
- Glisser dans le vide Canvas = lasso (plus un pan caméra) ; la caméra reste molette / défilement.
- Undo omet une identité dont le rectangle précédent est inconnu (`null`).
- Lot de persistance porté à 4096 ; au-delà, l’écriture échoue encore.
- Le compactage d’origine est un reflow local, pas une physique d’attraction continue.

### D5 (aperçu / Focus / 100 %)

Fichiers : `crates/viewport-engine/src/focus_inspect.rs` (pixels source, zoom 1:1 physique, easing) ;
`crates/viewport-engine/src/lib.rs` (transition caméra interruptible) ; `crates/renderer-wgpu/src/lib.rs`
(Focus conserve le rectangle Grid/Canvas, fondu des voisins, LOD inspect 1280) ;
`apps/desktop/src-tauri/src/viewport_host.rs` (`set_focus_inspect`, plus de refit à chaque scène) ;
`apps/desktop/src/stores/use-ui-store.ts` (`focusSession`, `focusInspect`, `inspectImmersive`) ;
`use-application-shortcuts.ts` (Espace, Entrée avec `return`, Échap 100 % puis aperçu/Focus) ;
`focus-inspect-controls.tsx` (`data-testid` `focus-fit` / `focus-actual-size`).

Commandes :

- `cargo test --locked -p infinite-viewer-viewport-engine -p infinite-viewer-renderer-wgpu` — **41 + 26
  verts**.
- Clippy desktop+bench `-D warnings` — **passé**.
- `npm test --workspaces` — desktop 205, contrats 37, UI 3, e2e unit 34.
- oxlint / oxfmt / typecheck — passés.
- E2E navigateur `INFINITE_VIEWER_E2E_PORT=15421` — **2 specs, 33 tests, 0 échec** (dont Espace /
  Focus / 100 % / Échap sans désélection).
- E2E natif, damier Retina visuel, React Doctor : **non obtenus**.

Limites, donc **D5 n’est pas A6 livré** :

- Le 100 % caméra est prouvé unitairement (1 px source = 1 px physique via `dpi_scale`). La texture
  d’inspect est plafonnée à **1280** (page d’atlas 2048) : ce n’est pas un décodage source tuilé.
- Les autres images s’atténuent pendant la transition Focus ; au repos elles ne sont plus dessinées.
- `prefers-reduced-motion` est transmis dans `ViewportSyncPayload` et coupe la durée à 0.
- Pas de Space plein écran macOS. Le chrome immersif 100 % garde Ajuster / 100 % / Focus pour revenir.

### D6 (recette A1–A12)

Fichiers ajoutés ou ajustés : tests A1/A4/A6/A10/A11 ; `canvasPositionsMatchingCommitGeneration` ;
smoke Canvas pack (plus de spirale) ; rename via `command-rename-selection` ; restart inspector
si le chrome minimal le masque ; Focus next hors snapshot borné (`extendOrderedLocationKeys`,
sélection d’une identité résidente absente du snapshot) ; `viewport_e2e_reset_benchmark` pour
mesurer le p95 Focus idle ; pont E2E `applyCanvasNativeCommit` / `undoCanvas` pour A10
(l’input natif contourne `useViewportInput`, donc l’historique React) ;
`library_e2e_arm_canvas_persist_fail` pour le rollback persist ;
`createGridNavigationQueue` pour A4 (destination demandée = `pendingItemId`, pas l’actif affiché) ;
smoke dépôt A8 sur voisin occupé (voisin séparé à 24, cluster distant inchangé) ;
readback wgpu A1 d’une rangée justifiée portrait/carré/paysage/panorama (pas de pixels via Tauri) ;
smoke pages Grid A3 (PageDown saute le voisin immédiat, End/Home bornent le résultat, PageUp depuis la fin) ;
smoke rangées Grid A3 (ArrowDown depuis la 3ᵉ vignette saute le voisin, ArrowUp restaure la colonne) ;
smoke densité/sidebar A2 (taille des vignettes native, rangée plus courte, sidebar masquée → rangée plus longue, ancre `image-00020.png` conservée) ;
smoke Cmd+A A5 (page résidente 24, catalogue 80, Shift+ArrowRight étend, Cmd+A prend les identités hors page, actif conservé, Comparer désactivé au-delà de 6) ;
smoke classement A5 (Cmd+A 80 → note 3 persistée sur `image-00079.png` et `image-00040.png` hors page ; filtre favoris 4 ; Cmd+A ne reprend pas le catalogue entier).

Commandes :

- `cargo test --locked -p infinite-viewer-viewport-engine --lib` — **45 verts**.
- `cargo test --locked -p infinite-viewer-renderer-wgpu --lib` — **28 verts** (damier A6 + rangée justifiée A1, `tmp_db62fb1e`).
- `npm test --workspace @infinite-viewer/desktop` — **208 verts** (session précédente) puis
  `library-selection` + `use-library-store` **19 verts** (2 cas A3 ajoutés).
- `npm run build:e2e:desktop` puis `INFINITE_VIEWER_E2E_BINARY=… npm run test:e2e:desktop` —
  restart **2/2** ; smoke **22/22** (10k Focus next, filtre classification) + lasso cluster +
  undo/redo Canvas A10 (`tmp_dcadd277`), persist-fail (`tmp_f7dce4d4`), held-keys Grid A4
  (`tmp_51c98487`, 8× `ArrowRight` sur le listbox → `image-00008.png`) et dépôt voisin occupé A8
  (`tmp_9d58d573`, marge 24, distant à 8000) et pages Grid A3 (`tmp_fc5f38cd`, PageDown/Home/End sur
  80 images) et densité/sidebar A2 (`tmp_11fdbf41`, `×1.0` → plus grand, ancre `image-00020.png`,
  rangée justifiée plus courte puis plus longue sans sidebar) et ArrowUp/Down de rangée A3
  (`tmp_bafded3e`, depuis `image-00002.png` le Down saute le voisin, deux Up restaurent la colonne)
  et Cmd+A A5 (`tmp_211822df`, page 24 / total 80, Shift+ArrowRight, identités hors page, Comparer > 6)
  et classement/Cmd+A filtré A5 (`tmp_4ccd1d79`, `tmp_a2e18a5f` : note 3 hors page puis Cmd+A limité aux 4 favoris) ;
  tauri-bridge, theme, viewport-device-recovery,
  viewport-overlay **verts**.
- `npm test --workspace @infinite-viewer/desktop -- src/hooks/grid-navigation-queue.test.ts` — **2 verts** (`tmp_0f0cda29`).
- `bench:smoke` / `bench:ci` — **6/6 verts**, SHA `53938f4`, working tree modifié, machine
  `local-darwin-25-6-0-arm64-apple-m4-24gb`. `grid-reflow-50k` ci p95 **310 µs** / budget 8000.
- `validate:artifact-safety` — passé.
- E2E navigateur `INFINITE_VIEWER_E2E_PORT=15421` — **2 specs, 33 tests, 0 échec** (`tmp_aff14e86`).
- React Doctor : **non obtenu**.

Limites, donc **D6 n’est pas une recette complète** :

- Readback wgpu A6 8×8 à 100 % Retina **vert** et A1 rangée justifiée 4 ratios **vert** (pas de pixels via IPC Tauri). Capture fenêtre Metal et pan 2D absents.
- Held-keys Grid A4 E2E **vert** (`createGridNavigationQueue` ; 8 keydown synthétiques sur le listbox, pas `browser.keys`).
- Pages Grid A3 E2E **vert** (PageDown > voisin +1, End `image-00079.png`, PageUp depuis la fin, Home `image-00000.png`, `tmp_fc5f38cd`).
- ArrowUp/Down de rangée A3 E2E **vert** (`tmp_bafded3e` : depuis `image-00002.png`, ArrowDown saute le voisin immédiat, un second Down avance encore, deux ArrowUp restaurent la colonne).
- Densité/sidebar A2 E2E **vert** (`tmp_11fdbf41` : `zoom-in` augmente `targetHeight`, moins d’items par rangée, masquage sidebar élargit le viewport sans changer la densité, ancre `image-00020.png` toujours visible). Resize de fenêtre native non isolé à part overlay.
- Cmd+A A5 E2E **vert** (`tmp_211822df` : page résidente 24, Cmd+A sélectionne les 80 identités du catalogue natif dont la dernière hors page ; Shift+ArrowRight étend ; l’actif reste `image-00001.png` ; Comparer désactivé au-delà de 6). Classement global + Cmd+A filtré **verts** (`tmp_4ccd1d79`, `tmp_a2e18a5f` : note 3 persistée sur `image-00079.png` / `image-00040.png` ; filtre favoris 4 dont deux hors page ; Cmd+A ne reprend pas les 80). Géométrie et renommage restent bornés aux assets résidents. Premier run `tmp_354a256e` : assertions OK, teardown WebDriver ECONNRESET.
- Undo Canvas A10 E2E **vert** (pont `undoCanvas` = même handler que Cmd+Z ; Meta+Z WebDriver
  intercepté par le menu natif). Persist-fail A10 E2E **vert** (`library_e2e_arm_canvas_persist_fail`,
  rollback UI + catalogue inchangé, `tmp_f7dce4d4`).
- Lasso A7 : E2E natif cluster vs distant **vert** ; pas de capture Metal.
- Dépôt voisin occupé A8 E2E **vert** (incoming chevauche l’hôte, l’hôte recule à la marge 24, distant à 8000 inchangé).
- Restore Canvas A9 E2E **vert** (`tmp_8a66a564` : catalogue SQLite encore chevauchant, affichage séparé, amas distant inchangé).
- Pan/zoom A11 E2E **vert** (`tmp_cde5df78` : caméra seule bouge, aucun `canvasPositionCommit`, rects catalogue inchangés).
- Le budget p95 8,34 ms du smoke 10k n’a pas été assoupli : il s’applique aux frames Focus idle
  après reset, pas à la fenêtre mixte Grid/Canvas 1024 instances.

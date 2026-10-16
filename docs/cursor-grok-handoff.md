# Passation opérationnelle — Infinite Viewer → Grok

> Reprise du bilan et du débogage le 26 septembre 2026 : voir le
> [bilan actuel](audit-viewer-2026-09-26.md). Les consignes et résultats du 19 septembre ci-dessous
> sont conservés comme historique ; ils ne décrivent pas seuls le checkout actuel.

État historique du 19 septembre 2026. La consigne de passer à Grok a été remplacée le 26 septembre
par **« continue sans grok »**. Codex poursuit dans ce checkout ; le bilan actuel ci-dessus est
le point d'entrée. Un accusé de réception Grok a été obtenu avant cette nouvelle consigne, sans
exécution autonome. Aucun commit ni push effectué pendant ce bilan.

## 1. Commencer ici : état réel, pas l’état de l’audit initial

- Reprendre **ce checkout** : `/Volumes/Dev/Code/Image-viewer`. Ne pas recloner ni repartir de HEAD.
- Branche : `codex/macos-theme-u1` ; HEAD observé : `0091fa58ab0a508e0ac30a0a1aee6aed6bbe2c8f`.
- Le travail est **non commité**. HEAD seul ne contient ni les correctifs ni tous les documents.
  Des nouveaux fichiers importants sont encore non suivis. Un patch des fichiers suivis seul les perdrait.
  L’inventaire des fichiers et empreintes est sous
  `artifacts/validation/viewer-polish/v4-native-composition/handoff-worktree.json`.
- Préserver le travail couleur préexistant de Jérôme dans `crates/media-worker/src/codec.rs`,
  `crates/media-worker/src/lib.rs`, `crates/media-worker/src/color_convert.rs` (non suivi).
  Ne pas les réécrire, nettoyer ou inclure accidentellement dans un correctif de clavier.
- Lire `AGENTS.md`, ce document, `docs/viewer-polish-execution.md`, puis
  `docs/plans/2026-09-19-viewer-polish-ai-roadmap.md`. L’audit reste le contexte et les sources,
  **pas** une liste de bugs tous encore ouverts : `docs/audit-viewer-2026-09-19.md`.
- Le choix du profil souris **1 / 2 / 3 est toujours attendu**. Ne pas choisir à la place de Jérôme.
  Conserver le défaut existant tant qu’il n’a pas répondu. Ce choix ne bloque pas V2/V5/V4.
- Aucun modèle Grok ni paramètre de reasoning n’a été activé par ChatGPT. « Grok élevé/modéré »
  ci-dessous décrit l’effort recommandé, pas un réglage API garanti disponible.

**Première séquence recommandée :** vérifier le checkout et les preuves → lire le dernier diagnostic
natif en section 4 → G3 consultation → V4 mesuré → V3 après choix → V6.
Ne pas refaire V1, G1, G2, la migration clavier ou le dispatcher média : ils sont déjà implémentés.

## 2. Ce qui est déjà fait

### V1 — types et infrastructure navigateur : terminé dans ce checkout

- `packages/ui/tsconfig.test.json` sépare les types Node du runtime UI.
- `packages/ui/tsconfig.json`, `packages/ui/package.json`, `package-lock.json` intègrent cette vérification.
- `tests/e2e/browser-e2e-server.mjs` possède le serveur Vite, attend son écoute, transmet le vrai port.
- `tests/e2e/browser-e2e-server.d.mts`, `browser-e2e-server.test.ts` décrivent et testent ce contrat.
- `tests/e2e/scripts/run-browser-e2e.mjs` l’utilise et ferme aussi le serveur si ChromeDriver échoue.
- Port automatique éphémère par défaut ; port explicite occupé = échec, jamais un serveur étranger
  accepté parce qu’il répond HTTP 200. Ne plus imposer 1420 : un autre projet l’occupe sur ce Mac.
- Tests de propriété, port occupé, erreur de démarrage et nettoyage déjà présents.

### V2 — clavier : gros du contrat implémenté, menus natifs à terminer

Fichier central nouveau : `apps/desktop/src/shortcut-registry.ts`.
Il définit actions, libellés, contextes, répétition, bindings par plateforme, alias et liens palette/aide.
Consommateurs :

- `shortcut-bindings.ts` et ses tests ; `hooks/use-application-shortcuts.ts` et ses tests.
- `components/shortcut-help-model.ts`, `components/command-palette-model.ts` et leurs tests.
- `components/preferences-panel.tsx`, `components/command-palette.tsx`.
- `hooks/use-application-command-palette.ts`, `hooks/use-palette-commands.tsx`.
- `app.tsx`, `components/application-deferred-surfaces.tsx`, `stores/use-ui-store.ts` et tests.

Comportements obtenus :

1. Lettres/ponctuations avec `event.key`, compatible AZERTY ; exception physique explicite pour
   la ligne des chiffres de classement. Ne pas revenir globalement à `event.code`.
2. `primary` résolu par OS. Control, Meta, Alt et Shift restent distincts. AltGr, touches mortes,
   composition et saisie gardent la propriété de leurs entrées. F11 normalisé et réservé correctement.
3. Commandes OS protégées et conflits Canvas inclus. Un binding invalide déjà stocké ne s’exécute pas.
4. `shortcutBindingsVersion=2` : migration idempotente, personnalisations valides conservées,
   conflits visibles/désactivés/réparables. Ne jamais « réparer » en réinitialisant toutes les préférences.
5. Ouvrir = ⌘O/Ctrl+O ; ajouter dossier = ⌘⇧O/Ctrl+Shift+O.
6. ⌘F/Ctrl+F ouvre la recherche d’images et lui donne le focus ; ⌘K/Ctrl+K ouvre les commandes.
   Fermer puis rouvrir restaure le bon mode. Ce ne sont pas deux raccourcis synonymes.
7. Favori/rotation non répétables ; zoom/navigation répétables. Alias Commande+/− conservés même
   après personnalisation de +/−. Aide, palette et réglages consomment le registre.
8. E2E navigateur : réparation d’un conflit, persistance puis rechargement ; recherche distincte.

**Restant V2 :** qualification du transport natif de double-clic. G1 (libellés) et G2 (menus natifs)
sont vérifiés dans ce checkout.

### V4 — panne du dispatcher média corrigée

Fichier : `apps/desktop/src-tauri/src/media_worker_host.rs`.
`claim_dispatch_loop` retournait l’ancienne valeur de `AtomicBool::swap(true, AcqRel)` : false au
premier appel. L’appelant `ensure_media_dispatch_loop` quittait alors sans démarrer la boucle.
Résultat reproduit : worker prêt mais aucune texture, aucun résultat collecté, LOD en attente.

Correction minimale : retourner **la négation** du résultat du swap. Le premier appel possède
la boucle ; les suivants ne la démarrent pas. Deux régressions Rust : premier appel puis second,
et 16 appelants concurrents avec exactement un gagnant. Les deux tests ont échoué avant le correctif.
Aucun changement de protocole ni transfert de pixels/base64 par Tauri.

Nouveau `tests/e2e/specs/desktop/preview-presentation.e2e.ts` : ouvrir les exemples via l’UI → Photo →
aperçu résident → détail complet 512×384 de l’image active. Son nom historique contient presentation,
mais son commentaire précise qu’il prouve **résidence GPU et raffinement**, pas les pixels visibles.
`photo-quality.e2e.ts` exige également une vraie image résidente, plus seulement une frame/worker ready.

### G1 — libellés diagnostic via le registre : terminé dans ce checkout

`fixedShortcutDisplayLabel` formate le premier binding fixe du registre avec le formateur existant.
Le journal, le message de prêt, l’aide, la palette, l’intro des préférences et les boutons
Ajuster/100 % l’emploient. Mac `⌥⌘J` / `⌘,` / `⌘0` ; Windows `Ctrl+Alt+J` / `Ctrl+,` / `Ctrl+1`.
Preuves sous `artifacts/validation/viewer-polish/g1/`. Ce n’est pas V2 entier.

### G2 — menus natifs : terminé dans ce checkout

`apps/desktop/src-tauri/src/native_menu.rs` installe le menu Tauri. Le frontend écoute
`native-menu://action` une fois et synchronise disponibilité/accélérateurs. Preuves sous
`artifacts/validation/viewer-polish/g2/`. Le double-clic WebDriver reste rouge.

## 3. Preuves disponibles et portée exacte

Dossiers relatifs au checkout ; les artefacts sont locaux et peuvent être ignorés par Git.
Les préserver lors d’une reprise sur une autre machine, après expurgation. Ne pas publier de médias privés.

| Dossier                                  | Preuve                                                           | Limite                                                   |
| ---------------------------------------- | ---------------------------------------------------------------- | -------------------------------------------------------- |
| `artifacts/audit-2026-09-19/`            | Baseline audit, sources, rouge typecheck initial                 | Historique avant correctifs                              |
| `artifacts/validation/viewer-polish/v1/` | Types, runner, 49 E2E navigateur                                 | V1 uniquement                                            |
| `.../v2/`                                | 5 régressions clavier rouges puis vertes, 51 E2E                 | Premier incrément clavier                                |
| `.../v2-registry/`                       | 53 E2E navigateur, tests npm, migration/aide/palette             | Menus natifs non terminés                                |
| `.../v4-preview/`                        | Dispatcher rouge/vert, Rust, natif GPU, benchmarks avant/après   | Checkout sale ; observation visuelle initiale non isolée |
| `.../v4-native-composition/`             | Recette système avec profil isolé, probes de séquence native     | Voir le dernier état en section 4                        |
| `.../g1/`                                | Libellés diagnostic via registre, 54 E2E navigateur              | G1 uniquement ; menus natifs non faits                   |
| `.../g2/`                                | Menu Tauri, dispatch exclusif, 55 E2E navigateur, snapshot natif | Double-clic WebDriver toujours rouge ; Windows non testé |

Derniers contrôles verts significatifs, **ne pas les étendre à du code futur** :

- Types complets, oxlint, oxfmt, diff check : verts.
- Npm tests V2 : **392 desktop + 46 contrats + 7 UI + 39 infrastructure = 484 exécutions**.
- E2E navigateur : **53/53** (`v4-preview/browser.log`) ; même frontend que V2.
- React Doctor : **81, 0 erreur, 17 avertissements**, scope changed. Trois nouveaux avertissements
  concernent de petites listes du registre, pas la collection d’images. Aucun objectif de score 100.
- Rust desktop défaut : **103 passent, 1 ignoré préexistant** (`rust-tests-after.log`).
- Rust desktop all-features : **104 passent, 1 ignoré préexistant** (`rust-tests-compiled.log`).
  Le test ignoré exige le sidecar Magika préparé ; ce n’est pas un nouveau skip.
- Clippy desktop all-targets/all-features avec `-D warnings` : vert (`v4-preview/clippy.log`).
- Le lot combiné tmp_25cf5343 a atteint 15 minutes après compilation, au démarrage des tests.
  Ce timeout reste conservé. Le job suivant tmp_6a826cf4 exécute les tests compilés et le benchmark,
  sortie 0. Ne pas raconter que le timeout était vert.
- Six benchmarks optimisés passent avant/après, seuils inchangés : input-replay, spatial-query-50k,
  compare-layout-6, grid-reflow-50k, grid-navigation-50k, media-scheduler-100k.
  JSON : `v4-preview/before-release.json`, `after-release.json`, compagnon `run-manifest.json`.
  Ils contiennent SHA, machine, quantiles, maximum, effectif, durée ; **pas une mesure entrée→photon**.
- Native GPU : premier aperçu 160×120, puis 512×384. `full-detail-after.json`, `native-detail.log`.
- Clavier macOS : **6 passent, 1 échoue** sur le double-clic WebDriver (`v2-registry/native-keyboard.log`).
  Le double-clic système réel a été vérifié séparément et fonctionne.

Les champs `evidenceValid` des benchmarks vérifient leur contrat interne ; ils ne rendent pas un
working tree sale éligible à une preuve de release propre. `releaseEvidenceEligible=false` dans
les manifestes est intentionnel. Windows, ICC, Retina, énergie/idle et packaging ne sont pas qualifiés.

**Contrôle de passation final :** tmp_56d82f1f termine avec code 0 : types complets, lint, format et
**53 tests navigateur sur 3 specs verts**, 2 min 43 s pour le navigateur. Journaux `handoff-types.log`,
`handoff-lint.log`, `handoff-format.log`, `handoff-browser.log` dans `v4-native-composition/`.
Les sondes temporaires ont été retirées ; le helper UI conserve seulement les changements V2 requis.
Ce résultat final ne remplace pas les rouges natifs détaillés ci-dessous.

## 4. Diagnostic natif : ne pas confondre produit, sonde et pilote

### 4.1 Surface blanche : observation initiale, puis vraie image en profil isolé

Une première recette Computer Use montrait le viewport blanc alors que le GPU annonçait 512×384.
Deux lancements Portly avaient échoué sur le contrat du profil ; Computer Use avait ouvert le bundle
sans isolation vérifiée. Ce rouge est conservé (`v4-preview/native-visual-observation.json`).

Nouvelle recette maîtrisée : job tmp_c7895697, profil créé **sous le répertoire temporaire système**
avec préfixe **`infinite-viewer-e2e-profile-`**, worker explicite, processus vivant vérifié avant CUA.
Résultat visible dans les captures de fenêtre : horizon et portrait, Photo sombre/clair, trois images
en Grille claire, navigation 1/3→2/3, double-clic Ajuster→100 % immersif→Ajuster, menu de thème fermé
avec retour du focus. `v4-native-composition/native-system-check.json` décrit les preuves.

**Conclusion autorisée : la présentation fonctionne sur ces fixtures dans le lancement isolé.**
La cause de l’ancienne surface blanche n’est pas établie. Ne pas modifier Metal ou la couleur à l’aveugle
pour « corriger » une panne non reproduite. Ne pas supprimer l’ancienne observation non plus.
Les captures sont dans la conversation, pas exportées comme fichiers ; Grok ne doit pas prétendre
les avoir vues s’il n’a accès qu’au dépôt. Refaire la recette pour sa propre qualification visuelle.

### 4.2 Double-clic WebDriver : cause identifiée

`tauri-plugin-wdio-webdriver` 1.4.0, `src/server/handlers/actions.rs`, émet Click après PointerUp,
mais pas DoubleClick. La trace déjà conservée montre deux paires mousedown/mouseup/click,
`detail=0`, aucun `dblclick`. Le geste système fonctionne avec une image réellement décodée.

**Ne pas modifier le viewer pour interpréter deux clicks synthétiques comme un double-clic.**
Ne pas remplacer le test par `dispatchEvent(new MouseEvent('dblclick'))` puis le présenter comme natif.
Options à instruire : correction versionnée du pilote avec régression de transport, ou véritable
transport d’entrée système dans un harness dédié. Une mise à jour de dépendance exige inspection
release notes/contrat, verrouillage, tests. Ne jamais patcher discrètement le cache Cargo local.
Si ce travail dépasse le lot, conserver le rouge et la preuve système séparée, sans annoncer V6 terminé.

### 4.3 Menu de thème : intermittence/ordre non résolu

Le parcours `photo-quality.e2e.ts` a échoué sur `chooseViewerOption('theme-toggle')`, à l’attente
que `viewer-options-menu` disparaisse. Le même parcours passe ensuite isolé (tmp_ebbd6518,
`menu-probe.log`, 1 test, 16,5 s). Le clic système passe aussi. **Ce n’est pas une correction.**

Le pilote `src/platform/executor.rs::click_element` exécute `el.click()` puis `el.focus()` :
ce n’est pas un clic système complet. Cela constitue une piste, pas une cause démontrée.
Hypothèses : double activation ; séquence/focus synthétiques ; popup fermé mais encore monté.
La séquence exacte aperçu puis Photo a été rejouée sous tmp_048d3d41 ; voir le complément terminal
ci-dessous et `menu-sequence-probe.log`. Ne pas réduire le timeout ou ajouter un retry pour verdir.

Pour une nouvelle sonde, relever uniquement : nombre/type d’événements, cible `data-testid`,
`detail`, thème avant/après, attributs ouvert/fermé du menu, élément actif, visibilité de fenêtre.
Pas de médias ni chemins de bibliothèque dans les traces. Retirer toute instrumentation DEBUG.

**Complément terminal de passation :** tmp_048d3d41 termine avec code 1, **0/2 specs réussies**.
La spec aperçu échoue sans détail d’assertion dans le log agrégé ; la spec Photo échoue plus tôt que
le menu, sur `inspector-name` non affiché (`photo-quality.e2e.ts:90`). L’enchaînement ne permet donc
pas de confirmer la cause du menu. La sonde temporaire a été retirée, aucun correctif produit ajouté.
Le JUnit aperçu resté sur disque porte un ancien timestamp et un ancien succès : **il ne décrit pas
ce run**. Se fier au log nommé de ce run, pas à l’existence d’un XML vert. Le log worker correspondant
est vide. Préparer une collecte fiable des erreurs de démarrage/session et un dossier par exécution
avant d’élargir la qualification native. Ne pas annoncer que tout le natif passe.

Le sanitizer lancé par le runner peut réécrire un log encore ouvert et laisser des octets NUL ;
conserver les originaux et noter cette limite de collecte, sans transformer une absence de trace
en absence d’erreur. Les preuves rouges antérieures restent nécessaires.

## 5. Lots prêts pour Grok, ordre et critères de sortie

| Lot                                          | Modèle conseillé / effort                 | Taille          | Dépendance                                        |
| -------------------------------------------- | ----------------------------------------- | --------------- | ------------------------------------------------- |
| Fiabiliser la collecte native du dernier run | Grok élevé                                | S/M             | Aucun ; priorité avant qualification native large |
| G1 consommateurs clavier                     | Grok modéré — **implémenté et vérifié**   | S               | Registre existant                                 |
| G2 menus natifs                              | Grok élevé — **implémenté et vérifié**    | M               | G1, ownership existant                            |
| G3 consultation minimaliste                  | Grok modéré/élevé                         | M               | Peut avancer indépendamment des gestes            |
| G4 mesures et petits coûts                   | Grok élevé                                | M par incrément | Baseline nouvelle par changement                  |
| A1 contrat exact phases/plateformes          | Astra xhigh seulement si arbitrage requis | M               | Choix profil utilisateur                          |
| G5 gestes                                    | Grok élevé                                | L découpé       | Profil choisi, A1 finalisé                        |
| A2 changement scheduler/cache                | Astra xhigh seulement sur preuve          | M/L             | Mesure G4 démontrant le besoin                    |
| G6 qualification                             | Grok élevé                                | L               | Lots concernés, matériel/OS disponibles           |

S/M/L décrivent la portée relative, pas un nombre d’heures promis. G1 et G2 sont vérifiés.
Enchaîner G3. Garder un seul lot de code actif. Astra seulement pour A1/A2.

### G1 — finir les consommateurs simples du clavier (modéré, S) — **vérifié**

Problème : le journal affichait `Ctrl+Alt+J` sur Mac. Comportement final : aide, palette, réglages
et diagnostic annoncent le binding fixe du registre via `fixedShortcutDisplayLabel`, Mac `⌥⌘J`,
Windows `Ctrl+Alt+J`. Pas de second tableau. Le diagnostic n’est pas personnalisable ; une
personnalisation d’une autre touche ne change pas son libellé.

Autres libellés en dur relevés : intro préférences `⌘,`/`Ctrl+,` et boutons Ajuster/100 %
(`primary+0`/`primary+1`) passés au même helper. `docs/windows-handoff-plan.md` reste un document
historique. Aucune modification de caméra.

Preuves `artifacts/validation/viewer-polish/g1/` : tmp_4b21dfc9 tests ciblés 32/32 ; tmp_71e768d0
types/lint/format/diff-check/npm test verts (396 desktop + 46 contrats + 7 UI + 39 infra) ;
tmp_9252851d navigateur **54/54** (3 specs, 1 min 23 s) ; tmp_a9742fd5 React Doctor 81, 0 erreur,
17 avertissements, scope changed vs origin/main. Ce n’est pas V2 entier. Menus natifs = G2.

### G2 — menus natifs et propriété des commandes (élevé, M) — **vérifié**

Problème : aucun menu Tauri n’était installé ; clavier seul. Comportement final : `native_menu.rs`
installe Fichier/Édition/Affichage/Image (plus le menu application macOS). Édition = items
prédéfinis OS (couper/copier/coller/sélectionner/annuler/rétablir). Les commandes applicatives
partagent `beginExclusiveCommand` avec le clavier. ⌘Z n’est pas un accélérateur de « Annuler la
corbeille ». Disponibilité synchronisée depuis le chrome (bibliothèque, sélection, modale, layout),
sans caméra par frame. Accélérateurs issus du registre, y compris personnalisations non conflictuelles.

Preuves `artifacts/validation/viewer-polish/g2/` : tmp_019876f4 types/lint/format/npm test
(408+46+7+39) ; tmp_164986af Clippy desktop `-D warnings` ; tmp_486a1234 navigateur **55/55** ;
tmp_70cf64f4 natif macOS : menu **2/2**, clavier **7 passent, 1 échoue** (double-clic WebDriver,
inchangé). `native-menu.log` contient des NUL du sanitizer ; `native-menu-decoded.log` est lisible.
Windows non testé. Le clic barre de menus n’a pas été exercé par Accessibilité ; le snapshot lit
les vrais `MenuItem` Tauri. Ce n’est pas V2 entier.

### G3 — polish de consultation indépendant des gestes (modéré à élevé, M)

- `components/photo-filmstrip.tsx` affiche des noms, pas des miniatures. Nom visible/accessible :
  **Images voisines**. Conserver les noms internes et `data-testid` existants pour compatibilité.
- Mettre à jour palette (`hooks/use-palette-commands.tsx`), aide et préférences associées.
- Actuellement tous les boutons ont `tabIndex=-1` : prévoir un point d’entrée Tab, déplacement
  interne flèches/Home/End, focus visible, activation clavier et retour au viewport cohérents.
  Choisir et tester une politique de focus distincte de la sélection si nécessaire ; pas de trap.
- `scrollIntoView({behavior:'smooth'})` actuel doit respecter `prefers-reduced-motion` et ses changements.
  Ne pas animer chaque répétition clavier ; pas de défilement involontaire de toute la fenêtre.
- Vocabulaire Photo/Grille cohérent, tokens de focus jaune, densité compacte, texte lisible.
- Tester 1024×700, texte 130 %, clair/sombre, noms longs, clavier seul, réduit/normal.
- De vraies miniatures sont un autre lot avec budget GPU/mémoire, pas des originaux/base64 dans React.

### G4 — mesurer la fluidité, corriger sur preuve (élevé, M par incrément)

- Fichiers : `hooks/use-media-preview-pipeline.ts`, `hooks/media-worker-poll-scheduling.ts`,
  `hooks/use-focus-zoom-percent.ts`, `components/viewport-region.tsx`,
  `stores/library-selection.ts`, `stores/use-library-store.ts`, dispatcher Rust.
- Vérifier l’état actuel avant d’optimiser : `use-library-selection-view.ts` utilise déjà une Map ;
  le risque `includes` quadratique de l’audit vise d’autres boucles, pas tous les accès sélection.
- Tracer : entrée → sélection → demande → cache/décodage → upload → présentation → détail actif.
- Mesurer idle bibliothèque **non vide**, masquage/minimisation, cache froid/chaud, rafale et inversion,
  sélection 50k. Compter le groupe Tauri/WebView/worker, pas seulement un thread CPU Rust.
- Cadences observées 250/350/120 ms : ce ne sont pas des latences mesurées à additionner.
  La boucle dispatcher fonctionne maintenant ; réévaluer ses réveils réels.
- Conserver ordre de sélection, priorité actif, annulation obsolète et limites uploads/mémoire.
  Ne pas paralléliser tous les await du scheduler : ils peuvent porter une priorité/backpressure.
- Avant/après optimisés, budgets inchangés, JSON complet ; aucun gain annoncé sans mesure adéquate.
- Revenir à un arbitrage architectural seulement si la mesure impose un changement d’ownership,
  cache, admission/annulation ou modèle de rendu. Pas de refonte préventive.

### G5 — gestes après décision de Jérôme (élevé, L découpé)

Les trois options détaillées sont dans la roadmap :

| Profil              | Molette verticale souris en Photo | Commande + molette | Usage               |
| ------------------- | --------------------------------- | ------------------ | ------------------- |
| 1 Photo, recommandé | Zoom sous le pointeur             | Zoom               | Consultation/détail |
| 2 Atelier           | Pan si image agrandie             | Zoom               | Grandes images      |
| 3 Tri rapide        | Précédente/suivante               | Zoom               | Parcours de série   |

Trackpad commun : deux doigts pan, pincement zoom ; panneaux/grille conservent leur scroll.
Aucun profil n’est encore adopté. L’option **Auto/Souris/Trackpad existe déjà** comme `PointerWheelMode`
dans `hooks/use-viewport-input.ts` : l’étendre proprement, ne pas créer une préférence concurrente.
Le profil comportemental et le type de périphérique sont deux axes différents.

Le code actuel `classifyWheelGesture` classe chaque événement par amplitude/unité et `ctrlKey`.
Il ne prouve pas l’identité matérielle. `handleGestureStart/Change/End` gère déjà le pinch WebKit ;
le filtrage wheel+Ctrl ne vaut que pendant `gestureActive`. Windows traite ses messages dans
`apps/desktop/src-tauri/src/windows_viewport_overlay.rs` avec ses tests de wheel.

Contrat difficile à respecter, avant de coder :

1. Normaliser unités, sens, modificateurs et ancre CSS à la frontière plateforme. Caméra,
   bornes, animation, picking, culling et LOD restent en Rust.
2. Une intention reste stable durant un geste et son inertie ; presser une touche en cours de pan
   ne doit pas transformer la fin inertielle en zoom/navigation. Annuler sur perte de focus/modale.
3. Ne pas inventer de phase inertielle que l’API ne donne pas. Documenter le fallback sans phases,
   sa temporisation et ses vecteurs de test ; un délai magique non mesuré n’est pas un contrat natif.
4. Dédupliquer les deux canaux pinch/wheel d’un même geste ; ne pas bloquer une vraie molette ensuite.
5. Le panneau sous le pointeur possède le scroll ; le drag consommé n’ouvre pas une image au relâché.
6. Profil 3 : pas de queue infinie de changements ; inversion immédiatement responsive ; horizontal
   = déplacement, jamais navigation de série ; aucun bouclage implicite.
7. Partager des vecteurs de conformité TypeScript/Rust si les adaptateurs ne peuvent partager le code.
   Tester souris crantée, libre/Magic Mouse, trackpad, pixels/lignes/pages, Ctrl/Meta, début/fin/cancel,
   focus, modale, zoom min/max, ancre, reprise. Les heuristiques ne remplacent pas la recette physique.

**A1 reste à finaliser après le choix** : valeurs de temporisation, stratégie exacte des phases et
mappage des plateformes. Ce document n’invente pas une qualification absente pour faciliter le handoff.
Grok peut avancer sur les lots indépendants ; solliciter Astra seulement pour une décision précise
avec trace/repro, pas pour approuver chaque composant.

### G6 — vérité d’image et qualification (élevé, L)

- Distinguer résolution source, aperçu résident et pixels affichés. 100 % est un cadrage, pas une
  promesse de détail source si seul un aperçu réduit/RAW embarqué existe.
- Ne pas annoncer développement RAW complet ; préserver le travail couleur de Jérôme jusqu’à
  recette native ICC appropriée. Tuilage >4096 et comparaison synchronisée sont hors de ce polish.
- Parcours : ouvrir → voir une image → voir net → zoomer → parcourir → retrouver le contexte.
- Reprise worker, perte GPU, fermeture/réouverture, installation et ouverture depuis le système.
- VoiceOver macOS, NVDA Windows ; machine Windows nécessaire pour la qualification Windows.
- Une capture WebView noire/blanche ne qualifie pas Metal. Une sonde GPU ne prouve pas la composition.
- Sortie : preuves par OS réellement exécuté, état source associé, défauts restants déclarés.

## 6. Commandes reproductibles

Toutes les commandes de build/test/format et les serveurs passent par **Portly**. Commencer par
`portly status`. Ne pas arrêter les nombreux projets voisins ni adopter leur port. Exemples depuis
le checkout ; chaque commande ci-dessous est le contenu d’un job, pas un lancement en arrière-plan.

```sh
job_id="$(portly temp 'export PATH=/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin:$PATH; npm run typecheck && npm run lint && npm run format:check && npm test' --name viewer-grok-quality --path /Volumes/Dev/Code/Image-viewer --timeout 30m)"
portly wait "$job_id"
```

Autres contenus de jobs à lancer séparément selon le lot :

```sh
npm run react:doctor
npm run test:e2e:browser
npm run build:e2e:desktop
INFINITE_VIEWER_E2E_BINARY=target/debug/infinite-viewer npm run test:desktop --workspace @infinite-viewer/e2e -- --spec specs/desktop/preview-presentation.e2e.ts --spec specs/desktop/photo-quality.e2e.ts
INFINITE_VIEWER_E2E_BINARY=target/debug/infinite-viewer npm run test:desktop --workspace @infinite-viewer/e2e -- --spec specs/desktop/keyboard-ownership.e2e.ts
cargo fmt --all -- --check
cargo clippy --locked -p infinite-viewer-desktop --all-targets --all-features -- -D warnings
cargo test --locked -p infinite-viewer-desktop --lib --all-features
INFINITE_VIEWER_BENCH_MACHINE=local-darwin-25-6-0-arm64-apple-m4-24gb cargo run --locked -p infinite-viewer-bench --release -- --profile smoke --gate --output artifacts/validation/viewer-polish/NOUVEAU-LOT/release.json
npm run sanitize:artifacts
npm run validate:artifact-safety
git diff --check
```

- Réutiliser l’alias machine ci-dessus seulement sur **ce Mac** ; ailleurs renseigner l’identité réelle.
- Créer le dossier d’artefacts avant la commande. Garder rouge/vert dans des noms distincts.
- `test:e2e:desktop` racine lance d’abord la suite restart ; pour diagnostic ciblé utiliser le script
  du workspace comme ci-dessus. Le runner prépare bundle/profil/port et nettoie ; préférer ce chemin.
- Un seul producteur Cargo debug à la fois et pas d’app utilisant le binaire pendant son remplacement.
- Accorder 30 min aux grosses compilations ; un `portly wait` qui rend une session vivante doit être
  repollé, pas relancé. Un timeout du job terminal reste un échec explicite.
- Ne pas lancer le sanitizer pendant qu’un autre job écrit les mêmes logs : il réécrit les fichiers.
- Pour la recette manuelle, lancer le **chemin absolu** du binaire du bundle avec profil valide et worker,
  dans un job Portly, vérifier qu’il reste actif avant de s’attacher à l’UI. Computer Use peut relancer
  implicitement une app arrêtée : ce n’est pas une preuve que les variables de profil ont été reprises.
- Le cleanup `stopMacosE2eAppProcesses` identifie le chemin absolu exact. Un lancement relatif doit
  être arrêté avec son ID Portly. Ne pas utiliser `pkill` global, ni mélanger des fenêtres de test.

## 7. Invariants et pièges à éviter

- Architecture : React = chrome ; Rust = caméra/culling/picking/LOD/animation. Pas de caméra par frame
  dans IPC ; pas de pixels/base64 en commandes Tauri ; worker processus séparé ; core indépendant de Tauri.
- Frontend : TS strict, kebab-case, Base UI, StyleX, Zustand chrome, Effect aux frontières I/O.
- Design Quiet Gallery : image prioritaire, compact, neutres clair/sombre ; jaune pour actif/focus/sélection.
  Pas de gradient décoratif, glassmorphism ou accent violet ; aucune multiplication de réglages esthétiques.
- Ne pas renommer aveuglément `atlas-*` : codename transitoire et atlas de textures sont différents.
- `data-testid` stables = contrats publics ; pas de tests sur classes StyleX générées.
- Chaque bug : régression au plus bas niveau utile, rouge observé, correction, vert. Un retry ne rend
  pas un test instable acceptable. Distinguer harness, pilote, produit et environnement.
- E2E navigateur avant passation/push ; natif local pour OS affectés par fenêtre/WebView/IPC/plateforme.
- Benchmarks release avant/après pour viewport/cache/scheduler/rendu, quantiles/effectifs/durée/SHA/machine.
  Aucun assouplissement de budget. `docs/performance-budgets.md`, `benchmarks/budgets.json` font foi.
- Rustfmt possède le format Rust ; Clippy/rustc les lints. Pas de suppression globale pour un module.
- Tout est local : pas de GitHub Actions, Dependabot, hosted CI ni publication automatique.
- Artefacts sous `artifacts/`, expurgés, sans secrets, chemins de bibliothèques privées ni images source privées.
- Pas de commit/push implicite ; pas de reset/stash destructif du checkout pour rendre les gates verts.

## 8. Format attendu du retour de Grok

Pour chaque lot : problème précis → comportement final → fichiers concernés → tests exécutés et codes
réels → preuves → limites → lot suivant. Une étape est « implémentée » puis « vérifiée » avec sa portée,
pas « terminée » parce que le code compile. Mettre à jour le journal et ce handoff sans effacer les rouges.
En cas d’arbitrage : fournir attendu/observé, reproduction minimale, hypothèses éliminées, diff proposé,
mesures brutes, décision unique demandée. Ne pas demander une revue Astra générale à chaque petit lot.

## 9. Prompt de reprise à copier

> Reprends le checkout existant /Volumes/Dev/Code/Image-viewer. Lis AGENTS.md puis
> docs/cursor-grok-handoff.md intégralement et docs/viewer-polish-execution.md. Jérôme demande une
> reprise Grok rapide : V1, le registre/migration clavier V2 et le dispatcher média sont déjà modifiés
> et testés dans le working tree, non commités. Préserve tous ces fichiers, y compris non suivis, et
> les trois fichiers couleur préexistants de crates/media-worker. Vérifie git status/HEAD et le dernier
> complément natif du handoff. Ne refais pas V1. Commence G1 (libellés diagnostic via registre), puis
> G2/G3 selon ce document, un lot à la fois. Le profil molette 1/2/3 n’est pas choisi : ne change pas
> le défaut. Les résultats WebDriver et gestes système sont distincts ; ne masque pas les rouges par
> mocks ou retries. Utilise Portly pour tout test/build/serveur, les gates locales et les preuves
> optimisées requises. Aucun commit, push, CI distante ou publication. Astra uniquement pour les
> arbitrages A1/A2 réellement difficiles, avec reproduction et décision bornée. Consigne les preuves,
> limites et prochain lot, et poursuis les tâches indépendantes sans multiplier les demandes d’accord.

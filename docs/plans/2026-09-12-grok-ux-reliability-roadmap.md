# Roadmap Grok — fiabilité et qualité UX d'Infinite Viewer

Date : 12 septembre 2026. Point d'entrée : [passation Grok](../cursor-grok-handoff.md).
Cette roadmap traduit le bilan Impeccable du même jour en lots exécutables. Elle prime sur l'ordre D2–D5
de la passation du 6 septembre. Elle complète le plan Photo du 8 septembre et la roadmap Q0–Q5 du 10 ;
elle n'autorise pas à relancer une refonte de thème, la capture, le cloud, l'IA ou le tuilage source.

## Résultat attendu

Conserver Quiet Gallery : image dominante, densité desktop compacte, surfaces neutres, clair/sombre,
jaune pastel pour activité, focus et sélection. L'amélioration doit être visible dans les gestes :
ouvrir une image nette, naviguer, retrouver son contexte, comprendre un échec, utiliser le clavier.

La base étudiée obtient 23/40 en UX et 13/20 en intégrité technique sur le périmètre du chrome.
Le détecteur Impeccable ne remonte rien, mais neuf constats manuels existent. Ces scores ne valident
pas le renderer natif. Preuves : `artifacts/audit-2026-09-12/` ; état après préparation de cette passation :
`artifacts/handoff-grok-2026-09-12/`. Les artefacts sont locaux et ignorés par Git : conserver ce checkout.

## Ordre de travail

| Lot                                   | État                                                                                 | Dépendance | Taille  | Livrable observable                                                                    |
| ------------------------------------- | ------------------------------------------------------------------------------------ | ---------- | ------- | -------------------------------------------------------------------------------------- |
| G0 — propriété du clavier             | Conservé ; 19 unitaires (18 G0 + Échap chrome) ; E2E natifs 3/3                      | —          | Réalisé | Recadrage prioritaire, personnalisation exécutée, éditeurs protégés.                   |
| G1 — tests et runtime cohérents       | Codé et validé (navigateur + redémarrage natif macOS)                                | G0         | M       | Prévisualisation sans erreur Tauri ; persistance vérifiée après réouverture explicite. |
| G2 — modales et contraste             | Codé et validé en E2E navigateur ; natif G2 non reconstruit                          | G1         | S       | Aucun focus derrière les préférences ; résultats actifs lisibles dans les thèmes.      |
| G3 — états utiles toujours visibles   | Codé et validé en E2E navigateur ; natif G3 non reconstruit                          | G1         | M       | Progression, annulation et récupération accessibles en profil Minimal.                 |
| G4 — palette et registre de commandes | Codé et validé en E2E navigateur ; natif G4 non reconstruit                          | G2         | M       | Chercher → flèches → Entrée ; disponibilité et raccourcis cohérents partout.           |
| G5 — états vides et vocabulaire       | Codé et validé en E2E navigateur                                                     | G3, G4     | S       | Aucun résultat expliqué ; mêmes noms pour les mêmes intentions.                        |
| G6 — dette des contrôles qualité      | Codé et validé (lint/Clippy/types/tests) ; rustdoc vert ; audits explicites          | G1–G5      | M/L     | Lint et Clippy stricts verts, avertissements React Doctor triés avec preuves.          |
| G7 — qualification du parcours Photo  | Qualifié avec limites ; Q0–Q5 présents ; netteté Retina non prouvée visuellement     | G6         | L       | Ajuster net sur Retina, navigation et cache vérifiés en natif.                         |
| G8 — revue finale et passation        | Revue faite ; sortie de chantier incomplète (netteté Retina, overlay cache, Windows) | G7         | M       | Preuves complètes, limites explicites, aucun échec dissimulé.                          |

Faire un lot à la fois. Un statut « codé » ne signifie pas « validé ». Pour chaque lot : reproduction
rouge, correction ciblée, tests adjacents, E2E approprié, journal expurgé, mise à jour de cette table.
Ne pas créer d'agents parallèles, de tâches distantes ou de publication sans instruction correspondante.

## G0 — socle clavier déjà préparé

**Cause :** le listbox React interceptait Entrée avant le listener global ; celui-ci possédait en plus
un retour anticipé qui rendait `onApplyCrop` inaccessible. Les branches rotation/navigation rejetaient
les modificateurs avant de comparer les raccourcis pourtant enregistrés. Échap était traité avant
les protections des éditeurs et pouvait annuler un recadrage depuis une saisie ou la palette.

**Code :**

- `apps/desktop/src/hooks/use-application-shortcuts.ts` : priorité palette/éditeurs avant Échap ;
  application du recadrage au premier Entrée simple, répétition ignorée ; comparaison des raccourcis
  complets avant le rejet des modificateurs de navigation fixe ; branches Photo/Comparaison communes.
- `apps/desktop/src/components/viewport-region.tsx` : suppression du traitement local d'Entrée.
  Le listener applicatif possède désormais le clavier ; clic et double-clic conservent leur chemin.
- `apps/desktop/src/hooks/use-application-shortcuts.test.ts` : 18 cas sur le vrai listener, dont
  modificateurs Ctrl/Meta/Alt, saisie, ancêtre éditable avec enfant non éditable, élément actif,
  composedPath, IME, événement déjà consommé, menu, palette, préférences, renommage et répétition.
- `tests/e2e/keyboard-ownership-support.ts` et les specs `browser/keyboard-ownership.e2e.ts`,
  `desktop/keyboard-ownership.e2e.ts` : même contrat exercé par les deux WebViews.

**Preuve rouge :** 11 échecs / 18 avant correction, puis 18/18 après correction. Le harness unitaire
substitue uniquement les hooks React et les descripteurs DOM ; les E2E couvrent la propagation réelle.

**Ne pas réintroduire :** un `onKeyDown` Entrée sur le listbox, un listener en capture pour contourner
un composant, un test limité au seul `event.target`, ni l'interdiction générale des modificateurs avant
`shortcutMatches`. Les raccourcis précédent/suivant personnalisables concernent Photo/Comparaison ;
la grille conserve sa navigation spatiale, ses extensions de sélection et ses bornes.

**Reste pour G4 :** validation des collisions avec les commandes fixes, cohérence des libellés de
raccourcis dans la palette, distinction Ctrl/Meta si le modèle de personnalisation évolue. G0 conserve
le contrat existant `primary` partagé entre plateformes. Il ne constitue pas un registre universel.

## G1 — rendre les preuves de validation fiables

### Souscription au runtime

`apps/desktop/src/hooks/use-viewer-session.ts:53` appelle `listen` sans garde native. Dans un navigateur,
cela produit `transformCallback` sur `undefined`. La suite shell utilise aussi des attentes héritées
d'un chargement initial qui n'existe plus.

1. Reproduire le montage hors Tauri : aucune souscription native et aucun rejet non géré.
2. Mettre la frontière native dans le service ou un adaptateur explicite, cohérent avec les autres
   services. Ne pas simuler `__TAURI_INTERNALS__` pour faire croire au navigateur qu'il est natif.
3. Couvrir désabonnement asynchrone après démontage, absence d'application d'un événement tardif,
   échec de souscription et montage/démontage répété en développement.
4. Charger explicitement les fixtures des E2E qui nécessitent une bibliothèque. Activer explicitement
   le profil ou le panneau qu'un test attend ; ne pas modifier les valeurs par défaut pour satisfaire
   un ancien test.
5. Conserver l'exigence d'absence d'erreurs console. Le reporter peut afficher une assertion passante
   alors que le hook `afterTest` signale une erreur : vérifier le code de sortie et les journaux.

### Persistance au redémarrage

`tests/e2e/specs/desktop/restart-persistence.e2e.ts:210` attend une réouverture automatique, contraire
à `use-last-library-restore.ts` et à son test. Conserver l'accueil sans rescan automatique. Après
redémarrage, ouvrir explicitement le dossier récent, puis comparer exactement note, classement,
rotation, recadrage et identité du nouveau processus. Ne pas supprimer ces assertions de persistance.

**Acceptation :** accueil vide sans appel de reopen/scan ; fixture chargée explicitement quand requise ;
aucune erreur `transformCallback` ; souscription nettoyée ; métadonnées identiques après réouverture.
Les nouveaux E2E clavier doivent passer sans erreur console sur navigateur et macOS.

**Journal G1 (12 septembre 2026, Grok) :** `listen` a quitté le hook pour `subscribeViewerSession` (garde
`hasTauriRuntime`, comme les autres services). `attachViewerSessionListener` ignore les événements tardifs,
désabonne si la promesse arrive après démontage, et signale un échec seulement à un owner encore monté.
Les E2E shell activent explicitement le chrome Balanced et isolent `localStorage`. Le redémarrage natif
ouvre le récent après un accueil vide. Échap depuis un bouton chrome quitte encore Focus/Compare ; les
éditeurs et la palette restent propriétaires. Q5, dépendances et G0 conservés.

Preuves : `artifacts/validation/grok/g1/` (unitaires 6/6 puis 26/26 ; E2E navigateur 18 rouges hérités,
puis 3 fichiers verts sans `transformCallback` ; clavier natif 3/3 ; redémarrage seed+verify verts).
Windows non exécuté.

## G2 — focus des préférences et contraste actif

**Fichiers :** `components/preferences-panel.tsx`, `components/command-palette.tsx`,
`packages/ui/src/tokens.stylex.ts`, specs de thème/accessibilité.

- Corriger `Dialog.Popup initialFocus={false}` avec les primitives Base UI existantes. À l'ouverture,
  donner un focus utile au dialogue ; rendre le fond inerte ; restaurer le focus au déclencheur.
- Test : ouvrir → Tab/Entrée ; le menu `viewer-options-menu` derrière le dialogue ne peut pas s'ouvrir.
  Tester aussi Shift+Tab, Échap, fermeture, réouverture et texte 130 % à 1024 × 700.
- Corriger le texte secondaire d'un résultat actif. Valeur observée : `#6c6b64` sur `#e0e0d9`, 11 px,
  ratio 4,034:1 ; variante claire Shadcn calculée à 3,728:1. Le seuil applicable est 4,5:1.
- Mesurer état normal, survol, focus et sélection pour les deux variantes en clair/sombre. Ne pas
  assombrir arbitrairement toutes les surfaces et ne pas agrandir tous les contrôles à 44 px sur desktop.

**Acceptation :** aucun focus/activation derrière la modale, retour au bon déclencheur, petit texte actif
au-dessus du seuil, aucune régression visuelle des autres thèmes. Aucun nouveau système de design.

**Journal G2 :** `Dialog.Popup` des préférences n’utilise plus `initialFocus={false}` ; le premier focus
va à l’onglet Apparence, Échap et Fermer rendent le déclencheur. `textMuted` clair macOS `#5c5b54`,
Shadcn sombre `#b0b0ba`, Shadcn clair `#52525b` — petit texte ≥ 4,5:1 sur chrome et `surfaceSelected`.
Le sombre macOS était déjà au-dessus du seuil. E2E thème : 5/5. Natif G2 non reconstruit après G1.

Preuves : `artifacts/validation/grok/g2/`.

## G3 — visibilité de l'état indépendamment des diagnostics

**Fichiers :** `components/application-status-bar.tsx`, `app.tsx`, composants d'état proches du viewport
ou du dossier, bindings de store ; pas de transfert du renderer dans React.

Aujourd'hui `statusBarVisible=false` cache aussi scan/Annuler, erreurs de bibliothèque/navigation et
Réessayer. Concevoir une zone contextuelle compacte pour les états dont l'utilisateur a besoin. Les
mesures CPU/worker/renderer restent dans les diagnostics optionnels.

**Contrat :** progression pendant le scan ; Annuler disponible ; erreur persistante compréhensible ;
une action de récupération ; disparition seulement quand l'état est résolu ou explicitement fermé.
Ne pas empiler des toasts qui expirent avant lecture. Associer une annonce accessible non répétée à
chaque transition utile, sans annoncer chaque frame ou chaque image traitée.

**Tests :** profil Minimal puis Image seule ; scan long et annulation ; dossier inaccessible ; erreur
de navigation ; aperçu relançable ; succès après erreur ; ouverture des préférences pendant un scan.
Une erreur doit rester compréhensible sans activer la barre d'état.

**Journal G3 :** bandeau `atlas-context-status` indépendant de `statusBarVisible`. Scan + Annuler, résumé
d’indexation, erreurs bibliothèque/navigation et preview + Réessayer restent accessibles en Minimal.
Les mesures CPU/worker/renderer restent dans la barre optionnelle. L’annonce live ne répète pas chaque
image traitée. E2E shell 32/32, dont le résumé visible sans barre d’état. Scan long natif, dossier
inaccessible et Image seule non rejoués en WebView native après G3.

Preuves : `artifacts/validation/grok/g3/`.

## G4 — palette utilisable et commandes cohérentes

**Fichiers :** `components/command-palette.tsx`, `hooks/use-palette-commands.tsx`,
`shortcut-bindings.ts`, `preferences-panel.tsx`, tests de clavier et disponibilités.

- Modèle accessible de recherche avec résultat actif : Haut/Bas, Entrée, Échap, annonce de l'actif,
  maintien dans la zone visible et absence de résultat gérée. Base UI avant un mécanisme artisanal.
- Navigation cohérente entre commandes et images ; ne pas voler l'IME ni les touches d'un éditeur.
- Sans requête : 3–4 actions pertinentes ou récentes. Avec requête : groupes sémantiques visibles.
  Mettre les diagnostics dans un groupe avancé. Conserver toutes les fonctions accessibles.
- Même disponibilité dans palette, menus et barre : aucune rotation/retouche/Photo active sans cible.
- Utiliser les raccourcis enregistrés pour les libellés. Valider les collisions avec sélectionner tout,
  undo/redo Canvas, comparaison, aperçu Espace, classements numériques et raccourcis système réservés.
  Définir la portée d'une collision : globale, viewport, Photo/Comparaison ou édition. Ne pas interdire
  toutes les combinaisons pour éviter de modéliser les propriétaires.

**Acceptation :** rechercher une commande et l'exécuter sans souris ; changement d'un raccourci visible
et exécuté partout ; ancienne touche libérée ; erreur de collision explicite ; aucune commande muette.
Les tests G0 doivent rester verts. Tester les combinaisons physiques sur macOS et Windows.

**Journal G4 :** palette en Autocomplete Base UI inline (Haut/Bas/Entrée, annonce de l’actif, groupes).
Sans requête : 4 suggestions contextuelles, diagnostics hors liste. Avec requête : groupes sémantiques,
« Avancé » pour journal et worker. Rotation/Focus/recadrage désactivés sans cible, comme la barre.
Libellés de raccourcis issus des bindings enregistrés. Collisions : globales, viewport, Photo/Comparaison
ou canvas — `primary+z` canvas n’interdit pas une rotation Photo. G0 3/3 navigateur. Combinaisons
physiques Windows non testées ; binaire natif non reconstruit après G4.

Preuves : `artifacts/validation/grok/g4/` (unitaires 4 rouges puis 32 ciblés / 291 desktop ; E2E
navigateur 6 rouges par boucle `onItemHighlighted`, puis 3 fichiers verts, shell 34/34).

## G5 — états vides et langage

**Fichiers :** `components/viewport-region.tsx`, `app.tsx`, `stores/use-library-store.ts`, préférences,
palette et boutons de disposition.

- Distinguer première ouverture, dossier vide, collection vide et aucun résultat de filtre/recherche.
  Utiliser le contexte de bibliothèque et les filtres, pas seulement `total === 0`.
- Aucun résultat : expliquer le filtre actif et proposer Effacer les filtres. Ne pas suggérer de
  réimporter les mêmes images. Conserver recherche/tri et accès aux récents.
- Employer Photo, Grille, Comparaison pour les intentions existantes. Réserver Moodboard à un document
  réellement disponible. Clarifier séparément la position des commandes fixes/flottantes.
- Remplacer Shadcn/chrome/rail/worker dans les surfaces usuelles par des effets ou des tâches lisibles.
  Conserver les identifiants internes ; `atlas` peut légitimement désigner une texture.

**Acceptation :** chaque état vide offre la bonne action suivante ; aucune confusion entre Canvas
comme disposition et Infinite Canvas comme présentation de l'interface ; aucune nouvelle décoration.

**Journal G5 :** `resolveEmptyViewportKind` distingue accueil, dossier vide, collection vide et
aucun résultat de filtre. L’état filtré explique le filtre et propose Effacer les filtres, sans
réimport. Photo remplace Focus dans les libellés ; Grille/Comparaison inchangés ; Canvas reste la
disposition, Infinite Canvas la présentation. « Lecture nette » remplace Shadcn ; « décodage des
aperçus » remplace worker média. Moodboard non exposé. E2E shell 35/35. Collection vide non rejouée
en E2E (couverte unitairement).

Preuves : `artifacts/validation/grok/g5/`.

## G6 — traiter les contrôles qualité sans casser la synchronisation

Lire les journaux de la passation : 45 diagnostics Oxlint dans l'audit initial, Clippy strict avec
17 diagnostics distincts, React Doctor avec 28 avertissements. Recompter après chaque lot ; les
diagnostics d'un outil ne sont pas automatiquement des bugs utilisateur.

- Hooks React : analyser refs pendant le rendu, ajustements d'état dans les effets et dépendances
  dites supplémentaires. Une dépendance de révision peut être un signal d'invalidation volontaire.
  Ne jamais la supprimer seulement pour satisfaire le lint : tester changement de dossier/sélection,
  réponse tardive et annulation des aperçus.
- Complexité : extraire des responsabilités ou transitions cohérentes. Ne pas fragmenter en composants
  artificiels et ne pas déplacer caméra, LOD ou animation dans React.
- Rust : `canvas_pack.rs`, `focus_inspect.rs`, `preview_cache.rs` et `src-tauri/src/lib.rs` dans le journal.
  Utiliser `Result` dans les tests faillibles, éliminer clones inutiles et conversions ambiguës.
  Pour les floats copiés exactement, conserver l'intention d'égalité ; ne pas ajouter une tolérance
  arbitraire pour faire disparaître une erreur.
- Rustdoc E0463 : reproduire après build terminé, avec un seul producteur d'artefacts debug. Diagnostiquer
  les métadonnées/dépendances de la crate native. Ne pas désactiver doctest ni lancer un nettoyage
  global destructif comme premier réflexe.
- `cargo audit` : vérifier si le doublon amont `RUSTSEC-2026-0244` est résolu. Ne pas modifier à la main
  la base pour obtenir un résultat vert. L'échec de chargement reste indisponible, pas « aucune faille ».
- npm : trois alertes faibles de la chaîne de test mocha/diff dans l'audit ; pas de `audit fix --force`.
  Aucun nouveau bump de dépendance n'est requis pour commencer les corrections UX.

**Acceptation :** formatage, lint, types, tests, Clippy et preuves de dépendances au statut explicite ;
aucune règle globale désactivée, aucun budget desserré. Régression ciblée pour chaque correction réelle.

**Journal G6 (12 septembre 2026, Grok) :** Oxlint 75 → 0 sans règle globale. Contrôleurs paresseux en
`useState(() => new Controller())` ; état d’erreur/brouillon/recherche/collections dérivé de la clé
active plutôt que réinitialisé dans un effet ; `catalogRevision` et identités de bibliothèque conservés
comme signaux d’invalidation (commentaires locaux). Clippy : `Result` à la place de `expect` dans les
tests Canvas, clone superflu retiré, égalité flottante exacte conservée, `map_or`, `Duration::from_mins`,
commande Tauri de budget autorisée comme les autres. Rustdoc vert après un build debug terminé (pas
E0463). `cargo audit` échoue toujours au chargement de la base (`RUSTSEC-2026-0244` dupliqué amont) :
indisponible, pas « aucune faille ». npm : 0 haute/critique ; 3 faibles mocha/diff, pas de
`audit fix --force`. React Doctor changed-scope : 13 avertissements triés (8 complexités chrome non
éclatées, sondes native légitimes, sélections petites). Desktop 300/300. E2E non rejoué : aucun geste
utilisateur changé hors retrait de `role="status"` sur la bannière (l’`output` interne annonce encore).
Natif G2–G5 non reconstruit. Windows non exécuté.

Preuves : `artifacts/validation/grok/g6/`.

## G7 — qualifier Photo avant d'ajouter des fonctions

Reprendre [la roadmap Q0–Q5](2026-09-10-photo-quality-roadmap.md) en inspectant d'abord le code actuel.
Q0 est déjà livré ; plusieurs parties Q1–Q5 existent, dont des changements Q5 non commités. Ne pas
recommencer un lot sur la seule base de sa date ou d'une case ancienne.

- Ajuster Retina : demande dimensionnée aux pixels physiques, 160 avant palier écran, limites 4096
  honnêtes ; pas de préchargement 4096 des voisins ; budgets upload inchangés.
- Première image : vérifier l'aperçu embarqué et le fallback selon les fixtures, sans pixels/base64 IPC.
- Navigation : bornes, wrap désactivé par défaut, keep-view explicite, compteur, changements rapides
  et réponses obsolètes. Retour au dossier avec sélection, tri, recherche et position conservés.
- Accueil : récents, aucune grande racine rescannée sans action.
- Cache/NAS : budget persisté/réinitialisable, LRU, volume réseau sans écriture de preview, tests OS.
  Préserver `volume_locality.rs` déjà présent ; son branchement Windows demande une vérification locale.

**Acceptation :** preuves visuelles du vrai rendu natif en clair/sombre, souris et trackpad ; reports
optimisés conformes ; pas seulement une capture du WebView qui omet Metal. Le benchmark smoke CPU ne
prouve ni le temps jusqu'à l'image nette ni la fluidité GPU. Ne commencer ni tuilage >4096, ni G/B
multi-sources/moodboards tant que cette porte n'est pas satisfaite.

**Journal G7 (13 septembre 2026, Grok) :** inspection du code, pas un nouveau lot Q. Q0–Q5 sont
présents : LOD Fit Retina 2944 (pas 4096) puis 160 avant palier, voisins 160+640 ; première peinture
JPEG/RAW au seuil 256 ; wrap/keep-view off par défaut, compteur n/N ; accueil sans auto-restore ;
budget cache 512/2048/8192 et `volume_locality` macOS + UNC + fixture réseau. HEIC non branché.

Contrats unitaires rejoués verts (`validate:focus`, 46 vitest, Q0–Q5 cargo). E2E navigateur 3 fichiers
43/43. Natif macOS reconstruit : Photo 1/1 (compteur, wrap off puis on, frame Metal `instanceCount=1`),
thème 1/1, clavier 3/3, redémarrage seed+verify. `viewport-overlay` : pipeline 3 instances Metal OK,
puis échec 30 s sur `previewCachePath` resté `null` — non relancé. Captures WebView Photo clair/sombre
noires (Metal sous le WebView). Bench smoke release `Mac16,10-Apple M4`, SHA `69d1570`, 6/6 budgets,
horloge CPU — ne prouve pas le temps jusqu’à l’image nette. Trackpad non exercé. Windows
`GetDriveTypeW` non exécuté. Tuilage >4096 et G/B non commencés.

Preuves : `artifacts/validation/grok/g7/`.

## G8 — définition de terminé

- Parcours ouvrir photo/dossier → naviguer → Ajuster/100 % → édition → retour rejoué sans action muette.
- Préférences, palette, menus et éditeurs ne se volent pas le clavier ; modifications réversibles.
- Erreurs visibles en Minimal/Image seule ; filtres vides récupérables ; aucune confusion de modes.
- Contrastes et navigation clavier vérifiés en clair/sombre, variantes actives, 1024 × 700 et texte 130 %.
- E2E navigateur complet, E2E natif macOS et Windows pour les comportements concernés. Plateforme non
  accessible = non vérifiée, jamais verte par analogie.
- JSON benchmark optimisé : p50/p95/p99/max, échantillons, durée, SHA et machine ; ancien rapport conservé.
- Artefacts expurgés, comptes de tests et codes de sortie exacts ; aucune relance ne masque une flakiness.
- Mise à jour du journal et de la passation. Commit/push/publication seulement si Jérôme le demande.

**Journal G8 (13 septembre 2026, Grok) :** rejoue format, Oxlint, types, 300 unitaires desktop,
rustfmt, E2E navigateur 43/43, natif macOS Photo 1 / thème 1 / clavier 3 / redémarrage 2. Overlay
cache **non relancé** (rouge G7 conservé). Windows non exécuté. Bench smoke G7 copié sous
`artifacts/validation/grok/g8/` (machine `Mac16,10-Apple M4`, SHA `69d1570`, 6/6, CPU). sanitize
0/763, safety 763+444. Passation : `docs/cursor-grok-handoff.md`. La définition de terminé n’est
pas entièrement satisfaite : pas de preuve visuelle Metal de l’Ajuster net, `previewCachePath`
natif non exposé, trackpad et Windows absents. Aucun commit.

Preuves : `artifacts/validation/grok/g8/`.

## Références de produit à utiliser avec discernement

La [comparaison du 12 septembre](../../artifacts/audit-2026-09-12/concurrents.md) documente qView,
PureRef, Eagle, XnView MP, Atlas et Shottr. En retenir ouverture directe, retour au contexte et classement
efficace. Les concurrents n'ont pas été chronométrés : ne pas promettre une supériorité de performance.
Le choix recommandé est Quiet Gallery et la finition Photo, pas une copie de leurs interfaces entières.

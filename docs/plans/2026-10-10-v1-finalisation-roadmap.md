# Finalisation de Infinite Viewer V1

> Journal historique et exigences F0–F8. Le [suivi V1 courant](../v1-status.md) remplace les états datés
> ci-dessous pour piloter le travail ; les exigences et les preuves historiques restent conservées.

Date : 10 octobre 2026. Objectif demandé : établir une roadmap IA et effort, puis l'exécuter jusqu'à une V1 Photo,
Grille et Moodboards fiable, installable et vérifiée. Cette roadmap reprend les huit chantiers de finalisation et
conserve les invariants du [plan Photo, Grille et Moodboards](2026-09-08-folder-viewer-plan.md).

## Périmètre et résultat final

La V1 permet d'ouvrir une image ou des dossiers choisis, de parcourir les photos rapidement, d'explorer la même
sélection dans une grille ou un espace libre, puis de composer et rouvrir des moodboards indépendants. Les originaux,
le catalogue, les retouches et les placements sont préservés après fermeture, interruption et migration.

La livraison comprend une recette complète du contenu source courant, une configuration de production distincte
des fixtures E2E, une installation et des mises à jour récupérables. La cible et le canal de première livraison
sont à préciser ; la qualification Windows reste obligatoire avant toute annonce de compatibilité Windows.
La capture d'écran, les nouveaux providers cloud, l'IA produit, le développement RAW et la minimap restent dans
les extensions déjà différées. Leurs fonctions existantes restent couvertes par non-régression.

## Choix des modèles et de l'effort

Les profils ci-dessous sont des recommandations d'exécution par lot. Ils ne constituent pas une preuve qu'une
configuration de modèle a été changée dans ce chat. Astra convient aux choix difficiles ; Sol aux implémentations
coordonnées ; Luna aux travaux bornés de chrome, fixtures et documentation. Les niveaux sont calibrés selon le
risque des données et des interactions, en suivant les guides officiels de
[sélection de modèle](https://developers.openai.com/api/docs/guides/model-selection) et
[raisonnement](https://developers.openai.com/api/docs/guides/reasoning).

| Profil                  | Modèle        | Effort   | Usage dans cette roadmap                                                    |
| ----------------------- | ------------- | -------- | --------------------------------------------------------------------------- |
| Architecture            | `gpt-6-astra` | `max`    | Identités de board, migrations, index spatial, limites GPU et reprise       |
| Implémentation sensible | `gpt-6.1-sol` | `xhigh`  | Rust, SQLite, worker, IPC, interactions natives et qualification            |
| Implémentation courante | `gpt-6.1-sol` | `high`   | Parcours frontend, contrats, tests et intégration de release                |
| Travail borné           | `gpt-6-luna`  | `high`   | Chrome, textes, aide, fixtures et documentation après contrat fixé          |
| Inventaire et synthèse  | `gpt-6-luna`  | `medium` | Classement des changements et comptes rendus à partir de résultats vérifiés |

L'effort IA décrit la profondeur du raisonnement ; il ne constitue pas une estimation de durée. Une migration de
données et une retouche de libellé n'ont pas le même coût, même lorsqu'elles utilisent le même modèle. Les lots sont
exécutés par dépendance ; les compilations et mesures de performances ne sont pas mises en concurrence sur la même machine.

## Ordre de livraison

| Lot | Résultat                                 | Profil conseillé     | Effort          | Dépendances                | État                |
| --- | ---------------------------------------- | -------------------- | --------------- | -------------------------- | ------------------- |
| F0  | Inventaire fiable et baseline complète   | Sol                  | `high`          | Aucune                     | Terminé, diagnostic |
| F1  | Fiabilité native reproductible           | Sol, revue Astra     | `xhigh` / `max` | F0                         | En cours            |
| F2  | Sources et portées de scan complètes     | Sol                  | `xhigh`         | F0                         | En cours            |
| F3  | Documents moodboards et migrations sûres | Astra puis Sol       | `max` / `xhigh` | F0, contrat de F2          | En cours            |
| F4  | Exploration spatiale de tout le contenu  | Astra puis Sol       | `max` / `xhigh` | F3                         | En cours            |
| F5  | Parcours moodboards complet et sobre     | Sol, chrome Luna     | `high`          | F2, F3, F4                 | En cours            |
| F6  | Qualité d'image et performances réelles  | Sol, revue Astra     | `xhigh` / `max` | F1, F2, F4, F5             | À faire             |
| F7  | Accessibilité et matrice matérielle      | Sol, assistance Luna | `high`          | F1, F5, F6                 | À faire             |
| F8  | Production, installation et distribution | Sol et utilisateur   | `xhigh`         | F6, F7, décisions de canal | À faire             |

### F0 Inventaire et baseline

- Conserver les changements existants, puis établir un inventaire avec chemins relatifs, empreintes et SHA de référence.
- Rejouer les validateurs, format, lint, types, tests frontend, Rust et Clippy sur l'état courant.
- Rejouer les E2E navigateur et la recette native macOS complète, y compris redémarrage, récupération du GPU et couleurs.
- Examiner les avertissements React Doctor dans leur contexte ; traiter les régressions sans désactivation générale.
- Relier les résultats au même contenu source. Un worktree modifié est identifié comme tel ; il ne prouve pas une release propre.

Sortie : un inventaire exploitable, des rapports locaux assainis et un registre explicite des échecs à résoudre.

### F1 Fiabilité native

- Reproduire et établir la cause des blocages de capture de fenêtre et des dépassements Canvas consignés.
- Vérifier navigation rapide, inversion, interruptions d'animation, resize et restauration du contexte entre les modes.
- Vérifier worker interrompu, fichier illisible ou remplacé, perte de GPU, veille et changement d'écran.
- Ajouter une régression au niveau utile pour chaque défaut corrigé et conserver les rapports rouges.

Sortie : recette native déterministe, sans ajout de retry ni augmentation des budgets pour convertir un rouge en vert.

### F2 Sources et portées

- Exposer le choix direct/récursif persistant par source sans déclarer absents les descendants hors portée.
- Accepter une sélection explicite de plusieurs dossiers avec ordre stable, limites de ressources et annulation par source.
- Unifier ouverture OS, sélecteur et dépôt de fichiers/dossiers en conservant l'ouverture Photo du parent immédiat.
- Couvrir changement de source, fichiers déplacés, volume déconnecté, refus de permission et événements de watcher coalescés.

Sortie : tests de portée et réconciliation, parcours multi-sources et absence de perte de classement ou références de board.

### F3 Documents moodboards

- Séparer le document nommé d'une racine de catalogue et conserver les anciens Canvas.
- Utiliser une identité de nœud indépendante de l'asset/localisation ; permettre plusieurs occurrences d'une même image.
- Séparer transformations du board et retouches de l'original. Préserver les références devenues manquantes.
- Ajouter création, renommage, ouverture, suppression récupérable du document, caméra et révision persistantes.
- Ajouter un historique transactionnel pour ajout/retrait, placement, redimensionnement, texte et groupes.
- Vérifier migration depuis le schéma actuel, fermeture forcée, réouverture, FK et intégrité SQLite.

Sortie : documents multi-dossiers indépendants, persistants et récupérables ; aucune suppression d'original par action sur un board.

### F4 Exploration spatiale

- Remplacer la fenêtre contiguë dans l'ordre du catalogue par des requêtes spatiales bornées sur les positions effectives.
- Représenter les positions par défaut et les nœuds déplacés dans un index persistant, avec révisions cohérentes.
- Calculer les bornes globales et offrir Cadrer tout / Cadrer la sélection sans charger toutes les textures.
- Représenter tout le contenu au zoom éloigné et raffiner la bonne zone en conservant une résidence détaillée bornée.
- Conserver picking, sélection et mouvements dans Rust, avec coordonnées précises et traitement incrémental.

Sortie : n'importe quelle zone d'un board 10k/50k peut être atteinte ; les rapports optimisés respectent les budgets existants.

### F5 Parcours moodboards

- Ajouter une entrée claire pour créer, ouvrir et choisir un board depuis Photo ou Grille.
- Ajouter des images de plusieurs sources, groupes, notes, redimensionnement et commandes Annuler/Rétablir.
- Conserver contexte et sélection lors des retours Photo, des changements de document et du redémarrage.
- Respecter Quiet Gallery, thèmes clair/sombre, jaune de sélection, Base UI et StyleX.
- Vérifier clavier, champs de texte, dialogues, menus, états vides, progression et erreurs compréhensibles.

Sortie : le scénario utilisateur complet créer → composer → inspecter → annuler → fermer → rouvrir passe en navigateur et en natif.

### F6 Image et performances

- Qualifier les formats annoncés sur un corpus réel varié et vérifier couleurs, orientations, transparence et export.
- Conserver une distinction explicite entre pixels source et aperçu. Le plafond actuel de détail est de 4096 pixels ;
  un vrai affichage source au-delà exige un chemin haute résolution borné, pas une hausse arbitraire de l'atlas.
- Mesurer ouverture froide/chaude, navigation, changements de mode, gros PNG et RAW Browse, disque lent et cache réduit.
- Mesurer CPU, mémoire, GPU, repos et endurance de l'arbre app/WebView/worker. Nommer correctement submit, present et photon.
- Conserver rapports avant/après avec p50/p95/p99/max, échantillons, durée, SHA, état source et identité machine.

Sortie : matrice des formats et limites publiée, mesures pertinentes sur le contenu courant, aucun budget desserré.

### F7 Matériel et accessibilité

- Recette physique souris/trackpad, écrans de densités différentes, resize, plein écran et veille/reprise.
- Parcours principal VoiceOver puis Narrator/NVDA sur Windows ; focus et annonces accessibles sans souris.
- Exécuter les mêmes sources sur Windows avec WebView2, codecs natifs, presse-papiers, fichiers et GPU.

Sortie : matrice par OS et matériel, avec preuves locales. Une plateforme non exécutée reste non qualifiée.

### F8 Livraison

- Arrêter licence, identité, icônes, versions minimales, architectures et canal ; obtenir les certificats si livraison signée.
- Préparer configuration release, CSP minimale testée, capabilities et absence des commandes/fixtures E2E en production.
- Préparer bundle/DMG macOS et installateur Windows selon les cibles retenues.
- Tester première installation, migration, mise à jour, coupure, rollback et désinstallation sur une machine propre.
- Fermer audits locaux, notices et documentation utilisateur, puis produire checksums et notes de version.
- La publication intervient après acceptation du candidat concret par l'utilisateur.

Sortie : artefacts installables du contenu qualifié, avec installation et récupération prouvées. Les certificats,
les décisions de licence et la machine Windows sont des dépendances externes ; elles n'arrêtent pas les lots indépendants.

## État de départ et preuves

Le checkout contient les travaux Photo/Zeiger et les animations Grille/Photo ajoutées depuis les bilans historiques.
Le rapport [gallery-motion](../../artifacts/gallery-motion-2026-10-10/verification.json) prouve ses parcours ciblés,
pas la recette globale de cette V1. Les nouveaux rapports de finalisation appartiennent à `artifacts/v1-finalisation/`.

- F0 : [inventaire initial](../../artifacts/v1-finalisation/worktree-inventory-initial.json), 263 fichiers modifiés
  ou non suivis. Les contrôles rapides passent après assainissement des anciens rapports et correction du validateur
  média resté au protocole v4 ; le protocole courant est v6, couvert par trois tests de régression.
- [Baseline diagnostique](../../artifacts/v1-finalisation/baseline-summary.json) : 69 tests navigateur et 838 tests
  Rust réussis ; 57 tests natifs, dont trois échecs. Ce rapport conserve l'état rouge initial et ne qualifie pas une release.
- F1 : causes établies pour trois défauts de recette : focus natif acquis après le retour de LaunchServices, clic
  synthétique sur le conteneur plutôt que sur son bouton et attente de dimensions CSS pour une surface Metal comprenant
  la barre de titre. Les parcours corrigés passent individuellement ; les cycles clavier et Comparaison/Grille sont
  répétés sans retry. Un échec supplémentaire a montré seulement deux textures résidentes pour trois images ; sa cause
  reste ouverte même si les exécutions ciblées suivantes passent. La recette complète, le redémarrage et la capture
  physique restent nécessaires.
- Recette après correction et reconstruction : 605 tests frontend, 69 tests navigateur, 841 tests Rust et
  57 tests natifs passent ; les deux phases seed/verify du redémarrage passent aussi. Cela établit une vérification
  fonctionnelle du worktree courant, avec les limites ci-dessus ; la qualification de release reste ouverte.
- [État courant conservé](../../artifacts/v1-finalisation/current-summary.json) : les résultats, empreintes et
  rapports rouges initiaux restent distincts. F0 est terminé comme inventaire diagnostique ; cela ne constitue pas
  une référence de release propre et qualifiée.
- Capture physique : le scénario clair/sombre/noir échoue parce que `screencapture` ne peut pas produire une image
  de la fenêtre. Le contrôle macOS en lecture seule `CGPreflightScreenCaptureAccess()` retourne `false` dans
  l'environnement Portly. Cette permission manque pour la recette ; aucune conclusion sur les couleurs visibles
  n'est tirée de cet échec. L'échec de capture reste conservé dans les rapports.
- F2 : préférence direct/récursif persistante dans le catalogue, reprise par le scanner et les rescans du watcher,
  avec résolution canonique des alias de dossier. Trois tests ciblés passent, dont un scénario direct → récursif → direct
  conservant les descendants hors portée et leur note. Au 11 octobre, les commandes natives et le contrôle utilisateur
  « Analyser les sous-dossiers » passent leurs scénarios navigateur et natifs : sélection, favoris et tri sont conservés,
  les descendants indexés restent présents, et une entrée Photo depuis l'OS reste directe. Un défaut de compteur a été
  reproduit puis corrigé : le watcher publie désormais le total catalogue séparément du nombre observé par le scan.
  Les tests frontend passent (622), ainsi que les 72 tests navigateur, le Clippy desktop strict et la régression Rust
  de portée/compteur. Le parcours complet multi-dossiers reste en cours suivant le
  [contrat multi-sources](../adr/0032-explicit-multi-source-queries.md).
  Le [bilan de portée du 11 octobre](../../artifacts/v1-finalisation/source-scope-2026-10-11-summary.json)
  conserve les preuves ciblées, le redémarrage seed/verify et les limites de la suite native complète.
- F2, socle multi-dossiers du 11 octobre : le schéma 17 conserve une liste explicite de sources choisies et des
  regroupements révisés indépendants des racines. Les requêtes Rust dédupliquent les dossiers qui se chevauchent,
  conservent les copies distinctes, appliquent tri naturel et filtres avant pagination, et maintiennent l'identité des
  éléments lors d'un changement de représentant, d'un déplacement de source ou d'un échange de noms. La migration
  additive et son rollback préservent notes, classement, géométrie et Canvas. Les commandes Tauri et leurs schémas
  Effect sont vérifiés par 122 tests du catalogue, deux tests de frontière native et un scénario macOS avec trois
  dossiers réels. Les contrôles frontend passent (653 tests), avec Clippy strict du workspace et compilation sans
  E2E. Le [bilan des requêtes](../../artifacts/v1-finalisation/source-query-2026-10-11-summary.json) conserve les
  rapports. Restent la sélection par lots via sélecteur/dépôt, l'annulation par source, le registre de watchers, le
  contexte natif et le raccord Grille/Photo/chrome ; F2 n'est pas terminé.
- F1, 11 octobre : la suite native complète reproduit la perte d'une vignette après Comparaison → Grille
  (57 réussites, un échec sur 58 tests). Les diagnostics suivants passent 100 bascules isolées et 100 bascules dans
  la suite, mais ne prouvent pas de correction. Le second passage complet révèle un échec distinct d'acquisition
  du focus clavier dans le parcours Photo. Les deux journaux rouges sont conservés ; la recette native globale
  reste non qualifiée. L'instrumentation frontend temporaire est retirée.
- F1, recette Rust du même lot : 856 réussites et un échec sur 857 tests. Le test de déplacement Canvas à 10 000
  éléments dépasse son budget de 500 ms au premier passage (690,44 ms), puis passe au retry ; Nextest conserve
  correctement ce résultat comme échec instable. Le [rapport rouge](../../artifacts/v1-finalisation/source-query-rust-suite-red-2026-10-11.xml)
  et son journal sont conservés. Aucune correction du Canvas ni modification de budget n'est revendiquée.
- F3 : [contrat des documents indépendants](../adr/0031-independent-moodboard-documents.md) écrit ; migration et
  implémentation non livrées. F3 à F8 restent ouverts.
- F2, admission native des lots du 11 octobre : une nouvelle commande de sélecteur multi-dossiers prépare une
  capacité opaque. L'admission vérifie tous les dossiers, conserve leur ordre, réutilise les identités et préférences
  existantes, puis écrit racines et choix dans une transaction unique. Les alias, doublons, dossiers devenus
  inaccessibles et dépassements de 24 sources rejettent tout le lot. Les autorisations expirent après dix minutes,
  occupent au plus 1024 emplacements de dossier et peuvent être abandonnées sans évincer un autre ajout en attente.
  Les scans préparés sont liés à leur source ; un dossier remplacé rejette la prise de scan avec rollback.
  Les sources devenues invérifiables restent visibles avec leur préférence enregistrée. Le
  [bilan des lots](../../artifacts/v1-finalisation/folder-batch-2026-10-11-summary.json) conserve 676 exécutions de
  tests frontend (les paquets partagés sont aussi inclus dans la suite desktop), 867 tests Rust, 72 tests navigateur
  et trois scénarios macOS réussis, ainsi que Clippy strict et la compilation sans E2E. Le premier passage natif
  conserve un échec de fixture supposant le catalogue vide ; la fixture corrigée vérifie les choix des sessions
  précédentes. La commande du sélecteur reste à relier au chrome, et son dialogue OS n'a pas été automatisé.
  Restent l'annulation et l'admission des scans par source, les watchers, le retrait de source, le dépôt multi-dossiers
  de production et les contextes Grille/Photo. F2 reste en cours ; le passage Rust vert ne clôture pas le défaut
  intermittent Canvas ni les autres défauts de F1.

Lot F2 du 11 octobre, ordonnancement : le registre Rust indépendant de Tauri borne les demandes en cours/en attente
à 48, avec deux demandes au plus par source connue. L'annulation d'une source arrête ses générations et libère ses
autorisations inutilisées sans toucher les autres sources. Une demande annulée en attente du catalogue se termine
avant la libération du verrou ; une génération périmée ne publie ni progression, ni watcher, ni notification de
type de fichier. La réutilisation d'un identifiant de scan alloue une génération native distincte. Le nouveau
parcours macOS suspend un scan de 260 images, annule une autre source en attente, la relance puis annule le scan
suspendu ; l'autre source termine et tous les fichiers originaux restent présents.

Le [bilan d'admission](../../artifacts/v1-finalisation/source-scan-admission-2026-10-11-summary.json) conserve
702 exécutions frontend, 875 tests Rust et 72 tests navigateur réussis, avec le scénario macOS ciblé réussi.
La recette des quatre scénarios natifs conserve deux échecs : fixture de progression Tauri corrigée et défaut
de focus WebView toujours ouvert. Les rapports optimisés
[avant](../../artifacts/v1-finalisation/source-scan-admission-baseline-2026-10-11.json) et
[après](../../artifacts/v1-finalisation/source-scan-admission-after-2026-10-11.json) mesurent uniquement le coût
du registre. Pour 24 demandes, le p95 passe de 5,625 à 48,667 µs et le p99 de 6,5 à 74,75 µs ; les vérifications
de portée, générations et invalidation ajoutent du travail. Les mesures n'incluent ni scan, ni I/O, ni IPC, ni GPU,
et les autres charges de la machine ne sont pas contrôlées. Aucun budget existant n'a été modifié. Le registre de
watchers, le retrait des sources, le contexte natif et le raccord de l'interface restent à terminer ; F2 reste ouvert.

La recette native historique de ce lot conserve 32 réussites et deux échecs sur 34 tests : acquisition du focus
clavier et densité Grille (quatre colonnes observées lorsque le scénario attend davantage). L'annulation d'un
scan natif actif puis sa reprise passent. Le [rapport rouge](../../artifacts/v1-finalisation/source-scan-admission-native-legacy-red-2026-10-11.log)
reste distinct du scénario d'admission ciblé ; ces échecs de F1 ne sont pas convertis en réussites.

Lot F2 du 11 octobre, surveillance : le registre natif conserve jusqu'à 24 racines, avec coalescence et diagnostic
indépendants. Réouvrir la même racine canonique conserve sa génération. Arrêter une surveillance invalide son
rescan en attente/en cours et ses publications tardives ; les autres sources restent actives. La commande de
restauration surveille les choix disponibles indépendamment des récents et conserve les choix déconnectés.
Le scénario macOS vérifie des ajouts et une suppression dans deux dossiers, l'arrêt d'un rescan derrière un scan
suspendu et la restauration des choix. Il vérifie la commande de restauration, pas un redémarrage du processus.
Le [bilan des watchers](../../artifacts/v1-finalisation/source-watch-2026-10-11-summary.json) conserve les suites
frontend, navigateur, Rust et natives, ainsi que les rapports rouges.

Les mesures optimisées [avant](../../artifacts/v1-finalisation/source-watch-baseline-2026-10-11.json) et
[après](../../artifacts/v1-finalisation/source-watch-after-2026-10-11.json) portent sur l'abonnement et l'arrêt de
répertoires vides. Pour 24 demandes, le p95 observé passe de 98,136 à 321,248 ms ; l'ancienne version conserve un
seul watcher, la nouvelle les 24. Les séries ont respectivement 21 et 16 échantillons, avec p99/max de 119,139 et
321,248 ms. Ces petites séries et les charges hôtes non contrôlées ne qualifient ni une frame ni le débit d'images.
Aucun budget existant n'est desserré. L'abonnement OS reste à sortir des verrous de contrôle avant la qualification
des sources lentes et du retrait concurrent.

La recette native partagée conserve quatre réussites et un échec sur cinq scénarios de sources : après un scan
récursif réussi, le menu ne devient plus utilisable à sa réouverture. Un probe isolé passe sans confirmer la cause ;
son instrumentation est retirée et le rapport partagé reste rouge. Le dernier binaire passe les cinq scénarios
de sources ; ce passage ne clôture pas la disparition intermittente du menu. La recette historique conserve 33 réussites et
l'échec de densité Grille sur 34 tests. Le focus acquis dans ce passage ne clôture pas les échecs intermittents de F1.
Un passage Rust révèle aussi une fixture de contention lisant un marqueur de résultat avant la fin de son écriture.
Le worker publie désormais le fichier terminé par renommage, avec régressions de visibilité et d'écriture échouée ;
le [rapport rouge](../../artifacts/v1-finalisation/source-watch-rust-suite-red-2026-10-11.xml) reste conservé.

La recette suivante conserve aussi des timeouts de watcher/rendu et le dépassement Canvas dans son
[rapport brut](../../artifacts/v1-finalisation/source-watch-rust-atomic-fixture-2026-10-11.xml). Le quota est désormais
vérifié par deux tests du registre Rust, sans abonnements OS ; le scénario natif de deux sources et le benchmark
optimisé de 24 répertoires gardent leur couverture réelle. Le groupe local Nextest sérialise Metal/ImageIO, les
watchers et le test de durée Canvas, en conservant 500 ms, les délais de terminaison et l'échec des tests flaky.
Le dernier passage compte 884 réussites. Cette organisation locale et ce passage vert ne clôturent pas les défauts
historiques ni la qualification de performance de F6.

F2 reste ouvert : retrait natif des choix et révocation des lots en attente, politique des watchers pour les contextes
legacy au plafond, redémarrage réel multi-sources, contexte Grille/Photo et raccord du chrome/dépôt multi-dossiers.
F3 à F8 restent dans le périmètre initial.

## Retrait natif des sources — 11 octobre, lot suivant

Le [bilan du retrait](../../artifacts/v1-finalisation/source-removal-2026-10-11-summary.json) conserve le code
inventorié et les preuves propres à ce lot. La commande native arrête la surveillance d'une source choisie,
invalide ses scans et révoque ses autorisations émises, y compris les lots déjà en cours de validation. Les contrôles
de répertoire et l'abonnement OS sortent des verrous des autorisations, du registre des scans et de la surveillance.
Un démarrage réservé avant le retrait reste périmé après celui-ci. Les autres sources, le catalogue et les originaux
sont conservés ; un retrait répété ne modifie plus les révisions des requêtes.

Le schéma 18 mémorise le passage à une sélection explicite. Retirer son dernier dossier conserve donc un choix vide
au lieu de restaurer un ancien dossier récent. L'ouverture et la restauration réservent leurs surveillances avant les
lectures disque ; les racines déconnectées restent choisies tant que l'utilisateur ne les retire pas. Les régressions
couvrent aussi l'identité native d'une racine non vérifiée, la capacité des réservations annulées et le rollback de la
migration depuis le schéma 17. La migration des moodboards devient la suivante, au schéma 19.

Les contrôles comptent 893 tests Rust réussis, 716 exécutions TypeScript, 72 tests navigateur, les deux nouveaux tests
macOS réussis et 37 validations locales. Clippy strict, rustfmt, oxfmt, lint, types et la construction native passent ;
React Doctor reste à 83/100 avec ses diagnostics existants. La recette commune conserve 6 réussites et 1 échec sur
7 tests : la WebView n'acquiert pas le focus clavier dans le scénario du menu de source. Cet échec reste rouge ;
les anciens défauts intermittents de menu, de focus et la densité Grille ne sont pas clôturés.

Les nouveaux rapports optimisés gardent les anciens rapports bruts comme références historiques, sans les renommer.
Pour 24 surveillances réelles de répertoires vides, le p95 observé passe de 321,248 à 82,644 ms (16 puis 23 échantillons).
Le p99/max actuel vaut 83,126 ms sur 2 019,805 ms de mesure. Pour 24 admissions/annulations/libérations natives, le
p95 observé passe de 48,667 à 27,334 µs ; le nouveau rapport contient 45 555 échantillons, p99 de 28,042 µs et maximum
de 130,041 µs sur 2 000,014 ms. Les charges hôtes ne sont pas contrôlées. Ces mesures ne prouvent ni une amélioration
causale, ni le débit de scan, ni une frame, ni le coût complet de la commande de retrait ; aucun budget n'est desserré.

F2 reste en cours : borner et invalider les préparations avant émission d'une autorisation, sortir les contrôles de
disponibilité des réponses du verrou des mutations de choix, qualifier les volumes lents et les contextes legacy au
plafond, vérifier un redémarrage réel multi-sources, puis raccorder le contexte Grille/Photo, le chrome et le dépôt
multi-dossiers. Le défaut de focus F1 observé reste à diagnostiquer. F3 à F8 restent ouverts.

## Préparations avant autorisation et disponibilité — 11 octobre

Le [bilan des préparations](../../artifacts/v1-finalisation/source-preparation-2026-10-11-summary.json) ajoute la
réservation avant les lectures disque : 48 validations au maximum, deux par source connue, en partageant les
1 024 places de dossiers avec les autorisations émises. Une validation annulée ou expirée garde sa place jusqu'à
la fin de son accès natif. Le retrait invalide les préparations d'une source connue et garde un historique privé
de 24 retraits pour les sélections encore non résolues. Une sélection trop ancienne pour cet historique doit être
refaite ; les autorisations émises, les scans et les préparations connues des autres sources restent intactes.
La préférence direct/récursif ne change plus si sa préparation a été retirée avant publication.

Les réponses figent les choix sous le verrou des mutations, puis le libèrent avant les contrôles de disponibilité.
Les deux nouveaux scénarios macOS suspendent réellement ces étapes et prouvent qu'un retrait et l'admission
d'une autre source restent possibles. Une réponse différée décrit son ancien instantané : le futur chrome doit
ignorer les réponses des actions dépassées, plutôt que les appliquer selon leur ordre d'arrivée.

Les 898 tests Rust, les 716 exécutions TypeScript, les 72 tests navigateur et les 9 tests natifs de sources passent.
Le premier passage Rust signale aussi une sortie restant ouverte après un test, sans nom conservé par la sortie
animée. Le diagnostic du catalogue passe ses 133 tests sans reproduire ce signal ; la seconde suite complète garde
une sortie explicite. Ces passages ne clôturent pas le signal initial, conservé au titre de F6. L'automatisation
locale demande désormais des noms et statuts explicites. Le build de production passe Clippy strict ; le helper
d'arrêt réservé aux tests est exclu de ce build, sans allowance de warning. Les anciens échecs de focus/menu et
de densité Grille restent ouverts malgré le passage natif vert de ce lot.

Le nouveau protocole de réservation/émission/consommation est mesuré en build optimisé avec une identité déjà
vérifiée, sans accès disque dans l'échantillon. Pour 24 préparations, p50 45,209 µs, p95 90,791 µs, p99 339,042 µs,
maximum 61 626,209 µs, 25 306 échantillons sur 2 000,030 ms. Il n'a pas de série historique comparable. Le coût
d'admission/annulation des scans est aussi remesuré : son p95 pour 24 demandes passe de 27,334 à 54,959 µs,
avec p99 92,833 µs et maximum 16 662 µs sur 34 346 échantillons. La hausse observée reste dans les rapports bruts ;
les charges hôtes sont non contrôlées et aucune cause n'est attribuée. Aucun budget n'est desserré et ces séries
ne qualifient pas une frame, une commande complète ou un volume lent.

F2 reste en cours : gestion des réponses dépassées dans le chrome, contexte natif agrégé Grille/Photo, redémarrage
réel multi-sources, disponibilité sur volumes lents, politique legacy au plafond et dépôt/sélecteur multi-dossiers.
F1 et F3 à F8 restent dans le périmètre initial, avec le signal de nettoyage des sorties ajouté à F6.

## Layout natif des regroupements — 11 octobre

Le [bilan du layout agrégé](../../artifacts/v1-finalisation/source-layout-2026-10-11-summary.json) conserve les
preuves de cette étape. Le catalogue Rust fournit toutes les métadonnées de layout d'une requête, au-delà de la
limite de 5 000 éléments d'une page résidente. Il applique le même tri global, les mêmes filtres et la même
déduplication, puis écrit les identités d'affichage dans la transaction du snapshot. Cette liste complète reste
native ; les aperçus et les pixels ne passent pas dans ce retour de commande.

Le viewport distingue le contexte d'une racine legacy de celui d'un regroupement. L'identifiant d'affichage d'un
élément de regroupement pilote sélection et navigation ; la ressource garde son véritable asset, sa racine et sa
localisation. Le retrait du dossier représentant une image commune préserve l'identité affichée et rattache la
ressource à l'autre source. Les placements des anciens Canvas ne sont pas mélangés entre dossiers.

Le premier scénario natif a révélé qu'une révision périmée était acceptée lors d'un hit du cache de layout. La
régression corrigée vérifie désormais la révision autoritaire juste avant l'installation, en partageant le verrou
des mutations de sources avec les changements de membres. La lecture du layout complet reste hors de ce verrou.
Les ressources résidentes manquantes ou devenues incompatibles sont rejetées ; leur validation utilise l'index
natif existant. Le scénario macOS ciblé passe aussi dans la recette commune. Les contrôles comptent 720 exécutions
TypeScript, 902 tests Rust et 72 tests navigateur réussis ; Clippy strict du workspace et sans E2E passent, avec la
construction native. React Doctor conserve 83/100 et ses diagnostics existants.

La recette commune conserve neuf réussites et un échec sur dix tests : la WebView ne prend pas le focus clavier
dans le scénario de portée, avant tout scan ou ouverture de menu. Ce rapport reste rouge. La boucle diagnostique
réduit ce défaut à l'activation de la fenêtre au lancement ; aucune correction de focus n'est encore revendiquée.
Les vingt lancements froids échouent avec une application inactive, une fenêtre non clé et une WebView masquée.
La [lecture de session macOS](../../artifacts/v1-finalisation/source-layout-focus-environment-2026-10-11.json)
effectuée après cette boucle confirme une session verrouillée. Ces observations sont cohérentes avec ce verrouillage ;
la recette devra être rejouée dans une session déverrouillée. Elles ne permettent pas d'attribuer rétroactivement
les anciens défauts de menu, de résidence Comparaison/Grille ou de densité, qui restent ouverts avec le nettoyage F6.

Le [rapport optimisé du nouveau layout](../../artifacts/v1-finalisation/source-layout-after-2026-10-11.json)
mesure, pour 10 000 éléments et 24 sources, une première liaison à 287,017 ms, puis p50 181,550 ms, p95 232,886 ms,
p99/max 232,920 ms sur 20 échantillons en 3 741,175 ms. Pour 1 000 éléments, p95 22,425 ms sur 130 échantillons.
Ce protocole n'a pas de série historique comparable ; il mesure uniquement SQL, métadonnées et liaison des
identités sur un catalogue synthétique. Il exclut ouverture de base, attente de verrou, IPC, GPU et frame.
Ce coût de contexte reste à qualifier sur des bibliothèques et disques réels dans F6.

Les contrôles optimisés existants de [reflow](../../artifacts/v1-finalisation/source-layout-grid-reflow-2026-10-11.json)
et de [navigation](../../artifacts/v1-finalisation/source-layout-grid-navigation-2026-10-11.json) à 50 000 éléments
respectent leurs budgets CI : p95 de 142 µs et de 4 µs, avec 8 063 et 212 377 échantillons sur une seconde chacun.
Ils mesurent le temps CPU du moteur, pas une frame produit. Les charges hôtes restent non contrôlées et aucun
budget n'est modifié ; les rapports comprennent machine, SHA, durée, p50/p95/p99 et maximum.

Cette étape vérifie la frontière native Grille/Focus, les identités, les révisions et les ressources. Elle ne
prouve pas le parcours Photo de production, les images décodées affichées ou un redémarrage multi-sources. F2
reste en cours : raccorder le chrome avec protection contre les réponses dépassées, les pages et le retour Photo,
le dépôt/sélecteur multi-dossiers, puis qualifier redémarrage, volumes lents et politique legacy au plafond.
F1 et F3 à F8 restent dans le périmètre initial.

## Livraison des aperçus aux éléments affichés — 11 octobre

Le raccord frontend révèle une dépendance native : le worker et le cache utilisent les identités réelles, alors
que la scène agrégée utilise une identité d'affichage indépendante. L'ancien chargement acceptait l'aperçu avec
sa localisation réelle, mais la texture restait différée et l'élément actif ne possédait aucune texture. Il acceptait
aussi une livraison périmée après le remplacement du représentant. Les deux échecs sont conservés dans les
rapports [de livraison](../../artifacts/v1-finalisation/source-resources-native-before-2026-10-11.log) et
[de résidence](../../artifacts/v1-finalisation/source-resources-residency-before-2026-10-11.log).

La scène reconstruit maintenant un index natif des ressources résidentes vers leurs identifiants affichés. La
livraison vérifie cet index sous le verrou du host ; les aperçus et leurs dimensions rejoignent le bon élément,
et une ancienne ressource ne peut plus alimenter une texture différée étrangère à la scène. Les notifications
de cache et les fichiers conservent leurs véritables identités. Animation, couleurs et recette d'export suivent
le même raccord. Le parcours de métadonnées est étendu au décodage réel, au cache et à la résidence GPU : le test
ciblé passe sur le nouveau binaire après avoir échoué sur le témoin précédent. Il ne qualifie pas l'affichage visible
de la fenêtre, toujours soumis à la session macOS déverrouillée.

Le [rapport optimisé du routage](../../artifacts/v1-finalisation/source-resources-routing-after-2026-10-11.json)
mesure la reconstruction de l'index à 1 024 éléments : p50 91,834 µs, p95 199,250 µs, p99 277,042 µs et maximum
4 134,333 µs sur 19 123 échantillons en 2 000,066 ms. Les 24 recherches d'une ressource dans cet index prennent
un p95 de 0,292 µs sur 200 000 échantillons en 71,744 ms, avec un maximum de 1 584,083 µs. Les petites recherches
atteignent le plafond d'échantillons avant deux secondes ; leurs durées réelles restent dans le rapport. Ces séries
n'incluent ni décodage, disque, cache, IPC, upload GPU, ni frame. Elles n'ont pas de référence comparable, les
charges hôtes ne sont pas contrôlées et aucun budget n'est modifié.

Ce lot est une dépendance du raccord Grille/Photo, qui reste ouvert. Le chrome et ses réponses dépassées, le dépôt
multi-dossiers, le redémarrage réel et les sources lentes restent à terminer. L'audit suivant corrige l'interprétation
de la révision donnée dans le bilan de ce lot : les triggers du schéma 17 couvrent déjà scans, profondeur, classement
et géométrie. Le raccord frontend doit relire cette révision existante après les mutations. Les occurrences répétées d'un board
nécessitent une cible d'instance explicite et une résidence de textures partagée ; cette étape ne livre pas F3.
Les défauts historiques de F1, le nettoyage et la performance de F6, F7 et F8 restent ouverts.

Lot F2 du 11 octobre, révisions et identité d'affichage : les triggers du schéma 17 couvraient déjà les changements
de contenu. Le nouveau consommateur transactionnel empêche une écriture entre la vérification de révision et
l'installation de la scène ; son test à deux connexions prouve le blocage d'un écrivain et le rejet avant effet
d'une ancienne révision. Aucun second compteur de contenu ni nouvelle migration n'a été ajouté.

Le contrôleur de requête frontend relit la révision avant chaque page et ignore les réponses dépassées après un
changement de regroupement, de fenêtre ou de vue. La projection de scène, la sélection, les aperçus et la bande
Photo distinguent l'identifiant affiché de l'emplacement réel, y compris après remplacement du représentant d'une
image dédupliquée. Un regroupement vide possède son état vide et transmet une scène native vide. Les contrôles
structurels de recadrage et d'accessibilité suivent le modèle de scène extrait, avec leurs garanties conservées.

F2 reste en cours : l'application ouvre encore un contexte de dossier unique. Il reste à raccorder les contrôles de
choix/retrait multi-dossiers, les événements de scan et de mutation au contrôleur de requête, la pagination et la
navigation agrégées, la résolution des sélections hors fenêtre, le retour Grille/Photo et le redémarrage du processus.
Le contrôleur et les composants capables de recevoir ce contexte ne constituent pas encore ce parcours de production.
F1 et F3 à F8 restent dans le périmètre initial.

Preuves de ce lot : [synthèse des révisions et identités](../../artifacts/v1-finalisation/source-revision-2026-10-11-summary.json),
733 tests frontend, 906 tests Rust réussis et 9 ignorés, 72 tests navigateur réussis, 37 validateurs locaux réussis,
Clippy strict avec et sans toutes les fonctionnalités, build natif et React Doctor 84/100. Le scénario natif ciblé
confirme les révisions de classification, les aperçus chauds/en cache, le remplacement du représentant et la scène
vide après retrait des trois sources du fixture. La suite native partagée conserve 9 succès et un échec de focus
clavier sur 10 tests ; la session macOS est toujours verrouillée. Aucun passage vert ne clôture ce défaut de F1.

Le [rapport optimisé](../../artifacts/v1-finalisation/source-revision-layout-after-2026-10-11.json) mesure la lecture
globale à 24 sources et la vérification transactionnelle sans contention. À 10 000 images, la lecture complète a
un p95 de 239,154 ms ; le consommateur trivial vérifié a un p95 de 7,625 µs sur 200 000 échantillons. Le catalogue
est en mémoire, les autres charges de la machine ne sont pas contrôlées, et ces mesures excluent l'attente du host,
l'installation réelle de scène, le disque durable, le décodage, l'IPC, le GPU et la frame. Les cas rapides atteignent
le plafond d'échantillons avant deux secondes. Aucun budget n'a été modifié ; F6 reste ouvert.

Lot F2 du 11 octobre, contrôles de sources : la sidebar utilise maintenant la liste explicite des sources choisies,
le sélecteur natif multi-dossiers et le retrait natif. Deux analyses sont admises simultanément ; leur progression
et leurs erreurs restent propres à chaque dossier. Les réponses tardives de liste/préparation/retrait ne peuvent
remplacer un état plus récent, et les autorisations inutilisées sont révoquées. Un lot ajouté pendant la consultation
d'un dossier conserve ce contexte ; au premier ajout, le premier dossier réussi dans l'ordre du choix est ouvert.

Le retrait d'une source inactive garde la vue courante. Celui du dossier affiché efface la sélection, les résidents
et le layout natif, sans effacer les originaux ni les données catalogue. Le menu reste utilisable pour retirer une
source en cours d'analyse, avec les commandes de portée désactivées pendant son scan. Une erreur de lecture des
sources propose une reprise explicite. La capture navigateur a révélé les options des lignes inactives placées
sous leur nom : toutes les lignes utilisent désormais les mêmes colonnes nom/compteur/options, avec une assertion
géométrique E2E et un menu compact pour le retrait seul.

F2 reste ouvert : activation d'une vue agrégée dans l'application, événements de mutation/surveillance vers la
requête, pagination et navigation globales, résolution des sélections hors fenêtre, retour Grille/Photo agrégé,
retrait de la session de fichier autonome lors d'un changement de source, dépôt multi-dossiers et redémarrage.
Les contrôles de gestion sont livrés ; la grille actuelle continue d'afficher le dossier actif. F1 et F3 à F8
restent dans le périmètre initial.

La [synthèse du chrome de sources](../../artifacts/v1-finalisation/source-management-2026-10-11-summary.json)
conserve 741 tests frontend réussis, 76 tests navigateur réussis et React Doctor 84/100. Le nouveau scénario Tauri
utilise deux vrais dossiers via une capacité opaque de sélecteur, effectue le retrait dans le menu de la sidebar,
observe un layout natif vide et vérifie les deux originaux. La suite native partagée garde 10 succès et un échec de
focus sur 11 tests. Le dernier passage Rust de 906 tests et ses Clippy stricts restent applicables : les 117 fichiers
backend modifiés/non suivis de cet inventaire conservent exactement leurs empreintes. Les 37 validateurs locaux
passent ; les défauts historiques et la qualification physique de F1/F7 restent ouverts.

La [capture de la sidebar](../../artifacts/v1-finalisation/source-management-ui-2026-10-11.png) confirme les trois
lignes alignées et le menu compact. Le [benchmark du contrôleur](../../artifacts/v1-finalisation/source-management-coordination-after-2026-10-11.json)
utilise son bundle minifié après échauffement V8 : p95 de 4,209 µs pour deux sources et 91,792 µs pour 24 sources,
respectivement 100 000 et 31 817 échantillons. Les ports sont synthétiques et immédiats ; ce coût de coordination
ne qualifie ni l'admission native, ni le disque, l'IPC, le décodage, React, le GPU ou la frame. Les charges de la
machine ne sont pas contrôlées, le cas rapide atteint son plafond avant deux secondes, et aucun budget n'est modifié.

Lot F2 des 11 et 12 octobre, sélection hors page : le catalogue résout désormais une demande de 1 à 5 000 identités
d'affichage distinctes dans l'ordre fourni, avec leurs vrais fichiers et leurs indices globaux. La révision, le
filtre et le tri sont vérifiés ensemble ; une identité inconnue, issue d'une autre requête ou confondue avec une
localisation réelle fait échouer toute la demande. Les liaisons sont actualisées dans la même transaction, après
résolution complète, pour conserver la sélection lors d'un changement de dossier représentant une image ou d'un
cycle de renommage. Le nouveau contrat IPC transmet uniquement des métadonnées et valide aussi l'identité,
l'ordre et la révision de la réponse à la frontière Effect.

La [synthèse de ce lot](../../artifacts/v1-finalisation/source-query-items-2026-10-11-summary.json) conserve 908 tests
Rust réussis, les deux Clippy stricts, 744 exécutions frontend, 76 tests navigateur et 37 validateurs locaux verts.
React Doctor reste à 84/100 avec ses diagnostics ouverts. Le scénario Tauri utilise trois vrais dossiers,
résout une sélection hors de la page chargée, rejette une ancienne révision et retrouve une nouvelle localisation
avant la page suivante. La suite native des sources conserve 10 succès et un échec de focus sur 11 tests,
sur la session macOS verrouillée ; le focus physique et Windows restent non qualifiés.

Le [rapport optimisé](../../artifacts/v1-finalisation/source-query-items-optimized-2026-10-11.json) contient les
percentiles, maxima, effectifs, durées et identités de source/machine. Sur 10 000 images et 24 sources, le p95 de
résolution est de 76,865 ms pour une image, 74,238 ms pour 128 et 126,648 ms pour 5 000, respectivement sur 28,
28 et 20 échantillons. Le catalogue est synthétique et en mémoire ; ces mesures excluent disque, IPC, décodage,
GPU et frame. Les charges de la machine ne sont pas contrôlées, certains cas rapides atteignent leur plafond
d'échantillons avant deux secondes, et aucun budget n'est modifié.

F2 reste ouvert : ce résolveur est disponible au niveau catalogue/IPC. Son raccordement à la sélection et au
classement de la vue agrégée de production, la pagination/navigation, les événements de mutation/surveillance
et le retour Grille/Photo restent à terminer. La grille actuelle affiche encore le dossier actif. Le retrait des
sessions de fichier autonomes, le dépôt multi-dossiers et le redémarrage restent également dans le périmètre,
ainsi que F1 et F3 à F8.

## Vue agrégée de production — 12 octobre

La sidebar propose désormais « Toutes les sources ». Ce parcours ouvre une requête explicite sur les dossiers
choisis et raccorde son contexte au viewport natif. Les paragraphes précédents décrivant une grille limitée au
dossier actif restent des états historiques. Le nouveau propriétaire de domaine conserve la dernière page
acceptée pendant un chargement, invalide les réponses dépassées et garde les identités d'affichage séparées des
localisations réelles. Il ne porte ni caméra, ni layout, ni animation et ne place pas les snapshots catalogue dans
Zustand.

La sélection suit l'ordre global natif ; les plages et « Tout sélectionner » peuvent résoudre des éléments hors
de la fenêtre chargée par demandes de 5 000 au maximum. Le mode Photo charge une fenêtre bornée autour de l'indice
global et conserve sa sélection au retour en Grille. Le classement résout les vrais fichiers avant la mutation.
Les changements de tri, filtre, sources et les notifications de rescan actualisent la requête ; les contrôles
propres à une racine ne reçoivent plus l'identité de cette requête comme s'il s'agissait d'un dossier.

L'entrée dans la vue agrégée et le changement de dossier retirent la session de fichier autonome. Une génération
native invalide les ouvertures en cours, y compris un résultat tardif du sélecteur ou un chemin déjà dépilé.
Les dimensions d'un aperçu étranger ou d'une session retirée ne republient plus la session. Le frontend ignore
les pages déjà émises par les sessions retirées. Les tests de régression couvrent ces courses au niveau Rust et
au niveau du propriétaire frontend.

La [synthèse du lot](../../artifacts/v1-finalisation/aggregate-view-2026-10-12-summary.json) et son inventaire
conservent 910 tests Rust réussis, les deux Clippy stricts, 753 exécutions frontend et 37 validateurs locaux verts.
React Doctor reste à 84/100 avec ses diagnostics ouverts. Le nouveau scénario Tauri ouvre trois
vrais dossiers depuis la sidebar, vérifie l'ordre global, le passage Photo, un favori dans une autre source et
le retrait d'un dossier sans altérer les originaux. Les 77 tests navigateur passent ; la suite native des sources
conserve 11 réussites et un échec sur 12 tests. La capture navigateur qualifie le chrome ; son fallback ne
qualifie pas les images natives affichées. Le test de focus clavier reste rouge sur la session macOS verrouillée.
Le [benchmark de coordination](../../artifacts/v1-finalisation/aggregate-view-coordination-2026-10-12.json)
mesure uniquement les métadonnées du propriétaire frontend avec des ports synthétiques immédiats, sans disque,
SQLite réel, IPC, décodage, React, GPU ou frame. Aucun budget existant n'est modifié.
Sur 24 sources, le p95 vaut 1,443 ms pour 10 000 éléments et 19,593 ms pour 50 000, sur respectivement
1 613 et 141 échantillons couvrant au moins deux secondes après échauffement. Les charges de la machine ne sont
pas contrôlées ; ces chiffres ne qualifient pas la fluidité des images affichées.

F2 reste en cours : reprise après redémarrage réel, dépôt multi-dossiers et unification de tous les chemins
d'ouverture, recherche globale, actions de fichiers et récupération sur sources lentes/déconnectées restent à
qualifier. Canvas agrégé et persistance de documents indépendants ne sont pas livrés par ce lot ; ils dépendent
de F3/F4. Les défauts historiques de F1, la qualification de performance de F6, F7 et F8 restent ouverts.

## Reprise de la vue multi-sources — 12 octobre

Le profil WebView conserve désormais un signet validé de la requête agrégée : son identité, son tri, ses filtres,
la photo active, son ancien indice et le mode Grille/Photo. Ce signet ne contient ni chemins locaux, ni snapshots
catalogue, ni images, ni caméra. La reprise ouvre la même requête à sa révision actuelle et résout l'identité stable
de la photo à son nouvel indice global, même hors de la première page. Une cible retirée ou filtrée revient à
l'indice sauvegardé, borné au résultat actuel. Les nouvelles ouvertures et changements de contexte invalident
les résultats tardifs. Sans signet agrégé, l'accueil reste vide ; une session de fichier autonome garde la priorité.

Les watchers des sources choisies sont restaurés sans appliquer au chrome le dossier retourné par l'adaptateur
legacy. Un changement de contexte explicite efface le signet, tandis que le démontage du propriétaire conserve
la reprise. Les erreurs de stockage et signets invalides ne bloquent pas le démarrage. Les snapshots restent
hors de Zustand ; seule la préférence de mode est observée dans le store de chrome.

La [synthèse du lot](../../artifacts/v1-finalisation/source-resume-2026-10-12-summary.json) conserve les preuves
du test à deux processus : 600 images, deux dossiers, filtre de note et tri décroissant, photo à l'indice 599,
identité de requête conservée, fenêtre Photo bornée et un seul élément dans la scène native. Un ajout réel de fichier
après redémarrage est réconcilié par le watcher et actualise la requête sans perdre la photo active. Les deux phases
possèdent leurs rapports JUnit distincts. La migration du nom de catalogue legacy conserve aussi les identités.

La recette native a permis d'atteindre un défaut jusqu'alors masqué par l'échec de focus : les options de portée
étaient cachées pour un dossier catalogue actif extérieur aux choix agrégés. Elles sont maintenant accessibles
quand sa portée est vérifiée, sans exposer des commandes catalogue pour une session d'image autonome. La régression
navigateur couvre ce cas ; les rapports rouges initiaux et la reproduction native isolée restent conservés.
La suite native des sources passe désormais ses 12 tests. Ce passage ne clôture pas les défauts intermittents
historiques de F1 ni les qualifications matérielles, visuelles et Windows.

Le [rapport optimisé de coordination](../../artifacts/v1-finalisation/source-resume-coordination-2026-10-12.json)
mesure la reprise et la sélection globale pour 10 000/50 000 éléments et 24 sources avec les vrais propriétaires
frontend compilés et minifiés. Ses ports sont synthétiques et immédiats : il exclut stockage réel, SQLite, IPC,
disque, décodage, React, GPU et frame. Les charges de la machine ne sont pas contrôlées et aucun budget n'est modifié.
La reprise seule vaut environ 0,034 ms au p95 dans ce protocole. La sélection globale affiche un p95 plus élevé
que dans le lot précédent, mais la [comparaison alternée des deux bundles](../../artifacts/v1-finalisation/source-resume-selection-comparison-2026-10-12.json)
ne reproduit pas ce contraste : p95 de 23,741/25,077 ms après contre 29,879/30,948 ms avant sur 50 000 éléments,
avec les mêmes fixtures et le même wrapper. Les deux rapports bruts et les hashes des bundles sont conservés.
Cette comparaison ne contrôle pas les autres charges de la machine et ne qualifie pas F6.

F2 reste en cours : dépôt multi-dossiers, unification des entrées OS/sélecteur/dépôt, recherche globale, actions de
fichiers, sélection multiple après redémarrage et qualification des sources lentes/déconnectées. Le signet restaure la photo active ; il ne restaure pas
une sélection multiple complète, une caméra ou un document Canvas. Ces exigences restent dans les parcours
concernés de F3 à F7. F1 et F8 restent ouverts ; le but global conserve son périmètre initial.

## Entrées dossiers unifiées — 12 octobre

Le sélecteur multi-dossiers, les dépôts natifs, les ouvertures de dossiers par macOS et les arguments de démarrage
alimentent maintenant le même gestionnaire de scans. Un avis natif conservé avant la souscription de la WebView
est consommé une seule fois ; une nouvelle entrée en attente libère la capacité précédente. Les scans restent
bornés à deux travailleurs. Un ajout par le sélecteur conserve le contexte courant ; plusieurs dossiers choisis
sur l’accueil ouvrent « Toutes les sources ». Les intentions natives d’ouverture activent leur vue après les scans.

La retraite d’une session Photo vérifie la révision native d’ouverture avant de libérer les ressources du worker.
Une image ouverte plus récemment garde ainsi sa session ; les dossiers scannés restent disponibles. Une préparation
échouée ou dépassée libère son lot, un dépôt pendant un ajout est signalé et libéré, et recliquer sur le regroupement
actif conserve sa sélection. La branche d’ouverture OS garde la condition de plateforme requise par Tauri.

Le [bilan des entrées](../../artifacts/v1-finalisation/source-intake-2026-10-12-summary.json) rapporte 911 tests Rust,
776 tests frontend, 78 tests navigateur, 37 validateurs locaux, Clippy strict dans les deux configurations et React
Doctor à 84/100. Les 13 cas natifs des sources contiennent 12 réussites et un échec de focus clavier : la session
macOS est verrouillée, constat conservé séparément. Les parcours ajoutés d’ouverture groupée, LaunchServices et
protection d’une nouvelle image passent. Le démarrage avec deux dossiers avant la WebView, le dépôt ciblé et la
reprise dans deux processus distincts passent également. Le rouge clavier reste à qualifier après déverrouillage.

Les mesures optimisées de coordination donnent un p95 de 2,250/100,375 µs pour 2/24 dossiers du sélecteur et de
4,583/133,583 µs pour une entrée externe. Les petites séries atteignent 100 000 échantillons en 225/244 ms ; les
séries à 24 sources durent deux secondes. La préparation native prend un p95 de 2,792/45,167 µs pour 1/24 capacités.
Les rapports conservent tous les percentiles, durées, SHA, empreintes source et identité machine. Ces mesures
excluent disque, décodage, React, GPU et frame ; la charge hôte n’est pas contrôlée et aucun budget n’est modifié.

F2 reste ouvert pour la reprise de toute la multi-sélection, la recherche et les actions de fichiers globales,
les volumes lents/déconnectés, les refus d’accès et la cohérence de navigation entre sources. Le geste physique de
dépôt et Windows restent à qualifier. Les défauts historiques de F1 et les lots F3 à F8 restent dans le périmètre
initial ; ce lot ne constitue pas une qualification de release.

## Recherche entre les sources — 12 octobre

La palette recherche maintenant dans la vue active ou « Toutes les sources », avec le nom du dossier dans chaque
résultat. Le cœur Rust applique la portée, les filtres et le tri ; les résultats sont classés par pertinence et gardent
leur vrai indice dans la vue navigable. Les commandes retournent au plus 100 métadonnées, la palette en demande 40.
L’identité de requête reste distincte des vrais dossiers et localisations. Les notes et documents de recherche
invalident les révisions concernées ; un résultat périmé ou une intention remplacée ne peut pas ouvrir Photo.

Une ouverture hors filtre charge une fenêtre de cinq images au maximum et garde une référence à la vue initiale :
tri, filtre, fenêtre et sélection. Le retour relit les métadonnées natives, retire les identités supprimées et conserve
le signet en cas d’erreur. Cette référence optionnelle reste compatible avec les signets v1 existants et survit à un
redémarrage réel. Une vue Photo devenue vide restaure la grille d’origine. La caméra et le rendu restent natifs.

Le [bilan de ce lot](../../artifacts/v1-finalisation/source-search-2026-10-12-summary.json) rassemble les tests,
les rapports initiaux rouges et les empreintes source. Le test v17 prépare sa note avec le SQL historique de v16,
sans changer ses assertions de rollback ou de conservation. Les fixtures natives isolent leurs trois dossiers dans
le profil temporaire du runner ; elles ne qualifient pas les volumes déconnectés. Le rouge clavier macOS reste
conservé tant que la session est verrouillée.

Le benchmark a révélé une jointure qui rescannait les correspondances FTS pour chaque localisation. Un test
interrompt désormais la recherche dense de 1 000 images si elle dépasse deux millions d’instructions SQL ; il était
rouge avant la correction. Les correspondances sont maintenant matérialisées une fois. Les
[rapports avant/après](../../artifacts/v1-finalisation/source-search-performance-comparison-2026-10-12.json)
conservent les mesures brutes : p95 dense de 1 674,47 à 26,36 ms pour 1 000 images ; 249,05 ms pour 10 000 et
960,52 ms pour 50 000 après correction. Les cas clairsemés et filtrés sont également mesurés, avec tous les
percentiles, durées, effectifs, SHA et identité machine. La comparaison couvre seulement 1 000 images : les essais
initiaux à grande échelle ont été arrêtés. Les mesures portent sur le SQL en mémoire, excluent disque, IPC, décodage,
GPU et frame, et gardent les budgets existants. La recherche de 50 000 images reste autour d’une seconde ; F4 doit
encore améliorer son indexation et ses caches.

F2 reste en cours pour la reprise de la multi-sélection ordinaire, les actions de fichiers entre sources, les volumes
lents/déconnectés et les refus d’accès. Les gestes physiques, Windows, les défauts historiques de F1 et les lots F3
à F8 conservent leur place dans le périmètre initial. Ce lot ne constitue pas une qualification de release.

## Reprise de toute la sélection — 12 octobre

Le signet ordinaire conserve désormais toutes les identités sélectionnées, l’image active, l’ancre et la taille de
fenêtre. Les anciens signets v1 restent lisibles. Au redémarrage, le cœur Rust vérifie jusqu’à 50 000 identités
contre l’ordre natif courant, après filtre et tri. Il conserve les membres encore présents, remplace une cible
supprimée et garde une sélection volontairement vide. Les identités hors de la fenêtre ne sont pas perdues.

La reprise recharge une fenêtre bornée autour de l’image active ; Photo reste limité à cinq métadonnées résidentes.
Une fermeture, un changement de vue ou une sélection directe interrompt l’adoption d’une réponse retardée. Le
signet ne contient ni chemins d’origine, ni pixels, ni caméra. Le rendu et la navigation physique restent natifs.

Le [bilan de reprise](../../artifacts/v1-finalisation/source-selection-2026-10-12-summary.json) rattache 919 tests
Rust, 795 tests frontend et 79 tests navigateur au contenu courant. Clippy strict passe dans les configurations
par défaut et toutes fonctionnalités ; les 37 validateurs locaux passent, et React Doctor reste à 84/100.
La recette à deux processus vérifie 600 images
sélectionnées dans deux dossiers, l’image active à l’indice 599, l’ancre, les filtres, le tri et les watches restaurés.
Un ajout réel de fichier conserve cette sélection. Les deux phases de recherche et retour passent aussi. La suite
des sources compte 13 réussites et un échec clavier pendant le verrouillage macOS : au total, 17 cas natifs passent
et un reste rouge. Les rapports initiaux et l’état de verrouillage sont conservés.

Une régression ciblée a reproduit l’adoption d’une ancienne sélection lorsque sa fenêtre était chargée sur une
nouvelle révision du catalogue. La reprise vérifie maintenant cette révision avant d’adopter la sélection ; l’erreur
conserve le signet. Les réponses retardées après une autre intention utilisateur restent également couvertes.

Le [rapport optimisé](../../artifacts/v1-finalisation/source-selection-optimized-2026-10-12.json) mesure neuf cas :
1, 512 ou toutes les identités sélectionnées, dans des catalogues de 1 000, 10 000 ou 50 000 images réparties entre
24 sources. Le p95 va de 20,93 à 23,08 ms pour 1 000 images, de 197,17 à 199,95 ms pour 10 000, et de 1 156,72 à
1 228,00 ms pour 50 000. Les petites séries atteignent 100 échantillons avant deux secondes ; les grandes en ont 20. Les rapports conservent p50/p95/p99/max, durée, SHA, empreinte source et machine. Le protocole utilise un
catalogue synthétique en mémoire, exclut disque, stockage du signet, IPC, décodage, GPU et frame ; la charge hôte
n’est pas contrôlée. Aucun budget n’est modifié. Il ne dispose pas d’un protocole historique comparable et ne
qualifie pas la fluidité de l’interface. Le coût de reconstruction de l’ordre global reste à réduire dans F4/F6.

Le lot suivant ci-dessous livre la corbeille/restauration d'un fichier dans une vue agrégée. Le renommage entre
sources, les volumes lents/déconnectés et les refus d'accès restent ouverts dans F2. F1 et F3 à F8 conservent leur
périmètre ; la reprise de sélection ne constitue pas une qualification de release.

## Actions de fichiers dans les vues agrégées — 12 octobre

La corbeille retire maintenant la localisation physique sélectionnée et ses alias de dossiers imbriqués. Une copie
distincte reste visible, même si elle possède la même identité d'asset. Le schéma 19 conserve la localisation,
les références de board et l'identité d'élément de requête pendant cette indisponibilité réversible. Les scans
d'absence ordinaires préservent ce marqueur ; une observation du fichier restauré le remet disponible. La migration
18 vers 19 et son rollback sont couverts, ainsi que le maintien de la fixture historique du schéma 16.

Sur macOS, la vraie corbeille utilise le reçu privé renvoyé par le système, même en présence d'un nom déjà occupé.
La restauration refuse d'écraser un fichier à son ancien emplacement. Les opérations lentes passent dans une tâche
native bloquante qui conserve le permis partagé avec les scans jusqu'à la réconciliation catalogue. L'historique de
la session garde le reçu si la mise à jour catalogue échoue et distingue une restauration physique déjà effectuée.
La fermeture forcée entre ces étapes reste à traiter avec un journal durable.

Le propriétaire de requête capture le contexte de l'action, relit sa révision actuelle puis réconcilie toute la
sélection. La suppression de la photo active garde le mode Photo et choisit un voisin dans une fenêtre bornée.
Un changement de source ou une nouvelle sélection invalide les réponses tardives. Le résolveur des actions conserve
les localisations distinctes ; le classement continue de dédupliquer les assets. Le chrome empêche les doubles
mutations en attente et annonce progression ou erreur dans le contexte concerné.

La [synthèse du lot](../../artifacts/v1-finalisation/source-file-actions-2026-10-12-summary.json) conserve 922 tests
Rust réussis et 11 ignorés, Clippy strict sur tout le workspace avec et sans toutes les features, 809 exécutions
de tests frontend, 80 tests navigateur et 20 exécutions macOS réussies. Ces dernières comprennent le scénario
corbeille exécuté seul puis dans les 15 tests des sources, ainsi que quatre étapes de reprise à deux processus.
Le scénario réel restaure les octets des trois fichiers et leurs identités de requête ; les reprises conservent
la sélection de 600 images et le contexte temporaire de recherche. Le test de focus clavier passe dans cette
recette. Ses anciens échecs pendant le verrouillage restent consignés et les autres défauts historiques F1 restent
ouverts. React Doctor reste à 84/100 avec ses diagnostics existants.

Le premier journal navigateur contenait une erreur de hook de contrôle console malgré un rapport XML vert : il
est conservé et ne sert pas de qualification. Les erreurs de corbeille déjà traitées par le chrome sont maintenant
des avertissements diagnostiques ; deux régressions unitaires rouges puis vertes couvrent ce comportement, et le
nouveau passage navigateur ne contient plus d'erreur inattendue. Les erreurs initiales de fixture native, typage,
lint et Clippy restent également conservées. Le validateur SQLite vérifie maintenant la contrainte de disponibilité
et l'invalidation des seules requêtes concernées, y compris une écriture sans changement. Les 37 validateurs locaux
passent après mise à jour de ce contrat et assainissement des nouveaux journaux.

Les [rapports optimisés comparés](../../artifacts/v1-finalisation/source-file-actions-performance-comparison-2026-10-12.json)
conservent les neuf cas précédents et nouveaux avec leurs percentiles, échantillons, durées, SHA et machine. Pour
50 000 images, le p95 actuel vaut 1,10 s avec une seule sélection, 1,53 s avec 512 et 2,19 s avec toutes, contre
1,16/1,16/1,23 s auparavant. Le dernier cas augmente de 79 % dans ces mesures séquentielles. La charge hôte n'est
pas contrôlée et la cause de cette différence n'est pas établie ; aucun budget n'est augmenté. Le protocole mesure
la reconstruction et la réconciliation metadata en mémoire, excluant disque, actions de fichiers, IPC, décodage,
GPU et frame. Il ne qualifie pas la fluidité. La reconstruction globale et cette régression restent à diagnostiquer
et réduire dans F4/F6, avec les deux rapports bruts conservés.

F2 reste ouvert pour le renommage par lot entre sources, le journal durable de corbeille et la reprise après
interruption/remplacement, les volumes lents/déconnectés et les refus d'accès. La recette Windows reste requise ;
l'adaptateur actuel ne permet pas l'annulation de corbeille Windows. F3 doit ensuite livrer les documents moodboards
indépendants selon l'ADR 31 ; F4 à F8 gardent leurs critères de sortie initiaux. Ce lot ne clôture pas la V1.

## Préparation du renommage agrégé : alias cohérents — 12 octobre

Le renommage existant ne modifiait que la localisation choisie. Un fichier du dossier enfant restait donc catalogué
sous son ancien nom dans le dossier parent, jusqu'à un rescan. Une régression rouge avec vrais fichiers a reproduit
ce défaut. Le commit catalogue prépare maintenant les autres localisations vérifiées et disponibles du même chemin
physique dans la transaction. Il conserve leur racine réelle, leurs identités et leurs classements propres ; une
copie située ailleurs reste inchangée. Les clés de destination sont uniques par racine. Le rafraîchissement des
documents de recherche couvre les racines affectées et le journal conserve son compte de mutations physiques,
distinct du nombre de localisations mises à jour.

Le lookup effectue un passage catalogue par lot et réutilise les chemins natifs des racines. Des preuves d'alias
contradictoires ou un conflit catalogue dans une autre racine refusent le commit sans mise à jour partielle. Les
six frontières du commit sont couvertes avec un alias supplémentaire ; chaque rollback garde les anciennes clés
et le journal récupérable. Le renommage puis son inverse conservent les identités d'élément de requête et les octets
des originaux. Les localisations déjà marquées indisponibles gardent la politique de disponibilité du lot précédent ;
leur récupération et les remplacements restent dans le périmètre ouvert de F2.

La [synthèse du lot](../../artifacts/v1-finalisation/source-rename-overlap-2026-10-12-summary.json) conserve 925 tests
Rust réussis et 11 ignorés, Clippy strict avec et sans toutes les features, 809 exécutions frontend et 80 tests
navigateur. La recette native courante comporte 20 exécutions : 19 passent, et le test de focus clavier reste rouge
alors que macOS signale l'écran verrouillé. Le nouveau scénario passe dans les 16 tests des sources ; il arrête les
watchers de la fixture avant la confirmation afin qu'un rescan ne répare pas les alias. Il utilise le vrai panneau,
la confirmation, l'aperçu d'annulation et la requête d'origine. Les quatre étapes de reprise à deux processus passent
également. Les 37 validateurs locaux, les formats Rust/TOML/frontend et les types passent ; React Doctor reste à
84/100. L'essai ciblé préalable reste conservé séparément. Le premier passage complet
a aussi révélé une course de fixture : l'admission des sources précédait la fin des scans et l'activation agrégée.
La fixture attend maintenant ces résultats visibles avant de choisir le dossier vide. Aucun retry ni budget augmenté.

Le [contrat du renommage multi-sources](../adr/0033-recoverable-multi-source-renames.md) conserve le résultat attendu :
un propriétaire explicite racine/requête, les racines figées par entrée, une seule opération atomique et récupérable,
un historique agrégé, Undo/Resume et le raccord à la sélection complète du panneau. Ce socle n'est pas encore
implémenté : l'opération durable et le hook existants restent limités à une racine. La correction des alias est un
prérequis et ne clôture pas le renommage agrégé. Le permis natif partagé avec les scans doit aussi couvrir cette
future opération pendant tout son travail bloquant et sa réconciliation.

La qualification ci-dessus porte sur la correction catalogue ; elle ne fournit pas de nouvelle mesure de frame ou
de débit. La régression de performance à 50 000 éléments consignée au lot précédent reste ouverte dans F4/F6.
La corbeille durable, les sources indisponibles, la recette Windows, les autres défauts F1 et F3 à F8 restent ouverts.

## Règles de suivi

Les preuves fonctionnelles, les preuves de performance et la validation d'une plateforme sont distinctes. Après chaque
lot, mettre à jour son état et citer les rapports concernés. Ne pas effacer un échec historique, modifier un contrat
public `data-testid`, déplacer le rendu dans React, transmettre des pixels par Tauri ou ajouter un runner hébergé.
Le but global reste actif jusqu'à la vérification de chaque exigence ci-dessus et de chaque porte de livraison applicable.

F2, socle du journal multi-sources du 12 octobre : la migration additive 20 distingue le propriétaire racine du
propriétaire requête, sans placer une identité de requête dans un champ racine. Chaque entrée conserve sa vraie
racine et les preuves natives du dossier. La préparation valide révision, appartenance et profondeur dans une
transaction immédiate, puis réserve les racines et chemins contre une opération concurrente. Le plan commun
numérote tout le lot et déduplique les alias physiques, en conservant les copies distinctes.

Les régressions Rust vérifient deux dossiers réels, un contexte périmé sans déplacement, les alias parent/enfant,
l'exclusion entre opérations racine/requête, une migration interrompue et les protections de provenance. Les
interruptions après staging, publication et avant commit sont reprises après réouverture, même après retrait d'un
membre ; l'annulation crée un inverse exact de tout le lot. Les parcours et autorisations Tauri, l'historique de
requête, la sélection hors page du panneau et sa qualification E2E restent à livrer suivant l'ADR 33. F2 reste ouvert.
Aucune amélioration de latence image ou de performances de rendu n'est revendiquée par ce socle.

Recette du socle : 932 tests Rust, 809 exécutions frontend, 80 tests navigateur et Clippy strict par défaut/toutes
fonctionnalités passent. Le scénario natif du panneau conserve un échec avant son ouverture : le total agrégé reste
à zéro alors que les dossiers enfant et copie affichent chacun une image. Le passage instrumenté suivant réussit
sans correction du produit ; cet échec intermittent reste rouge. Le
[bilan du journal](../../artifacts/v1-finalisation/source-rename-owner-2026-10-12-summary.json) distingue les preuves
du moteur, la persistance native et ce défaut de chargement encore à diagnostiquer. F2 et la qualification native
restent ouverts.

F2, historique et rapports du journal multi-sources du 12 octobre : le catalogue expose maintenant un historique
paginé et un statut dans un espace de requête distinct de celui des dossiers. Les curseurs refusent une autre requête,
les preuves de propriétaire manquantes arrêtent la lecture et le retrait d'une source conserve l'historique. Le moteur
produit des rapports avec les vrais dossiers de chaque entrée et uniquement des noms de fichiers neutralisés. Les
états proposent Undo, Resume ou une revue de la requête. Une reprise confrontée à un fichier tiers conserve les
originaux et rend l'intervention visible. Les contrats et autorisations Tauri, le permis de scan partagé et le panneau
agrégé restent à raccorder ; ce lot ne livre pas encore leur parcours utilisateur.

Le défaut natif du compteur agrégé à zéro reste ouvert : les séries de diagnostic n'ont pas recapturé l'erreur,
y compris une série avec un délai artificiel entre la lecture de l'en-tête et de la page. Les traces temporaires ont
été retirées. Aucun correctif produit n'a été établi ; les passages ultérieurs ne convertissent pas l'échec original
en réussite. La recette globale de ce nouveau socle est conservée séparément de celle du journal propriétaire.

Le [bilan de l'historique et des rapports](../../artifacts/v1-finalisation/source-rename-query-history-2026-10-12-summary.json)
relie 934 tests Rust exécutés sans retry, 809 exécutions frontend, Clippy strict par défaut/toutes fonctionnalités,
37 validations locales et React Doctor 84/100. Le job initial s'est arrêté sans résultat terminal pendant un timeout
WebDriver sur une commande clavier ; son rapport navigateur était incomplet et le handle Portly avait disparu à
la reprise. Une exécution indépendante des étapes restantes livre 80 tests navigateur et les trois phases natives
renommage/annulation puis redémarrage. Aucun correctif produit n'a été appliqué entre ces observations. Le timeout
clavier et le compteur natif intermittent restent ouverts ; ces passages ne rendent pas la qualification globale
verte. F2 reste en cours et les exigences F1/F3–F8 restent dans le périmètre de l'objectif.

F2, commandes de lecture du renommage agrégé du 12 octobre : trois commandes Tauri dédiées exposent l'historique,
le statut et les rapports dans l'espace `queryId`. Les contrats Effect vérifient les limites, les curseurs et la
cohérence de la page ou du rapport. Le lecteur valide les demandes avant I/O, refuse une réponse d'une autre
requête/opération et conserve l'erreur initiale sans retry. Les localisations distinctes d'un même asset restent
permises. Les tests natifs de sérialisation font circuler un vrai lot de deux dossiers après retrait des sources.

Le [bilan des commandes de lecture](../../artifacts/v1-finalisation/source-rename-query-read-2026-10-12-summary.json)
conserve 936 tests Rust sans retry, 821 exécutions frontend, 80 tests navigateur, Clippy strict dans les deux
configurations, les 37 validations locales et React Doctor 84/100. Le scénario natif du panneau reproduit le
compteur 0 au lieu de 2 avant les nouvelles assertions et reste rouge. Les deux phases de redémarrage passent.
Un scénario natif indépendant invoque les trois nouvelles commandes après un vrai renommage de fichier et
vérifie l'exclusion d'une opération de dossier ; il passe. Ce résultat prouve la frontière de lecture et ne clôture
pas le défaut du panneau. L'aperçu/exécution/Undo/Resume multi-sources, les autorisations, le permis de scan partagé,
la sélection complète et le panneau restent à terminer. F2 et l'objectif F1/F3–F8 restent ouverts.

F2, changement de source depuis la vue agrégée du 12 octobre : le contrôleur comparait l'identité de la vue
« Toutes les sources » (`rootId: null`) au dossier conservé dans le store. Après l'ouverture d'un premier dossier,
il rejetait donc le chargement du dossier suivant et conservait le statut de sélection. Le contrôle de réponse
capture maintenant l'identité réelle du store au départ de l'ouverture ; la garde du dossier affiché reste
distincte. Une autre ouverture qui remplace cette identité invalide toujours une réponse tardive.

Trois régressions exercent le véritable hook : dossier différent, retour au même dossier depuis la vue agrégée
et remplacement du dossier pendant le chargement. Deux échecs sont conservés avant correction. La recette native
attend aussi l'identité du dossier enfant et ses assets, car parent et enfant ont le même compteur. Elle vérifie
le renommage sous le bon propriétaire, l'annulation, les références agrégées et le retour au dossier conservé.

Le [bilan du changement de source](../../artifacts/v1-finalisation/source-switch-2026-10-12/summary.json) conserve
824 exécutions frontend, 80 tests navigateur, trois parcours natifs macOS, les 37 validations locales, le format,
le lint, les types et React Doctor 84/100. Les sondes temporaires sont retirées du code et le prototype de diagnostic
est déplacé sous `artifacts/`. Ce lot ne modifie pas le moteur Rust ni les performances du viewport ; le socle de
936 tests Rust reste documenté dans le bilan précédent. Le défaut intermittent du compteur agrégé et le timeout
historique des actions clavier restent ouverts, sans conversion des échecs antérieurs en réussites. L'autorisation
et les commandes de mutation agrégée, le permis de scan partagé, la sélection complète et le panneau restent à
livrer ; F1, F2 et F3–F8 restent dans l'objectif actif.

F2, permis natif de renommage et de scan du 12 octobre : l'exécution, l'exécution d'Undo et Resume passent par
un même exécuteur détaché. Il acquiert le verrou de mutation et le permis partagé avec les scans manuels,
watchers et la corbeille, puis transfère les deux dans la tâche bloquante. L'annulation de l'appelant IPC ne
libère pas ces permis pendant la publication des fichiers et la réconciliation du catalogue. Les deux
régressions Rust échouent avant correction. Un scénario Tauri met un scan en pause dans un dossier et confirme
un renommage dans un autre : l'ancien binaire publie trop tôt ; le nouveau attend la libération du scan.

Le [bilan des permis de scan et de renommage](../../artifacts/v1-finalisation/rename-scan-permit-2026-10-12/summary.json)
conserve 938 tests Rust sans retry, Clippy strict par défaut/toutes fonctionnalités, 825 exécutions frontend,
80 tests navigateur, six exécutions natives macOS, les 37 validations locales et React Doctor 84/100. Les trois
scénarios de renommage du smoke sont filtrés explicitement et vérifient aussi Undo, Resume et la récupération
au démarrage. Une régression supplémentaire corrige l'échappement des marqueurs d'assainissement dans les XML
d'échec ; l'original invalide reste conservé avec une copie réparée, sans changement de verdict.

Les JSON optimisés avant/après mesurent uniquement l'acquisition des permis, l'envoi à une tâche bloquante et
son retour, sans fichiers, SQL, IPC ou GPU. Ils conservent percentiles, maximum, durée, nombre d'échantillons,
SHA, empreinte source et identité machine. La baseline suit l'extraction de l'exécuteur commun et précède la
prise du permis de scan. Les workloads externes ne sont pas contrôlés ; aucun budget ni débit n'est déclaré
qualifié. L'intégration du renommage agrégé doit réutiliser cet exécuteur. Son autorisation, ses commandes de
mutation, la sélection complète et le panneau restent à livrer, ainsi que les autres exigences de F2 et F1/F3–F8.
Le compteur agrégé intermittent et le timeout clavier historique restent ouverts, sans correction causale établie.

F2, frontière de mutation agrégée du 12 octobre : cinq commandes Tauri dédiées couvrent aperçu, aperçu d'Undo,
confirmation, préparation de Resume et Resume. Leurs registres bornés restent distincts des confirmations de
dossier et lient le jeton à la requête, à sa révision capturée, à l'opération et au plan. Une demande étrangère ne
consomme pas la bonne autorisation. La confirmation historique de dossier refuse désormais explicitement une
opération de requête, même avec son hash public correct ; la lecture du propriétaire sémantique reste dans le
catalogue Rust. Les mutations réutilisent l'exécuteur commun et ses permis natifs détenus par la tâche bloquante.

L'aperçu résout tous les identifiants d'affichage demandés dans Rust par blocs de 5 000, avec une limite explicite
de 10 000 et sans troncature. Une fixture de 5 001 vrais fichiers vérifie le dernier élément et sa numérotation.
Les contrats Effect et le mutateur vérifient les deux frontières, refusent les DTOs de dossier, corrèlent les
réponses et conservent les erreurs sans retry automatique. Le scénario Tauri exécute un vrai lot de deux dossiers,
refuse une requête étrangère puis l'ancienne confirmation de dossier, rejoue le résultat durable, annule exactement
le lot, interrompt une préparation durable et reprend après retrait d'une source. Les jetons en mémoire expirent
après cinq minutes ou peuvent être évincés à capacité ; l'historique, les rapports et une nouvelle préparation de
Resume servent à la récupération après redémarrage.

Le [bilan des commandes de mutation agrégée](../../artifacts/v1-finalisation/query-rename-mutation-2026-10-12/summary.json)
conserve 944 tests Rust sans retry, Clippy strict dans les deux configurations, 835 exécutions frontend, 80 tests
navigateur, sept scénarios natifs macOS dans la recette et un passage direct initial des nouvelles commandes.
Les 37 validations locales, le format, le lint, les types et React Doctor 84/100 passent. Les scénarios existants de
lecture, renommage/Undo de dossiers chevauchants, permis partagé, Resume et récupération au démarrage passent.
Il n'y a pas de nouvelle mesure de viewport, cache, renderer ou scheduler ni de prétention de débit de publication.

Cette frontière native ne livre pas encore le panneau agrégé. Restent la capture frontend de la sélection complète,
le fencing de génération, le panneau et son historique, la confirmation, les erreurs, la récupération après
redémarrage et leurs E2E. Le compteur natif intermittent, le timeout clavier historique, les autres exigences de
F2 et F1/F3–F8 restent dans l'objectif actif ; les succès présents ne remplacent pas leurs échecs antérieurs.

### Panneau de renommage agrégé — 12 octobre 2026

Le panneau compact est désormais partagé par les parcours Dossier et Toutes les sources, avec des drivers typés
qui gardent leurs commandes, propriétaires et capacités distincts. L’ouverture capture toutes les identités
sélectionnées, même hors de la fenêtre résidente, avec la révision et la vue. Des générations monotones invalident
les réponses après changement de sélection ou de tri, même lors d’un retour A → B → A ; les échos natifs identiques
et l’actualisation du lot ne comptent pas comme une nouvelle intention. La limite de 10 000 images est explicitée
avant l’I/O sans tronquer la sélection.

L’aperçu et le rapport affichent le nom de chaque source. Le panneau expose confirmation, historique, Undo et
Resume, conserve les hints de récupération propres au dossier et restaure le focus à la fermeture explicite.
La capture visuelle a montré l’étirement des petites listes ; les lignes sont maintenant fixées à 44 px, vérifiées
par leur position réelle dans l’E2E navigateur. Les six régressions de session couvrent notamment 5 001 identités
pour seulement 512 lignes résidentes et le rejet des réponses tardives.

La recette navigateur complète passe 82 tests. Les validations locales passent, avec 841 exécutions de tests
frontend et React Doctor à 84/100. Le [bilan du panneau agrégé](../../artifacts/v1-finalisation/query-rename-panel-2026-10-12/summary.json) conserve
la recette native finale rouge : six scénarios passent et deux échouent avant l’ouverture du panneau. Le nouveau
parcours n’obtient pas ses deux images ; le parcours chevauchant retrouve le total 0. Les commandes agrégées,
le permis partagé et les trois parcours Root de renommage/Resume/récupération au démarrage passent.
Le passage isolé initial du panneau a exercé les fichiers réels, Undo et Resume après retrait de source sur le
contenu antérieur aux corrections d’espacement/hints ; il reste auxiliaire et ne qualifie pas le parcours courant. Les premiers rapports rouges sont conservés : deux attentes du libellé Dossier,
et une exécution interrompue après un changement de hook pendant le rechargement à chaud.

Restent la récupération du panneau agrégé après redémarrage du processus, le défilement d’un grand aperçu et
sa publication hors page dans le panneau natif, les volumes indisponibles/permissions et la corbeille durable.
Le compteur agrégé intermittent, le timeout clavier historique, F1 et F3–F8 restent ouverts. Ce lot ne qualifie
ni Windows ni la V1 complète et ne modifie aucun budget de performances.

### Restauration d'un signet obsolète — 12 octobre 2026

La sonde I/O native s'est arrêtée au premier échec : après un passage réussi, le nouveau catalogue recevait
quatre lectures de la même ancienne requête, toutes rejetées comme inexistantes. Aucune nouvelle requête
n'était créée à l'ajout des dossiers. Le workspace conservait `requested: true`, ce qui demandait à la gestion
des sources de préserver un contexte invalide. Cette trace établit la cause de cet échec ; elle ne qualifie pas
toutes les observations historiques du compteur à zéro.

Le correctif reconnaît seulement l'erreur native exacte de disparition de la requête demandée et conserve son
type à la frontière Effect. La restauration automatique libère alors son contexte et le writer existant retire
le signet obsolète. Les erreurs temporaires et étrangères conservent le signet. Une réponse tardive ne peut pas
effacer une nouvelle intention, y compris une réouverture de la même requête. Six nouvelles exécutions de
régression couvrent ces frontières. Le test natif recharge réellement le WebView avec un signet obsolète injecté,
puis vérifie son retrait et le panneau de renommage sur deux dossiers réels, Undo et Resume après retrait de source.
Les régressions causales échouent avant correction ; la sonde temporaire est retirée avant la recette finale.

Le [bilan courant](../../artifacts/v1-finalisation/source-entry-io-2026-10-12/summary.json) conserve 847 exécutions
frontend, 82 tests navigateur, dix exécutions natives macOS, les 37 validations locales et React Doctor 84/100.
Les dix exécutions comprennent les huit parcours ciblés de renommage/lecture/permis/Root et les deux phases
d'un redémarrage réel de SourceQuery. Ce dernier restaure un signet valide, 600 identités sélectionnées, Photo
hors page, le tri, le filtre et les watchers. Le panneau agrégé courant et le parcours des dossiers chevauchants
passent désormais. Les rapports rouges du lot précédent restent conservés.

La recette initiale termine avec le code 1 après les tests : son collecteur attendait deux noms XML obsolètes.
Les rapports réels par scénario sont récupérés dans les dossiers seed/verify sans relancer les tests ; cet échec
de copie reste distinct des verdicts JUnit. Le format, le lint et les types passent. Les 120 entrées Rust/Cargo
de l'inventaire qualifié restent identiques ; les 944 tests Rust, 12 ignorés et Clippy strict du lot parent sont
reconduits comme preuve antérieure, sans prétendre à une nouvelle exécution Rust.

Restent le redémarrage du journal de renommage agrégé via le panneau, le défilement d'un grand aperçu et sa
publication hors page en natif, les sources indisponibles/permissions et la corbeille durable. Les autres
observations historiques du compteur à zéro, le timeout clavier, F1 et F3–F8 restent ouverts. Ce lot qualifie
le parcours ciblé sur macOS ; Windows et la V1 complète restent à qualifier. Aucun budget de performances ne change.

### Journal agrégé après relancement — 12 octobre 2026

Le [scénario de redémarrage du panneau](../../artifacts/v1-finalisation/query-rename-panel-restart-2026-10-12/summary.json)
passe ses deux phases dans deux processus natifs distincts. La première confirme un lot sur deux dossiers réels,
puis interrompt durablement un second lot après préparation. La seconde constate la récupération automatique
au démarrage, la même requête et sa sélection, puis ouvre l'historique pour annuler les deux lots dans l'ordre
inverse. Les noms exacts, les octets de chaque fichier et les liens de chaque Undo vers son opération sont vérifiés.
Le runner exerce également la migration du catalogue depuis son ancien nom interne.

Ce scénario clôt la qualification ciblée du journal agrégé après un arrêt ordonné du processus avec un lot
préparé interrompu. Il n'ajoute pas de preuve de kill forcé à chaque frontière de publication ni de récupération
sur un volume indisponible. Les deux premiers précontrôles échouent sur le lint puis les types du nouveau test,
avant toute exécution native ; leurs logs restent conservés. Le scénario corrigé passe sans retry.

Le code applicatif reste identique au lot précédent, vérifié par empreintes : 847 exécutions frontend,
82 tests navigateur, les dix exécutions natives précédentes, les 37 validations locales et React Doctor 84/100
restent des preuves reconduites. Les deux nouvelles exécutions natives portent le total de ces deux lots à douze,
sans les présenter comme une nouvelle recette globale. Le format, le lint, les types et la sécurité des artefacts
passent sur le contenu courant.

Le prochain point F2 est le grand aperçu : défilement réel et publication des images hors de la page résidente
depuis le panneau natif. Les sources indisponibles, les permissions, la corbeille durable, les autres anomalies
historiques, F1 et F3–F8 restent ouverts. La qualification globale de la V1 et Windows reste à terminer.

### Grand aperçu et publication hors page — 12 octobre 2026

Le défaut de défilement est reproduit dans le navigateur : les espaces de virtualisation étaient appliqués à
la liste qui faisait elle-même office de zone de défilement. Avec le box-sizing global border-box, 300 lignes
forçaient cette zone à 12 716 px malgré sa limite de 264 px. Elle est maintenant distincte de la liste intérieure
qui porte les espaces. L'aperçu et le rapport gardent leurs lignes à 44 px, leur numérotation accessible et leurs
identifiants de test. Le même contrôle mesure désormais 264 px, parcourt le milieu et la dernière ligne, puis
confirme et annule le lot. Les deux régions de défilement ont un focus clavier visible ; les allowances du lint
restent limitées aux deux attributs tabIndex intentionnels.

Le scénario Tauri sélectionne 5 001 emplacements réels dans deux dossiers avec seulement 512 lignes résidentes.
Il vérifie l'aperçu avant mutation, le milieu et le dernier élément, publie les 5 001 fichiers, parcourt le rapport,
annule exactement le lot et vérifie tous les noms, tous les octets et la sélection complète conservée. Ce point
F2 est désormais qualifié sur macOS. Le
[bilan du grand panneau](../../artifacts/v1-finalisation/large-query-rename-panel-2026-10-12/summary.json) conserve
la régression causale rouge et les preuves courantes.

Les deux premiers essais navigateur échouent sur le montage du test, avant la géométrie : une hypothèse de fenêtre
résidente fixe, puis l'attente d'un index natif complet dans le navigateur. Ils restent rouges. Le navigateur
qualifie la géométrie sur 300 lignes synthétiques ; Tauri qualifie séparément les 5 001 fichiers hors page. Le premier
essai natif est interrompu à 60 secondes par le wrapper WDIO, qui capture le timeout avant le corps du test.
Le timeout de cinq minutes déjà déclaré dans ce nouveau test est déplacé au niveau de sa suite pour être effectif.
Le scénario corrigé passe ; l'ancien rapport de timeout et le nouveau rapport complet restent distincts.
Le délai par défaut des autres scénarios natifs et les budgets du renderer ne changent pas. Le lot ne prétend pas
qualifier le débit optimisé de publication.

Les 847 exécutions frontend, 83 tests navigateur, les 37 validations locales, le format, le lint, les types et
React Doctor 84/100 passent. Les treize exécutions natives courantes comprennent le nouveau grand lot, les
parcours existants de renommage/lecture/permis/Root et les deux recettes de redémarrage en deux phases.
Le moteur Rust reste identique au lot qualifié précédent : ses preuves restent
reconduites après vérification d'empreintes. Les sources indisponibles/permissions et la corbeille durable sont
les prochains points F2. Les autres anomalies historiques, F1, F3–F8, Windows et la qualification globale restent ouverts.

### Disponibilité et identité des dossiers choisis — 12 octobre 2026

Trois régressions sont reproduites avant correction : un dossier lisible créé au même chemin était annoncé
disponible malgré une identité native différente ; un résultat de watcher en échec ne rafraîchissait pas les
sources ; le retour du focus ne déclenchait pas leur vérification. Le contrôle natif compare maintenant l'identité
enregistrée du dossier, sa nature et sa lisibilité dans une tâche bloquante. La disparition temporaire conserve
le choix, sa portée d'analyse et les données du catalogue. Les sources sans identité native enregistrée gardent
leur ancien contrôle par chemin lisible ; ce cas ne prouve pas l'identité d'un remplacement.

La barre latérale conserve « Indisponible », l'annonce dans le nom accessible et propose « Vérifier les dossiers ».
Les résultats de watcher valides, y compris en échec, et le focus rafraîchissent la disponibilité. Un scan incomplet
ne réconcilie toujours pas la bibliothèque. Le parcours navigateur vérifie le retour au premier plan et le bouton
de récupération sans remplacer la requête ou ses images.

Le nouveau scénario natif admet deux dossiers réels. Il exerce disparition, remplacement lisible au même chemin,
refus de mettre à la corbeille le fichier de remplacement, retour du dossier original, refus de lecture POSIX et
réadmission explicite du dossier déplacé. La requête, toute la sélection, les identités d'image/localisation/élément,
note, classement, favori, étiquette et rectangle Canvas historique sont conservés. Il ne qualifie pas les futurs
documents moodboards indépendants. Les contrôles de retour au focus utilisent l'événement DOM ; le focus physique
reste à qualifier dans F1/F7.

La première attente native, puis sa sonde, échouent sur le remplacement. La sonde montre pourtant l'erreur native
d'identité attendue et aucun scan en attente. Le test comparait les compteurs indépendants des notifications OS
et de l'injection de dépassement ; leurs publications peuvent réécrire la dernière révision observée. La fixture
s'abonne maintenant avant l'injection et attend l'événement réellement publié pour sa racine. Les deux rapports
rouges restent conservés ; aucun code de watcher ni délai n'est modifié. Les premières erreurs de commande,
syntaxe, lint et de payload de test restent également distinctes des régressions causales.

Le [bilan de disponibilité](../../artifacts/v1-finalisation/source-availability-2026-10-12/summary.json) conserve
945 tests Rust réussis et 12 ignorés, Clippy strict par défaut et avec toutes les features, 849 tests frontend,
84 tests navigateur, 37 validations locales et React Doctor 84/100. Six tests natifs passent : disponibilité,
surveillance, deux retraits de source, corbeille/restauration et panneau de renommage agrégé. Le septième, portée
du scan, échoue avant son scan parce que la WebView n'acquiert pas le focus clavier. L'observation macOS en lecture
seule après ce test trouve la session verrouillée. Ce résultat reste rouge et demande une recette en session
déverrouillée ; les autres cas sont terminés séparément sans retry du cas en échec.

Les changements applicatifs Rust de ce lot se limitent à la disponibilité des sources ; caméra, rendu, culling,
LOD, cache et scheduler ne changent pas. Aucune mesure de performance ni hausse de budget n'est revendiquée.
Le journal durable de corbeille après redémarrage est le prochain lot F2. Débranchement réel, volumes lents,
révocation de confidentialité macOS et ACL Windows restent à qualifier. F1, F3–F8 et la livraison globale restent
ouverts, avec les échecs historiques conservés.

### Corbeille durable et récupération — 13 octobre 2026

Le catalogue reçoit un journal privé en schéma 21. L'intention précède le déplacement système ; le reçu exact
précède la publication de l'indisponibilité. Cette publication et la fermeture de l'opération sont atomiques.
L'annulation enregistre son intention avant la restauration, puis rétablit les disponibilités et ferme son
journal dans une transaction. Les références d'emplacement et leurs alias au même chemin restent protégés
pendant la réconciliation d'un scan. La migration conserve le catalogue, les notes, les positions Canvas et
le journal de renommage existant ; une migration volontairement interrompue revient au schéma 20 intact.

Le premier scénario natif en deux processus reproduit l'absence d'historique après relancement avec l'ancien
stockage en mémoire. La correction restaure le fichier, les identités de requête/image/emplacement/élément,
le classement, la note et le rectangle Canvas historique. Le test d'interruption avant persistance du reçu
révèle ensuite que l'application empaquetée ne peut pas énumérer la corbeille. Une référence Foundation privée,
créée avant mutation, permet de retrouver le fichier sans cette énumération ; son identité et son appartenance
au dossier de corbeille enregistré doivent correspondre. Le cas corrigé passe dans deux processus UI.

Une matrice séparée arrête cinq sous-processus Rust avec le signal 9 aux frontières de préparation, déplacement,
reçu persistant, préparation de restauration et fichier restauré. Elle utilise le même exécuteur Foundation et
le même journal. Les cinq frontières passent dans la première exécution et dans la recette courante, qui compare aussi les octets
et conserve les fixtures privées en cas d'échec. Elles restent distinctes d'un crash de fenêtre/WebView/IPC.
L'essai SIGKILL directement dans WebDriver reste rouge : son superviseur perd son application et ne qualifie pas
la phase de vérification. Les fixtures de retour d'erreur, les erreurs de compilation/lint et tous les rapports
natifs en échec restent conservés dans le [bilan de corbeille](../../artifacts/v1-finalisation/durable-trash-2026-10-12/summary.json).

La recette UI empaquetée constate aussi une opération système lente : le corps du scénario de déplacement prend
58,7 secondes et un échantillon de pile situe l'attente dans Foundation/DesktopServices, pendant la lecture de
propriétés et getattrlist. Les anciens timeouts à quinze secondes restent rouges. Une sonde bornée plus longue
atteint la frontière du reçu, mais sa phase de restauration reste rouge à son délai initial. Les délais de ce
nouveau scénario d'interruption sont maintenant explicites ; aucun budget du renderer ni délai d'un scénario
existant ne change. Cette lenteur reste à traiter et ne constitue pas une recette de performances optimisée.

Les 849 tests frontend, les 84 tests navigateur, les 955 tests Rust et Clippy strict par défaut et avec toutes les
features passent. Quatorze tests Rust sont ignorés dans la suite normale, dont les deux entrées de qualification
du crash natif exécutées séparément. Les trois scénarios natifs courants de corbeille/restauration, disponibilité
et watchers passent. React Doctor donne 81/100 sur toute l'application et 84/100 au périmètre des changements,
comme dans le lot parent. Aucun code React applicatif ne change dans ce lot. Les 37 validations locales, le format,
les types, le lint et la sécurité des artefacts passent.

Le statut détaillé de récupération, l'historique utilisateur, sa rétention et les remplacements de dossiers
restent à terminer. Les volumes débranchés/lents, les autorisations natives et Windows ne sont pas qualifiés.
Les anciennes anomalies de focus/capture/Canvas, F1 et F3–F8 restent ouvertes. Cette étape ajoute la durabilité
macOS ; elle ne clôt pas F2 ni la V1.

### Historique de corbeille — 13 octobre 2026

Le panneau est accessible depuis le menu du viewer et la palette, même sans bibliothèque ouverte. Il affiche le nom,
l’état, la date et une indication de récupération, par pages de vingt lignes. Les actions interrompues proposent
Réexaminer ; une opération terminée propose Restaurer. Retirer demande une confirmation, ne supprime aucun fichier et
reste interdit pour une opération inachevée. Les états chargement, attente, erreur et historique vide sont explicites,
avec conservation de la page affichée en cas d’erreur et retour du focus à la fermeture. Clair et sombre utilisent les
tokens Quiet Gallery existants. Les captures vérifient le nom long, l’alignement et l’absence de débordement.

Le catalogue conserve jusqu’à 256 entrées restaurées/annulées et protège jusqu’à 1024 opérations récupérables. Le retrait
d’une entrée conserve les références manquantes et le reçu physique. Un déplacement système refusé avant mutation
annule son intention quand l’original et son dossier correspondent ; remplacer le dossier de corbeille ne peut plus
rediriger une restauration avec un lien vers le même inode. Les deux défauts disposent de tests rouges puis verts.

Un troisième test rouge révèle une URL native de dossier déclarée comme fichier. Son indicateur est corrigé. Les tests
conservent les destinations occupées, dossiers et liens cassés, et vérifient identité, horodatage et octets. Cette
correction ne supprime pas l’attente native. L’essai de déplacement exclusif a été retiré après le même dépassement.

Les 90 cas navigateur, les 857 exécutions frontend, les 341 tests Rust des deux paquets touchés et Clippy strict workspace
par défaut/toutes features passent. Onze cas Rust restent ignorés/exclus dans ce périmètre. Les cinq arrêts SIGKILL
passent explicitement sur le code final. Le passage workspace antérieur compte 961 cas et 14 ignorés avant les nouveaux
tests d’URL ; le reste du source Rust est inchangé. React Doctor reste 84/100 et les 37 validations locales passent.

La recette native d’historique reste rouge : parcours global et hook de préparation au-delà de 60 secondes, puis reçu
préparé séparément dont la restauration dépasse les 15 secondes existantes. Le panneau reste réactif et le journal garde
l’intention de restauration. La session macOS est verrouillée ; ce fait ne confirme pas la cause de l’attente. Un
déverrouillage et une investigation des accès/appels natifs restent nécessaires. Les deux cas de disponibilité et
watchers ont passé dans la recette précédente du lot ; ils ne qualifient pas la restauration. Aucun délai ni budget de
performances n’est augmenté. Les profils isolés en échec restent privés et les rapports rouges sont conservés.

Le [bilan courant](../../artifacts/v1-finalisation/trash-history-2026-10-13/summary.json) distingue ces limites des résultats
verts. L’implémentation de l’historique et sa rétention sont présentes ; la récupération native, les volumes et droits
réels, Windows, F1 et F3–F8 restent ouverts. Cette étape ne clôt ni F2 ni la V1.

- F3, stockage des documents : migration 22 des tables communes `boards` / `board_nodes`, correspondance
  legacy à UUID stable, occurrences répétées et références privées conservées après disparition d'une source.
  Création, renommage, pagination bornée, caméra, révision et suppression récupérable sont disponibles dans le cœur Rust.
  Les schémas 16/17/18 et 21, les champs de groupes/notes existants, le rollback SQL et un arrêt SIGKILL pendant
  la migration sont couverts. Les tables à clé UUID évitent une recherche intermédiaire par rowid.
  [Rapport du lot](../../artifacts/v1-finalisation/moodboard-documents-2026-10-13/summary.json).
  F3 reste en cours : identifiants d'opération, retries idempotents, historique durable Annuler/Rétablir,
  mutations de nœuds et validation de hiérarchie restent à implémenter. Le modèle n'est pas encore exposé en IPC/UI ;
  le moteur, l'exploration spatiale et le parcours complet appartiennent aux étapes F4/F5 ouvertes.

- F3, commandes de composition : le schéma 23 ajoute un journal transactionnel et des reçus idempotents.
  Ajout/retrait, déplacements, taille, rotation/crop d'instance, notes Unicode, parentage de groupes, ordre et flags
  sont stockés avec révision attendue. Annuler/Rétablir et la caméra survivent à la réouverture ; la caméra conserve
  sa propre logique de navigation. La suppression d'un groupe trop grand échoue atomiquement, sans troncature.
  Les tests couvrent rollback tardif, sources disparues, branches redo écartées et trois frontières SIGKILL.
  [Preuves du lot](../../artifacts/v1-finalisation/board-operations-2026-10-13/summary.json).
  L'interface et le moteur ne consomment pas encore ces commandes : F3 reste en cours, avec le raccordement des
  gestes de groupe et opérations de masse natives, puis les exigences F4/F5 et leur parcours complet.

### Fondations spatiales des moodboards — 13 octobre 2026

Le schéma 24 ajoute un index RTree persistant par document, avec des rectangles canoniques en double précision.
Les triggers mettent à jour cet index dans la même transaction que les placements, les retraits et leur historique.
La migration remplit l’index à partir des documents nommés du schéma 23 ; les Canvas historiques restent conservés.
Les requêtes vérifient document, révision et bornes, puis filtrent les candidats par intersection du rectangle tourné
en `f64`. Les rectangles sans rotation utilisent leurs bords directs pour préserver les petites dimensions loin
de l’origine. Les pages contiennent au plus 256 nœuds et examinent au plus 1024 candidats géométriques ; une page
vide peut donc avoir une continuation. Le curseur est lié à la requête et à sa révision. Le tri SQLite peut examiner
tous les candidats d’une région très dense ; cette API ne constitue pas un chemin de frame synchrone.

Les bornes globales utilisent quatre recherches d’extrêmes indexées, sans hydrater le document ou ses textures.
Le hash spatial natif limite aussi chaque objet à 4096 cases et l’ensemble à un million d’entrées. Les objets qui
excèdent ces seuils restent testés dans une liste séparée, sans omission ni duplication. Le comportement au zoom
éloigné reste linéaire quand de nombreux objets passent dans cette liste ; ce plafond d’allocation ne remplace pas
le futur aperçu agrégé du board.

Le [bilan spatial](../../artifacts/v1-finalisation/board-spatial-2026-10-13/summary.json) conserve la recette et les
rapports optimisés. Le renderer doit encore séparer occurrences et ressources média, préserver les coordonnées
canoniques jusqu’au rebasing GPU, consommer ces pages et produire l’aperçu éloigné. Les commandes Cadrer tout /
Cadrer la sélection et le parcours UI complet restent à intégrer. F3, F4, F5 et la qualification V1 restent ouverts.

La recette courante de ce lot compte 970 tests Rust, 857 exécutions frontend et 90 tests navigateur réussis,
avec Clippy strict sur tous les targets/features et les budgets optimisés inchangés. Les bornes globales 50k
mesurent environ 0,009 ms au p95 ; la recherche locale 0,060 ms. Restreindre les candidats avant de lire les nœuds
ramène la page large de 29 à 10 ms et la page dense de 33 à 19 ms. Ce sont des mesures SQLite en mémoire ; elles
n’incluent ni disque, ni IPC, ni décodage, ni frames GPU, et les charges de l’hôte ne sont pas contrôlées.

La recette native garde huit cas réussis et quatre rouges : six Canvas et deux sources passent. Le scénario 10k
échoue au focus de la WebView après avoir atteint son Canvas profond et le mode Photo. La première animation
Gallery échoue au même contrôle avant son chargement des samples ; les deux cas suivants dépendent du contenu
que ce premier cas devait préparer. La session macOS est verrouillée au moment du contrôle, sans cause confirmée.
Aucun scénario inchangé n’est relancé, aucun délai n’est augmenté. Les XML rouges et le contexte sont conservés ;
F1 et la qualification native restent ouverts, ainsi que la restauration de corbeille précédemment rouge.

### Ressources partagées entre occurrences — 13 octobre 2026

Le renderer distingue désormais le placement logique et la ressource média. Sélection, picking, placement,
recadrage et poses de transition restent attachés au placement ; les slots atlas/détail, swatches et uploads sont
partagés par identité d’asset/emplacement réel. Retirer une occurrence conserve la texture utilisée par les autres.
L’ingestion native peut maintenant cibler cette ressource partagée sans choisir une occurrence arbitraire. Les reçus
du worker, le contrôle du fingerprint et les validations de cache restent dans leur frontière existante. Les actions
Photo dépendantes d’une occurrence conservent leur rejet d’ambiguïté jusqu’à l’intégration explicite du parcours board.

Trois tests GPU vérifient un upload pour deux recadrages et deux identités de picking, le retrait d’une occurrence,
le changement de source, les collisions numériques entre les espaces d’identité, l’accès couleur/animation et le
changement de focus avec le même aperçu détaillé. Le nouveau scénario natif utilise le vrai worker et le catalogue
pour vérifier ce partage dans la fenêtre, indépendamment du focus clavier. Le [bilan des ressources partagées](../../artifacts/v1-finalisation/shared-media-2026-10-13/summary.json)
conserve les résultats exacts et les comparaisons optimisées ; il ne vaut pas validation du parcours moodboard complet.

Le contexte natif de document, les coordonnées f64 jusqu’au rebasing GPU, l’aperçu éloigné, le cadrage, les notes,
les groupes et l’interface de composition restent à terminer. Les scénarios de focus/présentation et de corbeille
précédemment rouges restent ouverts ; aucun cas inchangé n’est rejoué pour le convertir en vert.

Le contenu courant passe 230 tests Rust sur les deux paquets touchés, Clippy strict workspace tous targets/features,
857 exécutions frontend, 90 tests navigateur et dix cas natifs : partage via le vrai worker (un cas), identité de
source/disponibilité/watchers (trois) et Canvas (six). Les cas de focus 10k, Gallery et corbeille précédemment rouges
ne sont pas rejoués inchangés et restent non qualifiés. React Doctor reste à 79/100 sur l’application complète.
Les huit budgets engine passent sans changement. La génération CPU de 50k instances avec une allocation résidente
mesure 0,732 ms au p95 avant et après ; cela n’évalue ni une frame GPU complète ni 1024 textures détaillées.

Le premier cas natif de retrait reste conservé rouge : sa fixture gardait l’ordinal 1 pour une liste de taille 1,
hors de la fenêtre résidente [0,1). La fixture courante réindexe cet ordinal à 0 en conservant l’identité logique,
la position et le crop. Elle vérifie le retrait de chacune des deux occurrences sans nouveau décodage. Aucun budget
ni délai n’a changé pour obtenir le résultat. L’ordonnancement du catalogue ne remplace pas le futur contexte spatial
de document ; cette intégration reste dans F4.

### Lot coordonnées précises et recalage GPU — 13 octobre 2026

Les rectangles Grille/Canvas, leur passage par Tauri et le staging des gestes natifs gardent désormais leurs
coordonnées `f64`. Le rendu soustrait une origine proche de la caméra avant de convertir positions et caméra
relative en `f32`. Picking et visibilité gardent les rectangles canoniques ; les conversions de présentation
Gallery gardent également leur précision. L'origine est recalée après plus de 2048 pixels CSS de déplacement à
l'échelle courante. Un déplacement ordinaire ne reconstruit pas les sommets.

Deux régressions GPU lisent les pixels de deux images de 0,125 unité placées à ±900 millions d'unités, au zoom 256×.
Elles couvrent les identités distinctes, picking, visibilité, déplacement sans nouvel upload, aller-retour de
recalage et présentation Gallery maintenue. Un test natif distinct couvre coordonnées IPC, révélation, zoom et
écart des rectangles présentés. Ce test de scène primitive ne qualifie pas encore l'interface de documents.

Le benchmark ciblé a révélé un recalage à **83,42 ms au p95** pour 1024 images Canvas déjà positionnées : le moteur
relançait le packing automatique, dont les rectangles calculés étaient ensuite ignorés. Le renderer évite désormais
ce calcul lorsque chaque image a déjà son rectangle canonique. Le p95 descend à **0,03296 ms** ; le déplacement
ordinaire est à **0,00363 ms**, sans upload de sommets. Le rapport conserve l'avant/après brut, machine, SHA,
empreinte source, p50/p95/p99/max, durée et nombre d'échantillons. Un contrôle optimisé vérifie que ce seul coût
reste sous le budget existant de 8,33 ms ; il ne prouve pas une frame complète à 120 Hz.

Les huit budgets moteur passent sans modification. La génération CPU de métadonnées à 50 000 éléments passe de
**0,732 à 0,771 ms au p95**, soit une hausse de 5,3 % conservée pour F6. Les charges de la machine n'étaient pas
contrôlées. Ces mesures excluent exécution GPU, décodage, disque, IPC et 50 000 textures détaillées. Les très grands
quadrilatères et les dimensions GPU en `f32` n'acquièrent pas une précision arbitraire.

Le [bilan de ce lot](../../artifacts/v1-finalisation/precise-world-2026-10-13/summary.json) distingue les vérifications
courantes, les fixtures corrigées et les anciens échecs natifs. F4 reste en cours : contexte natif de document,
consommation des pages spatiales, aperçu éloigné, Cadrer tout / Cadrer la sélection, puis parcours de composition
F5 restent à intégrer. Les échecs historiques de focus/Gallery et d'historique de corbeille, Windows et la
qualification de publication restent ouverts.

### Lot document natif et fenêtre spatiale — 13 octobre 2026

Le viewer accepte désormais une identité de document et une révision, sans liste d'images envoyée par React.
Rust restaure la caméra, charge des pages spatiales de 256 nœuds et garde une fenêtre de 1024 nœuds maximum.
Les pages réunissent dans un même snapshot les positions, la visibilité des ancêtres repliés et les références
source validées. Les résultats devenus obsolètes par changement de caméra, portée ou révision sont écartés avant
installation. Les régions denses qui dépassent la résidence indiquent explicitement leur troncature.

Chaque occurrence conserve sa rotation, son placement et son crop, indépendamment de la retouche photo source.
Les aperçus passent par le vrai worker et le partage existant des ressources, avec 64 identités proches au maximum.
La fermeture vers une vue de catalogue enregistre la caméra par une opération persistante ; la réouverture lit
la révision ainsi avancée. Les commandes durables de document actualisent le viewport après mutation.

Le scénario natif crée un document, place deux occurrences proches d'une même image et une troisième à 100 000
unités, vérifie le partage d'aperçu, atteint la zone éloignée, déplace son occurrence, ferme puis rouvre à la caméra
enregistrée et rejette une ancienne révision. Il passe avec les onze autres cas natifs ciblés de non-régression.
Les 345 tests Rust des paquets touchés passent, ainsi que Clippy strict workspace tous targets/features.

Un défaut de contour apparu pendant l'ajout de rotation est conservé dans le rapport rouge : le calcul basé sur
les UV perdait un bord physique à faible zoom. Le shader garde désormais le calcul original des bords en pixels
physiques et applique auparavant l'inverse de la rotation. Les tests GPU de rotation, de picking et de contour,
ainsi que les contours existants, passent. Une scène explicitement vide reste vide lors d'un changement de layout
ou d'un recalage GPU, au lieu de réintroduire les tuiles synthétiques réservées aux fixtures.

F4 reste ouvert : agrégation éloignée, Cadrer tout / Cadrer la sélection et raffinement des aperçus à l'intérieur
de la couverture déjà chargée. F5 doit encore ajouter l'interface de documents, les gestes d'édition, le dessin
des notes/groupes, la sélection et le retour depuis Photo. Les notes et groupes sont actuellement des métadonnées ;
les gestes de composition sont désactivés dans ce nouveau contexte. La sauvegarde à la fermeture de fenêtre,
les anciens échecs natifs de focus/Gallery/corbeille, le matériel physique, Windows et la release restent ouverts.

Les mesures optimisées du [bilan de ce lot](../../artifacts/v1-finalisation/board-viewport-2026-10-13/summary.json)
conservent deux préoccupations ouvertes. La génération CPU de 50k métadonnées passe de 0,771 à 2,955 ms au p95 ;
sa cause n'est pas établie et les charges de la machine n'étaient pas contrôlées. Les pages larges/denses de 256
nœuds dans un document de 50k notes mesurent 31,735/36,714 ms au p95, sur le thread d'I/O. Le tri SQL peut toujours
parcourir tous les candidats chevauchants. Le benchmark utilise des notes sans hiérarchie dans SQLite en mémoire ;
il exclut les jointures de sources, le disque, l'IPC et la frame complète. Ces résultats ne ferment pas F4/F6.
Les huit budgets moteur et le budget CPU de mise à jour de caméra passent sans modification.

La recette frontend a aussi révélé un dépassement de 5 secondes dans le cas de renommage de 10 001 images.
La sélection en masse faisait un parcours complet de la liste pour chaque identifiant, alors que les identifiants
absents venaient déjà d'être ajoutés à l'ordre. Ce parcours quadratique est supprimé ; une régression au niveau
sélection couvre 50k identités, les éléments hors page, leur ordre, l'élément actif et les tableaux d'entrée.
Le délai de test et la limite de renommage restent inchangés. Une ouverture de document refusée restaure également
la portée du document actif, afin que ses prochaines pages spatiales ne restent pas bloquées par la génération
de la requête rejetée. Les requêtes antérieures restent invalidées.

Après ces corrections, les contrôles locaux, format, lint et types passent ; les 860 tests frontend, les 90 cas
navigateur et les douze cas natifs ciblés sont verts sur le contenu courant. Les quatre régressions du mécanisme
de fenêtre spatiale passent aussi. React Doctor reste à 79/100 avec ses diagnostics existants. Le bilan garde les
rouges initiaux, les empreintes des producteurs de benchmark et l'inventaire du worktree modifié. Les anciens
échecs natifs inchangés restent rouges ; ces résultats ciblés ne qualifient ni Windows ni une release.

### Lot cadrage visible et trajet spatial — 13 octobre 2026

Le cadrage natif lit maintenant les bornes canoniques du document dans SQLite, indépendamment des nœuds et
textures résidents. Il vise tout le contenu visible, une liste de nœuds ou tout sauf une liste de nœuds. Les
listes comprennent au maximum 1024 identités uniques, présentes dans le bon document ; une cible vide conserve
la caméra. Les descendants d'ancêtres repliés ou absents sont exclus, avec validation de profondeur et de cycles.
Le cache de hiérarchie d'un snapshot est partagé avec la projection des pages spatiales.

Le contrat IPC transporte une identité de document, une révision et une cible compacte. Géométrie, caméra et
animation restent dans Rust. La révision, la portée native et l'intention de cadrage sont vérifiées avant
application. Un nouveau cadrage ou un geste réel annule les résultats en attente ; survol et ticks d'animation
les conservent. Le service frontend utilise Effect et les schémas de validation du contrat.

Le trajet spatial conserve un repère à l'écran pendant un grand changement de zoom. Il garde le repère de la
vue actuelle lors du dézoom et rapproche progressivement le centre visé lors du zoom. Un remplacement repart
de la caméra affichée et un geste peut interrompre l'animation. Les cadrages animés non plafonnés utilisent
désormais les limites de zoom configurées du contrôleur, notamment [-32,32] pour les documents. Le cadrage garde
24 pixels CSS de marge et applique immédiatement sa cible en mouvement réduit.

La première exécution native est restée rouge après le zoom vers une occurrence éloignée : une ancienne
couverture très large était considérée suffisante pour toute vue contenue, même après forte augmentation du
zoom. Une fenêtre tronquée pouvait ainsi conserver des nœuds sans rapport avec la cible. La couverture est
désormais renouvelée lorsque son étendue dépasse quatre fois celle de la vue ; la fin d'un cadrage renouvelle
également une fois la géométrie et les aperçus au niveau de détail final. Les délais et retries n'ont pas changé.

Les 198 tests catalogue, 94 tests moteur et six régressions de fenêtre native passent. Le scénario Tauri cadre
trois occurrences sur 900 millions d'unités, vérifie un zoom inférieur à l'ancienne limite, rejoint une occurrence
hors de la fenêtre précédente, cadre tout sauf cette occurrence et conserve une cible vide. Il passe avec les
onze autres cas natifs ciblés. Les cas historiques inchangés de focus/Gallery/corbeille restent non qualifiés.

Ces commandes sont disponibles au niveau API natif et service typé. L'interface de documents, ses raccourcis et
sa sélection par gestes restent dans F5. F4 doit encore représenter le contenu au zoom éloigné, raffiner les
aperçus pour les petits mouvements dans une couverture conservée et fournir la sélection globale par jetons.

Les rapports optimisés du [bilan de cadrage](../../artifacts/v1-finalisation/board-fit-2026-10-13/summary.json)
mesurent séparément SQLite, caméra et fenêtre native. Pour 50k notes visibles, les bornes globales sont à
0,040 ms au p95. Le premier rapport révélait un parcours dépendant du document pour 1024 cibles explicites :
38,742 ms au p95 à 50k. Leur lecture utilise désormais l'index unique des identités avant le tri des bornes ;
le nouveau rapport est à 17,557 ms. Le cas 1k passe toutefois de 4,176 à 14,139 ms ; ces deux mesures restent
conservées, avec des charges machine non contrôlées. Aucune amélioration universelle n'est annoncée.

Le cas de 50k descendants repliés atteint 138,314 ms au p95 : il peut parcourir beaucoup de candidats extrêmes
pour trouver les bornes visibles, sur le thread d'I/O. Cette limite reste ouverte. Le renouvellement d'une fenêtre
de 1024 métadonnées après zoom mesure 0,012 ms au p95, celui de fin de cadrage 0,011 ms. Ces mesures excluent
pagination, aperçu, notification Tokio, IPC, GPU et frame complète. Les huit budgets moteur et le budget CPU du
trajet de caméra, repris du budget d'entrée existant, passent sans modification.

Le contenu final de ce lot passe les validateurs locaux, format, lint et types, les 862 exécutions frontend,
les 90 cas navigateur et douze cas natifs ciblés. React Doctor reste à 79/100 avec ses diagnostics existants.
Le bilan conserve le cas natif rouge avant renouvellement de fenêtre, les contrôles initiaux rouges de lint/types,
les rapports bruts et l'inventaire source. F4/F5 restent ouverts ; Windows, les anciens échecs natifs inchangés et
la qualification de publication ne sont pas fermés par ces résultats.

### Lot aperçu éloigné et révélation des amas — 13 octobre 2026

Le catalogue agrège désormais tous les candidats exacts visibles de la région native dans une grille de 64 × 32
cellules au maximum. Les positions, bornes et rotations gardent leur précision f64 ; les descendants repliés sont
exclus et les sources manquantes gardent leur géométrie. La lecture ne charge ni pixels, ni liaisons média, ni
texte de nœud. Chaque cellule conserve son compte, ses nœuds non image, son centre moyen et l'union de ses bornes.

Un buffer GPU séparé dessine des repères neutres de 2 à 6 pixels CSS. Leur taille résiste au zoom et au DPI ; leurs
positions sont recalées depuis les coordonnées f64. Une image isolée déjà lisible n'ajoute pas de repère ; les
notes/groupes et les fenêtres détaillées tronquées gardent leur représentation. Les couleurs suivent le thème et
un déplacement ordinaire garde les sommets résidents. Les repères n'empruntent aucune identité de picking d'image.

La résidence détaillée reste limitée à 1024 nœuds et 64 identités média proches. La première page d'une région
charge son agrégat complet, conservé pendant les pages détaillées suivantes. Révision, portée et génération de
fenêtre protègent l'installation. Sortir du document ou le supprimer efface l'agrégat précédent.

La commande de révélation prend un contexte de document et un point dans la vue. Rust détecte les repères sous
ce point puis cadre leur région, avec les protections de révision et d'intention du cadrage. La première recette
native est restée rouge : deux cellules pouvaient dessiner des repères presque superposés et le picking du seul
repère le plus proche ne révélait qu'une moitié de l'amas. La révélation unit désormais toutes les cellules sous
la zone visée. Une régression au niveau utile vérifie leur compte total et leurs bornes. Aucun retry ni délai de
test n'a été ajouté pour convertir cet échec en vert.

La preuve catalogue couvre 50k nœuds présents dans au plus 2048 cellules, sans texte hydraté. La preuve GPU lit
deux repères distincts à 900 millions d'unités, leur rayon aux DPI 1 et 2, le retour après recalage, les changements
de teinte, l'absence d'identité d'image et le nettoyage de la couche. Le parcours natif compose 3003 occurrences
du même média, conserve 1024 détails, vérifie le compte global, révèle un amas et rejoint une occurrence absente
de la première fenêtre détaillée.

F4 reste en cours pour la sélection globale par jetons, les aperçus adaptés aux petits mouvements conservant la
couverture et les preuves de performances complètes. F5 doit fournir l'interface de documents, ses gestes et le
vrai dessin de notes/groupes. L'accessibilité des agrégats, le mouvement physique, Windows, les anciens échecs
natifs inchangés et la qualification de publication restent requis.

Les rapports optimisés du [bilan d'aperçu](../../artifacts/v1-finalisation/board-overview-2026-10-13/summary.json)
mesurent l'agrégation de 50k notes à 55,607 ms au p95 en région large, 72,868 ms dense et 170,042 ms repliée.
Ce scan est sur le thread d'I/O ; sa latence et le cas de nombreux descendants cachés restent à améliorer.
La synthèse et l'encodage CPU de 2048 repères prennent 0,096 ms au p95, le pan ordinaire 0,013 ms sans upload de
sommets et le recalage 0,156 ms. Ces coûts excluent exécution GPU, décodage, disque, IPC et frame complète.
Les huit budgets moteur restent inchangés et passent. Les charges machine n'étaient pas contrôlées ; les
rapports conservent p50/p95/p99/max, durée, échantillons, SHA, état modifié, empreintes source et machine.

Le lot commencé le 13 octobre et vérifié le 14 passe les validateurs locaux, format, lint, types et Clippy strict,
les 864 exécutions frontend, 90 tests navigateur et douze cas natifs ciblés. Les huit tests de fenêtre/révélation,
200 tests catalogue et 56 tests renderer passent, avec la régression GPU enrichie après la première suite complète.
React Doctor reste à 79/100 et ses diagnostics existants restent ouverts. Les rapports conservent les rouges
initiaux et les empreintes courantes. Ces vérifications ne ferment pas F4/F5, le matériel physique ou la release.

### Parcours des documents — 14 octobre 2026

Une section Moodboards permet de créer un document sans racine active, de le nommer, de l’ouvrir et de revenir
à la bibliothèque. La liste est paginée par 100 documents. Depuis une source ou un regroupement, le bouton +
d’un document ajoute la sélection chargée, jusqu’à 256 références, puis ouvre ce document. La sélection de
la bibliothèque reste disponible au retour. Les sélections hors de la fenêtre chargée sont refusées sans
troncature silencieuse ; leur intégration aux jetons de sélection de masse reste dans F4/F5.

La transaction Rust prépare le placement sous le contenu existant, préserve les proportions et crée une
seule entrée d’historique. Aucun rectangle, pixel ou état de caméra ne passe par le chrome. Les services
Effect décodent les contrats et vérifient les identités des réponses. Une réponse perdue conserve exactement
le même identifiant d’opération ; une révision explicitement refusée permet une nouvelle action après lecture.
Le nom, la révision, les compteurs d’historique et le nombre de nœuds sont lus dans un même snapshot SQLite.

Le document dispose de sa barre d’outils : retour, Annuler/Rétablir et Cadrer. Échap, Home et Cmd/Ctrl+Z,
Cmd/Ctrl+Maj+Z respectent les champs de texte et les surfaces modales. Les actions sur les originaux, le
panier d’aperçus de la source et le diaporama de la bibliothèque ne pilotent pas cette session. Les thèmes
clair/sombre reprennent les tokens existants ; le document actif garde un contour jaune fin, les panneaux
secondaires laissent de l’espace au viewport et la barre remplit la hauteur du chrome courant.

La sortie et le changement de document attendent une sauvegarde native de caméra. Une caméra inchangée ne
fait pas avancer la révision. Le contexte natif est actualisé après la sauvegarde et les UUID sont comparés
sous leur forme canonique, même si une autre représentation textuelle demande le même document.

Les preuves de ce lot sont conservées sous `artifacts/v1-finalisation/board-ui-2026-10-14/`. Les échecs initiaux
et le diagnostic ChromeDriver de la disposition clavier sont conservés. Les tests de raccourcis vérifient les
événements DOM logiques ; ils ne qualifient pas le clavier physique du poste.

F3/F4/F5 restent ouverts : jetons de sélection globale, gestes d’édition et sélection native du document,
notes/groupes dessinés, inspection Photo d’une occurrence, restauration automatique et sauvegarde à la
fermeture de fenêtre. Les anciens échecs natifs, Windows, les essais physiques et la release restent ouverts.

Le [bilan vérifié](../../artifacts/v1-finalisation/board-ui-2026-10-14/summary.json) conserve les empreintes,
les JUnit, les recettes et les mesures brutes. La version finale passe 201 tests catalogue, 876 tests frontend,
93 tests navigateur et quatre scénarios natifs ciblés, avec format, lint, typage, Clippy strict, validateurs
locaux et sécurité des artefacts. React Doctor reste à 79 et conserve un avertissement de complexité du
composant Moodboards ; aucune règle n’a été désactivée.

La préparation native de 256 placements sur un document de 50k nœuds prend 2,391 ms au p95 ; une seule
référence prend 0,018 ms. Ces mesures excluent les écritures et l’historique, la durabilité disque, l’IPC,
le décodage, le GPU et les frames complètes. Les huit budgets moteur existants passent sans modification.
Les charges du poste n’étaient pas contrôlées. Ce lot ne qualifie pas la release ni les plateformes restantes.

### Sélection globale des occurrences — 14 octobre 2026

La sélection des moodboards dispose d’un jeton natif : occurrences explicites, ou tout le document avec
exclusions. Elle dépasse la fenêtre des 1024 détails résidents sans envoyer de tableau de nœuds au chrome.
Le catalogue calcule le compteur et les bornes canoniques depuis une révision SQLite cohérente, sans pixels,
texte de notes ni ressources hydratées. Les descendants masqués sont exclus ; les tombstones restent dans
le prédicat pour retrouver la sélection après annulation.

Le clic et le clic modifié utilisent le picking Rust. Cmd/Ctrl+A sélectionne tout, Cmd/Ctrl+Maj+A efface la
sélection et Maj+Home cadre ses bornes. La barre indique le compteur global. Les contours jaunes des
occurrences résidentes sont actualisés dans un seul batch ; une sélection identique évite tout upload de
sommets et les textures partagées restent en place. Les repères éloignés prennent le jaune quand le document
entier est sélectionné sans exclusion. Le host conserve cette sélection lors des changements de document
et des retours à la bibliothèque.

La recette a révélé deux défauts de cycle de scène : la dernière actualisation après cadrage pouvait encore
être en attente quand le viewport annonçait prêt, et une resynchronisation de la même scène remplaçait sa
portée et sa couverture. Le chargement couvre désormais les actualisations en attente et les scènes déjà
courantes sont réutilisées. Les régressions conservent le refus des documents, révisions et générations périmés.
Un autre échec appartenait au test : son clic supposait une caméra centrée en zéro. Le scénario projette
maintenant un point connu dans l’image depuis la caméra réelle ; il exige toujours une occurrence sélectionnée.
Le cadrage de la grande sélection utilise également la révision courante du document composé.

La dernière exécution passe les quatre scénarios natifs ciblés : parcours des documents et sélection par l’interface,
3003 occurrences dont seulement 1024 détaillées, coordonnées précises et médias partagés. Les raccourcis
et clics sont des événements DOM logiques traversant le vrai picking natif ; la souris, le clavier et le
trackpad physiques restent à qualifier. Les premiers échecs sont conservés sous
`artifacts/v1-finalisation/board-selection-2026-10-14/`.

F3/F4/F5 restent en cours pour les gestes de déplacement/redimensionnement/marquee, les opérations de masse,
les notes et groupes dessinés, l’inspection Photo, la composition de sélections sources hors page et la
restauration automatique, dont la sauvegarde à la fermeture native de fenêtre. Les anciens échecs natifs,
Windows, les mesures de frames sur médias réels et la livraison restent ouverts.

Une exécution antérieure du parcours des documents a aussi dépassé l’attente des résidents après le premier
ajout. Sa cause reste à établir : les passages ultérieurs réussis ne qualifient pas son déterminisme. Ce cas
reste rouge dans le bilan de stabilité native, sans retry pour le convertir en réussite. Le lot conserve donc
une qualification native partielle, même lorsque les quatre JUnit de la dernière observation sont verts.

Le [bilan courant de sélection](../../artifacts/v1-finalisation/board-selection-2026-10-14/summary.json)
conserve les rapports optimisés, leurs empreintes, les JUnit et les échecs initiaux. La recette finale passe
881 tests frontend, 204 tests catalogue, 57 tests renderer, neuf tests de fenêtre native et 93 tests navigateur,
avec typage, lint, format et Clippy strict. React Doctor reste à 79/100, avec l’avertissement de complexité du
composant Moodboards ouvert. La stabilité native du premier ajout reste rouge ; F3/F4/F5 et la release restent
incomplets.

Les mesures optimisées finales sur 50k nœuds synthétiques donnent 46,343 ms au p95 pour Tout sélectionner,
47,155 ms pour Tout sauf un, 0,014 ms pour une occurrence et 2,311 ms pour 1024 occurrences explicites.
Le batch des 1024 instances résidentes prend 0,095 ms ; répéter le même état prend 0,024 ms sans upload de
sommets. Le recalage à 1024 instances prend 0,067 ms. Le raffinement de fenêtre après cadrage prend 0,012 ms.
Les huit budgets moteur et le budget de recalage passent sans modification. Les anciens rapports caméra et
fenêtre sont conservés avec les nouveaux. Les charges machine ne sont pas contrôlées ; ces mesures CPU et
uploads excluent IPC, médias, fin d’exécution GPU et frames complètes. Le stress renderer de 50k instances
reste distinct de la résidence native bornée à 1024.

### Ordre des scènes et premier ajout contrôlé — 14 octobre 2026

Une ancienne demande de sortie pouvait recevoir sa génération après les I/O de sauvegarde de caméra,
puis dépasser une ouverture de moodboard plus récente. La régression native contrôlée reproduit l’effacement
du document en moins d’une seconde, avec le chrome toujours actif. La génération est maintenant réservée
avant ces I/O ; les resynchronisations consécutives du même UUID canonique et de la même révision restent
regroupées. Une sortie intermédiaire impose une nouvelle intention. Les captures de bookmark et les
mutations du catalogue de layout refusent les demandes dépassées.

La nouvelle portée conserve les pages déjà acceptées quand la révision ne change pas. Une page en vol
est re-demandée dans cette portée et l’ancienne réponse reste refusée. Une fenêtre en erreur peut reprendre
son chargement. Les régressions de fenêtre et d’intention passent : onze tests spatiaux et un test d’ordre.
Les pauses et leur marqueur de fin sont compilés uniquement avec E2E ; la compilation sans E2E a été vérifiée.

Les six scénarios natifs passent dans l’exécution courante : ordre forcé des sorties, premier ajout réel par
l’interface avec sortie suspendue, parcours complet des documents, viewport de 3003 occurrences et deux
parcours multi-sources Grille/Photo. Le test du premier ajout attend la fin effective de la commande ancienne
puis inspecte directement le snapshot ; il ne rouvre pas le document pour masquer un effacement.
Le contrôle navigateur passe 93 tests. Clippy strict, typage et lint passent ; React Doctor reste à 79/100.
Les huit budgets moteur restent inchangés. Les rapports optimisés et les rouges initiaux sont conservés dans
`artifacts/v1-finalisation/board-scene-order-2026-10-14/`.

Ce défaut d’ordre est démontré et corrigé. Le timeout historique au premier ajout ne disposait pas de trace
suffisante pour l’attribuer avec certitude au même défaut ; sa stabilité reste donc ouverte malgré le nouveau
parcours contrôlé réussi. F1/F3/F4/F5 restent en cours, avec les autres échecs natifs, les gestes d’édition,
la persistance à la fermeture/redémarrage, les notes/groupes, les essais physiques et Windows, puis la livraison.

### Transaction de translation globale — 14 octobre 2026

Le catalogue fournit une translation par prédicat natif, indépendante des 1024 détails GPU et de la fenêtre
chargée. La transaction conserve un historique exact des x/y avant et après, une entrée par geste, sans
charger les textes ni les médias. Les descendants d’un groupe se déplacent une seule fois, même repliés ;
les verrous de nœud ou d’ancêtre et les sous-arbres retirés sont protégés. Révision, validation de coordonnées,
références étrangères et replay d’opération gardent leurs contrôles.

Le schéma 25 ajoute des lignes de positions liées à leur entrée d’historique. Elles disparaissent quand cette
entrée est élaguée ou qu’une branche après Undo est remplacée. La rétention reste de 128 entrées dans 32 MiB
comptabilisés, avec 128 octets conservateurs par ligne. Les snapshots et commandes existants restent limités
à 2 MiB ; l’enveloppe interne de translation a un plafond de 8 MiB pour le prédicat borné à 100k IDs.
Aucun budget moteur ou frame n’est augmenté et aucun tableau de rectangles n’est ajouté au chrome.

Les cinq régressions couvrent les coordonnées éloignées, les valeurs f64 exactes, le replay idempotent,
les groupes/verrous, les erreurs et rollback, 50k nœuds après réouverture, Undo/Redo et le nettoyage de branche.
Le cache de hiérarchie conserve sa profondeur : une régression initialement rouge démontre que les parents
déjà en cache ne peuvent contourner la limite de 64. Le test de migration conserve le rollback du schéma 24
et vérifie ensuite l’ouverture au schéma courant 25. La suite catalogue courante passe 209 tests.

Le benchmark optimisé mesure la transaction complète, reçu et historique compris, dans SQLite en mémoire.
Pour 50k nœuds synthétiques, le p95 est de 1495,008 ms pour déplacer, 1892,396 ms pour annuler et 1456,970 ms
pour rétablir, sur seize échantillons par opération. Une occurrence prend 0,441 ms ; 1000 prennent 27,060 ms.
La rétention observée reste sous 32 MiB. Ces mesures excluent durabilité disque, IPC, aperçu natif, GPU et
frames ; les charges machine ne sont pas contrôlées. Les huit budgets moteur passent sans changement.

Cette étape prépare les commits des gestes et ne ferme pas F4/F5. Le déplacement par souris reste à intégrer,
avec aperçu natif indépendant des I/O, capture/annulation, protections de portée et de sélection, reçu et
retry de la même opération. Redimensionnement, marquee, notes/groupes dessinés, Photo d’occurrence et
persistance de session restent nécessaires. Les anciens rouges natifs et la qualification physique/Windows
et de livraison restent ouverts. Les preuves de ce lot sont conservées sous
`artifacts/v1-finalisation/board-translation-2026-10-14/`.

### Déplacement direct natif des occurrences — 14 octobre 2026

Le board reçoit désormais les gestes de pointeur pour déplacer les images et les sélections. Rust conserve
le picking, le seuil de quatre pixels CSS, le point de prise, les coordonnées mondiales et l’aperçu des
rectangles résidents. Le transport frontend coalesce les mouvements en attente et conserve l’ordre des
commandes ; il transmet des coordonnées écran et une portée, sans calcul de placement dans React.

Le relâchement produit une seule transaction de translation et une entrée d’historique. Les verrous et la
hiérarchie suivent le même prédicat pour l’aperçu et le commit ; la sélection globale inclut les occurrences
hors écran. Annuler/Rétablir restaure les positions exactes. Une annulation de pointeur ou une capture perdue
restaure l’aperçu ; une portée périmée est refusée. Une répétition du dernier end retrouve son reçu sans
appliquer le delta à nouveau. Une réponse incertaine expose Réessayer/Actualiser et bloque les autres écritures.

La qualification de ce lot est conservée dans
[le rapport de déplacement](../../artifacts/v1-finalisation/board-drag-2026-10-14/summary.json). Les suites
frontend (892), catalogue (210), renderer (58) et navigateur (93) passent. La recette macOS ciblée couvre
le geste de pointeur sur une image réelle, l’historique, l’annulation, le refus de portée, le déplacement
d’une sélection globale de 3 003 occurrences et la répétition du end. Son premier passage rouge est conservé :
la fixture native cherchait une listbox DOM qu’elle ne créait pas ; elle utilise désormais les dimensions
qu’elle transmet à la scène native. Cette correction de fixture ne change pas le renderer ni les budgets.

L’aperçu optimisé de 1 024 rectangles prend 0,182 ms au p95 sur 2 000 échantillons. Le batch identique
n’envoie aucun sommet. Le stress isolé de 50k rectangles prend 9,238 ms au p95 ; la résidence détaillée de
l’app reste bornée à 1 024. Ces mesures couvrent le batch CPU, l’index de picking et l’envoi à la queue,
sans textures, complétion GPU, IPC ou frame produit. Les huit budgets moteur passent sans modification.
React Doctor reste à 79/100 ; ses diagnostics existants restent ouverts.

F3/F4/F5 restent en cours. Les repères agrégés au zoom éloigné ne suivent pas encore l’aperçu de déplacement,
et la latence de préparation des grands prédicats doit être mesurée. La récupération du reçu après une
panne de rendu/lecture survenue après commit demande une régression dédiée. Restent le redimensionnement,
la sélection par rectangle, le dessin des notes/groupes, l’inspection Photo des occurrences, la composition
depuis des sources hors page et la persistance complète après fermeture/redémarrage. La recette physique,
Windows, les anciens rouges natifs et la livraison restent ouverts.

### Récupération du reçu après commit — 14 octobre 2026

Deux régressions ont été reproduites et corrigées : le prédicat de portée refusait la lecture d’un reçu
existant, et une panne de statut après commit laissait la scène à l’ancienne révision, ce qui empêchait
sa sauvegarde de caméra au départ. Le catalogue retourne désormais le reçu d’une enveloppe identique
avant la fence externe. Les nouvelles mutations conservent leurs trois contrôles transactionnels ;
une collision d’enveloppe est refusée et ne modifie ni les positions ni l’historique.

Le runtime conserve le reçu durable dès le retour du writer, puis le statut avant la présentation.
Une panne de statut synchronise la révision connue ; une panne de présentation ne restaure pas un
déplacement déjà commis. Un end retenu peut récupérer son résultat après expiration de la portée,
sans réinstaller une scène remplacée. Le départ peut enregistrer la caméra dans une révision suivante :
le reçu distingue cette révision courante de celle du déplacement initial.

Le scénario natif ciblé passe avec deux pannes déterministes réservées aux builds E2E : avant lecture
du statut, puis après présentation. Il vérifie le départ de scène, Réessayer, la répétition du résultat,
la stabilité des révisions et une seule entrée de déplacement. La régression Rust vérifie également
qu’une portée expirée refuse une nouvelle écriture et qu’une enveloppe différente ne peut utiliser
le reçu existant. Les premiers rapports rouges et la qualification élargie sont conservés dans
[le bilan de récupération](../../artifacts/v1-finalisation/board-receipt-recovery-2026-10-14/summary.json).

Ce correctif clôt le point de récupération du reçu identifié dans le lot précédent. F3/F4/F5 restent
ouverts pour le redimensionnement, la sélection par rectangle, les notes/groupes, l’aperçu agrégé,
l’inspection Photo, la composition hors page et la persistance complète. La qualification physique,
Windows, les défauts natifs historiques et la livraison restent dans le périmètre initial.

La qualification élargie de cette récupération passe : 892 tests frontend, 211 tests du catalogue,
93 tests navigateur et sept scénarios natifs macOS, avec Clippy strict du workspace. React Doctor reste
à 79/100. Le nouveau rapport optimisé de translation 50k donne 1 540 ms au p95, contre 1 495 ms au
relevé précédent, soit environ +3 % sur cette série de 16 échantillons. Les charges machine ne sont pas
contrôlées ; les deux rapports bruts restent disponibles et aucun budget n’a été desserré. Les huit budgets
moteur passent sans changement. Ces mesures en mémoire excluent disque durable, IPC, aperçu, GPU et frames.

### Redimensionnement des occurrences — 14 octobre 2026

Le redimensionnement proportionnel est raccordé au geste de pointeur et au renderer natif. Les poignées
de sept pixels CSS conservent le jaune de sélection et une zone de prise native ; elles restent séparées
sur une sélection très étirée. Le coin opposé reste fixe et le décalage de prise est conservé. Les images
et la sélection hors écran sont redimensionnées dans une transaction, avec les mêmes règles de groupes
et de verrous que le déplacement. Les textures et les originaux restent intacts.

Le schéma 26 ajoute des dimensions exactes à l’historique géométrique par une table liée, sans réécrire
l’historique de translation existant. Le lot conserve les plafonds d’historique et de commandes. Les tests
ciblés passent pour 50k nœuds, la réouverture, Annuler/Rétablir, les groupes, les verrous, les paramètres
invalides et le rollback de migration. Le test GPU vérifie taille écran, précision distante, thèmes,
absence d’envoi répété et effacement des poignées. La recette macOS ciblée passe sur une image réelle
redimensionnée à 150 %, avec Annuler/Rétablir, et sur les 3 003 occurrences d’une sélection globale.

Les preuves et les mesures optimisées de la qualification élargie sont conservées dans
[le bilan de redimensionnement](../../artifacts/v1-finalisation/board-resize-2026-10-14/summary.json).
F3/F4/F5 restent ouverts : accès clavier au redimensionnement, sélection par rectangle, notes/groupes,
aperçu agrégé pendant les transformations, inspection Photo, composition hors page et persistance
complète. Les anciens rouges natifs, la recette physique/Windows et la livraison restent nécessaires.

La qualification élargie de ce lot passe : 892 tests frontend, 215 tests du catalogue, 59 tests du renderer,
96 tests du moteur, 93 tests navigateur et sept scénarios natifs macOS. Clippy strict du workspace passe
et React Doctor reste à 79/100 avec ses diagnostics existants ouverts. Les rapports optimisés mesurent
le redimensionnement de 50k nœuds à 1 275 ms au p95 en mémoire, avec Annuler à 1 056 ms et Rétablir à
1 054 ms sur 16 échantillons. Le batch de redimensionnement de 1 024 rectangles pré-calculés prend
0,113 ms au p95 sur 2 000 échantillons ; un batch inchangé n’envoie aucun sommet. Ces mesures excluent
l’IPC, les textures, la complétion GPU et la frame produit. Les huit budgets moteur restent inchangés.
La translation 50k mesure 1 634 ms, contre 1 540 ms au relevé précédent, soit environ +6 % sur cette série ;
les charges machine ne sont pas contrôlées et les deux rapports bruts sont conservés sans hausse de budget.

### Taille de sélection au clavier — 14 octobre 2026

Les boutons Agrandir/Réduire de 10 % et `Alt + Maj + ↑/↓` utilisent maintenant la transaction native
de redimensionnement, autour du centre de la sélection calculé dans Rust. Ils conservent les règles
de groupes/verrous, Annuler/Rétablir et l’enveloppe exacte de récupération après une réponse perdue.
Le frontend transmet direction, portée et identité, puis reçoit les compteurs et le reçu.

Le parcours navigateur a reproduit une perte du compteur de sélection après une commande de taille.
Le reçu natif transporte maintenant cette métadonnée à la révision courante ; les commandes restent
ainsi disponibles sans dépendre d’une nouvelle scène. Les tests vérifient identité/révision du reçu,
répétition de la requête, refus des autres écritures tant que sa réponse est incertaine, champs éditables,
ancêtres contenteditable et composition. Le chrome compact est vérifié à 800 pixels. Les parcours
natifs ciblés vérifient les boutons, le raccourci logique et une réponse perdue après commit.

Les preuves de qualification et les mesures sont conservées dans
[le bilan des commandes de taille](../../artifacts/v1-finalisation/board-size-controls-2026-10-14/summary.json).
Les touches physiques/VoiceOver, Windows, la sélection par rectangle, les notes/groupes dessinés,
l’inspection Photo des occurrences, la composition hors page et la persistance complète restent à terminer.
F3/F4/F5 et la qualification de livraison restent ouverts.

Les contrôles complets de ce lot passent pour 901 tests frontend, 215 tests du catalogue, 94 tests navigateur
et sept scénarios natifs macOS. Les deux tests Rust d'admission passent aussi. Les huit budgets moteur restent
inchangés et React Doctor reste à 79/100 avec ses diagnostics existants ouverts.

Le rapport optimisé final de commande de taille mesure préparation, écriture et métadonnées du catalogue en
mémoire : le total prend 0,542 ms au p95 pour une occurrence, 97,833 ms pour 1 000 et 3 994 ms pour 50 000.
Le premier relevé de ce lot donnait 1 309 ms pour 50k. Les charges machine ne sont pas contrôlées : ces deux
séries ne permettent pas d'attribuer la hausse à une modification du code. Le
[premier rapport](../../artifacts/v1-finalisation/board-size-controls-2026-10-14/size-step-pre-departure.json)
et le [rapport final](../../artifacts/v1-finalisation/board-size-controls-2026-10-14/size-step-after.json)
restent conservés. La latence du catalogue à grande échelle reste à qualifier dans F6.

Le rapport de redimensionnement existant est régénéré avec son producteur courant. Pour 50k nœuds, le p95
passe de 1 275 à 3 880 ms pour l'écriture, de 1 056 à 3 748 ms pour Annuler et de 1 054 à 2 891 ms pour Rétablir,
sur 16 échantillons. L'[ancien rapport](../../artifacts/v1-finalisation/board-size-controls-2026-10-14/scale-before.json)
et le [nouveau rapport](../../artifacts/v1-finalisation/board-size-controls-2026-10-14/scale-after.json)
restent disponibles sans augmentation de budget. Ces mesures excluent disque durable, locks/aperçu du host,
IPC, GPU et frames ; elles ne qualifient pas la latence visible du produit. Le rapport d'aperçu CPU du lot
précédent reste utilisable car son empreinte de producteur est inchangée.

La qualification native élargie a reproduit un décalage catalogue/host à la révision 2 avec un chrome à la
révision 1, puis un cadrage refusé après resize. Deux frontières sont corrigées : le chrome retire sa portée
avant l'I/O de fermeture et attend le départ natif sérialisé ; l'accusé d'une révision déjà résidente conserve
la génération courante. Les rouges et la régression de départ sont conservés. Les deux tests Rust de gardes
et les trois parcours natifs ciblés passent après correction, sans retry de recette. Cela ne clôt ni les
autres rouges historiques ni la qualification globale de F1.

# Infinite Viewer — plan d’exécution Photo, Grille et Moodboards

Date : 8 septembre 2026. Destinataire : Grok, avec accès au dépôt et aux outils locaux.
Révision de référence : `7622abb01bc7a949e00fb35f3f43e329cb1c2911`.
Statut : architecture cible et travaux à réaliser ; aucune fonctionnalité ci-dessous n’est déclarée livrée par ce plan.

Ce plan traduit le recentrage demandé par Jérôme : ouvrir une photo, parcourir rapidement les images de son dossier,
zoomer à la molette, explorer des dossiers choisis dans une grille spatiale, et composer des moodboards indépendants.
Il remplace l’ordre de priorité Grid ↔ Canvas des anciennes roadmaps pour ce chantier. Les anciens budgets,
invariants, travaux réalisés et preuves historiques restent applicables.

Lire aussi la [matrice de validation](2026-09-08-folder-viewer-tests.md) et le
[message de transmission](../handoffs/grok-folder-viewer.md). Les noms de modules et commandes marqués « proposés »
ne sont pas des API existantes. Vérifier le SHA et les interfaces réelles avant chaque modification.

## 1. Résultat attendu

### 1.1 La scène de référence

1. Depuis Finder, ouvrir une photo au milieu d’un dossier de 1 000 images.
2. La photo demandée apparaît avant que les métadonnées de toutes les images du dossier aient été enrichies.
3. Gauche/droite parcourt uniquement les images dont le parent immédiat est ce dossier.
4. Maintenir droite puis inverser vers gauche reste réactif, sans écran vide sur les images préparées ni retour tardif.
5. La molette de souris zoome au curseur, sans Ctrl ; le trackpad conserve pan à deux doigts et pincement.
6. Passer en Grille montre le dossier avec la photo active révélée ; revenir conserve le contexte.
7. Choisir quelques images et les ajouter à un moodboard avec des images d’un autre dossier.
8. Déplacer, redimensionner, annoter, annuler, fermer et rouvrir le board sans perdre sa composition.

### 1.2 Les trois modes

| Mode visible | Contenu                                                             | Organisation                                             | Entrée principale                                                |
| ------------ | ------------------------------------------------------------------- | -------------------------------------------------------- | ---------------------------------------------------------------- |
| Photo        | Session d’un dossier, d’une sélection explicite ou d’un board       | Ordre de navigation stable                               | Ouvrir une image ; Entrée/double-clic depuis Grille ou Moodboard |
| Grille       | Un dossier choisi ou une agrégation explicite de plusieurs dossiers | Disposition automatique avec pan/zoom spatial et densité | Ouvrir un dossier ; revenir de Photo                             |
| Moodboards   | Documents nommés avec leur propre liste d’éléments                  | Placement libre, groupes, textes, historique             | Nouveau moodboard ; Ajouter au moodboard                         |

Photo peut afficher des éléments d’un board, mais revient au même board. Une photo ouverte directement depuis l’OS
commence toujours dans son dossier immédiat. Une bascule Grille → Moodboards ne crée pas automatiquement un board
contenant toutes les images. Les collections existantes restent disponibles comme fonction secondaire.

La grille spatiale n’est pas simplement la grille actuelle renommée : elle doit permettre d’éloigner la caméra,
de cadrer tout l’ensemble, puis d’entrer dans une zone. Le pan ne change pas la disposition des images.

### 1.3 Décisions par défaut à appliquer

- Nouvelle source : contenu direct seulement. Récursion activable explicitement et mémorisée par source.
- Session ouverte depuis une image : toujours contenu direct, même si un favori parent a la récursion activée.
- Ouvrir un fichier ponctuellement ne crée pas un favori et ne déclenche pas un scan global.
- Ordre naturel par nom ; tri explicite par date/nom possible ; pas de boucle dernier → premier par défaut.
- Le zoom revient à Ajuster à chaque nouvelle photo ; une option « Conserver le zoom » pourra préserver échelle et
  centre normalisé. Ne pas inventer cette conservation silencieusement.
- Échap quitte d’abord un dialogue ou une édition en cours, puis Photo vers son contexte d’origine ; depuis une
  ouverture directe, Photo revient à la Grille du dossier. Ne pas fermer l’app avec Échap par défaut.
- App ouverte sans fichier : accueil et dossiers récents, sans rescanner automatiquement une ancienne grande racine.
- Aucune exploration de Pictures, Downloads, Home ou d’un disque si l’utilisateur ne les a pas choisis.
- Boutons Image, Dossier et Moodboard compréhensibles ; l’interface reste Quiet Gallery en clair et sombre.
- Les flèches et raccourcis du viewer ne s’activent pas dans un champ, une recherche, une note ou un dialogue.
- Le contenu d’un board référence les originaux ; supprimer un élément du board ne supprime jamais son fichier.
- Retirer un dossier des favoris retire une source affichée et sa surveillance, pas ses photos ni les éléments de board.
- La première tranche cible macOS pour la validation physique ; le code partagé doit rester compatible Windows.
  Le produit ne sera pas déclaré validé Windows sans exécution locale sur Windows au même contenu.

### 1.4 Périmètre différé

Capture, nouveaux providers cloud, IA, détection sémantique, nouveaux codecs et renommage avancé ne sont pas dans le
chemin critique. Préserver les fonctions et données existantes. Ne pas les supprimer pour simplifier les tests.
Minimap, dessin libre, connecteurs entre notes, collaboration, export portable avec médias et automatisation de tri
viennent après le socle demandé. Le développement RAW complet n’est pas requis ; le RAW Browse existant reste limité
aux aperçus réellement disponibles.

## 2. Références de conception

| Référence                                                | Usage de comparaison                               | Limite de la preuve actuelle                                       |
| -------------------------------------------------------- | -------------------------------------------------- | ------------------------------------------------------------------ |
| [qView](https://interversehq.com/qview/)                 | Simplicité et préchargement pour le parcours photo | Site officiel consulté ; pas de mesure côte à côte                 |
| [ApolloOne](https://www.apollooneapp.com/about)          | Parcours photo sans import obligatoire             | Vérifier les mêmes formats et résolution affichée lors des mesures |
| [Atlas for Mac](https://asekachov.com/atlasformac)       | Exploration spatiale demandée par l’utilisateur    | Référence visuelle et d’usage, pas promesse de performances copiée |
| [PureRef](https://www.pureref.com/)                      | Gestes et organisation des références              | La composition est un document distinct                            |
| [BeeRef](https://github.com/rbreu/beeref)                | Notes, placement et organisation de board          | Son embedding d’images n’est pas notre défaut                      |
| [ImageCanvas](https://github.com/viktorkpkn/ImageCanvas) | Dossiers locaux, grille et références libres       | Évaluer en pratique sans présumer sa maturité                      |
| [XnView MP](https://www.xnview.com/en/xnview/)           | Filmstrip, tri et comparaison                      | Ne pas copier la densité de toutes ses fonctions dans l’accueil    |

Les concurrents servent à comparer des tâches identiques, pas à reproduire leur code ou tous leurs outils.
Les prix, licences et fonctionnalités évoluent ; les revérifier uniquement si une décision d’achat/distribution en dépend.

## 3. Carte du code actuel et risques confirmés

| Point d’entrée actuel                                                                                  | Constat au SHA de référence                                                | Conséquence pour l’implémentation                                                           |
| ------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| `crates/library-scanner/src/lib.rs` — `ScanOptions`                                                    | `recursive: true` par défaut ; un mode non récursif existe                 | Passer une portée explicite ; ne pas modifier aveuglément tous les appelants                |
| `apps/desktop/src-tauri/src/library_commands.rs` — `library_choose_folder`, `select_dropped_folder`    | Choix d’un dossier ; dépôt d’un fichier ou de plusieurs dossiers refusé    | Unifier les entrées fichiers/dossiers et leur gestion d’erreur                              |
| Même fichier — `run_scan_path`                                                                         | Utilise `ScanOptions::default()`                                           | Le scan doit être associé à une portée persistante et à une révision                        |
| `crates/catalog-store/src/lib.rs` — `complete_scan_in_transaction`, `load_existing_for_reconciliation` | Réconciliation avec toutes les localisations d’une racine                  | Un scan direct ne doit pas constater la disparition des descendants                         |
| `apps/desktop/src-tauri/src/library_watcher.rs` — `LibraryWatchState`                                  | Un seul `active: Option<WatchedRoot>`                                      | Multi-sources nécessite un registre borné et des annulations par source                     |
| `apps/desktop/src/hooks/use-focus-navigation.ts`                                                       | Fenêtre de cinq métadonnées ; génération anti-réponse tardive              | Conserver le principe d’invalidation, déplacer l’autorité de navigation vers Rust           |
| `apps/desktop/src/hooks/preview-scheduling.ts`                                                         | Actif 160/640/1280 ; voisins immédiats 160/640                             | Planification native adaptative et dimensionnée à l’écran                                   |
| `apps/desktop/src/hooks/media-worker-poll-scheduling.ts`                                               | Poll actif à 350 ms                                                        | Le chemin d’affichage ne doit plus attendre le polling React                                |
| `apps/desktop/src/hooks/use-media-preview-pipeline.ts`                                                 | Visibilité interrogée à 250 ms ; ingestion déclenchée après réception JS   | Un seul consommateur natif des résultats, puis notification UI sémantique                   |
| `apps/desktop/src-tauri/src/media_worker_host.rs` — `MediaSourceResolver`                              | Résolution via catalogue, identité native et fingerprint                   | Créer une source temporaire sûre sans scan préalable, en conservant les vérifications       |
| `crates/renderer-wgpu/src/lib.rs`                                                                      | Pages d’atlas 2048² ; uploads ≤ 2 et ≤ 8 MiB/frame ; LOD 160/640/1280      | Un simple passage à 2560/4096 ne rentre pas dans ce chemin ; staging/tuilage nécessaire     |
| `crates/media-protocol/src/lib.rs`                                                                     | Protocole v4, preview max edge 4096                                        | Le vrai 100 % au-delà exige un nouveau contrat de représentation, pas une hausse arbitraire |
| `apps/desktop/src/hooks/use-viewport-input.ts`                                                         | Molette = pan ; Ctrl + molette = zoom                                      | Distinguer souris/trackpad ; implémenter aussi le contrat natif Windows                     |
| `packages/contracts/src/viewport.ts`                                                                   | Contexte `rootId`, `collectionId` ; layout `grid/canvas/compare/focus`     | Introduire un contexte de contenu typé, distinct du layout et des identités média           |
| `crates/catalog-store/migrations/0015_canvas_boards.sql`                                               | Board par défaut par root ; unicité `(board_id, location_id)` ; FK cascade | Préserver le legacy et permettre des occurrences indépendantes dans les nouveaux boards     |
| `apps/desktop/src/stores/canvas-history.ts`                                                            | Historique existant côté chrome                                            | Ne pas le confondre avec un journal durable de document                                     |

Le chemin inspecté ne démontre pas un scan automatique de tout l’ordinateur. Le plan corrige la portée et les entrées
sans inventer la cause exacte de la session native signalée par l’utilisateur.

## 4. Architecture arrêtée pour ce chantier

### 4.1 Répartition des responsabilités

```text
Finder / Explorer / menu / dépôt
              ↓
Adaptateur natif d’ouverture et registre de capacités privées
              ↓
ViewerSession (Rust, ordre, contexte, cible, révisions)
              ↓
ViewerRuntime (Rust, I/O, cache, priorités, worker, présentation)
      ├── énumération directe / catalogue et sources persistantes
      ├── worker média hors processus → leases privées vérifiées
      ├── scheduler → RAM décodée → staging GPU → texture publiable
      └── viewport/renderer Rust → présentation et acquittement
              ↓
Snapshots sémantiques bornés → React/Base UI/StyleX

BoardStore (SQLite) → contenu/instances du board → même ViewerRuntime
```

Créer un module ou crate pure `viewer-session` proposé pour les états, l’ordre, les décisions de navigation et
les politiques déterministes. Le runtime I/O peut être intégré à `crates/atlas-app` ou placé dans un module Rust
approprié ; Tauri reste adaptateur et ne devient pas une dépendance de la machine à états.

React possède barre latérale, menus, boîtes de dialogue, sélection de contrôles et affichage des snapshots.
Il ne possède ni la caméra, ni le LOD, ni la vérité sur l’image demandée/prête/présentée. Zustand reste local au chrome.
Le store existant peut subsister pour les parcours legacy pendant la migration ; ne pas créer une seconde autorité
active pour le nouveau parcours et ne pas entreprendre un refactoring global des outils hors périmètre.

### 4.2 Identités : séparer quatre notions

| Identité proposée    | Durée                | Rôle                                                                                 |
| -------------------- | -------------------- | ------------------------------------------------------------------------------------ |
| `SourceCapabilityId` | Session/autorisation | Résout une source privée et son fingerprint ; jamais un chemin fourni par le WebView |
| `MediaResourceId`    | Ressource décodable  | Clé interne de réutilisation des previews/textures validées                          |
| `ContentItemId`      | Contexte de contenu  | Élément navigable d’un dossier, d’une sélection ou instance d’un board               |
| `BoardNodeId`        | Durable              | Occurrence indépendante avec ses transformations et son historique                   |

`assetId` et `locationKey` restent les identités durables existantes, quand elles existent. Un fichier ouvert sans
catalogue n’obtient pas un faux `locationKey` présenté comme une ligne SQLite. Utiliser une union explicite
`SourceRef = CatalogLocation | SessionCapability` côté Rust ; le frontend reçoit un identifiant opaque.

Deux occurrences du même fichier dans un board partagent la ressource décodable mais jamais leurs identités de picking,
sélection, transformations, accessibilité ou historique. Adapter `SceneAsset`/instances et clé de texture en conséquence.
Les noms affichés et chemins normalisés pour l’UI ne sont jamais des clés d’identité.

### 4.3 Contexte de contenu indépendant du layout

Union proposée `ContentContext` :

- `FolderSession(sessionId)` : fichiers directement dans un dossier ouvert, ordre figé par révision.
- `SourceQuery(queryId)` : une ou plusieurs sources choisies, portée/tri/filtres explicites.
- `ExplicitSelection(selectionId)` : plusieurs fichiers choisis ensemble ; ne pas ajouter leurs voisins implicites.
- `Board(boardId)` : occurrences du document et ordre de navigation propre au board.

`ViewMode` visible est Photo/Grille/Moodboard ; Compare peut rester un sous-parcours.
Conserver les sélecteurs E2E publics existants et utiliser un adaptateur de layout legacy pendant la transition.
Un `ReturnContext` natif garde contexte, révision, actif, ancre et caméra de retour. Le passage en Photo ne réinterprète
pas silencieusement un board comme un dossier.

### 4.4 Ouverture instantanée et catalogue facultatif

1. L’adaptateur OS reçoit la demande, valide le fichier et garde le chemin exact côté Rust.
2. Il obtient une capacité bornée, un fingerprint et l’identité native selon les règles existantes.
3. Le runtime prépare l’image demandée sans attendre la migration ou le verrou de la base principale.
4. En parallèle, énumérer les noms du seul dossier parent, filtrer les candidats puis produire un ordre naturel.
5. Lire dimensions/EXIF et décoder seulement la cible et les voisins prioritaires ; compléter en fond.
6. La session temporaire possède son cache mémoire ; son fonctionnement ne dépend pas d’une écriture de cache SQLite.
7. Réutiliser un cache durable seulement après validation de source ; une panne de catalogue ne bloque pas le fichier ouvert.
8. Lors d’un ajout explicite à une source favorite, un board ou une classification durable, promouvoir les références
   nécessaires dans le catalogue avec une correspondance atomique. Garder le `ContentItemId` visible stable.

Pour un format sans extension reconnue : l’ouverture explicite tente la détection bornée déjà disponible ;
l’énumération initiale n’attend pas Magika pour chaque fichier. Un enrichissement tardif peut signaler de nouveaux
candidats mais ne doit pas réordonner le parcours pendant une répétition clavier.

Ne pas simuler un scan complet avec un seul fichier pour obtenir une localisation durable. Ne pas insérer une ligne
incomplète puis appeler la réconciliation autoritative d’une racine. L’accès temporaire doit suivre les mêmes
protections contre remplacement de fichier et résultat périmé que l’accès catalogue.

### 4.5 Ordre, énumération et rafraîchissements

Comparateur Rust déterministe : segments numériques comparés sans conversion susceptible de déborder ; segments
texte selon une politique définie et versionnée ; égalités départagées par nom exact natif puis identité. Le tri par
défaut n’a pas besoin d’être présenté comme identique au Finder si ce n’est pas garanti.

Les octets natifs/UTF-16 restent réversibles. Ne pas déduire le parent avec `split('/')`, une chaîne d’affichage ou
un `LIKE 'folder%'`. Stocker/calculer la clé native du parent et comparer exactement. Ne pas suivre les liens de
répertoire, jonctions ou alias qui élargiraient la portée sans décision explicite.

Pendant l’énumération, la photo est déjà visible ; si l’ordre des voisines n’est pas prêt, afficher « Lecture du dossier »
et conserver une intention de navigation bornée. Ne pas prétendre que l’ordre final est connu avant d’avoir découvert
les noms. Une fois l’ordre prêt, appliquer la cible déterministe et publier la révision.

Le watcher collecte des deltas coalescés ; il ne déclenche pas un scan complet à chaque événement. Appliquer les
insertions/réordonnancements après le geste clavier en conservant l’actif par identité. Un fichier absent reste
identifiable avec une erreur discrète ; suivant/précédent permet d’en sortir. Une erreur de permissions ou un volume
déconnecté ne transforme pas le dossier entier en vide confirmé.

### 4.6 Portée des scans et migration non destructive

Ajouter un concept persistant `ScanScope` : racine autorisée, dossier de départ exact, profondeur direct/récursif,
politique liens/cachés et révision. La clé de portée doit figurer dans les observations, lease, complétion et requêtes
de réconciliation. Les noms SQL exacts seront choisis dans la migration suivante disponible, sans réécrire 0001–0015.

Règle fondamentale : une complétion ne peut conclure « absent » que pour les localisations de la même portée
effectivement explorée. Un changement de portée invalide le scan en cours. Les descendants hors portée restent
conservés, avec classifications, collections, caches et références de board.

Migration des racines existantes : conserver les données ; migrer les favoris affichés vers une vue directe par défaut
pour respecter le nouveau produit, sans lancer de suppression ni de rescan implicite. Le réglage « Inclure les
sous-dossiers » donne accès aux descendants déjà connus. Les anciens Canvas restent récupérables dans des boards legacy.

Ne pas corriger seulement les requêtes d’affichage : les scanners, watchers, compteurs, recherche, réconciliation et
reprises de scan doivent tous transporter la portée. Un scan interrompu, partiel, illisible ou annulé reste conservateur.

### 4.7 Navigation, décodage et présentation cohérente

La session distingue `requestedItem`, `preparedItem` et `presentedItem`. Une intention incrémente un identifiant
de requête ; elle contient session, révision de contenu et cible. La présentation vérifie aussi fingerprint, révision
de géométrie, génération du worker, génération du renderer et représentation.

Conserver deux règles différentes : une preview devenue inutile pour l’affichage peut encore enrichir le cache si sa
source est valide ; elle ne peut jamais reprendre la main sur l’image active. Un changement de session ferme les
capacités et annule les tâches correspondantes. Une annulation peut être coopérative : rejeter aussi le résultat tardif.

Quand la cible est chaude, échanger la texture prête sans attendre React. Quand elle est froide, conserver brièvement
l’image effectivement présentée avec son nom, signaler discrètement la demande en cours, puis échanger de manière
cohérente. Une preview basse résolution de la bonne image peut être présentée puis affinée. Ne pas mettre le nouveau
nom sur l’ancienne photo. Une preview d’une image différente n’est jamais un placeholder valable.

### 4.8 Retirer le polling JS du chemin critique

Un seul dispatcher Rust consomme la file d’événements du worker. Il vérifie et enregistre la lease privée, livre le
résultat au runtime, programme l’upload, puis publie un snapshot sémantique au chrome. Le transport worker reste hors
processus. Réutiliser la lecture existante stdout/événements avant d’inventer une seconde boucle de supervision.

Ne pas laisser `media_worker_poll_events` et le nouveau runtime vider la même file en concurrence. Pendant la
migration, exposer une copie de diagnostics expurgés pour les anciens tests/consommateurs ; une lease a un seul
propriétaire et une libération déterministe, y compris sur erreur, perte de device et sortie.

Tauri peut fournir un Channel pour les snapshots, avec limites, séquence et réabonnement ; aucun pixel ni chemin privé
n’y transite. La notification UI n’est pas le signal qui autorise le rendu. Ne pas remplacer 350 ms par un polling
à 1 ms ni diffuser des données caméra par frame. La visibilité et le LOD se décident là où vit le viewport Rust.

### 4.9 Préchargement et budgets

Point de départ à mesurer : cible, ±1 protégés, puis jusqu’à deux images derrière et quatre devant dans le sens du
parcours. Une inversion promeut immédiatement le voisin arrière. Réduire la fenêtre sous pression mémoire ; ne pas
faire d’un nombre fixe d’images une garantie de mémoire.

Priorités : cible demandée > voisin immédiat probable > voisin arrière > vignettes visibles > anticipation distante >
indexation/enrichissement. Éviter la famine permanente des vignettes une fois la cible prête. Coalescer les jobs par
ressource/fingerprint/représentation ; une priorité augmentée doit modifier le job existant, pas dupliquer le décodage.

Budgéter séparément bytes compressés/cache disque, buffers décodés RAM, leases en transit, staging et VRAM. Vérifier
les tailles avec arithmétique contrôlée avant allocation. Ne pas multiplier plein format × voisins × copies temporaires.
Les chiffres mémoire exacts seront fixés après baseline sur la machine de référence et inscrits dans les budgets
versionnés ; aucun plafond existant n’est augmenté implicitement par ce plan.

### 4.10 Résolution utile, uploads et vrai 100 %

Résolution utile = dimensions de l’image à l’écran en pixels physiques, orientation/crop inclus. Elle dépend du viewport,
du DPR, du mode Ajuster/100 % et des capacités du décodeur. Utiliser une échelle de représentations avec hystérésis pour
ne pas redécoder à chaque petit mouvement. Le choix appartient à Rust.

Conserver l’atlas pour les petites vignettes. Ajouter un chemin haute résolution dédié, constitué de textures ou tuiles
qui respectent les limites de l’adaptateur. Uploader progressivement dans un état non publiable ; rendre visible la
nouvelle représentation seulement quand la portion nécessaire est complète. Le budget 2 uploads/8 MiB par frame reste
appliqué à la somme des chemins. Une image plus grande que 8 MiB ne doit pas rester affamée dans une file qui exige
un upload monolithique ; la découper en blocs admissibles avec pitch et limites GPU corrects.

Ne pas réallouer l’atlas global à chaque navigation. Réserver des ressources réutilisables et maintenir l’ancien affichage
jusqu’au swap cohérent. Une perte de device invalide les textures, pas les identités de session ni les buffers sûrs.

Pour le 100 %, prévoir une représentation source/tuilée au-delà du plafond preview de 4096, avec contrat worker versionné.
Éviter de redécoder intégralement le fichier pour chaque tuile : réutiliser une session de décodage bornée ou une stratégie
de codec adaptée. Pour RAW Browse, préciser que 100 % concerne l’aperçu embarqué si les pixels capteur ne sont pas
développés. Les formats/tailles dépassant les protections actuelles gardent une limite honnête et une erreur utile.

### 4.11 Entrées OS et souris/trackpad

Unifier menu Ouvrir une image, menu Ouvrir un dossier, dépôt, ligne de commande et ouverture OS dans une même file
native. Une demande reçue avant la création du WebView ou du renderer doit être conservée et consommée une fois.
Plusieurs fichiers explicitement ouverts forment une sélection explicite ; plusieurs dossiers forment des sources
choisies. Un dépôt mixte ne fait pas perdre les éléments acceptables : présenter le résultat partiel et les rejets.

macOS : traiter `RunEvent::Opened` pour les URLs de fichiers, les ouvertures à froid/à chaud et l’association de documents
dans un bundle local de test. Windows : traiter `args_os`, le répertoire courant de l’appelant et l’ouverture dans
l’instance existante. Ne pas supposer que l’événement macOS existe sur Windows. Vérifier les versions installées et les
API avant d’ajouter un plugin. Ne pas changer l’app par défaut du système sans demande de l’utilisateur.

Le binaire de développement n’est pas une preuve d’association Finder/Explorer : produire le bundle local de test
nécessaire au scénario, sans annoncer signature/notarisation/distribution terminées. Les bookmarks et permissions
persistantes macOS dépendent du mode de distribution ; utiliser le mécanisme adapté au build testé.

Définir un événement d’entrée normalisé avec origine souris/trackpad lorsqu’elle est disponible. macOS peut fournir
des deltas précis natifs ; les seules propriétés DOM ne suffisent pas à classifier tous les périphériques. En cas
d’ambiguïté, exposer un réglage explicite souris/trackpad, et tester souris crantée, souris haute résolution et trackpad.
Ne pas assimiler automatiquement toute petite valeur de delta à un trackpad. Conserver le pincement, réduire le
mouvement selon la préférence OS et éviter le double traitement WebView + overlay.

### 4.12 Boards : documents et instances

La base contient déjà `boards`/`board_nodes`. Étendre leur usage au lieu de créer un deuxième stockage divergent.
Prévoir un `kind` distinguant board legacy et moodboard libre, une révision de document, un état de sauvegarde et
des commandes transactionnelles. Garder les UUID existants et les positions des Canvas hérités.

L’unicité `(board_id, location_id)` ne peut pas s’appliquer aux nouvelles occurrences libres. Ne pas simplement retirer
l’index puis conserver les JOIN legacy qui supposent une ligne : isoler leur invariant dans une table de correspondance
legacy ou un modèle équivalent, et utiliser `BoardNodeId` pour tous les nouveaux parcours. Migration et JOIN doivent
être modifiés ensemble. Une occurrence supprimée, déplacée ou redimensionnée ne touche pas ses sœurs.

Une localisation supprimée du catalogue ne doit pas effacer les instances de board par cascade. Prévoir une référence
nullable avec état manquant et identité privée de reliaison, ou une localisation tombstone durable. Si la table est
reconstruite pour changer une FK, conserver colonnes, payload, indexes et liens parent/enfant et valider les données
avant commit. Ne jamais conserver un chemin privé dans les rapports exportés.

Transformations du board (position, taille, rotation, crop d’instance) distinctes de la géométrie photo existante.
Groupes sans cycle ni parent d’un autre board. Z-order déterministe. Texte : stockage Unicode borné, édition accessible,
rendu spatial natif au repos, overlay d’édition uniquement pendant la saisie ; éviter une scène entière d’éléments DOM.

Historique : commandes avec `operationId`, `expectedBoardRevision`, avant/après et transaction atomique. Une répétition
de la même opération ne l’applique pas deux fois. Un drag continu produit un seul commit sémantique et une seule entrée
Undo à la fin ; l’animation intermédiaire reste native. Sauvegarder automatiquement le document ; indiquer Enregistrement,
Enregistré ou Échec. Le journal durable doit permettre réouverture et Undo/Redo selon sa limite documentée.

### 4.13 Spatial et grande échelle

Les grilles automatiques doivent pouvoir calculer une fenêtre visible, les extents et un overview pour l’ensemble,
sans charger chaque image dans React ou en VRAM. Choisir une disposition stable (lignes/colonnes ou packing déterministe)
et expliciter le moment où un changement de densité recalcule les positions.

Les boards libres nécessitent un index spatial persistant avec bounds, révisions et mises à jour transactionnelles.
Conserver les coordonnées canoniques en `f64`. Si SQLite R*Tree est retenu, ses coordonnées flottantes ne sont pas
la source exacte : l’utiliser comme filtre conservateur, puis vérifier l’intersection sur les valeurs canoniques.
À grande distance, des cellules partitionnées/rebasing peuvent être nécessaires pour garder le nombre de candidats borné.

Caméra et rendu relatifs à une origine proche pour limiter la perte de précision GPU. L’overview représente tout
l’ensemble avec un nombre borné d’agrégats, y compris quand les détails ne sont pas chargés. Cadrer tout utilise les
extents globaux, pas seulement la page résidente. Les détails se chargent par requête spatiale native avec génération.

## 5. Contrats publics proposés

### 5.1 Enveloppes et limites

Toute commande de session porte `sessionId` et `expectedContentRevision` sauf création/ouverture.
Toute mutation de board porte `boardId`, `expectedBoardRevision`, `operationId`.
Toute réponse asynchrone porte l’identifiant de requête et une révision ; les compteurs JS restent des entiers sûrs ou
sont encodés en chaînes si les compteurs Rust peuvent dépasser cette limite. Rejeter NaN/Infinity/rectangles invalides.

Limites initiales à contractualiser et tester : snapshot UI ≤ 256 items/page ; fenêtre détaillée native ≤ 1 024 items
selon les budgets existants ; ouverture groupée ≤ 256 références par message, avec pagination native au-delà ; aucune
troncature silencieuse. Les opérations de masse utilisent un jeton de sélection résolu côté Rust au-delà de la limite
du payload. Respecter les plafonds historiques plus stricts lorsqu’ils s’appliquent.

### 5.2 Commandes sémantiques

| Commande proposée                 | Entrée essentielle                               | Sortie / effet                                                    |
| --------------------------------- | ------------------------------------------------ | ----------------------------------------------------------------- |
| `viewer_choose_image`             | Sélecteur natif                                  | Demande d’ouverture conservée ; aucune chaîne de chemin retournée |
| `viewer_choose_folders`           | Choix multiple natif                             | Capacités de dossiers choisies                                    |
| `viewer_open_grant`               | Jeton natif + intention                          | Session et snapshot initial                                       |
| `viewer_navigate`                 | Session, révision, direction ou cible connue     | Nouvelle intention native, snapshot cohérent                      |
| `viewer_set_mode`                 | Mode + contexte de retour                        | Préparation puis commit du mode                                   |
| `viewer_set_zoom_mode`            | Ajuster / 100 %                                  | Instruction au contrôleur natif                                   |
| `viewer_read_window`              | Curseur opaque/révision, limite                  | Métadonnées bornées pour chrome/accessibilité                     |
| `viewer_subscribe`                | Session + dernière séquence                      | Channel de snapshots sémantiques, resync si trou                  |
| `source_add` / `source_set_scope` | Capacité choisie / source + profondeur           | Favori et portée persistante ; annulation des travaux obsolètes   |
| `source_remove`                   | Source identifiée                                | Retrait des favoris et surveillance, sans suppression d’originaux |
| `board_create` / `board_open`     | Nom / boardId                                    | Document, révision et fenêtre utile                               |
| `board_apply_operation`           | Opération bornée, révision attendue, operationId | Commit atomique ou conflit explicite                              |
| `board_undo` / `board_redo`       | Board et révision                                | Nouvelle révision de document                                     |
| `board_relink`                    | NodeId + nouvelle capacité choisie               | Référence réparée après validation                                |

Ces noms peuvent être adaptés aux conventions du dépôt. La sémantique, les limites et les tests sont obligatoires.
Ne pas créer une commande générique « lire tout chemin » ou transmettre le board complet pour chaque déplacement.

### 5.3 Snapshot minimal

```ts
// Contrat conceptuel : à implémenter avec des schémas Effect et des structs Rust concordants.
type ViewerSnapshot = {
  sessionId: string;
  contentRevision: number;
  sequence: number;
  contextKind: 'folder' | 'sources' | 'selection' | 'board';
  mode: 'photo' | 'grid' | 'moodboard';
  requestedItemId: string | null;
  presentedItemId: string | null;
  total: number | null; // inconnu pendant l’énumération
  orderReady: boolean;
  canPrevious: boolean;
  canNext: boolean;
  loading: 'enumerating' | 'preparing' | 'ready' | 'error';
};
```

Le compteur et le nom affichés sont dérivés de `presentedItemId` ; le snapshot peut décrire séparément la cible en
cours. Les erreurs ont un code typé, une action de reprise et un texte expurgé. Le frontend ne reconstruit pas l’ordre
complet à partir de pages ni ne calcule les voisins à partir de son seul tableau chargé.

## 6. Lots d’exécution, dépendances et portes

Exécuter des tranches cohérentes et testables. Un lot ne passe à Fait qu’avec son résultat observable et ses preuves.
Les niveaux de risque servent à prioriser la revue, pas à attribuer des capacités non vérifiées au modèle Grok.

### F0 — état initial et point de reprise

**Dépendance :** aucune. **Risque :** faible. **Résultat :** baseline reproductible.

- F0.1 Lire AGENTS, ce plan, les contrats et les fichiers ciblés ; relever HEAD et les changements locaux.
- F0.2 Vérifier Portly, Node 22.18+ (référence locale 22.23.2), npm, Rust/outil de qualité selon le dépôt.
- F0.3 Rejouer les gates nécessaires ; conserver les échecs initiaux et distinguer environnement, existant et régression.
- F0.4 Réserver un dossier d’artefacts par run ; corpus synthétiques hors rapports ; aucune donnée utilisateur exportée.
- F0.5 Tenir un journal d’exécution avec lot, fichiers, décision, test, rapport et prochaine action.

La préparation a identifié quatre erreurs de lint existantes dans le smoke test desktop et une collision de nom des
rapports JUnit navigateur. Le message de transmission donne les lignes et les résultats initiaux. Les corriger dans
F0, avec preuve complète par spec et régression du reporter, sans masquer les échecs précédents.

**Porte :** le modèle sait quelle baseline il modifie ; aucun succès historique présenté comme preuve du nouveau code.

### F1 — contrat de session et parcours direct

**Dépendance :** F0. **Risque :** élevé. **Fichiers :** nouvelle `viewer-session`, scanner, native-path-key, contrats.

- F1.1 Implémenter les identités typées, `ContentContext`, état demandé/préparé/présenté et générations.
- F1.2 Implémenter le comparateur naturel pur et les transitions limites/suppression/révision.
- F1.3 Créer l’énumération directe annulable avec noms d’abord ; caméra/React absents de cette couche.
- F1.4 Traiter noms natifs atypiques, fichiers cachés, liens et fichiers qui disparaissent entre lecture et ouverture.
- F1.5 Ajouter les tests FS et de machine à états de la matrice ; injecter I/O, horloge et complétions pour éviter sleeps.

**Porte :** ouvrir l’identité d’un fichier et calculer ses seuls voisins directs sans catalogue ni récursion.

### F2 — sources temporaires et migration de portée

**Dépendance :** F1. **Risque :** critique. **Fichiers :** catalogue, migrations, library_commands, resolver, watcher.

- F2.1 Ajouter `SessionCapability` au resolver avec revalidation native et durée de vie explicite.
- F2.2 Permettre le décodage temporaire sans écriture dans la base ni fausse localisation.
- F2.3 Introduire la portée de scan et de réconciliation dans une migration additive ; adapter staging/leases/reprise.
- F2.4 Adapter les requêtes d’affichage, compteurs et recherche au même scope ; conservation des descendants.
- F2.5 Définir la promotion temporaire → durable, correspondance d’identité et cache valide.
- F2.6 Migrer les sources existantes sans suppression ni rescan implicite ; vérifier base vide/v15/interrompue/concurrente.

**Porte :** un scan direct après un ancien scan récursif ne perd ni descendants, ni notes, ni références.

### F3 — ouverture depuis l’OS, menus et dépôt

**Dépendance :** F1 et F2 pour l’intégration. **Risque :** élevé. **Fichiers :** shell Tauri, platform-integration, intake UI.

- F3.1 Ajouter la file d’ouvertures native et sa consommation avant/après disponibilité du renderer.
- F3.2 Brancher sélecteur image, sélecteur dossiers multiple et dépôt avec résultat partiel explicite.
- F3.3 Implémenter réception macOS à froid/chaud et relais Windows vers l’instance existante.
- F3.4 Ajouter configuration de bundle local de test et associations des formats réellement pris en charge.
- F3.5 Définir ouvertures concurrentes : dernière demande explicite devient active ; aucune réapparition de l’ancienne.
- F3.6 Tester permissions du parent, volumes externes, noms non ASCII et ouverture avant le WebView.

**Porte :** « Ouvrir avec Infinite Viewer » conduit à la bonne photo et au dossier direct ; macOS/Windows ont leurs preuves distinctes.

### F4 — livraison native des résultats et cohérence de présentation

**Dépendance :** F1/F2. **Risque :** critique. **Fichiers :** media_worker_host, viewport_host, atlas-app, media hooks.

- F4.1 Créer un seul dispatcher natif, préserver le séquençage et la supervision worker.
- F4.2 Déplacer vérification de lease, ingestion et déclenchement du rendu hors du polling JS.
- F4.3 Définir les états de préparation/presentation et rejeter les réponses tardives à chaque frontière.
- F4.4 Réduire les hooks React à la souscription et au chrome ; adapter les diagnostics legacy sans double consommation.
- F4.5 Gérer worker crash, sequence gap, renderer reset, fermeture, backpressure et libération exactement une fois.
- F4.6 Ajouter acquittement de frame avec provenance de la mesure ; ne pas confondre `surface.present()` et photon mesuré.

**Porte :** suspendre les notifications JS ne bloque pas une navigation native déjà préparée ; aucune lease orpheline.

### F5 — préchargement, résidence et qualité d’image

**Dépendance :** F4. **Risque :** critique. **Fichiers :** scheduler/runtime, cache-store, renderer-wgpu, worker/protocole.

- F5.1 Mesurer les étapes de la baseline ; fixer séparément la fenêtre metadata et les buffers à préparer.
- F5.2 Implémenter priorités, déduplication, promotion, annulation, anticipation directionnelle et retour arrière.
- F5.3 Ajouter budgets mémoire par état, cache décodé, éviction avec éléments protégés et métriques de hit/miss.
- F5.4 Ajouter représentations adaptées au viewport/DPI et staging haute résolution sous le budget upload existant.
- F5.5 Implémenter le chemin source/tuile nécessaire au vrai 100 %, versionner le protocole et tester les bornes.
- F5.6 Vérifier les profils couleur, EXIF orientation, alpha et crop lors du remplacement progressif de représentation.
- F5.7 Produire les rapports release chaud/froid, clavier tenu/inversé, cache réduit et volume lent.

**Porte :** parcours chaud sans frame vide ni stale frame ; résolution écran correcte ; limites des formats affichées honnêtement.

### F6 — contrat souris, trackpad, focus et zoom

**Dépendance :** F3/F4 ; F5 pour la qualité du 100 %. **Risque :** élevé. **Fichiers :** input Rust, hooks, overlays.

- F6.1 Normaliser les sources d’entrée et supprimer le double traitement éventuel entre WebView et natif.
- F6.2 Brancher molette souris au zoom ancré sans modificateur dans les trois modes spatiaux.
- F6.3 Préserver pan/pinch trackpad, calibration et réglage explicite de périphérique si ambigu.
- F6.4 Appliquer les règles clavier aux contextes de focus ; raccourcis globaux du viewer désactivés en édition.
- F6.5 Réduire le mouvement selon le système ; garantir Ajuster et 100 % au clavier et par commandes accessibles.
- F6.6 Valider physiquement les périphériques et le changement d’écran/DPI sur chaque OS affecté.

**Porte :** les gestes demandés fonctionnent dans le vrai viewport, sans dépendre d’un modificateur non annoncé.

### F7 — interface Photo et Dossiers

**Dépendance :** F3/F4/F6. **Risque :** moyen. **Fichiers :** application-frame, sidebar/sources, toolbar, contrats UI.

- F7.1 Mettre Ouvrir une image, Ouvrir un dossier et dossiers récents dans l’accueil ; garder thème et tokens.
- F7.2 Mettre Dossiers avant collections ; montrer source/portée et total fiable, sans prétendre que total inconnu = zéro.
- F7.3 Ajouter compteur cohérent, filmstrip optionnel, plein écran, Ajuster/100 % et retour à la bonne Grille.
- F7.4 Ajouter erreurs de source lisibles, annulation de lecture, reprise et chemin de récupération des panneaux cachés.
- F7.5 Conserver les testids publics ; ajouter noms accessibles, infobulles et focus visible.
- F7.6 Tester clair/sombre, Image seule, fenêtre étroite et grandes tailles de texte.

**Porte :** le parcours principal n’exige aucune connaissance du catalogue ou du scheduler.

### F8 — fermeture du jalon Photo

**Dépendance :** F1–F7. **Risque :** élevé. **Résultat :** première livraison utilisable quotidiennement.

- F8.1 Exécuter la matrice Photo et les gates applicables ; corriger chaque régression au plus bas niveau utile.
- F8.2 Mesurer le même corpus avec qView/ApolloOne lorsque disponibles ; noter versions, qualité et états des caches.
- F8.3 Faire valider à Jérôme le geste réel : ouvrir, tenir droite, inverser, zoomer, fermer et rouvrir.
- F8.4 Livrer un bilan du SHA, preuves, plateformes validées et limites ; ne pas démarrer les boards pour masquer un échec.

**Porte H1 :** Photo répond au contrat et aux budgets mesurés sur macOS. La fermeture Windows reste séparée si l’hôte manque.

### G1 — plusieurs sources et portée visible

**Dépendance :** H1 et F2. **Risque :** élevé. **Fichiers :** catalogue, source registry, watcher, query context, sidebar.

- G1.1 Ajouter plusieurs sources favorites et leur portée indépendante ; choix actif et agrégation explicite.
- G1.2 Dédupliquer une même localisation accessible par des racines qui se recouvrent, sans fusionner des copies distinctes.
- G1.3 Définir le tri global : clé naturelle puis source et identité pour les égalités ; paginer côté Rust.
- G1.4 Remplacer le watcher unique par un registre borné ; suspendre/fermer uniquement les sources retirées.
- G1.5 Gérer débordement watcher, volume déconnecté et racines imbriquées sans rescan global ni pollution des autres sources.
- G1.6 Préserver classifications et collections dans les transitions de source.

**Porte :** une collection de dossiers choisie reste explicite, stable, et aucune source extérieure n’est parcourue.

### G2 — vraie grille spatiale

**Dépendance :** G1 et F5. **Risque :** critique. **Fichiers :** viewport-engine, viewport_catalog, renderer, catalogue.

- G2.1 Figer le layout automatique et sa stratégie de révision/densité ; calculer les extents globaux.
- G2.2 Interroger les éléments visibles/overscan côté natif et produire des deltas bornés.
- G2.3 Ajouter overview de tout l’ensemble, Cadrer tout, Cadrer la sélection et entrée dans une zone lointaine.
- G2.4 Maintenir précision des coordonnées, picking et accessibilité au zoom min/max et grandes distances.
- G2.5 Restaurer caméra/ancre/actif après passage en Photo, changement de source et réouverture.
- G2.6 Mesurer 10k/50k puis stress 100k ; aucun tableau de 100k éléments dans React et aucune allocation de 100k textures.

**Porte H2 :** le mode façon Atlas explore bien les dossiers sélectionnés, sans trous dus à une page arbitraire.

### B1 — documents moodboards et migration legacy

**Dépendance :** H1 ; G2 avant fermeture visuelle complète. **Risque :** critique. **Fichiers :** migrations/catalogue, contrats.

- B1.1 Ajouter kind/révision de board et modèle d’instance ; conserver les anciens boards et rectangles.
- B1.2 Adapter unicité legacy, JOIN et FK de localisation ; permettre plusieurs occurrences d’un même média.
- B1.3 Ajouter création, liste, renommage, ouverture et retrait du document avec comportement d’origine préservé.
- B1.4 Ajouter référence manquante et reliaison ; retirer une source n’efface pas les éléments de board.
- B1.5 Ajouter index spatial conservateur et vérification géométrique exacte ; aucun faux négatif visible.
- B1.6 Tester migration base réelle synthétique v15, interruption, réouverture concurrente et incompatibilité ancien binaire.

**Porte :** modèle de données capable de représenter plusieurs boards multi-dossiers et occurrences indépendantes.

### B2 — gestes de composition et historique

**Dépendance :** B1/F6. **Risque :** élevé. **Fichiers :** board runtime, viewport, renderer, historique, overlays d’édition.

- B2.1 Ajouter « Ajouter au moodboard » depuis Photo/Grille et dépôt explicite dans un board ouvert.
- B2.2 Implémenter sélection, lasso, déplacement, redimensionnement, rotation, z-order et groupes sans cycle.
- B2.3 Appliquer transformations d’instance sans modifier la géométrie source ni les autres occurrences.
- B2.4 Ajouter notes texte, édition accessible, alignement et répartition ; hit targets indépendants du niveau de zoom.
- B2.5 Journaliser commandes, idempotence, Undo/Redo, transaction groupée et révision attendue.
- B2.6 Sauvegarder à chaque commit sémantique ; montrer les erreurs et maintenir une possibilité de reprise.

**Porte :** une composition reste correcte après Undo/Redo et redémarrage ; un drag correspond à une action d’historique.

### B3 — fermeture Moodboards et cohérence globale

**Dépendance :** B2/H2. **Risque :** élevé.

- B3.1 Valider board multi-sources, plusieurs occurrences, source déplacée, fermeture pendant sauvegarde et reprise.
- B3.2 Vérifier retour Photo → board avec caméra, actif, groupe et sélection inchangés.
- B3.3 Comparer les gestes à PureRef/BeeRef sur une même composition de test.
- B3.4 Mesurer 100/1 000 nœuds manipulables et 10k/50k pour l’exploration ; préserver les budgets existants.
- B3.5 Passer les gates et la vérification physique macOS/Windows selon les changements effectués.

**Porte H3 :** les trois usages demandés forment un flux cohérent, sauvegardé et prouvé.

## 7. Stratégie de migration et de reprise

Les migrations SQL sont append-only et transactionnelles. Choisir les prochains numéros libres au moment d’exécuter.
Préparer une copie cohérente de la base avec WAL pris en compte avant une migration risquée ; ne pas copier seulement
le fichier principal d’une base ouverte. Tester échec avant/après chaque étape critique et reprise idempotente.

Un ancien binaire peut être incompatible avec une base migrée. Ne pas promettre un downgrade SQL sans perte après de
nouvelles écritures : refuser proprement le schéma inconnu ou restaurer la sauvegarde appropriée avec une procédure
explicite. Conserver les nouveaux documents si une reprise exige un export intermédiaire. Aucun effacement automatique.

Introduire le nouveau runtime par contexte/feature interne contrôlée pour éviter les doubles traitements. Après
validation, en faire le défaut de Photo puis de Grille/Board. Supprimer le chemin legacy d’un contexte seulement quand
ses tests ont une correspondance et ses utilisateurs un chemin de migration ; ne pas conserver deux pipelines actifs.

## 8. Mesures et critères de performance

| Mesure                                      | Cible produit à ajouter                                   | Condition                                                                    |
| ------------------------------------------- | --------------------------------------------------------- | ---------------------------------------------------------------------------- |
| Touche → bonne image chaude présentée       | p95 ≤ 33 ms ; p99 ≤ 50 ms                                 | App ouverte, cible préparée ; état RAM/GPU annoncé                           |
| Ouverture d’une image locale                | p95 ≤ 250 ms jusqu’à preview utile                        | App ouverte, JPEG/HEIC 12–24 MP sur SSD ; énumération indépendante           |
| Parcours chaud                              | 0 frame vide ; 0 mauvaise identité présentée              | 1 000 changements et inversions ; pas de reset artificiel entre chaque appui |
| Zoom/pan                                    | Budgets existants inchangés, dont entrée < 16 ms à 120 Hz | Matériel et affichage compatibles ; preuve de méthode                        |
| Grille chaude 1 000 éléments                | Budget existant < 500 ms                                  | Décrire cache et première frame utile                                        |
| Bascule Grille ↔ contexte spatial chaud 10k | p95 ≤ 150 ms ; p99 ≤ 200 ms ; max ≤ 250 ms                | Conserver le contrat historique applicable                                   |
| GPU upload                                  | ≤ 2 uploads et ≤ 8 MiB/frame                              | Cumul vignette, photo haute résolution et tuiles                             |
| Résidence                                   | Plateau et budgets existants                              | Inclure tout l’arbre app/WebView/worker et staging                           |

Les nouvelles cibles ne sont pas des résultats obtenus. Les garde-fous historiques restent visibles ; ne pas les
substituer aux objectifs utilisateur. Distinguer cache disque, décodé RAM et prêt GPU. Un benchmark préchargeant toutes
les images ne prouve pas la qualité de l’anticipation pendant un usage normal.

Rapport optimisé : p50/p95/p99/max, échantillons, durée, SHA, arbre propre/sale, identité machine non personnelle,
OS/build, formats, dimensions, état de cache, mémoire, taux d’images vides/périmées et méthode de chronométrage.
Rapports rouges conservés. Mesurer aussi démarrage à froid, disque externe lent, PNG lourds, RAW Browse et cache réduit
dans des scénarios séparés ; aucune promesse universelle de zéro délai.

La soumission d’une frame à wgpu n’est pas la preuve physique du moment où ses pixels apparaissent. Nommer séparément
`inputToSubmit`, `inputToPresentAck` et `inputToPhoton` selon la mesure réellement disponible. Pour le dernier, utiliser
une méthode OS/instrumentée ou une capture externe calibrée ; ne pas rebaptiser un timestamp DOM.

## 9. Discipline d’exécution pour Grok

1. Commencer par F0 puis F1–F4 ; ne pas attaquer la refonte visuelle avant le contrat d’ouverture.
2. Avant chaque lot, annoncer résultat, fichiers probables et test qui prouvera le comportement.
3. Livrer une tranche à la fois, sans migration globale de conventions ni renommage des `atlas-*`.
4. En cas d’erreur, garder l’échec et écrire la cause établie. Ne pas augmenter timeout/budget/retry pour rendre vert.
5. Tests unitaires ciblés puis gates applicables ; E2E navigateur avant handoff/push ; Tauri local pour OS/WebView/IPC.
6. Pour toute modification cache/scheduler/viewport/rendu, rapport optimisé obligatoire, même si l’interface paraît fluide.
7. Ne pas envoyer de messages, publier, pousser, installer un runner hébergé ou changer les associations système sans
   autorisation correspondante. Le travail local demandé est autorisé ; ne pas demander une confirmation pour chaque fichier.
8. Si Windows est indisponible, continuer les parties indépendantes et signaler exactement la porte Windows restante.
9. H1 doit être présenté à Jérôme avant de traiter G/B comme le prochain chantier principal.
10. Mettre à jour la matrice d’état avec preuves ; ne jamais écrire Fait uniquement parce que le code compile.

## 10. Handoff et répartition du travail complexe

La préparation Codex de cette passe est le présent découpage architectural, la cartographie des pièges, les contrats
proposés et la matrice de validation. Aucun refactoring partiel du runtime n’a été introduit : F2, F4 et F5 sont couplés
par l’identité des sources et la durée de vie des leases, et une correction isolée du polling ou de la récursion serait
insuffisante. Grok peut commencer avec un plan cohérent plutôt qu’un moteur à moitié migré.

Le handoff d’implémentation est prêt lorsque les documents sont vérifiés, l’état des tests navigateur de référence est
connu et les limites sont consignées dans le message de transmission. Ce handoff ne signifie pas que le produit est
prêt à être livré. Les portes produit restent H1, H2 et H3 avec les preuves natives/performance exigées.

Demander une revue ciblée à Codex aux frontières F2, F4/F5 et B1 si la migration diverge de ces invariants. Fournir le
diff, un scénario reproductible et le rapport brut concerné ; ne pas transférer tout le travail sans définir le blocage.

## 11. Sources techniques vérifiées

- [Tauri — communication Rust vers frontend](https://v2.tauri.app/develop/calling-frontend/) : Channels et événements
  ont des usages différents ; ce plan garde de toute façon le chemin pixel et rendu dans Rust.
- [Tauri — RunEvent](https://docs.rs/tauri/latest/tauri/enum.RunEvent.html) et
  [Single Instance](https://v2.tauri.app/plugin/single-instance/) : vérifier disponibilité par plateforme et version
  verrouillée avant de brancher ouverture à froid/chaud et arguments d’une autre instance.
- [SQLite R*Tree](https://www.sqlite.org/rtree.html) : index spatial utilisé comme filtre conservateur ; valeurs
  canoniques et tests géométriques précis restent distincts.
- Sources locales : `AGENTS.md`, `docs/performance-budgets.md`, `benchmarks/budgets.json`,
  `benchmarks/report.schema.json`, `scripts/run-local-gates.mjs`, `tests/e2e/README.md`.

Les liens vers `latest` documentent les concepts, pas une autorisation de mettre à jour les dépendances.

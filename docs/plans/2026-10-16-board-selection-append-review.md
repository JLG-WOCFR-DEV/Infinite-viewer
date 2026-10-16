# Ajout complet d'une sélection source à un moodboard

Statut : proposition à revoir avec Astra avant modification de l'historique persistant.
Référence examinée : `bf046af673c8c6849cd8c0627fc16f61e729244f`.
Prérequis corrigé depuis cet examen : `3c793fc73d5d126aa4ae578ad2fd16f92dc36b4d` refuse les versions de catalogue futures.
Ce lot met en œuvre P5/F3–F5 du [plan V1](2026-10-16-v1-execution-sol-6-1.md).

## Résultat attendu

Depuis Photo ou Grille, l'utilisateur ajoute toute sa sélection à un moodboard, y compris les images
hors de la page résidente et les sélections de plusieurs sources. L'ajout crée des occurrences distinctes,
conserve l'ordre de sélection et se défait en une seule action Annuler. Fermer puis rouvrir conserve le
résultat et l'historique. Réessayer après une réponse perdue ne crée aucun doublon. Les originaux ne changent pas.

La qualification doit couvrir 300, 5 001 et 50 000 identités, et le refus atomique d'une sélection dépassant
la capacité du document. La limite du contrat source agrégé est actuellement de 50 000 identités ; ne pas
tronquer une sélection plus grande ni présenter cette limite comme une qualification de performance.

## Constats vérifiés

- [`app.tsx`](../../apps/desktop/src/app.tsx) construit `boardSelection` depuis `stores.assets`, puis exige
  une correspondance complète avec les identités sélectionnées et au plus 256 éléments. Les images hors
  page désactivent donc l'action.
- [`board-document.ts`](../../packages/contracts/src/board-document.ts) et
  [`board-append.rs`](../../crates/catalog-store/src/board-append.rs) limitent `AppendAssets` à 256.
  Le placement et la validation des sources sont déjà natifs.
- [`board-operations.rs`](../../crates/catalog-store/src/board-operations.rs) enregistre une seule transaction,
  une révision et un reçu idempotent. Les snapshots JSON sont bornés à 2 MiB ; l'historique conserve 128 entrées
  et 32 MiB. Les gestes de masse utilisent déjà des tables d'historique spécialisées.
- [`board-node-operations.rs`](../../crates/catalog-store/src/board-node-operations.rs) conserve les nœuds
  retirés avec `present = 0`. Le plafond de 100 000 enregistrements inclut ces nœuds. Le chemin d'insertion
  courant recalcule `MAX(z_order)` pour chaque nœud : le généraliser tel quel créerait un coût évitable.
- [`source_query.rs`](../../crates/catalog-store/src/source_query.rs) résout les identités hors page par lots
  de 5 000, avec révision, filtre et sources faisant autorité. Cette méthode ouvre sa propre transaction et
  ne peut donc pas être appelée telle quelle depuis la transaction d'ajout au board.
- [`source_query/selection.rs`](../../crates/catalog-store/src/source_query/selection.rs) accepte déjà
  50 000 identités. Sa réconciliation peut retirer les absents ; cette sémantique ne convient pas à un ajout
  qui doit réussir entièrement ou échouer entièrement.
- Le contrôle `migrations_are_complete` dans [`lib.rs`](../../crates/catalog-store/src/lib.rs) compte les
  migrations connues, mais ne rejette pas explicitement une version supérieure. Ajouter une ligne de migration
  ne suffisait donc pas à garantir le refus d'un format inconnu. Le garde est corrigé dans `3c793fc` :
  trois régressions passent, ainsi que la sélection de tests de migration, l'ouverture concurrente,
  Clippy strict et rustfmt. Les [preuves](../../artifacts/v1-finalisation/catalog-version-2026-10-16/quality/summary.json)
  vérifient aussi que les octets du catalogue et son mode de journalisation restent intacts après refus.

## Contrat proposé

### 1. Capturer l'intention, sans hydrater la page dans React

Ajouter une commande sémantique `AppendSourceSelection` distincte de `AppendAssets`, qui reste compatible
pour les petits appels existants. L'enveloppe conserve `boardId`, `expectedRevision`, `operationId`.

Le sélecteur décrit soit une requête agrégée (`queryId`, révision, filtre, tri, identités d'affichage), soit
une bibliothèque simple (`rootId`, identités de localisation). Le frontend capture les identités et le contexte
au clic ; un résultat tardif ne recapture pas une autre sélection. Il n'envoie ni chemins, ni dimensions,
ni géométrie. L'état occupé et la possibilité de réessayer utilisent la même enveloppe immuable.

La requête agrégée vérifie sa révision sous la transaction. Le chemin bibliothèque simple vérifie le propriétaire
et la disponibilité de chaque localisation dans le même snapshot ; il ne prétend pas disposer d'une révision
source que le chrome actuel ne possède pas. Une disparition ou une référence étrangère refuse tout le lot.

Les doublons et UUID nuls sont refusés, sans déduplication silencieuse. L'ordre fourni est conservé. Deux appels
avec des identités d'opération différentes peuvent créer deux occurrences de la même image.

### 2. Une transaction native, un seul reçu

Dans une transaction immédiate :

1. Vérifier le reçu de l'enveloppe exacte avant de résoudre les sources. Un reçu retenu reste consultable même
   si la source ou la sélection n'est plus disponible ; il n'exécute aucune mutation.
2. Vérifier la révision du board, sa capacité restante et le contexte source.
3. Résoudre toute la sélection en Rust/SQLite. Réutiliser les règles de représentation canonique des requêtes
   agrégées, avec un helper interne acceptant la transaction ; éviter les transactions imbriquées et les dix
   reconstructions du même ordre global pour une sélection de 50 000.
4. Générer les UUID d'occurrence côté natif, préparer le placement et l'ordre Z en une seule passe. Une seule
   lecture du bas du document et du maximum Z suffit. Les sources restent validées sous le verrou d'écriture.
5. Insérer les nœuds et les références de source, leur historique, la nouvelle révision et le reçu, puis commit.

L'identifiant d'opération et le hash de la requête assurent l'idempotence durable ; des UUID aléatoires générés
dans la transaction conviennent si le reçu est testé avant toute nouvelle génération. Une transaction annulée
peut en générer de nouveaux, puisqu'aucun nœud de la tentative annulée n'est visible.

### 3. Historique de présence spécialisé — option proposée

Ajouter une table privée liée à `(board_id, sequence)` contenant les identités créées et leurs valeurs de
présence avant/après, avec un compteur correspondant dans `board_history`. Comme pour les historiques de
géométrie, le payload JSON principal reste borné ; aucune hausse des plafonds de commande ou de rétention
n'est nécessaire. Compter explicitement les octets retenus par ces lignes dans le budget de 32 MiB.

Annuler met uniquement ces nouveaux nœuds en absence ; Rétablir remet les mêmes nœuds en présence. Leurs
données de composition et leurs références restent dans les tombstones. Les opérations ultérieures sont
annulées avant de revenir à cet ajout ; leurs inverses doivent avoir restauré la géométrie, les groupes et les
verrous attendus. Une source supprimée reste nullable et ne doit jamais être recréée par l'historique.

Les triggers spatiaux participent à la même transaction. Refuser des lignes étrangères, des compteurs
incohérents ou un mélange non prévu des formats d'historique. La suppression d'une branche Redo ou la rétention
supprime ses lignes spécialisées par cascade, sans supprimer les nœuds encore nécessaires au document.

Cette option demande une migration explicite et des tests de compatibilité. Un simple champ JSON facultatif
serait plus court à ajouter, mais un lecteur ancien pourrait l'ignorer et déclarer Annuler réussi sans retirer
les nœuds. Cette alternative n'est donc pas proposée sans protocole de version équivalent.

### 4. Frontière frontend et retour utilisateur

Effect décode les entrées et les réponses et lie chaque résultat au document et à l'opération demandés.
L'action utilise le nombre total d'identités sélectionnées, pas `stores.assets.length`. L'affichage occupé
couvre résolution et commit. Une erreur définitive de capacité, de source ou de révision explique le refus ;
une réponse incertaine garde l'enveloppe pour Réessayer. Le retour à la bibliothèque conserve la sélection.

Les interactions et thèmes existants restent applicables. La caméra, le placement, le picking et les textures
restent natifs ; ce changement n'ajoute pas de flux de caméra, de pixels ou de tableaux de rectangles au chrome.

## Questions précises pour Astra

1. L'historique de présence utilisant les tombstones est-il suffisant pour les chaînes ajout → transformation
   → groupe/verrou → retrait → Undo/Redo, ainsi que pour la disparition des sources et la rétention ? Identifier
   les invariants manquants et produire un contre-exemple si cette représentation est insuffisante.
2. Où placer la résolution des identités pour réutiliser les règles des requêtes agrégées sans créer de snapshot
   incohérent, de réconciliation partielle ou de transaction imbriquée ?
3. Quel protocole minimal protège le format persistant contre un lecteur incompatible, sachant que le code
   antérieur à `3c793fc` accepte les migrations futures ? Ces anciens binaires ne sont pas rétroactivement corrigés.
4. Vérifier le contrat de reçu avant résolution, les erreurs définitives/incertaines, la limite des 100 000
   enregistrements et le budget de rétention. Recommander une autre représentation si nécessaire, avec preuve testable.

La revue doit rendre une décision et ses conditions de validation, pas modifier le dépôt. Sol implémente ensuite
le contrat retenu. La proposition ne change pas le périmètre V1 et ne ferme aucune anomalie actuelle.

## Tests requis avant livraison

| Niveau      | Preuve attendue                                                                                                                                              |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Catalogue   | 300, 5 001 et 50 000 identités, dont hors page et plusieurs sources ; ordre complet, occurrences distinctes, un seul historique.                             |
| Atomicité   | Dernier élément invalide, capacité dépassée et erreur injectée après des insertions : aucun nœud, historique, index, révision ou reçu partiel.               |
| Idempotence | Réponse perdue après commit, même enveloppe puis nouvelle sélection avec même UUID : aucun doublon, rejet de l'enveloppe modifiée.                           |
| Historique  | Undo/Redo après fermeture, source retirée, transformations et groupes ; identité et géométrie exactes ; autres nœuds inchangés.                              |
| Rétention   | Branche Redo abandonnée et limite d'octets : lignes spécialisées cohérentes, aucun reçu rejoué comme nouvelle mutation.                                      |
| Migration   | Ancien catalogue et ancien historique conservés ; version future refusée avant modification ; corruption signalée.                                           |
| Frontend    | Capture immuable, sélection hors page, changement de source pendant l'attente, erreur définitive, retry après réponse perdue, réponses étrangères rejetées.  |
| E2E         | Créer → sélectionner au-delà de la page → ajouter → annuler/rétablir → quitter/rouvrir en navigateur et Tauri macOS.                                         |
| Performance | JSON optimisé avec p50/p95/p99/max/count/durée/SHA/machine, phases résolution/placement/écriture/historique/commit séparées ; aucun budget existant modifié. |

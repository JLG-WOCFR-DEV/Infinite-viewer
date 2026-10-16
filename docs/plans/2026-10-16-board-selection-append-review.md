# Ajout complet d'une sélection source à un moodboard

Statut : contrat revu en lecture seule par Astra xhigh le 16 octobre 2026 ; implémentation en cours.
Le [socle d’historique et la migration 27](../../artifacts/v1-finalisation/board-source-append-2026-10-16/presence-checkpoint.json)
sont enregistrés dans `2a7b7f4`. La résolution complète et la commande native passent maintenant
[leurs régressions catalogue](../../artifacts/v1-finalisation/board-source-append-2026-10-16/append-quality-final/summary.json).
La commande native est enregistrée dans `0a109db` ; le frontend dans `974b6cf`, avec montage navigateur
corrigé dans `f13b5ad`. Les [96 cas navigateur](../../artifacts/v1-finalisation/board-source-append-2026-10-16/append-browser-final/summary.json)
passent, ainsi que les [contrôles frontend](../../artifacts/v1-finalisation/board-source-append-2026-10-16/frontend-quality-browser-fixture/summary.json)
et la [frontière native](../../artifacts/v1-finalisation/board-source-append-2026-10-16/desktop-boundary-final/summary.json).
Les E2E Tauri de ce parcours et ses mesures optimisées restent à réaliser.
Référence revue : `2c4f39003bc8a20ebba15fc6f21d47ae9cc1e439`.
La [revue et ses contre-exemples](../../artifacts/v1-finalisation/board-append-review-2026-10-16/astra-review.json)
retiennent un historique JSON de présence, avec les limites de compatibilité et de reçu précisées ci-dessous.
Prérequis : `3c793fc73d5d126aa4ae578ad2fd16f92dc36b4d` refuse les versions de catalogue futures.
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

## Contrat retenu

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

Un reçu retenu confirme le résultat de l'enveloppe exacte. Les reçus sont bornés à 512 opérations :
après expiration, la révision initiale devenue obsolète empêche un nouvel ajout, mais ne prouve pas que
la première tentative a échoué. Une réponse perdue peut alors rester non confirmée. Ne jamais remplacer
automatiquement l'identifiant d'opération ni actualiser sa révision pour contourner ce conflit.
Des UUID d'occurrence aléatoires générés dans la transaction conviennent si le reçu est testé avant leur
génération. Une transaction annulée peut en générer de nouveaux, puisqu'aucun de ses nœuds n'est visible.

### 3. Variante JSON de présence retenue

Conserver `board_history` et ses budgets, sans nouvelle table d'historique. Les deux snapshots sont des
variantes exclusives du format courant :

```json
{ "kind": "presence-v1", "present": false, "ids": ["UUID canonique du nœud"] }
```

Le snapshot après utilise les mêmes identités et `present: true`. Avec 50 000 UUID canoniques, chaque JSON
compact occupe environ 1 950 060 octets, sous le plafond existant de 2 MiB. Vérifier la taille sérialisée
réelle dans les tests ; `byte_count` compte les deux payloads réels dans les 32 MiB, avec au plus 128 entrées.

Annuler met uniquement les nouveaux nœuds en absence ; Rétablir remet les mêmes nœuds en présence. Leurs
propriétés de composition et références restent dans les enregistrements absents. Les opérations ultérieures
s'annulent d'abord et doivent restaurer géométrie, groupes, ordre Z et verrous. Une référence source devenue
nulle reste nulle ; l'historique ne recrée jamais une source supprimée.

Le replay valide le format exclusif, les UUID uniques et non nuls, l'appartenance au document, la présence
attendue et le nombre exact de lignes affectées. Les triggers spatiaux participent à la même transaction.
Un payload incohérent ou mélangeant les formats est refusé avant modification du curseur et de la révision.

**Aucune collecte des nœuds absents dans ce lot.** Retirer une entrée d'ajout ne suffit pas à prouver que
son nœud est inutile : ajout → retrait → rétention de l'ajout → Annuler le retrait exige encore ce nœud.
Supprimer une branche Redo ou un préfixe d'historique conserve donc tous les enregistrements de nœuds.
Le plafond de 100 000 compte les enregistrements présents et absents, une fois chacun. Deux ajouts de
50 000 suivis d'Annuler peuvent remplir un document visuellement vide ; le message doit expliquer la
capacité du document, sans l'assimiler au nombre d'images visibles.

Ajouter la migration 27 : les lecteurs du schéma 26 corrigés par `3c793fc` refusent ce schéma inconnu. Les binaires de
développement antérieurs acceptaient les migrations futures ; ils ne sont pas corrigés rétroactivement.
Pour eux, le payload de présence **omet le champ legacy obligatoire `nodes`**, afin que son décodage
échoue au lieu d'annoncer un Annuler sans effet. Un champ facultatif ajouté à un snapshot legacy vide
ne suffit pas. Déclarer ces anciens binaires incompatibles sans prétendre qu'ils refusent l'ouverture.
Aucune V1 n'ayant été distribuée, ce lot n'ajoute pas de mécanisme de retour vers ces versions de développement.

### 4. Frontière frontend et retour utilisateur

Effect décode les entrées et les réponses et lie chaque résultat au document et à l'opération demandés.
L'action utilise le nombre total d'identités sélectionnées, pas `stores.assets.length`. L'affichage occupé
couvre résolution et commit. Un refus certain avant commit (capacité, source ou révision lors de la première
tentative) explique l'échec. Une erreur de transport, de décodage ou de rafraîchissement après commit garde
l'enveloppe pour Réessayer. Si un reçu expiré empêche de confirmer une tentative antérieure incertaine,
afficher explicitement cette incertitude ; le conflit de révision ne prouve pas son échec. La même enveloppe
reste attachée à ce résultat, sans nouvelle opération automatique. Le retour à la bibliothèque conserve la sélection.

Les interactions et thèmes existants restent applicables. La caméra, le placement, le picking et les textures
restent natifs ; ce changement n'ajoute pas de flux de caméra, de pixels ou de tableaux de rectangles au chrome.

## Questions soumises à Astra et décision

1. L'historique de présence utilisant les tombstones est-il suffisant pour les chaînes ajout → transformation
   → groupe/verrou → retrait → Undo/Redo, ainsi que pour la disparition des sources et la rétention ? Identifier
   les invariants manquants et produire un contre-exemple si cette représentation est insuffisante.
2. Où placer la résolution des identités pour réutiliser les règles des requêtes agrégées sans créer de snapshot
   incohérent, de réconciliation partielle ou de transaction imbriquée ?
3. Quel protocole minimal protège le format persistant contre un lecteur incompatible, sachant que le code
   antérieur à `3c793fc` accepte les migrations futures ? Ces anciens binaires ne sont pas rétroactivement corrigés.
4. Vérifier le contrat de reçu avant résolution, les erreurs définitives/incertaines, la limite des 100 000
   enregistrements et le budget de rétention. Recommander une autre représentation si nécessaire, avec preuve testable.

La revue en lecture seule est terminée : présence viable, JSON typé préféré à une table supplémentaire,
compatibilité legacy et expiration des reçus corrigées dans ce contrat. La résolution réutilise
`source_query_items` dans la même transaction immédiate : priorité des localisations sur les chemins,
sources autorisées, profondeur et filtres. Elle respecte les identités ordonnées fournies, refuse toute
résolution partielle et évite le classement global `layout_index`, inutile au placement du board.
Sol réalise l'implémentation et les preuves. Cette décision ne livre pas la fonctionnalité et ne ferme
aucune anomalie existante.

## Tests requis avant livraison

| Niveau      | Preuve attendue                                                                                                                                                                                                    |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Catalogue   | 300, 5 001 et 50 000 identités, dont hors page et plusieurs sources ; ordre complet, occurrences distinctes, un seul historique.                                                                                   |
| Atomicité   | Dernier élément invalide, capacité dépassée et erreur injectée après des insertions : aucun nœud, historique, index, révision ou reçu partiel.                                                                     |
| Idempotence | Réponse perdue après commit, reçu conservé puis expiré après 512 opérations : aucun doublon ni nouvelle identité automatique, résultat expiré explicitement non confirmé ; enveloppe modifiée rejetée.             |
| Historique  | Undo/Redo après fermeture, source retirée, transformations et groupes ; identité et géométrie exactes ; autres nœuds inchangés.                                                                                    |
| Rétention   | Branche Redo abandonnée et limite d'octets ; ajout → retrait → rétention → Undo ; tombstones conservés et comptés dans la capacité, aucun reçu rejoué comme nouvelle mutation.                                     |
| Migration   | Ancien catalogue/historique conservés ; lecteur du schéma 26 corrigé refuse 27 ; ancien replay reproduit le faux Undo puis refuse presence-v1 sans modifier nœud, curseur, révision ni reçu ; corruption signalée. |
| Frontend    | Capture immuable, sélection hors page, changement de source pendant l'attente, erreur définitive, retry après réponse perdue, réponses étrangères rejetées.                                                        |
| E2E         | Créer → sélectionner au-delà de la page → ajouter → annuler/rétablir → quitter/rouvrir en navigateur et Tauri macOS.                                                                                               |
| Performance | JSON optimisé avec p50/p95/p99/max/count/durée/SHA/machine, phases résolution/placement/écriture/historique/commit séparées ; aucun budget existant modifié.                                                       |

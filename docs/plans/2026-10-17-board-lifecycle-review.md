# Fermeture et reprise des Moodboards — contrat proposé pour revue

17 octobre 2026. État inspecté : `dc2b751` ; tests de catalogue ajoutés séparément, sans modification du
produit. **Ce document décrit une proposition, pas une fonctionnalité livrée.** Il couvre le lot P5 du
[plan V1](2026-10-16-v1-execution-sol-6-1.md). La V1 conserve Photo, Grille et Moodboards.

## Question à trancher

Valider le propriétaire natif de la fermeture et la persistance minimale qui permettent de fermer,
quitter, puis rouvrir un document sans perdre une opération acceptée, sa caméra ou sa sélection durable.
Définir explicitement le point de reprise après arrêt forcé. Examiner les courses et les interblocages
avant d'introduire la migration et les gestionnaires Tauri.

La revue proposée est en lecture seule. Elle doit rendre des corrections localisées, une décision sur
les invariants ci-dessous et les scénarios nécessaires. Elle ne vaut ni autorisation de publication,
ni qualification native, ni validation du DMG.

## État constaté

- `viewport-board.rs::save_bookmark` capture la caméra dans le host Rust, ouvre le catalogue, vérifie
  la révision et exécute `SaveCamera` si elle a changé. Il génère actuellement un nouvel identifiant
  d'opération à chaque appel. Il acquitte ensuite la révision dans le host.
- `viewport_board_leave` sérialise la sortie explicite avec `scene_requested_board`, avance la génération,
  sauvegarde et retire la scène. `viewport_set_scene` sauvegarde aussi lors des transitions de document.
- `SaveCamera` est transactionnel avec sa révision et son reçu. Il ne crée aucune entrée Annuler,
  ne supprime pas Rétablir et n'est pas annulé par l'historique des nœuds.
- `lib.rs` n'installe aucun traitement de `WindowEvent::CloseRequested` ou `RunEvent::ExitRequested`.
  Le menu macOS emploie le Quitter prédéfini de Tauri. Le helper E2E de sortie appelle `app.exit(0)`.
- `useBoardDocuments` recharge la liste ; `BoardDocumentWorkspace` initialise `active` à `null`.
  Le chrome ne restaure pas automatiquement de document. Le host conserve les sélections uniquement
  dans sa mémoire. La caméra n'est pas sauvegardée à chaque mouvement.
- La reprise des requêtes sources est stockée dans `localStorage`, validée par Effect, et donne priorité
  à une image autonome. Elle doit être coordonnée avec une reprise Moodboard : deux restaurations
  concurrentes ne doivent pas décider indépendamment de la vue active.
- Les opérations de document sont admises dans `library_board_apply` avant leur tâche bloquante.
  Les gestes possèdent une autre sérialisation, un reçu retenu et un état de résultat incertain.
  Un verrou autour du seul `save_bookmark` ne couvre donc pas tous les auteurs.

Les références sont relatives au dépôt :
[`viewport-board.rs`](../../apps/desktop/src-tauri/src/viewport-board.rs),
[`board-commands.rs`](../../apps/desktop/src-tauri/src/board-commands.rs),
[`viewport-board-gesture.rs`](../../apps/desktop/src-tauri/src/viewport-board-gesture.rs),
[`lib.rs`](../../apps/desktop/src-tauri/src/lib.rs),
[`board-operations.rs`](../../crates/catalog-store/src/board-operations.rs),
[`reprise des sources`](../../apps/desktop/src/hooks/use-source-query-resume.ts).

## 1. Fermeture normale : admission et drainage natifs

Introduire un coordinateur natif pour la fenêtre principale : Ouvert → Fermeture demandée → Drainage
→ Sauvegarde → Prêt à fermer. Un échec revient à une fenêtre utilisable avec une erreur et une action
Réessayer. Le chrome n'est pas responsable de la durabilité.

1. Dans le callback synchrone Tauri, empêcher la fermeture avant de lancer l'attente asynchrone.
   Coalescer les demandes répétées ; conserver la destination « fermer la fenêtre » ou « quitter ».
   Traiter aussi Quitter : ce chemin ne doit pas dépendre de l'émission d'une fermeture de fenêtre.
2. Fermer l'admission des nouvelles intentions du document : mutation, Undo/Redo, sélection, geste,
   navigation de scène, caméra et cadrage. Toute commande déjà admise possède une garde dont la durée
   couvre sa tâche bloquante et son acquittement natif, même si le demandeur IPC disparaît.
3. Attendre les tâches admises sans bloquer le thread UI. Le coordinateur ne conserve aucun verrou
   de host ou de scène pendant cette attente. Les lecteurs et mises à jour asynchrones antérieurs
   doivent être drainés ou invalidés pour ne pas réinstaller une scène après la barrière.
4. Arrêter les animations de caméra et annuler uniquement les aperçus non validés. Un geste dont le
   commit est accepté ou incertain est réconcilié via son identité et son reçu ; il n'est pas traité
   comme un simple aperçu annulable. Les prévisualisations non validées ne deviennent pas des edits.
5. Capturer caméra, document, révision et sélection dans le propriétaire Rust après drainage. Conserver
   la même enveloppe de sauvegarde et le même identifiant d'opération si la réponse est perdue.
   Une caméra identique ne doit pas produire une nouvelle révision de document.
6. Persister, puis publier l'acquittement. Si la fermeture échoue après commit, la fenêtre conservée
   doit lire la révision courante, sans conserver des commandes de chrome devenues obsolètes.
7. Passer à Prêt à fermer seulement lorsque toutes les écritures nécessaires sont confirmées. Consommer
   une autorisation native de fermeture pour éviter la boucle CloseRequested → sauvegarde → close.
   Ne pas rouvrir l'admission entre la vérification finale et la destruction effective.

L'ordre des verrous doit être écrit et testé. Les chemins existants qui prennent
`board_selection_actions`, `board_pending_gesture`, `scene_requested_board` et `host` ne doivent pas
prendre le nouveau coordinateur en ordre inverse. La fermeture d'une application sans document doit
rester possible ; les opérations sources/renommage/corbeille déjà acceptées conservent leur contrat
de journal et ne doivent pas être interrompues par un nouveau chemin de sortie précipité.

Sur Tauri verrouillé 2.11.5, `Window::close` émet CloseRequested ; `AppHandle::exit` émet ExitRequested.
L'API `prevent_exit` ne protège pas `restart`. Un futur redémarrage doit passer par la même préparation
avant d'appeler `restart`, et non compter sur son veto. Ces faits ont été vérifiés dans le code installé.
L'arrêt forcé n'exécute pas ces callbacks ; il relève du contrat suivant.

## 2. Reprise après arrêt forcé : proposition de persistance à examiner

**Proposition privilégiée :** une entrée de session native versionnée dans SQLite, distincte de
l'historique Annuler/Rétablir. Elle porte une génération monotone et une destination de premier plan
(`none`, `board` ou `sources`). Pour `board` : identité du document, jeton de sélection validé et
identité active éventuelle. La caméra canonique reste dans `boards` ; ne pas dupliquer sa valeur.
La destination `sources` renvoie au mécanisme existant ; ses données ne sont pas migrées aveuglément.

- Persister après l'installation réussie d'un document, après une sélection sémantique terminée,
  au terme d'un déplacement/cadrage de caméra, lors du départ et de la fermeture. Jamais par frame
  et jamais en envoyant la caméra depuis React. Grouper les intentions encore en attente en conservant
  leur ordre ; une écriture retardée ne remplace pas une destination plus récente.
- Caméra et entrée de session doivent provenir du même instant logique. Si les deux changent, les écrire
  dans une transaction catalogue commune. Une opération de contenu admise ensuite doit être ordonnée
  avant ou après ce checkpoint, sans lui donner une fausse révision.
- Le crash restaure le dernier checkpoint **confirmé**. Un mouvement encore en cours peut revenir à
  la caméra précédente. Les mutations de contenu déjà committées restent présentes à leur révision
  actuelle ; ne jamais rejouer une copie du document ni forcer sa révision à celle de la session.
- Le jeton de sélection reste borné par les limites canoniques. Recalculer compteur et bornes contre
  la révision actuelle ; filtrer les identités devenues invalides selon les règles existantes.
  Préserver la sémantique des tombstones pour Undo, sans rendre sélectionnables des objets supprimés.
- Une sortie explicite vers les sources ou l'accueil retire l'intention de reprise du board. Une
  simple perte de focus de fenêtre ne la retire pas. Une nouvelle ouverture utilisateur a toujours
  priorité sur une réponse tardive de restauration.
- Au démarrage : intention explicite de fichier/dossier > intention utilisateur reçue après démarrage
  > destination durable. Un seul arbitre choisit la reprise, avant de lancer les restaurations sources
  > ou Moodboard. Un ancien signet sources seul conserve le comportement actuel lors de la migration.
- Document supprimé, session inconnue ou métadonnées invalides : accueil utilisable et erreur bornée
  si utile ; aucun blocage du lancement. Une indisponibilité temporaire ne doit pas effacer le signet
  avant une action explicite. Une source absente laisse ses occurrences manquantes dans le document.
- Aucun chemin de bibliothèque, octet d'image ou secret dans cette session. Les textes de notes,
  géométries et ressources restent dans les propriétaires existants.

**Alternatives à examiner :** conserver seulement l'identité active dans le stockage WebView est plus
petit mais ne permet pas d'atomicité avec caméra/sélection ; enregistrer uniquement à la fermeture ne
couvre pas l'arrêt forcé. Une reprise volontaire par bouton peut servir de garde transitoire en cas
d'erreur, sans être présentée comme l'autorestauration finale demandée.

## 3. Preuves requises et ordre de réalisation

| Étape                    | Preuve exigée                                                                                                                                                                                                         |
| ------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Socle catalogue existant | Arrêt réel avant commit, après reçu non committé, après commit sans réponse ; reprise idempotente, caméra exacte, redo préservé et intégrité. Quatre nouveaux tests préparés dans ce lot.                             |
| Coordinateur             | Fermetures répétées, écriture déjà admise, commande refusée après barrière, annulation d'aperçu, résultat incertain, panne de sauvegarde et panne de fermeture ; tests déterministes avec barrières explicites.       |
| Nouveau checkpoint       | Migration, génération obsolète, atomicité session/caméra, sélection globale/explicite, corruption, document retiré et restauration à la révision courante ; arrêt réel avant/après chaque frontière transactionnelle. |
| Chrome                   | Erreur visible, retry sans doublon, commandes suspendues puis réactivées, priorité de l'intention utilisateur et concurrence avec reprise sources ; tests unitaires et E2E navigateur.                                |
| macOS natif              | Croix de fenêtre et Quitter dans deux processus distincts ; caméra éloignée, sélection au-delà de 1 024 résidents, redo en attente, geste/écriture en cours, panne I/O puis retry, arrêt forcé et réouverture.        |
| Performance              | Optimisé, avant/après sur mêmes corpus, p50/p95/p99/max/n/durée/SHA/machine ; isoler fin de geste, coût du checkpoint et fermeture. Aucune écriture par frame, aucun budget relâché.                                  |
| Non-régression           | Sources/Photo, renommage/corbeille interrompus, focus, tous gates locaux ; Windows seulement sur machine Windows.                                                                                                     |

La première livraison peut implémenter la fermeture normale sans changer le schéma, puis ajouter la
session durable après revue de la migration. Elle doit cependant installer la barrière d'admission
complète, pas seulement un callback de sauvegarde. Ni les tests SQLite ni une fermeture déclenchée
par commande IPC ne remplacent la recette des événements système.

## Décisions attendues de la revue Astra

1. Le coordinateur et son périmètre d'admission sont-ils suffisants pour éviter perte, interblocage et
   réinstallation tardive ? Identifier les producteurs à inclure, avec références aux fichiers.
2. Valider ou corriger la session SQLite proposée, son atomicité avec `SaveCamera`, la cohabitation du
   signet sources et la stratégie de migration sans modifier la sémantique de l'historique.
3. Définir le traitement d'un reçu expiré ou d'un geste au résultat incertain pendant Quitter, ainsi
   que l'état visible permettant de réessayer sans nouveau commit involontaire.
4. Confirmer les points de checkpoint de caméra/sélection et la garantie exacte après crash ; signaler
   les scénarios manquants avant la première modification du code de production.

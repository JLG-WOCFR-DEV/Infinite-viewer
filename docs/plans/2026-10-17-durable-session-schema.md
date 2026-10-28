# Session durable — proposition de schéma 28

Proposition complémentaire au [contrat de cycle de vie](2026-10-17-board-lifecycle-review.md).
Le propriétaire exclusif du catalogue est déjà acquis avant migration. Cette proposition définit
le socle Rust/SQLite ; la migration ne déclenche aucun appel automatique du runtime.

## Stockage et génération

- Table singleton `viewer_session_clock`, compteur entier positif ou nul, initialement zéro.
  Réserver une génération est une petite transaction `IMMEDIATE` qui incrémente ce compteur.
  Une réservation perdue laisse un trou. Elle ne crée ni ne remplace la destination durable.
  La prochaine admission après redémarrage réserve une génération supérieure à toutes les anciennes.
- Table singleton `viewer_session`, absente au sens logique tant que sa ligne n'existe pas.
  Colonnes : format, génération, destination JSON bornée à 4 Mio, SHA-256 de l'enveloppe originale,
  révision documentaire acquittée éventuelle. La destination est `none`, `sources` ou
  `board { id, selection, active }`. Ni caméra dupliquée, ni chemin, ni contenu de note.
- La comparaison porte sur la dernière génération **committée** : une réservation plus récente
  non committée ne rend pas invalide un checkpoint antérieur. Le propriétaire natif doit toujours
  ordonner ses admissions et conserver l'enveloppe immuable (une écriture + un prochain état coalescé).
  Une génération inférieure à la génération committée refuse toute écriture, caméra comprise.
  Une génération non réservée est refusée. Même génération et empreinte : reçu idempotent ; même
  génération et autre empreinte : conflit. Une génération dépassée ne prouve pas si elle a jadis
  été committée ; aucun retry ne crée une nouvelle identité automatiquement.

## Transaction

L'enveloppe comprend génération, destination, et, pour un board, révision attendue, caméra native
et mode caméra immuable. La date logique fait également partie de l'enveloppe. La transaction
`IMMEDIATE` vérifie génération, reçu puis révision. Elle valide strictement le prédicat et l'actif
sur le document complet, puis écrit caméra, session et reçu dans le même commit.

- `Document` conserve le comportement initial : une caméra différente avance la révision et
  `updated_at`. Le reçu peut émettre la preuve de transition caméra de `SaveCamera`, seulement à la
  révision courante. Un replay après une mutation de contenu ne peut pas produire cette preuve.
- `View` change la caméra sans avancer la révision de contenu ni `updated_at`, et n'émet aucune
  preuve de transition. Une commande de contenu préparée à la révision capturée reste donc valide.
  La validation de révision attendue reste stricte pour une nouvelle écriture ; un changement de
  contenu concurrent n'est pas rebasé. Plusieurs sauvegardes à la même révision sont ordonnées par
  la génération de session.

Le mode appartient au hash de requête. `Document` est omis de l'encodage pour conserver exactement
les octets des anciennes enveloppes ; `View` encode `camera_mode: "view"`. Le schéma reste 28 et le
format de session 1 : le hash durable est opaque, et la caméra courante est relue depuis le document.
Aucun historique ni reçu de commande n'est évincé dans l'un ou l'autre mode.

`none` et `sources` ne changent aucune caméra. Le départ du board précédent reste drainé et sauvegardé
avant installation du suivant. Une installation non engagée ne publie pas sa destination ; après
engagement natif, son checkpoint reste dû malgré une erreur ultérieure (contrat de cycle de vie, §16).
Le registre natif et l'activation durable d'un board sont raccordés. Les destinations Sources/None
explicites depuis le runtime, l'arbitre global et les déclenchements automatiques restent à intégrer.

## Lecture et normalisation

La lecture capture session, document courant et sélection dans une même transaction de lecture.
Elle distingue absence héritée, destination explicite, format inconnu, données corrompues et document
absent/supprimé. Une erreur SQLite reste une erreur : aucune suppression de ligne en récupération.
La lecture ne rembobine jamais la révision de contenu.

Une API de restauration distincte conserve `all` et les exceptions qui appartiennent encore au board,
y compris les tombstones et les descendants cachés. Elle retire les identités inconnues/étrangères,
recalcule compteur et bornes à la révision courante et retire l'actif s'il n'est plus présent, visible
et sélectionné. Elle n'affaiblit pas les commandes normales, qui continuent de refuser ces identités.
Pas de dépendance aux 1 024 résidents du renderer.

## Vérification avant activation

Migration depuis 27 (avec/sans FTS), absence préservée, refus des futurs schémas, générations après
redémarrage et réservations concurrentes ; ancienne génération sans effet ; replay identique et
conflit ; caméra identique sans nouvelle révision ; redo et reçus de contenu intacts ; corruption et
format inconnu sans effacement ; suppression de document ; sélection explicite/globale, tombstones,
groupes repliés, actif invalide et 100 000 occurrences ; révision courante après edits.
Arrêt réel d'un sous-processus avant commit, entre caméra et session, avant commit après session,
après commit sans réponse. Mesure optimisée séparée du coût de transaction/restauration ; pas de
qualification des délais d'inactivité caméra ni de fermeture système par ces seuls tests.

## Décision Astra et précisions retenues

Revue complémentaire du 17 octobre, `gpt-6-astra` xhigh, en lecture seule sur `51bc6d1`, dans
l'autorisation du contrat de cycle de vie. **GO pour le socle, sans activation automatique.**

- Compteur `[0, i64::MAX]`, checkpoint `[1, compteur]`, incrément vérifié. Compteur absent ou session
  au-delà du compteur : corruption, sans réparation automatique. Seule la migration initialise le compteur.
- Après les contrôles structurels, un replay exact retourne le reçu avant toute validation de sélection
  ou de révision attendue dépendant du document actuel. Suppression de l'actif, repli du groupe ou
  suppression du document ne détruisent pas la preuve du commit connu. Le reçu distingue révision
  committée et révision courante éventuelle ; une caméra inchangée ne donne pas de preuve de transition.
- La réservation ne lie pas l'enveloppe avant commit : cette obligation appartient au registre natif.
  Le résultat d'une génération dépassée demeure inconnu ; aucun nouveau retry automatique.
- Tables `STRICT`, singleton contraint, hash 32 octets, longueur en octets, révisions non négatives.
  Un checksum séparé couvre les champs persistés ; le hash de requête ne se recalcule jamais à partir
  de la caméra courante ou de la sélection normalisée. Format inconnu/corruption refusent l'écriture
  automatique ; un futur reset explicite devra avoir son propre contrat.
- La nouvelle transaction n'appelle pas `apply_board_operation(SaveCamera)` et n'élague aucun reçu.
  Normalisation dans la transaction de lecture existante, sans écriture ; UUID nuls et surdimensionnement
  refusés avant filtrage. `all=true` inclut les nouveaux nœuds visibles ajoutés après le checkpoint.
- Ajouter les tests : réservations dans les deux ordres, crash après réservation seule, compteur
  absent/épuisé, replay après suppression/repli, caméra identique/sélection différente, plus de
  512 checkpoints sans éviction des 512 reçus de contenu, lecture répétée sans écriture.

## Réalisation du socle

Implémenté par `87ca895`, avec [tests, arrêts réels et mesures](../../artifacts/v1-finalisation/durable-session-2026-10-17/checkpoint.json).
La migration n'active aucun appel automatique. Les 22 nouveaux tests et les contrôles globaux passent.
La sélection explicite de 100k coûte encore p95 251,87 ms pour le checkpoint avec réservation et
127,55 ms pour la lecture/restauration ; ce coût demeure ouvert avant activation native.
Le [raccordement restant](../../artifacts/v1-finalisation/durable-session-2026-10-17/next-runtime-notes.md)
couvre enveloppes natives, fin de mouvement, coalescence et arbitre des intentions.

Le mode `View` est implémenté par `1057c04` dans le catalogue et le registre natif. Les chemins runtime
d'activation, de départ et de sauvegarde existants restent en mode `Document` ; aucun déclenchement
automatique nouveau n'est activé. [Contrat, revue et qualification du mode](2026-10-17-board-lifecycle-review.md#17-checkpoint-de-vue-sans-nouvelle-révision--18-octobre).

Le lot `910b2de` ajoute la réservation native avant capture, l'attente bornée des commandes et la
reprise explicite du propriétaire bloquant, sans changer le schéma ou le format persistant.
[Contrat et qualification](2026-10-17-board-lifecycle-review.md#18-réservation-attente-et-reprise-exacte--18-octobre). Le runtime automatique
et la restauration globale restent à intégrer.

Le lot `aec81bb` transporte maintenant l'UUID d'installation et la séquence capturée dans le Draft
natif. L'acquittement après commit/publication ne nettoie que cette capture, y compris en reprise et
au départ. Ces métadonnées ne sont jamais ajoutées au hash, au format de session ou au schéma SQLite.
[Suivi et preuves locales](2026-10-17-board-lifecycle-review.md#19-suivi-natif-des-modifications--18-octobre).
Le déclenchement automatique, son statut autonome et la restauration globale restent à intégrer.

Le lot `0cfd75c` ajoute le journal natif borné des résultats, indépendant de SQLite et des hashes.
Un rejet ne disparaît ni sur succès de contenu ni sur une capture plus ancienne ; un remplacement
possédé sous Departure ne le retire qu'après confirmation de la destination suivante, distinctement
d'une sauvegarde de l'ancienne capture. [Contrat et preuves](2026-10-17-board-lifecycle-review.md#20-journal-natif-des-checkpoints--18-octobre).
Le déclenchement automatique, la récupération visible et la restauration globale restent ouverts.

Le lot `a9386d1` prépare le producteur natif unique et retient séparément les échecs de préparation.
Son intention est scalaire ; il réserve avant la capture et ne reprend jamais automatiquement un
propriétaire incertain. L'identité d'installation reste disponible même sans séquence capturable.
Ce lot ne modifie ni schéma ni hash persistant. [Contrat et preuves](2026-10-17-board-lifecycle-review.md#21-producteur-automatique-préparé-politique-désactivée--18-octobre).
La politique automatique reste `None` jusqu'à mesure et qualification natives ; événements/UI de
statut, récupération explicite et restauration intégrée restent ouverts.

Le lot `97bcd01` ajoute Retry/Recover natif, coalescence avant admission et obligation de récupération
engagée avant installation de la sélection normalisée. recovery_of reste une métadonnée native ;
aucun format ni hash persistant ne change. [Contrat et preuves](2026-10-17-board-lifecycle-review.md#22-récupération-native-autonome--18-octobre).
Le statut visible, sa resynchronisation à révision égale et la qualification Tauri restent à faire.

Le lot `4828f60` ajoute le statut sémantique natif et son séquenceur partagé entre lecture et
événement. Il ne modifie ni schéma durable ni hash persistant. Le statut associe journal et dirty de
l’installation courante sans diffuser de compteur par frame. Une erreur conservée ne disparaît pas
pendant un Retry/Recover et une panne terminale de l’observateur invalide les lectures suivantes.
[Contrat et preuves](2026-10-17-board-lifecycle-review.md#23-statut-sémantique-natif--18-octobre).
UI ordonnée, resynchronisation de sélection à révision égale, qualification Tauri et restauration
restent à faire ; la politique automatique demeure `None`.

Le raccordement UI du 19–20 octobre est préparé dans l’arbre de travail, avec projection native
en lecture seule sous identité d’installation et sans changement de schéma/hash. La revue Astra,
les tests frontend et le navigateur couvrent l’ordre des réponses et la sélection à révision égale.
La compilation Rust est bloquée dans un diagnostic minimal indépendant ; tests natifs, mesures
optimisées et qualification Tauri restent ouverts. [État détaillé](2026-10-17-board-lifecycle-review.md#24-ui-ordonnée-et-projection-de-récupération--1920-octobre-qualification-incomplète).

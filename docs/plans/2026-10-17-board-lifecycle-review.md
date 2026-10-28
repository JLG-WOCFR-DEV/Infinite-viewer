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
- Le crash restaure le dernier checkpoint **committé**. Un mouvement encore en cours peut revenir à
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

## 4. Corrections retenues après la revue Astra du 17 octobre

La revue `gpt-6-astra`, effort `xhigh`, a été autorisée puis effectuée en lecture seule sur `ffcfc82`
avec le travail notes en cours. [Compte rendu conservé](../../artifacts/v1-finalisation/board-lifecycle-review-2026-10-17/astra-review.md).
**Verdict : principe natif + SQLite validé ; contrat initial insuffisant avant implémentation.**
Les règles suivantes complètent et, en cas de différence, remplacent la proposition ci-dessus.
Aucun callback de fermeture ni nouveau checkpoint durable n'est livré par cette révision du contrat.

### Départ, admission et résultat incertain

- Un coordinateur commun couvre A→B, A→sources, croix et Quitter. Il ferme l'admission, draine,
  fige la caméra, capture, persiste puis remplace/détruit la scène. Une génération invalidant des
  lectures tardives ne peut pas annuler la fence d'une mutation déjà admise. En cas d'échec de B,
  la reprise de A reste cohérente jusqu'à une nouvelle destination installée avec succès.
- Le registre natif distingue tâche en cours et résultat non résolu. Il possède les enveloppes
  immuables de `library_board_apply`, gestes et sauvegardes, indépendamment de la durée de l'IPC.
  Une panne après commit ne retire pas l'opération du registre. La réconciliation interne fonctionne
  pendant le drainage sans réacquérir l'admission publique et sans attendre sa propre garde.
- Un reçu expiré signifie résultat inconnu. Retry conserve UUID, révision et contenu ; aucune nouvelle
  identité n'est créée automatiquement. Tant que le résultat demeure inconnu : inspection possible,
  mutations et checkpoints automatiques suspendus, fermeture normale empêchée avec erreur visible.
  Les checkpoints ne doivent pas continuer à évincer les reçus nécessaires à cette réconciliation.
- Périmètre : apply, sélection/marquee, gestes/taille clavier, scène/départ/sauvegarde, cadrage/overview,
  caméra IPC/native et animation caméra. Les installations de pages/scènes/cadrages vérifient l'époque
  encore valide. Sources, renommage et corbeille admis rejoignent aussi une condition de sortie sûre.
- Admission courte, libérée avant attente ; aucun accès SQLite sous `host`, aucun drainage sous
  `board_selection_actions`, `board_pending_gesture` ou `scene_requested_board`. Le chemin existant
  SQLite→host de `with_board_revision` interdit d'introduire l'ordre inverse.
- `Prepared/Closing` est terminal et idempotent jusqu'à sortie effective. Il autorise aussi
  `ExitRequested(None)` après destruction de la dernière fenêtre. Quitter pendant drainage promeut
  la destination application ; elle ne peut plus être rétrogradée. Un échec de `close()` avant
  destruction revient à un état visible et réconcilié, sans nouvelle sauvegarde aveugle.

### Checkpoint, révision et coût

- Reprise après crash = dernier checkpoint **committé**, y compris lorsque sa réponse a été perdue.
  Une intention seulement admise en mémoire n'est pas durable ; l'acquittement React ne définit pas
  la durabilité. Les mutations de contenu committées restent à la révision documentaire courante.
- Chaque checkpoint acquitte le host et publie au chrome un état sémantique révision/sélection.
  L'application des réponses est monotone : R+1 tardif ne remplace pas R+2. Les enveloppes de contenu
  capturées sont ordonnées avant/après le checkpoint, jamais réécrites à une révision plus récente.
- Une mise à jour de caméra seule conserve pages, nœuds et overview ; elle ne réutilise pas aveuglément
  `set_revision`, qui invalide actuellement le contenu. Ce chemin distinct exige une régression dédiée.
- La fin de mouvement appartient à la caméra : fin de geste et d'inertie ; pour molette/pinch,
  délai natif d'inactivité, valeur à fixer par mesure avant implémentation. Ni batch IPC, ni
  `is_animating()` global, ni fin des workers médias ne constitue cette frontière.
- Maximum : un checkpoint en écriture et un état suivant coalescé. Un départ draine l'ancien document
  avant installation du suivant ; il ne remplace pas son état par celui d'un autre document. Les délais
  d'attente sont bornés et produisent une erreur ; ils n'abandonnent pas une écriture déjà partie.
- La génération de session est persistante et distincte de `scene_request_generation`, allouée à
  l'admission. Comparer la génération avant toute écriture : une génération obsolète ne modifie ni
  caméra ni session. Même génération/même enveloppe = idempotent ; autre enveloppe = refus.
  Session et caméra sont écrites dans la même transaction.
- La V1 vise un propriétaire natif unique de session par catalogue. L'acquisition et la récupération
  après crash de cette propriété doivent être spécifiées et testées avant migration ; un second
  processus ne peut pas publier des checkpoints concurrents. Ce point reste une condition d'entrée
  du lot, pas une garantie déjà implémentée.

### Reprise, sélection et brouillons

- Un arbitre unique attribue une époque à toute intention. Un fichier initial prime sur la destination
  durable seulement tant qu'aucune intention utilisateur plus récente n'a été acceptée. Tous les
  résultats tardifs, y compris `useViewerSession`, vérifient cette époque.
- Suspendre l'écriture de reprise sources jusqu'à restauration réussie ou intention explicite. Corriger
  le `finally` actuel qui peut effacer le signet après une panne temporaire. Distinguer absence de
  session à migrer, `none` intentionnel, format inconnu/corrompu et indisponibilité temporaire.
- Normaliser la sélection restaurée dans une API dédiée, sans affaiblir les commandes : préserver
  prédicat canonique et tombstones ; recalculer visibilité/compteur/bornes/actif à la révision courante.
  L'actif doit être présent, visible et sélectionné. La restauration ne dépend pas des 1 024 résidents.
- Un brouillon de note reste provisoire jusqu'à Ajouter/Enregistrer. Il ne constitue pas une mutation
  admise. Le premier lot doit prévenir une fermeture/navigation normale qui le ferait perdre et
  proposer de revenir à l'édition ou d'abandonner explicitement ; le contrat crash ne promet pas la
  récupération d'un texte jamais enregistré. Cette protection reste à intégrer au coordinateur.
- Le lot sans migration couvre interception, drainage et caméra ; il ne peut pas annoncer sélection
  durable ou autorestauration finale. Le checkpoint durable suit seulement après résolution des
  règles de propriété, de génération et des bornes de délai ci-dessus.

### Tests ajoutés au plan

IPC disparu mais commit/acquittement poursuivis ; fermeture entre commit et statut ; A→B pendant
pan/fit/sélection/geste/checkpoint et échec de B ; R+1 reçu après R+2 ; pages conservées après pan ;
reçu perdu puis expiré sans nouvelle identité ; croix→destruction→ExitRequested(None) ; Quitter pendant
drainage ; wheel/pinch/inertie et média animé continu ; file saturée ; crash aux frontières de la
transaction caméra/session et après commit sans réponse ; génération après redémarrage et second
processus ; reprise sources en panne temporaire ; fichier initial lent dépassé par une intention
utilisateur ; session none avec ancien signet sources ; sélection à 100 000 avec tombstones, groupes
repliés et actif supprimé ; brouillon présent lors d'une fermeture/navigation normale.

## 5. Propriété du catalogue : socle implémenté le 17 octobre

Le runtime acquiert désormais un propriétaire exclusif avant migration ou récupération et le conserve
jusqu’à la fin du processus, même après destruction de l’état applicatif. Tous les chemins de catalogue
distribués aux commandes proviennent de cet état. Le mécanisme Rust indépendant de Tauri emploie un
verrou de fichier non bloquant, explicitement libéré à la destruction du garde ou par le système après
arrêt forcé. Un test rouge déterministe couvre le descripteur hérité qui pouvait retarder la libération
normale dans la première implémentation. Aucun fichier de verrou n'est supprimé automatiquement.
La clé est le chemin canonique de la base (parent canonique avant création) ;
les alias symboliques convergent, les bases liées physiquement sont refusées sur Unix.

[Tests et limites de qualification](../../artifacts/v1-finalisation/catalog-owner-2026-10-17/checkpoint.json) :
deux admissions concurrentes rouges avant correction ; tests à deux processus avec arrêt forcé,
sortie normale, alias, catalogue indépendant, échec de validation et plusieurs connexions internes.
L'exclusion intervient avant SQLite et avant les verrous du host. Elle concerne les instances qui
utilisent ce protocole ; un ancien binaire ou un outil SQLite externe peut l'ignorer. Déplacer ou
remplacer extérieurement une base ou son verrou pendant l'exécution sort de ce contrat.

Le schéma n'a pas changé. Ce jalon ne fournit ni registre des résultats incertains, ni admission
des mutations lors d'un départ, ni arbitre global des intentions, ni session durable.
Les tests des événements système dans une vraie fenêtre restent à exécuter sur macOS disponible.
Windows, dont l'identité des bases avec liens physiques, reste à qualifier sur machine Windows.
Les bornes d'inactivité caméra et de drainage restent à définir avant le checkpoint durable.

## 6. Registre natif des écritures : socle implémenté le 17 octobre

`2c98473` raccorde les trois auteurs de commandes documentaires au même registre : commandes du chrome,
transformations par geste/taille clavier et sauvegardes de caméra. L’admission sérialise seulement
les métadonnées et refuse une autre écriture du même document ; elle retient une enveloppe immuable
par document, au maximum 64 documents et 32 Mio sérialisés.
Les verrous de métadonnées ne couvrent ni SQLite, ni le host, ni une attente. Le garde est déplacé dans
le producteur bloquant, qui persiste et acquitte même après disparition de l’attente IPC.

Un échec natif conserve l’enveloppe et le reçu connu. Une autre écriture ne peut pas les évincer.
Un refus certain au premier essai libère l’admission ; le même refus après un résultat inconnu ne
prouve pas l’absence de commit. Le retry garde identité, révision, contenu et origine. La caméra
réconcilie sa sauvegarde initiale avant de capturer l’état suivant. Un geste non résolu ne devient pas
annulable simplement parce qu’une réponse a été calculée avant une panne de présentation.
Le chrome conserve les actions suspendues et le retry pendant une inspection, même lorsque le natif
refuse l’annulation. L’annulation confirmée d’un aperçu conserve le parcours existant.

[Tests et mesures](../../artifacts/v1-finalisation/board-write-registry-2026-10-17/checkpoint.json) :
12 nouveaux cas Rust, dont annulation réelle de la future d’attente avec producteur bloquant poursuivi,
perte de reçu après commit, expiration simulée, concurrence, refus définitif/indéterminé, retry caméra
et limites sans éviction ; deux régressions frontend observées rouges avant correction. La suite
application passe 235 cas, le frontend ciblé 44 et le navigateur 105. Les 640 échantillons optimisés
mesurent caméra et admission de grandes sélections ; ils ne qualifient pas la fermeture complète.

Ce socle ne constitue pas encore le coordinateur de départ. Restent l’admission de sélection/input/
animation et des installations tardives, la réconciliation interne pendant drainage, les délais,
la sortie sûre des opérations sources/renommage/corbeille, les callbacks système, les brouillons,
l’arbitre global et la session durable. La conservation des pages lors de l’acquittement caméra,
encore absente de ce premier lot, est traitée par le jalon suivant.
Les événements système et le scénario natif renforcé restent à qualifier sur un Mac disponible.

## 7. Acquittement caméra sans invalidation des pages : implémenté le 17 octobre

`5f87a2e` transporte jusqu’au host une preuve native de transition de révision, produite seulement
après un commit `SaveCamera` exact ou sa relecture idempotente à la même révision courante. Ses champs
sont privés ; aucun argument IPC ni entier arbitraire ne peut fabriquer cette preuve. Une opération
de contenu ultérieure ne permet plus de la restituer lors du replay. Le curseur conserve son document,
ses bornes et sa position ; les lectures SQLite conservent leur contrôle de révision.

À révision inchangée, l’acquittement laisse les requêtes en cours intactes. Pour un pas de caméra
prouvé, il conserve géométrie, overview, déduplication des aperçus, limite de résidence et sélection
à jour. Seule la page en cours est remplacée ; les réponses et échecs de l’ancien contexte sont ignorés.
Les anciens résultats de cadrage ne peuvent s’appliquer ; un cadrage déjà appliqué garde son
raffinement prévu. Une sélection issue d’une révision plus ancienne n’est jamais promue.
Le host ne vide ni la scène GPU ni les associations de ressources. Les aperçus utilisent les identités
de médias, indépendantes de la révision caméra. Un acquittement refusé ne libère pas l’enveloppe native.

[Preuves](../../artifacts/v1-finalisation/camera-ack-2026-10-17/checkpoint.json) : quatre défauts
reproduits avant correction ; sept nouveaux tests application, un test catalogue avec réouverture,
242/274 tests complets, 105 cas navigateur et contrôles stricts réussis. La comparaison optimisée
contient 768 échantillons par version ; les fenêtres retiennent 256, 256 et 1 024 nœuds contre zéro
avant correction. Sa portée est l’acquittement CPU, sans IPC/GPU ni garantie de frame. Les médianes
après correction atteignent la résolution du chronomètre ; elles ne démontrent ni coût nul ni facteur
d’accélération. Aucun budget n’est relâché. Le candidat E2E arm64 est reconstruit et ses empreintes vérifiées.

Le scénario Tauri renforcé reste non exécuté, sans nouvelle sonde de session ni ouverture de fenêtre.
Ce jalon concerne `viewport_board_save` et le chemin natif de signet. Il ne crée pas de checkpoint
automatique, de session durable ni de coordinateur de fermeture. La publication monotone au chrome,
absente de ce premier lot, est traitée au jalon suivant.
Le chemin générique des mutations documentaires conserve son invalidation de contenu existante.
Ces prérequis et les autres amendements de la revue Astra restent applicables au prochain lot.

## 8. Publication native des révisions caméra : implémentée le 17 octobre

`41574ae` ajoute un événement sémantique après acquittement du host : identité de document, révision
précédente/courante et résumé de sélection éventuel. Aucune géométrie, coordonnée de caméra ou image
n’est transmise. La publication appartient au producteur bloquant et précède la libération du registre.
Un échec d’émission conserve l’enveloppe et le reçu ; le retry republie le résultat sans second commit.
Le cache natif contient une seule notification. La lecture initiale capture prioritairement le contexte
actif du host, sans accès SQLite sous son verrou ; à défaut, elle retourne cette dernière notification.

Le chrome installe l’écouteur avant de demander cette lecture. Un ancien résultat ne remplace pas une
révision déjà observée. Le pas de caméra exact peut avancer les métadonnées connues ; un trou de révision
ou une lecture initiale plus récente impose la relecture du statut complet. Une seule lecture est active
par document, avec une cible la plus récente. Une notification dupliquée ne remplace pas une sélection
plus récente à révision égale. Les erreurs de lecture conservent l’inspection et le retry de l’écriture.
La publication ne libère jamais la barrière d’une mutation incertaine et ne choisit pas le document actif.

Les chemins ouvrir/créer suspendent la scène sortante avant l’attente de départ, comme le faisait déjà
fermer. Un événement de sauvegarde de A ne peut donc pas réinstaller A pendant A→B. En cas d’échec,
la restauration conserve la révision la plus récente connue, même si sa lecture de récupération échoue.
Ces protections du chrome ne remplacent pas le coordinateur natif commun demandé dans la revue.

[Preuves](../../artifacts/v1-finalisation/board-publication-2026-10-17/checkpoint.json) : sept cas rouges
initiaux et deux régressions de départ ; 19 nouveaux tests frontend, cinq tests application ; suites
complètes à 899 et 247 réussites, navigateur à 105, contrôles stricts réussis. Le cas Photo historique
reste ouvert. Les 1 536 échantillons optimisés mesurent seulement validation/cache/encodage d’une
notification, sans livraison Tauri, SQLite, chrome ni GPU ; aucun budget n’est relâché.
Le candidat arm64 et le harnais natif enrichi sont reconstruits, sans exécution en fenêtre ni sonde
de session. La protection des brouillons dans le chrome est traitée par le jalon suivant. Les callbacks
système, les checkpoints automatiques, la session durable et l’arbitre global restent à implémenter
et qualifier. Le drainage documentaire est traité par le jalon 10 ; les autres activités restent à raccorder.

## 9. Protection des brouillons dans le chrome : implémentée le 17 octobre

`53671be` ajoute une décision d’abandon explicite à l’éditeur de notes. Échap et Annuler conservent
un texte modifié jusqu’à confirmation ; continuer ou fermer cette confirmation rend le focus au texte.
Un éditeur inchangé peut se fermer directement. La décision est détenue par cet éditeur ; son démontage
sans accord refuse une navigation en attente. Le workspace suspend ouvrir/fermer/commande, capture
la commande avant toute attente, refuse les demandes concurrentes et revérifie les écritures admises
après l’accord. Une confirmation ancienne ne peut libérer un nouveau brouillon.

La consultation de l’état courant du workspace ferme la course précédant le rendu React de l’état
occupé. Les lectures et publications découvrant un document supprimé ne démontent plus le brouillon.
Fermer un éditeur dont l’écriture est incertaine conserve l’enveloppe, le retry et la barrière existante ;
cela n’annule pas une mutation déjà confiée au natif.

[Qualification](../../artifacts/v1-finalisation/board-draft-2026-10-17/checkpoint.json) : deux régressions
rouges avant leurs corrections, 15 nouveaux tests unitaires, suite frontend à 914 et navigateur à 106.
Typage, format, oxlint et React Doctor passent ; le diagnostic nouveau de complexité a été supprimé
par extraction du formulaire, sans désactivation de règle. Les captures claire/compacte et sombre sont
vérifiées. Le cas navigateur ciblé à cinq réussites a été refusé par le garde JUnit existant ; seule
la campagne complète constitue le passage du lanceur. Le rouge historique Photo reste ouvert.

Le candidat et le scénario Tauri enrichi sont préparés, sans exécution native ni nouvelle sonde de
session. Les sources Rust sont inchangées. **Ce jalon ne protège pas encore la croix système, Quitter,
une ouverture externe ou un arrêt forcé.** Le coordinateur natif devra obtenir la décision du chrome
avant de détruire sa fenêtre et conserver l’admission fermée jusqu’à la fin de la préparation ;
l’arbitre global doit aussi couvrir les intentions externes. Le contrat crash ne promet toujours pas
la récupération d’un texte jamais enregistré.

## 10. Départ documentaire natif : implémenté le 17 octobre

`7299a26` introduit une admission native commune aux écritures documentaires, gestes et tailles clavier,
sélections/marquee, cadrages/overview, entrées caméra, ticks et chargements de pages. Les activités
asynchrones possèdent leurs autorisations dans un producteur détaché du demandeur IPC. Les continuations
des écritures déjà acceptées utilisent cette même autorisation, sans demander une nouvelle admission.

Le départ ferme immédiatement l’admission, attend sans verrou de host/scène/sélection, puis obtient
une phase exclusive. Il réconcilie les enveloppes conservées avec UUID, révision et contenu inchangés.
Un résultat encore inconnu empêche le départ. Une fois les écritures acquittées, il annule les aperçus
non validés, arrête inertie et transition caméra, sauvegarde, puis publie la nouvelle génération.
Le changement de génération exige cette phase exclusive ; une intention dépassée ne peut le publier.
Les verrous de métadonnées d’admission sont courts et ne couvrent ni attente, ni SQLite, ni host.

L’installation de destination conserve l’intention après libération de la phase de sauvegarde. Une
ouverture plus récente peut la dépasser ; les résultats obsolètes ne s’installent pas et leur destruction
ne rouvre pas l’admission à la place du propriétaire courant. Le payload est validé avant l’intention.
Une erreur du chargement courant restaure la portée du document sortant avec sa révision acquittée.
Les notifications de page et d’animation sont réveillées au retour de la préparation.

Les attentes de drainage et de préparation sont limitées respectivement à cinq et quinze secondes.
Ces délais bornent l’attente, pas la durée d’une écriture déjà démarrée. Le producteur conserve son
autorisation exclusive jusqu’à son retour, même si le demandeur a expiré ; aucune sortie n’est autorisée
en abandonnant ce travail. Les lectures d’inspection restent disponibles.

[Preuves](../../artifacts/v1-finalisation/board-departure-2026-10-17/checkpoint.json) : régression rouge
du départ avant acquittement ; treize nouveaux cas Rust ; 260 tests application réussis, 16 ignorés ;
106 cas navigateur ; compilation production et contrôles stricts réussis. Les sources des tests avant
commit sont comparées par empreinte au commit publié localement. Le rouge historique Photo reste ouvert.
Deux scénarios Tauri ajoutés vérifient un geste admis puis le départ, et la réconciliation d’un résultat
perdu sans deuxième commit. Ils ne sont pas exécutés ; l’ancien scénario de retry explicite garde ses
assertions et le nouveau comportement de départ possède son scénario propre.

Les 5 120 échantillons alternés comparent le registre extrait de `3b7d340` au candidat, avec le même
code de mesure, corpus, cœur inchangé et versions de dépendances vérifiées. Les séries contiennent
encore des pointes : à 100k, le p95 après atteint 21,40 ms dans une série et le maximum 99,60 ms.
Les 2 048 mesures supplémentaires isolent admission/libération et drainage sans travail producteur.
La charge hôte reste non maîtrisée ; ces composants excluent IPC, GPU et fermeture complète.
Tous les rapports restent disponibles ; aucun budget n’est modifié ni déclaré qualifié.

**Ce jalon couvre A→B et A→sources, sans brancher les événements système.** La croix et Quitter doivent
encore obtenir la décision du chrome sur les brouillons, drainer l’admission applicative décrite
ci-dessous et conserver un état terminal `Prepared/Closing` jusqu’à destruction ou sortie effective. Les checkpoints automatiques,
la session durable, l’arbitre global et les recettes natives de fermeture/reprise restent ouverts.

## 11. Propriété des tâches applicatives : implémentée le 17 octobre

`25d5377` ajoute `NativeWorkState`, séparé de l’admission documentaire du viewport. Un scan courant
peut donc coexister avec A→B. Le futur coordinateur de fermeture devra fermer les deux admissions
avant toute attente, puis les conserver fermées jusqu’à destruction, sortie ou récupération d’un échec.
Ce lot ne branche pas les callbacks système et n’introduit pas encore `Prepared/Closing`.

Les tâches asynchrones des mutations de sources, des changements de profondeur, des scans directs,
du démarrage/publication/nettoyage des surveillances, des collections et métadonnées du catalogue,
de la corbeille et de son historique, des couleurs Photo et de l’export confirmé possèdent l’ensemble
de leurs continuations. Les références aux états Tauri sont obtenues à l’intérieur du producteur
propriétaire. Les quatre chemins d’exécution/reprise du renommage acquièrent cette admission avant
les deux files de verrous existantes ; le producteur bloquant garde les trois autorisations.
Une admission refusée ne consomme aucune confirmation de renommage.

Le scan bloquant possède et restitue son verrou partagé avec renommage/corbeille, avec son inscription
de scan et son résultat. Même la disparition de son attente intermédiaire ne libère pas ce verrou
pendant le travail de fichier ou SQLite. Le producteur externe continue jusqu’à publication et
nettoyage. Les mécanismes existants d’annulation par source et les journaux durables restent actifs.
L’export est admis après choix du chemin ; le décodage, la publication atomique et la libération du
buffer sont couverts. Un dialogue de choix encore ouvert n’est pas une copie déjà admise.

La boucle de surveillance attend l’admission sans posséder d’activité et reste annulable par retrait
de sa source. Elle lit le dernier snapshot après réouverture : les changements arrivés pendant
l’attente ne sont pas perdus. Une fois admise, elle possède aussi la publication du diagnostic.
La notification de réouverture attend la fin du dernier producteur exclusif, même si son demandeur
a déjà disparu. Aucun verrou de métadonnées d’admission ne couvre une attente.

[Preuves](../../artifacts/v1-finalisation/native-work-drain-2026-10-17/checkpoint.json) : deux régressions
rouges démontrent un drainage franchi avant la fin d’un renommage en file ou en cours après disparition
IPC. Huit nouveaux tests couvrent ces cas, le refus avant consommation de confirmation, la propriété
du scan avec catalogue synthétique réel, l’attente sans activité, les changements coalescés et le retrait
d’un watcher pendant fermeture. Suite Rust : 268 réussites, 16 ignorés ; navigateur : 106 réussites ;
compilation production et contrôles stricts réussis. Le frontend et les crates du cœur restent inchangés.
Les différences entre le contrôle frontend et le commit sont limitées aux trois ajustements Rust de
portée/format signalés par Clippy ; les sources frontend vérifiées sont identiques.

Les mesures optimisées contiennent 120 475 exécutions du composant de synchronisation du renommage
sur deux secondes : p95 28,208 µs, p99 64,375 µs, maximum 15 952,959 µs. Elles ne font aucune mutation
réelle de fichier ou SQLite. Les 2 048 autres mesures isolent admission/libération et drainage prêt.
Les échantillons bruts, p50/p95/p99, maximum, durée, SHA et machine sont conservés. Il ne s’agit ni
d’une mesure de fermeture de fenêtre ni d’une qualification des budgets. La charge hôte reste
non maîtrisée ; aucun budget n’est changé et les pointes documentaires antérieures restent ouvertes.

Le candidat E2E arm64 est reconstruit ; 1 117 sources, trois exécutables et dix composants sont vérifiés.
Aucune session graphique n’a été sondée et aucune recette Tauri n’a été exécutée pour ce lot.
Avant le raccordement : conserver le veto synchrone et la promotion Quitter, obtenir une décision de
brouillon corrélée sans autoriser un nouvel éditeur entre accord et destruction, couvrir les ouvertures
externes, et établir l’arrêt explicite des workers médias/type de fichier ainsi que la politique de cache.
Les sources locales Tauri montrent que `cleanup_before_exit()` ne garantit pas la destruction des
états gérés ; le seul `Drop` du superviseur média ne prouve donc pas l’arrêt des processus enfants.
[Notes pour ce raccordement](../../artifacts/v1-finalisation/native-work-drain-2026-10-17/next-closure-notes.md).
La session durable et les checkpoints automatiques restent à réaliser.

## 12. Coordinateur système : implémenté le 17 octobre, recette native ouverte

`462b224` raccorde `RunEvent::WindowEvent(CloseRequested)` et `RunEvent::ExitRequested`.
Le veto précède toute attente ; le coordinateur ferme admission applicative puis documentaire.
Les réservations de fermeture ne sont plus dépassables par un départ de scène. Les répétitions sont
coalescées, Quitter promeut seulement la destination, et `Prepared/Closing` autorise aussi la sortie
après destruction de la dernière fenêtre. Les gardes sont possédées par l’état jusqu’à sortie réelle.

Le chrome écoute avant sa lecture initiale, filtre les révisions décimales exactes et répond à l’UUID
courant. La protection de brouillon vérifie encore l’identité de l’éditeur ; les nouvelles commandes
Moodboard sont suspendues. La décision utilisateur attend au plus deux minutes ; un timeout conserve
la fenêtre. Le drainage applicatif attend cinq secondes, la préparation documentaire conserve son
contrat de quinze secondes. Ces délais bornent l’attente et ne sont pas des budgets de performance.
Aucun dépassement ne retire la garde du producteur encore en cours.

Après accord, l’analyse de types reçoit une annulation, les tâches acceptées sont drainées, puis le
protocole de départ existant réconcilie les enveloppes et acquitte la caméra. L’arrêt Magika attend
son acteur ; l’arrêt média termine le processus et attend explicitement sa fin après les consommateurs
acceptés. Il ne dépend pas d’une écriture potentiellement bloquante dans son stdin. Les travaux de
décodage facultatifs restants sont annulables. Le dispatcher continue à livrer les réponses des exports
acceptés pendant le drainage ; les nouveaux aperçus facultatifs sont libérés sans publication de cache.

Les tâches de découverte/analyse de types, la maintenance et les publications du cache, ses changements
de budget, la copie d’image, la lecture des couleurs et le décodage d’animation possèdent l’admission
appropriée. La construction du viewport conserve une garde dans sa tâche persistante, même après
expiration de son premier demandeur. Les choix de dossier et les ouvertures externes doivent encore
obtenir l’admission avant publication ; cela ne constitue pas l’arbitre durable des intentions.

En cas d’échec, `Recovering` retire immédiatement l’autorisation de sortie avant toute restauration
asynchrone. La récupération du scope courant et des workers se termine avant libération des deux réservations ;
une erreur de récupération est signalée distinctement. Un producteur exclusif encore vivant conserve
sa propre garde. L’ordre des verrous est coordinateur → admissions ; aucun chemin d’admission ne
rappelle le coordinateur. Aucun verrou du coordinateur ou des admissions ne couvre un await ou une I/O.

[Checkpoint et rapports](../../artifacts/v1-finalisation/native-close-2026-10-17/checkpoint.json) :
279 tests Rust (11 nouveaux, 16 ignorés), 922 tests frontend (8 nouveaux), 107 parcours navigateur
(1 nouveau), tous contrôles stricts réussis et React Doctor inchangé à 82/100. Le navigateur simule
le transport de fermeture ; il vérifie brouillon, coalescence, erreur visible et reprise de l’édition.
Le test de processus enfant prouve son arrêt et l’attente de sa fin, sans remplacer une fermeture
réelle de l’application. Les sources vérifiées avant commit correspondent par empreinte à ce commit.

3 584 mesures optimisées conservent échantillons bruts, percentiles, maximum, nombre, durée, SHA et
machine. La série retenue suit la fin des builds/tests du lot ; la première série concurrente reste
archivée et exclue. Les autres charges de la machine sont inconnues. Les mesures isolent admission,
coalescence, drainage prêt et transitions ; elles excluent les producteurs réels, SQLite, cache, GPU,
IPC, arrêt des workers et fermeture complète. Aucun budget n’est relâché ni déclaré qualifié.

Le candidat arm64 est reconstruit : 1 128 sources, trois exécutables et dix composants vérifiés.
Aucune session graphique sondée, aucune recette Tauri exécutée. La
[campagne native encore requise](../../artifacts/v1-finalisation/native-close-2026-10-17/remaining-native-recipe.md)
couvre événements OS, producteurs en cours, panne de sauvegarde/fermeture, récupération et enfants.
Le défaut historique Photo reste rouge. Le schéma, les crates du cœur et les dépendances sont inchangés ;
la sélection durable, le checkpoint de session atomique, les checkpoints caméra automatiques et
l’arbitre global restent les prochaines étapes de P5.

## 13. Socle de session durable : implémenté le 17 octobre, activation native ouverte

`87ca895` implémente le [contrat de schéma 28](2026-10-17-durable-session-schema.md), après revue
complémentaire Astra en lecture seule. Le compteur n'est initialisé qu'à la migration. Réserver laisse
la destination intacte ; le commit atomique écrit caméra/révision/session/reçu. Les anciennes générations
ne touchent rien ; la dernière génération reconnaît son enveloppe avant toute validation dépendant du
contenu courant. Le reçu reste reconnu après suppression de l'actif ou du document. Une génération
dépassée conserve un résultat historique inconnu. Aucun reçu documentaire n'est évincé.

La lecture distingue absence héritée, destination explicite, format inconnu, corruption et document
absent. Elle ne rembobine pas le contenu et n'écrit aucune réparation. La normalisation filtre les
exceptions étrangères/inconnues, conserve tombstones et descendants cachés, recalcule bornes/compteur
et retire l'actif devenu invisible. Elle fonctionne dans la transaction de lecture courante et à 100k.

[Checkpoint](../../artifacts/v1-finalisation/durable-session-2026-10-17/checkpoint.json) :
22 nouveaux tests Rust, 296 tests catalogue réussis (24 ignorés), 279 tests application (16 ignorés),
107 tests navigateur, contrôles stricts et React Doctor inchangé. Cinq arrêts de processus couvrent
réservation seule et frontières de transaction, dont commit sans réponse. Les 512 reçus de contenu
survivent à 520 checkpoints. Les tests d'anciens schémas ont été corrigés pour reconstruire les vraies
tables 25/26 ; aucun contrôle de données n'est supprimé. Après les contrôles application/navigateur,
seules trois fixtures de tests ont changé ; suite catalogue et Clippy ont été relancés.

[4 608 mesures optimisées](../../artifacts/v1-finalisation/durable-session-2026-10-17/optimized/benchmark.json)
isolent réservation, transaction et restauration, avec témoins existants sur les mêmes corpus.
Checkpoint 100k : p95 49,69 ms compact, 251,87 ms explicite ; maximum explicite 503,90 ms.
Lecture/restauration 100k : p95 46,21 ms compact, 127,55 ms explicite. Le coût des grandes sélections
explicites reste à améliorer avant activation. Cette série suit les tests/builds ; autres charges hôte
non maîtrisées. Elle ne mesure ni IPC, ni fin de mouvement, ni reprise de l'application. Aucun budget
n'est relâché ou qualifié. Les rapports bruts et leur provenance sont conservés.

Candidat E2E arm64 reconstruit, 1 135 sources, trois exécutables et dix composants vérifiés.
Aucune session graphique sondée, aucune recette native exécutée. Le runtime ne publie encore aucun
checkpoint de session : restent enveloppe native retenue, coalescence, fin de mouvement caméra,
arbitre global et reprise intégrée sources/Moodboards. La lecture des catalogues migrés est refusée
par les lecteurs récents limités au schéma 27 ; les anciens builds de développement ne sont pas une
voie de retour prise en charge. [Notes de raccordement](../../artifacts/v1-finalisation/durable-session-2026-10-17/next-runtime-notes.md).

## 14. Coût des sélections et validation réutilisée : 17 octobre, activation toujours ouverte

`1bf6927` conserve le schéma 28 et le contrat de durabilité. Les prédicats explicites denses utilisent
le parcours documentaire, choisi après une sonde indexée bornée à deux fois leur taille. Les prédicats
clairsemés conservent les lectures par identité. Les identités étrangères restent refusées dans les
commandes ; visibilité et tombstones gardent leur sémantique.

Le cache de validation contient une seule session par connexion. Il compare tous les champs bruts
relus dans la transaction et contrôle l'horloge avant réutilisation. Il ne mémorise ni document ni
sélection visible. Une nouvelle connexion valide les octets persistés ; une écriture externe invalide
la réutilisation. La publication du cache suit le commit, jamais son intention.
La [revue Astra](../../artifacts/v1-finalisation/session-performance-2026-10-17/astra-review.json)
ne relève aucun défaut produit et demande un test de refus réel de COMMIT. Ce test utilise une FK
différée : caméra et session reviennent à leur état antérieur ; après retrait du trigger, la même
enveloppe réussit avec `replayed=false`, puis son second retry retourne `replayed=true`.

[Qualification locale](../../artifacts/v1-finalisation/session-performance-2026-10-17/checkpoint.json) :
neuf nouveaux tests, 305 tests catalogue (25 ignorés), 279 application (16 ignorés), 107 navigateur,
contrôles stricts et React Doctor inchangé. Les cinq scénarios d'arrêt forcé restent verts.
Les échecs initiaux, dont la fixture au chemin de module incomplet, sont conservés. Les ajustements
après campagne sont explicités dans le manifeste ; le code final est couvert par catalogue, Clippy
et mesures optimisées. Aucune règle de lint ou limite n'a été relâchée.

Les rapports [avant](../../artifacts/v1-finalisation/durable-session-2026-10-17/optimized/benchmark.json)
et [après](../../artifacts/v1-finalisation/session-performance-2026-10-17/optimized/benchmark.json)
conservent 4 608 puis 4 864 échantillons, sur la même machine. Pour 100k identités explicites,
checkpoint avec réservation : p50 153,14 → 66,28 ms, p95 251,87 → 69,15 ms, p99 343,01 → 71,33 ms,
maximum 503,90 → 72,07 ms. Avec ouverture d'une nouvelle connexion : p95 97,74 ms, maximum 108,43 ms.
Les deux scénarios de connexion neuve sont supplémentaires, sans référence ancienne équivalente.
Les témoins compacts présentent des pointes supérieures : p95 checkpoint 49,69 → 57,38 ms et
lecture/restauration 46,21 → 84,30 ms. La charge des autres projets n'est pas maîtrisée : garder ces
pointes ouvertes, sans attribution causale ni qualification de budget. Aucun build ou test de ce
projet ne concurrence les séries finales.

Le candidat E2E est reconstruit et ses 1 137 sources, trois exécutables arm64 et dix composants sont
vérifiés. Aucune fenêtre ni sonde de session graphique n'a été exécutée. Le runtime doit encore retenir
l'enveloppe incertaine, ordonner les générations, regrouper les intentions, remplacer la sauvegarde
caméra séparée, détecter la fin de mouvement et arbitrer reprise sources/board et nouvelles actions.
Mesurer alors la durée de vie réelle de sa connexion : le gain de réutilisation ne dispense pas de
qualifier le premier checkpoint. La recette macOS Close/Quit/crash et la V1 restent ouvertes.

## 15. Checkpoint natif explicite et au départ : propriétaire implémenté

`d1d5b85` conserve l'enveloppe de session jusqu'au commit et à son acquittement natif. L'admission exclut atomiquement tous les producteurs
d'écritures documentaires pendant ce checkpoint ; un résultat incertain conserve génération, horodatage,
prédicat et caméra exacts. La disparition de l'IPC ne termine pas son producteur.
Sauvegarde explicite, départ du board et préparation de Close/Quit utilisent désormais le même
checkpoint atomique caméra/sélection. L'actif supprimé, masqué ou exclu devient absent avant
fixation de l'enveloppe ; le prédicat complet reste validé strictement. Un retry ne renormalise pas
cette enveloppe, même après un Annuler externe qui rendrait l'actif visible.

La [revue Astra en lecture seule](../../artifacts/v1-finalisation/session-native-owner-2026-10-17/astra-review.json) ne relève aucun défaut concret,
y compris après vérification du refus de publier un ancien reçu lorsque sa revalidation échoue.
[Preuves du lot](../../artifacts/v1-finalisation/session-native-owner-2026-10-17/checkpoint.json) : onze nouveaux tests application, 305 tests catalogue
réussis (25 ignorés), 290 application (17 ignorés), 107 navigateur. Production, rustfmt, Clippy strict,
typage, oxfmt et oxlint passent ; React Doctor reste à 82/100, zéro erreur, 29 avertissements.
Le rouge historique Photo reste ouvert. Après ces suites, seul le benchmark ignoré a changé :
emprunt des échantillons pour Clippy puis création des données par les commandes publiques du
catalogue. Le [manifeste d'écarts](../../artifacts/v1-finalisation/session-native-owner-2026-10-17/post-test-only-change.json) vérifie les trois versions ;
aucun code produit n'a changé. Les échecs initiaux, dont la fonction SQLite absente dans l'ancienne
fixture, restent conservés. Le candidat final est `c7c5912`.

[1 024 mesures optimisées appariées](../../artifacts/v1-finalisation/session-native-owner-2026-10-17/optimized-owner-accepted/benchmark.json)
incluent connexion neuve, normalisation de l'actif, réservation et transaction, avec et sans registre.
À 100k, checkpoint avec registre : p95 94,74 ms compact, 749,46 ms explicite, maximum
explicite 1993,84 ms ; témoin explicite direct p95 631,96 ms. Les médianes explicites sont
215,02 ms avec registre et 218,85 ms en direct. Les paires alternent leur ordre.
[640 mesures du registre existant](../../artifacts/v1-finalisation/session-native-owner-2026-10-17/optimized-registry/benchmark.json) sont également
conservées : admission 100k p95 45,96 ms, maximum 103,73 ms. Ces pointes restent ouvertes.
L'[analyse des mesures](../../artifacts/v1-finalisation/session-native-owner-2026-10-17/benchmark-analysis.json) distingue le temps des échantillons
de la préparation du corpus. Les anciennes fixtures catalogue ne sont pas un avant identique.
Capture, hôte, GPU, transport de publication, IPC et fermeture réelle sont exclus ;
les autres charges de la machine restent non maîtrisées. Aucun budget n'est relâché ou qualifié.

Candidat arm64 reconstruit : 1 141 sources, trois exécutables et dix composants vérifiés.
Aucune fenêtre ni sonde graphique exécutée. Restent déclenchements automatiques, coalescence,
ordre des commandes autour des changements de révision caméra, destination installée,
arbitre global et reprise intégrée. La recette macOS Close/Quit/crash reste nécessaire.

La normalisation de l'actif s'effectue contre la révision capturée et ne réduit pas les exigences du
prédicat. Le premier checkpoint complet est fixé avant l'appel SQLite ; tous les retries réutilisent
ses octets, sa génération et son horodatage. Après réponse perdue, l'ancien reçu en mémoire ne dispense
pas de revalider le reçu durable. Une génération dépassée ou une erreur maintient le blocage et interdit
la publication. Les verrous de métadonnées ne couvrent ni SQLite, ni l'hôte, ni un await.

La garde native possède l'admission jusqu'à la publication, y compris après annulation de l'attente
IPC. Le départ réconcilie cette garde avant de figer et recapturer le board sortant. Les tests vérifient
également qu'une écriture documentaire acceptée auparavant termine avant ce checkpoint.

Le lot n'active pas de sauvegarde en arrière-plan. Une sauvegarde caméra peut avancer la révision :
l'ordre avec les enveloppes utilisateur immuables doit être défini avant activation. Aucun UUID,
contenu ou numéro de révision d'une commande acceptée ne doit être réécrit pour contourner un conflit.
L'installation réussie de la prochaine destination, les destinations explicites Sources/None, une seule
intention suivante coalescée et l'arbitre global de reprise restent à raccorder. Le lanceur natif hérité
prépare les autres parcours ; il ne remplace pas une recette dédiée du checkpoint après Close/Quit/crash.

[Ordre de raccordement et scénarios à spécifier](../../artifacts/v1-finalisation/session-native-owner-2026-10-17/next-runtime.json).

## 16. Checkpoint après installation native du board : 18 octobre

`5e061c7` raccorde le checkpoint de la destination Board installée. La phase de départ reste détenue
pendant chargement, engagement, installation et publication de la sauvegarde. Avant engagement,
l'abandon de la réserve ne change ni génération ni destination durable. Le contrôle réussi de
l'intention marque l'engagement : une nouvelle intention arrivée ensuite attend la phase, même si
la mutation du host n'a pas encore eu lieu. L'installation engagée termine son checkpoint.

La transaction de validation de révision et le verrou du host sont libérés avant ce checkpoint.
Une erreur de fin de transaction après mutation du host ne permet pas d'abandonner l'obligation ;
l'erreur est retournée après tentative de sauvegarde et d'acquittement. Un échec conserve l'enveloppe.
Le rendu suit la sauvegarde : son échec ne restaure pas silencieusement l'ancienne destination.

Un UUID natif distingue l'installation de la génération durable. Il survit aux retries et son
acquittement suit la publication. L'identité acquittée reste disponible pour un second acquittement
idempotent. Le départ réconcilie d'abord toute opération retenue ; une resynchronisation du même
board déjà acquitté ne crée pas de nouveau checkpoint. Cette identité n'est pas sérialisée dans SQLite.

La [revue Astra en lecture seule](../../artifacts/v1-finalisation/session-activation-2026-10-18/astra-review.json)
ne relève pas de défaut concret de concurrence, de durée de vie ou d'ordre. Les
[preuves du lot](../../artifacts/v1-finalisation/session-activation-2026-10-18/checkpoint.json)
couvrent huit nouveaux tests, dont supersession précisément entre engagement et mutation du host,
annulation de l'attente IPC, erreur après installation, publication perdue, refus définitif conservé
et absence de doublon après acquittement. La suite application passe 298 cas, avec 18 ignorés ;
les 107 cas navigateur passent sans fermer l'incident Photo historique. Compilation hors E2E,
rustfmt, Clippy strict catalogue/application, typage, oxfmt et oxlint passent. React Doctor reste
à 82/100, zéro erreur et 29 avertissements. Les premières erreurs de compilation et de lint sont
conservées. Les derniers ajustements Rust sont couverts par une nouvelle suite application et les
contrôles stricts ; les sources frontend et navigateur n'ont pas changé.

[512 mesures optimisées brutes](../../artifacts/v1-finalisation/session-activation-2026-10-18/optimized/benchmark.json)
mesurent connexion neuve, lecture du document, copie de sélection, admission sans concurrence,
réserve, transaction de révision, marqueur d'installation, checkpoint et acquittement local.
La caméra reste celle du document, comme lors d'une nouvelle activation. Le corpus est créé par
les commandes publiques et conserve l'historique ; chaque cas comporte 128 échantillons.

| Éléments | Sélection | p50 ms | p95 ms | p99 ms | Maximum ms |
| -------- | --------- | ------ | ------ | ------ | ---------- |
| 1 000    | compacte  | 1,59   | 2,32   | 3,15   | 3,86       |
| 1 000    | explicite | 2,57   | 3,01   | 3,60   | 3,75       |
| 100 000  | compacte  | 45,38  | 125,55 | 224,52 | 504,68     |
| 100 000  | explicite | 103,78 | 235,88 | 352,93 | 458,14     |

Ces mesures excluent le host réel, GPU, fenêtre, IPC, transport de publication, rendu et attente
concurrente du départ. Elles ne sont pas un avant/après du benchmark précédent, qui changeait la
caméra. Les autres charges de la machine restent non maîtrisées. L’analyse du temps hors échantillons est
[conservée séparément](../../artifacts/v1-finalisation/session-activation-2026-10-18/benchmark-analysis.json). Aucun budget n'est modifié ou
qualifié ; les pointes des campagnes antérieures restent ouvertes.

Le [candidat arm64](../../artifacts/v1-finalisation/session-activation-2026-10-18/native-ready.json)
est reconstruit sur `5e061c7` : 1144 sources, trois exécutables et dix composants vérifiés.
Aucune fenêtre ni sonde de session graphique exécutée. La
[recette dédiée](../../artifacts/v1-finalisation/session-activation-2026-10-18/native-recipe.json)
reste à exécuter, en plus des événements Close/Quit et des défauts natifs déjà ouverts.

Ce lot ne persiste pas Sources/None depuis les transitions transitoires du chrome, n'active pas les
checkpoints automatiques et ne lance pas de restauration au démarrage. Restent fin de mouvement,
sélection et coalescence, ordre des enveloppes utilisateur autour des révisions caméra, arbitre
global et reprise intégrée. La V1 et la distribution signée restent ouvertes.

## 17. Checkpoint de vue sans nouvelle révision : 18 octobre

`1057c04` ajoute le mode immuable `View` au checkpoint catalogue et à son propriétaire natif.
La caméra et la session sont écrites atomiquement, sans avancer la révision du contenu ni sa date de
modification. L'historique, Rétablir, les pages et les curseurs spatiaux restent valides. Une commande
préparée avant la sauvegarde conserve son UUID, sa révision et son contenu ; elle peut ensuite être
appliquée telle quelle. Une vraie modification de contenu continue de rendre une ancienne révision
invalide. Le mode `Document` conserve son comportement précédent et ses octets d'encodage.

Le mode appartient au hash immuable : à génération identique, changer de mode est un conflit même
si la caméra est identique. Une génération plus récente gagne à révision constante ; le replay d'une
ancienne génération ne rembobine pas la caméra. Aucun changement de schéma 28 ou de format 1.

La [revue Astra en lecture seule](../../artifacts/v1-finalisation/session-view-mode-2026-10-18/astra-review.json)
ne relève pas de défaut produit concret pour ce lot catalogue/registre. Les
[preuves locales](../../artifacts/v1-finalisation/session-view-mode-2026-10-18/checkpoint.json)
couvrent neuf nouveaux tests catalogue et un test de propriétaire natif : octets historiques,
conflits de mode, ordonnancement, lectures froides et chaudes, continuité spatiale, rollback,
perte de réponse et de publication, puis application de la commande initiale inchangée. Les tests
parents provoquent de vrais arrêts d'un processus enfant aux cinq frontières de sauvegarde.
Suites complètes : 314 tests catalogue réussis, 25 ignorés ;
299 tests application réussis, 19 ignorés. Les 107 cas navigateur passent,
sans fermer le rouge Photo historique. Typage, oxfmt, oxlint, rustfmt, compilation hors E2E et Clippy
strict passent. React Doctor reste à 82/100, zéro erreur et 29 avertissements. Les rapports frontend
et navigateur précèdent uniquement les derniers ajustements Rust explicités dans le manifeste.
Après les suites complètes, Clippy a demandé de distinguer deux noms locaux dans le nouveau test.
Le renommage est vérifié octet par octet, puis couvert par le test exact, rustfmt et Clippy strict ;
aucune assertion ni ligne de production n'a changé. La référence qualifiée est `f7717de`.
Les premières erreurs restent conservées.

Les [trois contrôles interrompus par délai](../../artifacts/v1-finalisation/session-view-mode-2026-10-18/interrupted-jobs.json)
restent conservés. Leurs résumés bruts peuvent encore indiquer « running », mais Portly a confirmé
leur sortie 124. Les contrôles manquants ont été repris séparément ; seuls les trois contrôles
effectivement terminés du premier lot qualité sont réutilisés. Aucun timeout ne vaut réussite.

[1 024 mesures optimisées appariées](../../artifacts/v1-finalisation/session-view-mode-2026-10-18/optimized/benchmark.json)
comparent `Document` et `View` dans le même exécutable, avec caméra différente à chaque écriture.
Chaque ligne contient 128 échantillons ; l'ordre des paires alterne. Connexion neuve, admission au
registre, normalisation de l'actif, réservation, checkpoint et acquittement local sont inclus.
La préparation du corpus par les commandes publiques est chronométrée séparément.
L'[analyse des durées](../../artifacts/v1-finalisation/session-view-mode-2026-10-18/benchmark-analysis.json)
sépare ces fixtures, les échantillons et le temps des boucles incluant les copies de capture exclues.

| Éléments | Sélection | Mode     | p50 ms | p95 ms | p99 ms | Maximum ms |
| -------- | --------- | -------- | ------ | ------ | ------ | ---------- |
| 1 000    | compacte  | document | 3,16   | 5,56   | 10,48  | 23,78      |
| 1 000    | compacte  | view     | 3,12   | 5,47   | 7,46   | 22,03      |
| 1 000    | explicite | document | 4,62   | 7,59   | 7,95   | 8,76       |
| 1 000    | explicite | view     | 4,48   | 7,06   | 8,65   | 9,40       |
| 100 000  | compacte  | document | 44,22  | 88,40  | 128,63 | 166,99     |
| 100 000  | compacte  | view     | 43,14  | 83,28  | 94,37  | 159,67     |
| 100 000  | explicite | document | 149,14 | 282,28 | 501,97 | 516,14     |
| 100 000  | explicite | view     | 152,52 | 313,12 | 403,16 | 618,30     |

Ces mesures excluent copie de capture, host réel, GPU, transport de publication, IPC, concurrence,
déclenchement automatique et fermeture. Elles comparent deux modes d'un même build, sans constituer
un avant/après historique. Les autres charges du Mac restent non maîtrisées ; aucun budget n'est
modifié ou qualifié et les pointes antérieures restent ouvertes.

Aucun exécutable applicatif n'est reconstruit dans ce lot et aucune session graphique n'est sondée.
Le candidat E2E reste `5e061c7`, avec ses limites de recette native. Le runtime existant reste en
mode `Document`. Le [raccordement suivant](../../artifacts/v1-finalisation/session-view-mode-2026-10-18/next-runtime-notes.md)
doit réserver le slot avant capture, conserver les commandes en attente avec leur enveloppe exacte,
exposer la reprise d'un checkpoint bloquant et acquitter seulement la séquence dirty capturée.
Il doit ordonner les publications par génération et mesurer la fin d'activité wheel/pinch native.
Sources/None explicites, arbitre global, restauration au démarrage et distribution restent ouverts.

## 18. Réservation, attente et reprise exacte : 18 octobre

`910b2de` réserve l'emplacement natif de session avant de capturer le host. Une capture abandonnée
libère uniquement sa réserve et n'alloue aucune génération durable. Les commandes de contenu,
gestes et tailles attendent les checkpoints `View` dans le registre existant : 64 boards et 32 MiB
au maximum, un producteur par enveloppe. Les checkpoints `Document`, qui peuvent avancer la révision,
conservent leur exclusion. Un nouveau View ne peut pas passer devant une commande déjà retenue.

Le producteur possède son autorisation avant toute attente et survit à la disparition de l'IPC.
L'attente n'est pas une exécution ; le délai d'admission de cinq secondes conserve l'enveloppe et
ne supprime pas le checkpoint. L'incertitude d'une tentative précédente reste monotone, hors du hash
immuable, y compris lorsqu'un retry arrive pendant une autre tentative. Un refus ne devient définitif
que si aucune exécution antérieure n'est incertaine. Le départ réconcilie la session retenue avant
les commandes qui attendent sa publication.

L'erreur de blocage transporte l'UUID du propriétaire, lié au board et à l'opération. Le bouton de
reprise existant réconcilie ce checkpoint exact avant de renvoyer la commande originale. Il ne change
ni UUID, ni révision, ni contenu. Pour les gestes, End conserve sa propriété après remplacement du
transport de pointeur ; Refresh ne peut pas effacer un refus d'annulation natif. Une erreur d'un
nouveau transport ne libère pas une reprise déjà occupée.

La [revue Astra en lecture seule](../../artifacts/v1-finalisation/session-ordering-2026-10-18/astra-review.md)
ne relève plus de défaut bloquant dans ce lot. Les défauts de durée de vie des gestes ont été
reproduits avant correction ; les [preuves](../../artifacts/v1-finalisation/session-ordering-2026-10-18/checkpoint.json)
conservent aussi les échecs de lint et Clippy, sans les requalifier en réussite. Onze nouveaux tests
natifs couvrent réserve, réveil, bornes, perte d'IPC, publication perdue, incertitude antérieure et
ordre de départ. La suite application passe 310 tests, avec 19 entrées ignorées (benchmarks,
points d'entrée enfants et intégrations demandant une exécution dédiée). Les 69 tests
frontend ciblés et 109 cas navigateur passent, dont deux nouveaux parcours de reprise exacte.
La suite navigateur ne ferme pas le défaut Photo historique. Compilation hors E2E, rustfmt,
Clippy strict, typage, oxfmt et oxlint passent. Les deux dernières corrections Clippy limitent à
`cfg(test)` un adaptateur utilisé seulement par les tests et retirent un clone inutile dans un test ;
elles sont couvertes par la nouvelle suite native complète et les contrôles stricts.

React Doctor donne 80/100, zéro erreur et 35 avertissements dans le scan complet. Sa comparaison
sans cache avec la base `90e623a` ne détecte aucun nouveau problème ; les six diagnostics supplémentaires
sont dans des fichiers identiques à cette base. L'[analyse](../../artifacts/v1-finalisation/session-ordering-2026-10-18/react-doctor-analysis.json)
conserve cette différence sans attribuer une cause non démontrée ni supprimer une règle.

Les rapports optimisés [avant](../../artifacts/v1-finalisation/session-ordering-2026-10-18/registry-before/benchmark.json)
et [après](../../artifacts/v1-finalisation/session-ordering-2026-10-18/registry-after/benchmark.json)
conservent les échantillons bruts, percentiles, maxima, durées, identité machine et empreintes sources.
Les cinq scénarios historiques gardent le même code de mesure, avec 128 échantillons chacun ;
six scénarios d'admission en file ajoutent 768 mesures après changement.

| Scénario historique                   | p95 avant ms | p95 après ms | Maximum après ms |
| ------------------------------------- | ------------ | ------------ | ---------------- |
| camera-direct-control                 | 0.275625     | 0.103583     | 2.299791         |
| camera-registered                     | 0.214000     | 0.139125     | 0.298375         |
| admission-0-selection-exceptions      | 0.000625     | 0.000625     | 0.020375         |
| admission-50000-selection-exceptions  | 5.785292     | 5.991209     | 7.332875         |
| admission-100000-selection-exceptions | 10.580791    | 18.475750    | 25.917208        |

| Admission en file                                  | p50 ms   | p95 ms    | p99 ms    | Maximum ms |
| -------------------------------------------------- | -------- | --------- | --------- | ---------- |
| queued-uncontended-0-selection-exceptions          | 0.000750 | 0.000833  | 0.001167  | 0.067000   |
| queued-reserve-release-0-selection-exceptions      | 0.001541 | 0.001584  | 0.001791  | 0.012292   |
| queued-uncontended-50000-selection-exceptions      | 4.886458 | 6.150417  | 6.794084  | 6.927417   |
| queued-reserve-release-50000-selection-exceptions  | 4.927334 | 5.857000  | 6.435792  | 6.763333   |
| queued-uncontended-100000-selection-exceptions     | 9.873917 | 11.628958 | 12.101417 | 12.521167  |
| queued-reserve-release-100000-selection-exceptions | 9.986000 | 10.878291 | 12.203416 | 12.462708  |

L'admission immédiate à 100k présente une hausse observée du p95 de 10,58 à 18,48 ms et du maximum
de 12,07 à 25,92 ms. Ce point reste ouvert : la charge hôte diffère entre les campagnes et aucune
cause n'est établie. Les queues du même build ont des percentiles plus faibles malgré une préparation
commune ; cela ne ferme pas l'écart historique. Aucun résultat de reprise ne remplace les données brutes.

Les durées murales de la paire caméra sont comptées une seule fois dans l'
[analyse](../../artifacts/v1-finalisation/session-ordering-2026-10-18/benchmark-analysis.json).
L'admission mesure encodage, empreinte, rétention et promotion ; la copie de sélection du demandeur
est exclue des échantillons, mais incluse dans la boucle. `reserve-release` abandonne une réserve
View avant capture : ce n'est pas une attente derrière un checkpoint SQLite en cours. Les mesures
excluent host, GPU, IPC, fenêtre et délais du scheduler ; charge hôte non maîtrisée, aucun budget
modifié ou qualifié. Les limites antérieures à 100k occurrences restent ouvertes.

Aucun binaire applicatif n'est reconstruit, aucune session graphique sondée, et la
[recette native](../../artifacts/v1-finalisation/session-ordering-2026-10-18/native-recipe.json)
reste non exécutée. Les chemins existants restent en mode `Document`. L'activation automatique exige
encore le compteur de modifications lié à l'installation, l'acquittement de la seule capture écrite,
une prochaine capture regroupée, un statut ordonné et sa reprise visible sans commande en attente.
La fin d'activité wheel/pinch doit être mesurée sur le Mac disponible avant choix du délai.
Sources/None explicites, arbitre global, restauration et distribution restent ouverts.

## 19. Suivi natif des modifications : 18 octobre

`aec81bb` rattache le suivi caméra/sélection à l'UUID d'installation du board. Le compteur utilise
un incrément vérifié ; son épuisement ne revient jamais à un état propre. Une révision de contenu,
un rescope, une page ou une lecture seule ne créent pas d'installation et n'acquittent rien.

Chaque capture transporte son UUID et sa séquence dans le Draft natif immuable, séparément de
l'identifiant d'activation. Ces métadonnées ne changent ni SQLite, ni le hash durable, ni le format
de session. L'activation utilise la nouvelle installation à la séquence zéro. La confirmation suit
le commit et la publication ; elle observe encore la caméra courante avant d'acquitter la seule
séquence capturée. Un changement pendant SQLite, même sans frame présentée ensuite, reste dû.

Les changements sont observés avant les chemins de rendu pouvant échouer. La comparaison des
trois coordonnées reste exacte, avec une justification Clippy locale : aucune tolérance ne doit
effacer un déplacement inférieur au pixel. Les événements caméra ne traversent pas React ou IPC.
Le signal commun du registre réveille aussi une attente quand le dernier contenu est terminé ou
définitivement rejeté ; aucune nouvelle saisie n'est nécessaire pour ce réveil.

La [revue Astra en lecture seule](../../artifacts/v1-finalisation/session-runtime-2026-10-18/astra-tracking-review.md)
n'identifie aucun défaut bloquant dans ce raccordement. Les preuves demandées ont renforcé les
fixtures d'activation et la fonction d'acquittement native partagée avec le host. Les
[contrôles locaux](../../artifacts/v1-finalisation/session-runtime-2026-10-18/tracking-checkpoint.json)
couvrent 319 tests application, dont neuf nouveaux tests de suivi, et 109 cas navigateur. Les 19
tests ignorés restent exclus du résultat. Le dernier passage Rust contrôle aussi le format,
le build de bibliothèque sans fonctionnalités par défaut et Clippy strict sur toutes les cibles.
Le frontend est inchangé ; typage, lint et format passent. React Doctor saute son analyse différentielle
faute de fichier React modifié. Son résultat complet antérieur reste 80/100, sans nouvelle mesure ici.
Les trois déclarations const et la justification de comparaison exacte ont suivi le passage navigateur ;
elles sont couvertes par la dernière suite Rust. Le test supplémentaire vérifie un pas flottant minimal.
Le rouge Photo historique et la qualification native ne sont pas clos par ces contrôles.

Le [rapport optimisé final](../../artifacts/v1-finalisation/session-runtime-2026-10-18/tracking-tracking-benchmark-final/benchmark.json)
mesure directement le module de production dans un petit exécutable de mesure isolé. Chaque variante
comprend 128 échantillons, chacun regroupant 4 096 appels ; les ordres contrôle/suivi alternent.
Les durées ci-dessous sont celles d'un lot de 4 096 appels, en millisecondes.

| Scénario               | p50 ms   | p95 ms   | p99 ms   | Maximum ms |
| ---------------------- | -------- | -------- | -------- | ---------- |
| unchanged-control      | 0.007375 | 0.007667 | 0.013666 | 0.023375   |
| unchanged-tracked      | 0.014958 | 0.015375 | 0.059875 | 0.208667   |
| camera-changed-control | 0.004584 | 0.008125 | 0.014583 | 0.030709   |
| camera-changed-tracked | 0.010625 | 0.017667 | 0.028042 | 0.102417   |
| capture-ack-control    | 0.004500 | 0.004583 | 0.004625 | 0.004666   |
| capture-ack-tracked    | 0.013083 | 0.013792 | 0.015417 | 0.317916   |

Les échantillons bruts, durées, SHA, empreintes et machine sont conservés, ainsi que la
[première mesure](../../artifacts/v1-finalisation/session-runtime-2026-10-18/tracking-optimized/benchmark.json).
Ces mesures excluent host, verrous, catalogue, copie de sélection, IPC, GPU, fenêtre et déclenchement
automatique ; la charge hôte n'est pas maîtrisée. Aucun budget n'est qualifié ou modifié, et les
écarts historiques à 100k restent ouverts. L'[analyse](../../artifacts/v1-finalisation/session-runtime-2026-10-18/tracking-benchmark-analysis.json)
conserve ces limites sans assimiler le coût scalaire à une latence produit.

Les exécutables applicatifs E2E et production antérieurs sont vérifiés inchangés. Aucun parcours
Tauri ni nouvelle sonde graphique n'a été exécuté. Le runtime automatique reste désactivé : restent
le propriétaire unique avec une intention suivante regroupée, l'erreur persistante après rejet connu,
la récupération explicite, le statut ordonné avec lecture initiale, et la politique de fin de mouvement
mesurée nativement. Sources/None explicites, restauration globale et l'ensemble du périmètre V1 restent ouverts.

## 20. Journal natif des checkpoints : 18 octobre

`0cfd75c` conserve un journal borné sous le verrou du registre. Preparing, Saving, Unconfirmed,
Rejected, Confirmed et Abandoned distinguent une réservation, une capture engagée, une incertitude,
un rejet connu, sa confirmation et son abandon. Le statut est enregistré avant libération du slot
et réveil des contenus retenus ; une place vide ne prouve jamais une sauvegarde.

Le snapshot inclut l'identité du checkpoint, le board, l'installation et la séquence capturée.
Les compteurs traversent IPC sous forme décimale exacte, y compris au-delà de 2^53. Aucun contenu
de caméra ou de sélection n'est publié. Le dépassement du compteur ferme explicitement le journal ;
après commit il conserve le propriétaire et le reçu, sans réutiliser un ancien Confirmed.

Le rejet retenu est indépendant du dernier résultat. Une commande de contenu réussie ou une réserve
Document abandonnée ne l'efface pas. Toute nouvelle réserve View reste refusée. Une récupération
Document doit couvrir le même board, la même installation et au moins la séquence rejetée ; une
capture plus ancienne ne peut pas abaisser ce seuil par un nouveau rejet.

La [revue Astra](../../artifacts/v1-finalisation/session-runtime-2026-10-18/astra-outcomes-review.md) a
identifié le remplacement implicite du rejet et le cas d'une installation supprimée, incapable
de confirmer son ancienne capture. Ces deux cas sont corrigés. Une activation explicite sous le
permis Departure peut lier un remplacement avec UUID/stamp initial cohérents. Ce lien conserve le
propriétaire exact du rejet, même en reprise Activity. Après commit et publication réussis, le
snapshot expose `retiredRejection` séparément de la capture Confirmed de la destination suivante.
Abandon, supersession avant engagement, échec de publication et épuisement ne retirent pas l'erreur.
Le départ intermédiaire seul ne constitue pas une confirmation. `retiredRejection` décrit cette
transition et disparaît au prochain begin ; il ne constitue pas un historique.

Les [preuves locales](../../artifacts/v1-finalisation/session-runtime-2026-10-18/outcomes-checkpoint.json)
couvrent 331 tests Rust application, dont 12 nouveaux tests du journal, et 109 cas navigateur.
Les 19 tests ignorés sont exclus. Format Rust, bibliothèque sans fonctionnalités par défaut et
Clippy strict passent ; typage, oxlint et oxfmt passent aussi. React Doctor saute le scan différentiel
faute de source React modifiée, sans nouveau score complet. Le premier échec Clippy est conservé :
deux libérations explicites de verrous de tests et une justification locale du State imposé par Tauri
l'ont corrigé. La dernière suite Rust couvre ces changements et l'ajout des fichiers du journal à
l'empreinte du benchmark, après la campagne navigateur. Le rouge Photo historique reste ouvert.

Le [rapport optimisé](../../artifacts/v1-finalisation/session-runtime-2026-10-18/outcomes-registry-optimized/benchmark.json)
mesure les onze scénarios existants du registre, 128 échantillons chacun, sur le commit produit
propre. Il conserve p50/p95/p99, maximum, durée, SHA, empreintes, machine et données brutes.
L'[analyse comparative](../../artifacts/v1-finalisation/session-runtime-2026-10-18/outcomes-benchmark-analysis.json)
conserve aussi le rapport précédent. La charge hôte n'est pas maîtrisée et des changements de suivi
intermédiaires séparent les commits ; aucune causalité isolée n'est attribuée au journal. Le coût
reserve-release comprend maintenant ses transitions Preparing/Abandoned. Ces mesures excluent
capture host, checkpoint SQLite complet, GPU, IPC, fenêtre et déclenchement automatique ; aucun
budget n'est qualifié ou modifié, et l'écart historique d'admission immédiate à 100k reste ouvert.

| Scénario                                           | p95 précédent ms | p95 courant ms | Maximum courant ms |
| -------------------------------------------------- | ---------------- | -------------- | ------------------ |
| camera-direct-control                              | 0.103583         | 0.104292       | 2.015416           |
| camera-registered                                  | 0.139125         | 0.125750       | 0.298125           |
| admission-0-selection-exceptions                   | 0.000625         | 0.000667       | 0.039292           |
| admission-50000-selection-exceptions               | 5.991209         | 5.944875       | 7.031625           |
| admission-100000-selection-exceptions              | 18.475750        | 17.139416      | 23.761125          |
| queued-uncontended-0-selection-exceptions          | 0.000833         | 0.000833       | 0.080750           |
| queued-reserve-release-0-selection-exceptions      | 0.001584         | 0.001667       | 0.025875           |
| queued-uncontended-50000-selection-exceptions      | 6.150417         | 8.889834       | 11.352584          |
| queued-reserve-release-50000-selection-exceptions  | 5.857000         | 7.715125       | 11.378417          |
| queued-uncontended-100000-selection-exceptions     | 11.628958        | 18.231292      | 28.356583          |
| queued-reserve-release-100000-selection-exceptions | 10.878291        | 15.740250      | 22.295875          |

Les nouveaux écarts de queue restent aussi ouverts : à 100k, le p95 uncontended passe de 11,63 à
18,23 ms et reserve-release de 10,88 à 15,74 ms ; à 50k, de 6,15 à 8,89 ms et de 5,86 à 7,72 ms.
Aucune cause n'est établie. Les mesures immédiates plus faibles de cette campagne ne compensent
pas ces hausses et ne ferment pas le signal historique. Aucun passage répété n'est substitué aux données.

Les exécutables E2E et production sont vérifiés inchangés. Aucun parcours Tauri ni nouvelle sonde
graphique n'est exécuté. Ce lot apporte la lecture native du statut, sans événement ni UI nouvelle.
Restent le producteur automatique avec intention regroupée, l'erreur distincte de préparation,
la réconciliation host/catalogue avant récupération explicite, la lecture initiale ordonnée et les
événements de statut, la politique de fin de mouvement mesurée, Sources/None et la restauration.
La confirmation d'un checkpoint décrit sa capture ; elle ne signifie pas que toute la vue actuelle
est propre. Le statut final devra aussi consulter le suivi de modifications de l'installation.

## 21. Producteur automatique préparé, politique désactivée : 18 octobre

`a9386d1` ajoute un producteur natif unique. Il observe une intention scalaire courante, sans file
de sélections capturées. Les commandes de contenu gardent la priorité. Les notifications du host,
du registre et de l'admission sont enregistrées avant leur observation ; l'attente ne conserve
aucune Activity. La réservation précède la copie de sélection, et le host recontrôle installation,
révision et mouvement sous son verrou. Une écriture lente conserve les changements suivants comme
une seule intention à recapturer après confirmation. Le producteur engagé survit à la perte de son attente.

PreparationFailed distingue une capture non engagée d'une écriture incertaine. Son erreur est
enregistrée avant libération, sans enveloppe ni génération à reprendre exactement. Elle conserve
l'installation même sans séquence disponible. Elle survit aux commandes de contenu et aux tentatives
Document abandonnées ; seule une confirmation compatible ou une activation explicitement possédée
peut la résoudre ou la retirer. Un échec de préparation d'une récupération n'efface pas le rejet précédent.
Les échecs de préparation, les rejets et les propriétaires incertains suspendent les tentatives automatiques.

La [revue Astra](../../artifacts/v1-finalisation/session-runtime-2026-10-18/astra-producer-review.md)
a fait corriger les captures mal formées Sources/None, l'attribution de leur erreur à l'identité
recapturée, l'horloge unique Tokio et la conservation de l'installation sans stamp. Elle a aussi
identifié deux chemins natifs qui pouvaient rester Moving : Pan obsolète après publication caméra,
et animation abandonnée sur erreur de rendu. Update/End terminent le Pan obsolète ; une erreur de
frame termine inertie et transition Fit en conservant la caméra atteinte. Les fins de gestes
Marquee/Move concernées réveillent aussi l'observation. Les régressions utilisent le vrai contrôleur
et une publication de révision caméra, sans fenêtre. La revue ne vaut pas qualification Tauri.

La politique de molette/pincement reste `None` : aucun délai produit n'est choisi et aucun producteur
automatique n'est démarré. Les durées de 100 ms dans les tests sont des fixtures à horloge contrôlée,
pas une décision UX. Le mouvement exclut animation de média/GIF et effets du renderer ; il prend
en compte drag, inertie, transition caméra, geste documentaire et commit de geste.

Les [preuves locales](../../artifacts/v1-finalisation/session-runtime-2026-10-18/producer-checkpoint.json)
couvrent 350 tests Rust application, dont 11 nouveaux tests du producteur, quatre des échecs de
préparation et quatre du mouvement. Les 20 tests ignorés sont exclus. Rustfmt, build sans fonctionnalités
par défaut et Clippy strict passent. Les 109 cas navigateur, typage, oxlint et oxfmt passent ; React
Doctor saute le différentiel sans source React modifiée. Les derniers changements Rust après la
campagne navigateur sont listés et couverts par la suite Rust finale. Le premier échec Clippy et
l'erreur de champs de la fixture Fit sont conservés. Aucun lint global n'est assoupli et le rouge
Photo historique reste ouvert.

Le [rapport optimisé du producteur](../../artifacts/v1-finalisation/session-runtime-2026-10-18/producer-optimized/benchmark.json)
conserve 896 mesures brutes : sept scénarios, 128 échantillons chacun, avec p50/p95/p99, maximum,
durée, SHA propre, empreintes et machine. Les valeurs ci-dessous sont des temps par échantillon.

| Scénario                                  | Opérations par échantillon | p95 ms   | Maximum ms |
| ----------------------------------------- | -------------------------- | -------- | ---------- |
| signal-detached-4096                      | 4096                       | 0.001125 | 0.001167   |
| signal-unchanged-4096                     | 4096                       | 0.014917 | 0.015167   |
| signal-changed-4096                       | 4096                       | 0.044709 | 0.482292   |
| signal-changed-with-waiter-4096           | 4096                       | 0.316542 | 1.016417   |
| snapshot-control-256                      | 256                        | 0.019792 | 0.052833   |
| producer-content-held-256                 | 256                        | 0.122667 | 0.145000   |
| producer-through-in-memory-commit-and-ack | 1                          | 0.283625 | 1.351792   |

Les notifications sont scalaires ; l'attente utilise un backend synthétique avec mutex et canal
d'observation. La confirmation traverse une vraie tâche bloquante et SQLite en mémoire, sélection
vide. Ces mesures excluent verrou du host réel, GPU, IPC, durabilité disque, fenêtre et cadence
molette/pincement. Elles ne qualifient aucun budget de frame ou de sauvegarde.

Les [1 408 mesures du registre](../../artifacts/v1-finalisation/session-runtime-2026-10-18/producer-registry-optimized/benchmark.json)
et leur [comparaison avec le rapport précédent](../../artifacts/v1-finalisation/session-runtime-2026-10-18/producer-benchmark-analysis.json)
restent brutes et conservées. La charge hôte n'est pas maîtrisée ; aucune causalité isolée n'est
attribuée. De nouvelles hausses restent ouvertes : admission immédiate à 50k, p95 de 5,94 à 16,01 ms
(maximum 38,62 ms) ; file à 50k, uncontended de 8,89 à 13,67 ms et reserve-release de 7,72 à 20,01 ms ;
file à 100k, respectivement de 18,23 à 23,56 ms et de 15,74 à 24,22 ms. Les contrôles plus faibles
ne compensent pas ces queues. Les écarts historiques restent ouverts, aucune nouvelle mesure
n'est substituée à ces données et aucun budget n'est relevé.

Aucun exécutable applicatif nouveau, aucune fenêtre ni sonde graphique n'est exécuté. Les binaires
E2E et production précédents sont vérifiés inchangés. Restent réconciliation host/catalogue et
récupération explicite, statut sémantique et UI ordonnée, mesure native de fin de mouvement,
qualification Tauri des corrections et activation, destinations Sources/None et restauration intégrée.

## 22. Récupération native autonome : 18 octobre

`97bcd01` ajoute `viewport_board_session_action` avec un mode Retry/Recover et une cible
checkpointId/boardId/installationId. Retry ne remplace aucun payload et ne réussit jamais par absence
de propriétaire : il reprend l’enveloppe exacte, retourne son reçu encore connu, ou refuse la cible.
Son résultat porte l’identité et la séquence décimale de la capture confirmée ; il ne déclare jamais
la vue courante propre. La commande historique de déblocage des dépendances de contenu reste inchangée.

Les demandes simultanées identiques rejoignent un producteur unique avant toute prise d’admission.
Une clé différente est refusée. La disparition des demandeurs ne retire ni le producteur ni ses
permis ; le superviseur publie un résultat borné après terminaison, y compris panique, puis retire
conditionnellement son propre slot. Aucun mutex de coalescence ne traverse une attente.

Recover précontrôle l’erreur exacte et prend une Departure conditionnelle. Elle ne supersède ni
navigation, ni fermeture, ni phase déjà possédée. Après drainage, elle recontrôle erreur et absence
de session incertaine, réconcilie les contenus avec leurs enveloppes originales, puis réserve le
writer sous le même verrou que l’erreur attendue. Le host est figé et capturé ; la sélection est
normalisée à la révision courante dans la transaction catalogue, sans verrou host/registre.

Le recontrôle du host prépare le futur stamp, le timestamp, le Draft et une installation infallible
avant toute mutation de révision/sélection. Prepared → Installed engage l’obligation au dernier
contrôle réussi de Departure. Une supersession ultérieure attend sa phase. Un lien natif recovery_of,
distinct de l’activation, conserve l’erreur initiale et le nouveau propriétaire même lors d’un premier
rejet définitif. Une panique après engagement et un échec de publication conservent la reprise exacte.
Les boucles sont réveillées après libération du propriétaire de récupération et de ses permis.
Ni nouveau schéma SQLite, ni nouveau hash, ni nouvelle installation ou rescope de scène.

La [revue Astra](../../artifacts/v1-finalisation/session-recovery-2026-10-18/astra-review.md)
a demandé engagement avant mutation, conservation de l’obligation installée et coalescence avant
admission. Sa relecture a identifié la supersession indue d’une navigation par Recover : corrigée
et revue à nouveau. Aucun autre défaut concret n’a été signalé sur ce périmètre ; cela ne vaut
ni exécution du scénario Tauri ni qualification de la combinaison host réel/catalogue/publication.

Les [preuves](../../artifacts/v1-finalisation/session-recovery-2026-10-18/checkpoint.json) couvrent
366 tests application, dont 16 nouveaux tests d’action, récupération, admission, prédiction de
stamp et normalisation de sélection ; 21 tests ignorés exclus. Rustfmt, check sans fonctionnalités
par défaut et Clippy strict passent ; 109 cas navigateur, typage, oxlint et oxfmt passent. React
Doctor saute le différentiel sans source React modifiée. Les échecs intermédiaires sont conservés.
Les contrôles natifs préparés couvrent suppression externe d’un nœud, vrai rejet de révision,
coalescence des actions, exclusion, sélection normalisée et reçu exact.

Les [mesures optimisées de récupération](../../artifacts/v1-finalisation/session-recovery-2026-10-18/recovery-optimized/benchmark.json)
portent sur 512 échantillons : 1k/100k, sélection All ou explicite. Elles incluent le producteur
d’action, l’admission conditionnelle, le worker bloquant, la connexion froide, la restauration
complète de sélection et l’écriture/acquittement local. Elles excluent capture initiale, host/GPU,
IPC, transport d’événement, contention et fenêtre ; aucune valeur ne qualifie un budget produit.

| Scénario                             | p95 ms     | Maximum ms |
| ------------------------------------ | ---------- | ---------- |
| cold-1000-all-recovery-action        | 16.162416  | 174.043583 |
| cold-1000-explicit-recovery-action   | 11.266500  | 122.212625 |
| cold-100000-all-recovery-action      | 197.574792 | 252.446791 |
| cold-100000-explicit-recovery-action | 419.118750 | 612.585334 |

À 100k explicites, p95 419,12 ms et maximum 612,59 ms restent un coût ouvert ; le scénario All
atteint p95 197,57 ms et maximum 252,45 ms. Les maxima à 1k (174,04/122,21 ms) restent également
conservés. Aucun budget n’est déclaré satisfait et la charge partagée interdit une attribution causale.

Le [registre](../../artifacts/v1-finalisation/session-recovery-2026-10-18/registry-optimized/benchmark.json)
conserve 1 408 nouvelles mesures et leur [comparaison](../../artifacts/v1-finalisation/session-recovery-2026-10-18/benchmark-analysis.json).
L’admission immédiate passe de p95 16,01 à 20,26 ms à 50k, et de 17,66 à 39,00 ms à 100k
(maximum 161,97 ms). La file uncontended passe de 13,67 à 19,17 ms à 50k et de 23,56 à 28,52 ms
à 100k. Les mesures reserve-release plus faibles (9,82/18,43 ms) ne compensent pas ces hausses et
ne ferment pas les écarts historiques.
La charge hôte n’est pas maîtrisée ; les écarts antérieurs et les nouvelles hausses restent ouverts,
sans substitution de rapports ni relèvement des budgets.

Aucun binaire applicatif n’est reconstruit, aucun parcours Tauri ou sonde graphique n’est exécuté.
Le scénario natif est préparé pour un candidat ultérieur. Le statut devra associer journal et dirty
courant ; une capture Confirmed N ne nettoie pas N+1. La publication caméra ignorant une révision
déjà connue, la future UI devra resynchroniser la sélection normalisée même à révision égale.
[Notes du raccordement restant](../../artifacts/v1-finalisation/session-recovery-2026-10-18/next-status-notes.md).
Politique automatique `None`, statut/UI, qualification native, Sources/None et restauration restent ouverts.

## 23. Statut sémantique natif : 18 octobre

Le lot `4828f60` ajoute `viewport_board_session_status` et `viewport://board-session-status`.
Le [contrat](../../artifacts/v1-finalisation/session-status-2026-10-18/contract.md) distingue installation
courante, état dérivé, tentative du journal, erreur d’origine et action exacte. Les séquences sont
sérialisées en décimal u64. Aucun compteur de changement, caméra, sélection ou pixels n’est diffusé.

La lecture est séquencée sous host → registre. Les événements passent par le même séquenceur mais
sont livrés après libération des verrous. Une lecture ne consomme donc pas une publication attendue.
Les notifications broadcast sont armées avant observation. Un canal sémantique séparé réagit à
board/installation/modified ; une vue déjà dirty qui change encore ne réveille pas l’observateur.
Ce canal est attaché même lorsque la politique automatique reste `None`.

Saving/Unconfirmed dominent un host déjà acquitté. Confirmed N avec N+1 dirty reste Modified.
L’erreur d’origine survit aux tentatives suivantes. Si une récupération possède une nouvelle écriture
incertaine, Retry cible exactement ce nouveau propriétaire. Recover n’est proposé que sans slot et
avec l’identité complète de l’installation courante ; aucune cible n’est inventée pour une identité
manquante. La validation au moment de l’action reste nécessaire : Busy/Stale ne valent pas confirmation.

La [revue Astra](../../artifacts/v1-finalisation/session-status-2026-10-18/astra-review.md) a identifié
une panne de livraison qui arrêtait l’observateur sans invalider les lectures suivantes. La correction
verrouille désormais cette indisponibilité sous registre avant de tenter emit(null). Les lectures
futures échouent même si le host est clean. Aucun redémarrage implicite ne masque l’incident. Le futur
frontend devra aussi rejeter toute réponse déjà en vol après null. Une émission qui échoue ne prouve
pas la livraison de cette invalidation.

Les [preuves locales](../../artifacts/v1-finalisation/session-status-2026-10-18/checkpoint.json) couvrent
375 tests Rust dont 9 nouvelles régressions ; 22 ignorés exclus. Les 123 tests des contrats, 947 tests
frontend et 109 cas navigateur passent, ainsi que rustfmt, check sans défauts, Clippy strict, typecheck,
oxlint et oxfmt. React Doctor ignore le périmètre sans source React modifiée ; aucun score nouveau.
Le premier défaut de fixture et les trois diagnostics Clippy restent dans les rapports ; aucun lint
assoupli. La [note de provenance du vérificateur](../../artifacts/v1-finalisation/session-status-2026-10-18/runner-dispatch-change.json)
conserve ses deux révisions : seul le dispatch d’une future phase record inutilisée a été modifié
pendant des phases déjà chargées en mémoire. Les sources produit sont restées identiques pendant
chaque vérification finale.

Les [mesures release](../../artifacts/v1-finalisation/session-status-2026-10-18/status-optimized/benchmark.json)
conservent 768 échantillons avec p50/p95/p99/maximum, durée, SHA, empreinte source et machine.
Chaque valeur ci-dessous porte sur le lot entier, pas sur une frame native.

| Scénario                           | Opérations par lot | p95 ms   | Maximum ms |
| ---------------------------------- | ------------------ | -------- | ---------- |
| dirty-frames-detached-4096         | 4096               | 0.001834 | 0.001875   |
| dirty-frames-automatic-only-4096   | 4096               | 0.055417 | 0.055583   |
| dirty-frames-status-only-4096      | 4096               | 0.020166 | 0.021917   |
| dirty-frames-both-4096             | 4096               | 0.057667 | 0.058625   |
| unchanged-read-serialize-512       | 512                | 0.168959 | 0.292625   |
| observer-dirty-edges-serialize-256 | 256                | 0.205042 | 0.819500   |

Les lots de signal excluent host lock et IPC. Les lectures incluent projection du journal, verrou du
registre et sérialisation JSON. L’observateur ajoute le scheduler, un host scalaire simulé et deux
canaux de mesure. Aucun GPU/host réel, transport Tauri, disque, contention de rendu ou interaction
native n’est mesuré. La [comparaison descriptive](../../artifacts/v1-finalisation/session-status-2026-10-18/benchmark-analysis.json)
conserve les anciens rapports ; aucun budget n’est qualifié ou relevé. Le signal automatique seul
passe de p95 0,044709 à 0,055417 ms par lot de 4 096 appels ; le contrôle détaché passe de 0,001125
à 0,001834 ms. Ces hausses restent conservées sans attribution causale sur la machine partagée.
Les coûts de récupération à
100k et les queues du registre restent ouverts, quelles que soient ces mesures scalaires.

Aucun binaire applicatif n’est reconstruit, aucun parcours Tauri ni sonde graphique exécuté.
Le candidat E2E reste `5e061c7`, la production `984b4a0` et le `.app` non signé `e8b71bb`.
[Prochain raccordement](../../artifacts/v1-finalisation/session-status-2026-10-18/next-ui-notes.md) :
service Effect strict, workspace de statut indépendant des erreurs de contenu, réception ordonnée,
actions et resynchronisation de sélection/métadonnées sous identité d’installation même à révision
inchangée. Puis reconstruction et qualification native avec disponibilité Mac fraîche. La politique
automatique `None`, Sources/None, restauration intégrée, rouge Photo et régressions restent ouverts.

## 24. UI ordonnée et projection de récupération : 19–20 octobre, qualification incomplète

Le lot de travail est encore non committé, sur la base produit `4828f60` et documentation `77028bd`.
Le [contrat](../../artifacts/v1-finalisation/session-ui-2026-10-18/contract.md) raccorde le statut natif
à un service Effect strict et à un workspace séparé des erreurs de contenu. Subscribe précède Read,
les séquences sont comparées en BigInt et null reste terminal, même après reconnexion ou réponse
tardive. La confirmation d’une action ne suffit jamais à afficher Saved : une nouvelle observation
autoritaire et une projection de sélection suivent aussi les réponses perdues.

`viewport_board_session_refresh` lit les métadonnées, l’historique et le compte du document dans un
snapshot catalogue. Le host libéré pendant l’I/O est ensuite revérifié avec installation, scope,
révision et stamp capturé avant de retourner sélection en cache et statut séquencé. Cette commande
ne prend pas de Departure, n’installe aucune sélection et ne modifie pas le format durable.

La [revue Astra](../../artifacts/v1-finalisation/session-ui-2026-10-18/astra-review.md) a fait corriger
l’abonnement échoué qui pouvait laisser réapparaître Saved, la projection qui invalidait une sélection
en cours, les gestes non protégés dès Begin et la recréation de scène à révision égale. Un garde
idempotent reste possédé jusqu’à la publication de End ou la fin du nettoyage ; End incertain le
conserve après dispose. Les projections sautées restent signalées par Actualiser jusqu’à application
effective. La dernière relecture ne signale plus de défaut concret ; c’est une revue statique.

Le navigateur a ensuite révélé un défaut distinct : l’identité envoyée au schéma strict contenait
le champ `modified` du statut courant. La projection construit maintenant exactement boardId et
installationId ; une régression vérifie ces deux champs. Les quatre nouveaux parcours couvrent
récupération, réponse perdue, invalidation terminale et affichage compact clair/sombre. Le contrôle
de cadrage utilise une icône avec libellé accessible afin de préserver titre, compteur et actions à
800 pixels. Les [captures](../../artifacts/v1-finalisation/session-ui-2026-10-18/identity-browser/visuals/)
ont été inspectées.

Les [preuves](../../artifacts/v1-finalisation/session-ui-2026-10-18/checkpoint.json) distinguent la suite
complète (123 contrats et 973 tests frontend), les dernières régressions ciblées (70 tests), et les
113 assertions navigateur sans échec. Le vérificateur de cette dernière campagne reste rouge pour
une modification parallèle du seul document `docs/audit-2026-10-19.md` ; les empreintes produit
étaient identiques. Le [constat de provenance](../../artifacts/v1-finalisation/session-ui-2026-10-18/identity-browser/provenance-followup.json)
conserve cette différence sans remplacer le rapport d’origine. Typage, oxlint, oxfmt et rustfmt
passent. React Doctor retrouve quatre avertissements de complexité déjà présents ; aucun score
nouveau ni suppression de règle. Les délais de navigation à froid, le timeout du test de sélection
50k et le rouge Photo antérieur restent ouverts malgré les campagnes suivantes réussies.

La compilation application a attendu un verrou externe, puis s’est immobilisée sans diagnostic.
Une relance sans cache incrémental s’immobilise également avant les tests. Le
[diagnostic minimal](../../artifacts/v1-finalisation/session-ui-2026-10-18/compiler-probe.json) compile
une structure simple en 274 ms ; la même structure avec `serde::Serialize` dépasse 45 secondes.
La cause reste inconnue. Les campagnes possédées ont été arrêtées, sans toucher aux autres processus,
aux caches ni aux réglages de sécurité. L’échantillonnage a expiré pendant la résolution des symboles ;
spindump exigeait root et n’a pas été exécuté avec ce privilège.

Les trois nouvelles régressions Rust ne sont donc pas déclarées réussies ; check sans défauts et
Clippy du lot restent à exécuter. Le benchmark optimisé de projection 1k/100k est préparé mais n’a
aucune mesure. Aucun budget ni écart historique n’est fermé. Aucun binaire applicatif nouveau,
parcours Tauri ni sonde graphique n’a été exécuté. Le scénario IPC de récupération est étendu et un
scénario UI natif utilise le vrai bouton, l’événement Saving et le compteur normalisé ; ils attendent
une compilation puis une disponibilité Mac fraîche. Politique automatique `None`, restauration
intégrée, Sources/None, performances et qualification de distribution restent ouverts.

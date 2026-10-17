**Archive du suivi au commit `4948dec`, avant consolidation du 17 octobre 2026.**
Consulter [l’état courant](v1-status.md) pour les prochaines actions. Les résultats ci-dessous
conservent leur portée et leurs échecs historiques.

# État de livraison V1

Mis à jour le 17 octobre 2026. **La V1 conserve Photo, Grille et Moodboards, mais n'est pas encore qualifiée pour distribution.**
Première cible : macOS Apple Silicon, DMG signé et notarisé, licence [MIT](../LICENSE). Windows vient ensuite.
Le [plan Sol 6.1 et Astra](plans/2026-10-16-v1-execution-sol-6-1.md) définit les lots ; la
[roadmap](plans/2026-10-10-v1-finalisation-roadmap.md) conserve les exigences F0–F8.
Le [journal antérieur](v1-status-history-2026-10-16.md) garde les résultats précédents et tous leurs liens.

La référence applicative `2c4f390` a été construite et testée sur ce Mac déverrouillé, avec sources et
empreintes binaires inchangées : **83 cas natifs passent sur 86**, avec trois échecs en fin du smoke ;
**9 phases de redémarrage passent sur 10**, avec une reprise multi-source en Grille au lieu de Photo.
Les 5 001 renommages et leur annulation complète passent. Les anciens échecs intermittents restent ouverts.
Sur `65815a2`, les quatre fichiers natifs concernés par l'isolation passent **34 cas sur 34**, avec le même
binaire applicatif ; la suite navigateur complète passe **94 cas sur 94**, sans erreur Vite ni rechargement
de dépendances. Ces résultats ciblés ne remplacent pas la campagne générale ni celle de redémarrage.
Sur `f241da1`, une instrumentation temporaire limitée aux E2E conserve ce résultat navigateur de **94/94**
et reste absente du bundle de production. Le diagnostic natif ciblé passe ensuite ses deux phases sur le checkout propre `f86dede`, avec ce même
binaire : la reprise précède les rafraîchissements dans cette trace, sans reproduire la concurrence suspectée. Les contrôles Rust desktop passent : check, Clippy strict,
**193 tests réussis et 9 volontairement ignorés**, documentation stricte.
Le socle d’historique Moodboards est maintenant enregistré dans `2a7b7f4` : **236 tests catalogue réussis**,
17 ignorés, et **94/94 cas navigateur** sur ce commit propre. La commande native d’ajout complet est ensuite
implémentée et vérifiée : **245 tests catalogue réussis**, Clippy strict et check desktop sur toutes les cibles
et fonctionnalités, enregistrées dans `0a109db`. Le frontend est raccordé dans `974b6cf`, puis son montage
navigateur est corrigé dans `f13b5ad` : **954 tests JavaScript**, **194 tests desktop** et **96/96 cas navigateur**
passent. La sélection complète est capturée avant I/O ; une relance incertaine conserve son enveloppe.
Le parcours Tauri de cet ajout reste à qualifier ; ses premières mesures optimisées sont désormais disponibles.
Sur `fce36be`, les tests de changement de bibliothèque utilisent un client React monté avec effets et
nettoyage : **956 tests JavaScript et 96/96 cas navigateur** passent. React Doctor ne relève plus d’erreur :
**82/100, 29 avertissements sur le périmètre complet**, et 18 sur le périmètre modifié. Le hook applicatif
est inchangé ; le test prouve aussi le refus d’une réponse tardive après démontage.
Deux avertissements de remise à zéro hors `finally` sont justifiés par vérification de l’arbre syntaxique :
les appels sont dans ces blocs. Le résultat brut reste de 29 avertissements, dont 27 à examiner.
Le nouveau banc des phases d’ajout est réservé aux tests. Sa qualification ciblée et Clippy passent ;
la campagne catalogue complète compte **244 succès, 3 timeouts et 18 tests ignorés**. Les timeouts de
60 secondes touchent le double ajout 50k, Scale 50k et Translate 50k. Cette campagne reste rouge.
Sur le commit propre `83cf53b`, les six diagnostics d’ajout sur catalogue temporaire terminent sans retry.
À 50 000 éléments, le p95 sans observation détaillée vaut **19,13 s en bibliothèque et 24,85 s en requête**.
Les écritures dominent les phases instrumentées. Six échantillons conservés après quatre chauffes et une
charge machine non maîtrisée ne qualifient pas le budget produit de 100 ms, qui reste inchangé.

Le diagnostic d’écriture `e77d11f` précise maintenant cette répartition sur six nouveaux cas : à 50k,
l’insertion des nœuds représente **69 à 70 %** du temps d’écriture instrumenté, et les métadonnées de
source **28 à 29 %**. Les p95 sans observation détaillée valent **2,99 s et 2,93 s**. Le profil de mesure
et la charge diffèrent de la série précédente ; aucune optimisation applicative n’a été effectuée.
La suite catalogue de cette étape donnait **246 succès, un timeout et 18 tests ignorés** ; les anciens
timeouts restaient ouverts malgré le passage de Scale et Translate dans cette campagne.

Le diagnostic `15b161b` compare maintenant le cache SQLite courant (2 000 Kio) à 64 Mio dans un même
binaire optimisé. À 50k, les médianes passent de **3,16 à 1,74 s en bibliothèque** et de **2,43 à 1,75 s
en requête**, avec les mêmes compteurs SQL. Le p95 requête augmente cependant de **3,13 à 3,67 s** dans
cette série sous charge non contrôlée. À 5 001 éléments, les médianes restent presque identiques.
Le réglage de production reste inchangé : il faut encore vérifier le gain après réouverture du catalogue
et mesurer la mémoire dans des processus neufs. L’objectif de 100 ms reste non atteint.

Le diagnostic du double ajout 50k reproduit ensuite le timeout pendant le calcul de l’empreinte d’état.
`c77469d` remplace le formatage de chaque cellule par un encodage typé réservé aux tests, en conservant
les huit tables et toutes les assertions. **253 tests catalogue passent, 19 sont ignorés**, sans retry
ni délai augmenté ; le double ajout termine en **37,994 s** dans la suite complète. La mesure isolée
du hachage passe de 6,65 à 2,41 s sur le même catalogue synthétique. Elle ne qualifie pas les performances
du produit, et la charge variable empêche d’attribuer tout le gain du test complet à cette modification.

Le harnais `f6a3937` permet maintenant de retenir une vraie réponse de sélection E2E pendant un rescan ;
il est absent de production. Le correctif applicatif `cd47355` distingue ce rafraîchissement d’un choix
utilisateur, réconcilie la reprise au plus trois fois et protège le signet après un échec.
**996 tests JavaScript, dont 31 nouveaux cas de concurrence, et 96/96 cas navigateur** passent.
La comparaison native est maintenant exécutée : sur `f6a3937`, le témoin passe mais le rescan fait
revenir en Grille. Le candidat propre `c77469d`, contenant `cd47355`, passe **les quatre phases natives**
témoin/rescan, avec Photo à l’index 599, les 600 identités sélectionnées et l’ancre conservées.
Ce défaut de concurrence est reproduit puis corrigé ; la campagne native générale et les autres
défauts historiques restent à qualifier.

`73cecdf` retire ensuite la trace temporaire et intègre le rescan Photo à la suite de redémarrage
standard, avec attente de la page acceptée. **1 000 tests JavaScript et 96/96 cas navigateur** passent.
La campagne native compte **9 phases réussies, une échouée et deux non exécutées sur les 12 prévues**.
Les quatre phases Photo, le renommage et la recherche passent. La préparation de persistance échoue
sur le focus clavier avant les écritures, dans une session déverrouillée ; sa vérification n’est donc
pas lancée. Le Mac se verrouille plus tard avant la vérification de la corbeille. La campagne reste rouge.

La suite générale suivante couvre **86 tests réussis dans 42 fichiers, répartis sur deux lots**.
La limite globale Portly de 15 minutes, trop courte, interrompt le premier lot après 80 succès,
pendant le test des thèmes ; celui-ci et les trois fichiers non démarrés passent ensuite leurs six cas.
Cette couverture ne transforme pas le premier lancement incomplet en campagne réussie. Les deux phases
corbeille passent séparément. Le diagnostic de focus ne produit aucune observation : son lanceur quitte
avec le code 0 avant la disponibilité de WebDriver. Les échecs historiques restent ouverts.

`609b970` protège maintenant la commande de compilation de production contre les options et variables
E2E, les profils debug et les surcharges de compilation recensées. **1 038 tests JavaScript, dont
38 nouveaux cas ciblés, et 96/96 cas navigateur** passent. Deux appels Cargo réels confirment les refus
attendus. La compilation de production réussit en **249,12 s** : application et deux noms du worker
en `arm64`, avec empreintes enregistrées. Ces exécutables ne sont pas encore assemblés en paquet,
signés ni qualifiés après installation ; le bundle, la CSP et l’intégration ONNX signée restent à faire.

`d873cde` prépare ensuite la disposition ONNX du paquet : desktop, superviseur et worker partagent
la résolution de `Contents/MacOS` vers `Contents/Frameworks`. **46 tests des composants Magika et
194 tests desktop** passent. Les **deux intégrations natives explicites** passent avec le vrai worker
release, dont une arborescence temporaire déplacée, depuis un répertoire courant hors du dépôt.
La compilation de production arm64 et **96/96 cas navigateur** passent sur ce commit propre.
L’empreinte ONNX amont reste exigée ; l’authentification après signature et le paquet installé restent à qualifier.

Le [contrat ONNX signé](plans/2026-10-17-signed-runtime-contract-review.md) est préparé pour revue.
Un [diagnostic natif isolé](../artifacts/v1-finalisation/signed-runtime-contract-2026-10-17/first-run/summary.json)
valide les résultats attendus de **sept scénarios** : les altérations statiques sont refusées ; une
copie resignée ad hoc reste intègre mais échoue à l’exigence d’éditeur. Le contrat propose une ancre
d’inventaire compilée, des contrôles Developer ID par composant et une séparation explicite du staging
amont. L’application et ses contrôles de production sont inchangés ; certificat réel, chargement signé,
assemblage et portée face aux mutations concurrentes restent à qualifier.

`d4705c2` corrige les réponses d’aperçu arrivant après un démontage ou un remplacement de scène.
Chaque requête garde un propriétaire ; une réponse obsolète ne publie plus de résultat, ne modifie
plus le cache du chrome et ne lance plus de décodage. Un job reçu trop tard est annulé. Les
[12 régressions client](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/checkpoint.json)
couvrent aussi le retour au même asset, les générations renderer/worker, le statut périodique et les
24 places incluant les requêtes en attente. **1 050 tests JavaScript et 96/96 cas navigateur** passent.
React Doctor reste inchangé. Le nouveau binaire E2E est construit ; ses deux parcours natifs sont
préparés et attendent une nouvelle fenêtre d’utilisation du Mac. Le banc frontend conserve une
hausse du p95 de soumission/démontage ; la performance native et les anciens défauts restent ouverts.

`682de9b` ajoute un banc réservé aux tests pour les catalogues rouverts dans des processus neufs.
**254 tests catalogue passent, 20 sont ignorés**, et Clippy strict passe. Le
[diagnostic 50k](../artifacts/v1-finalisation/board-append-reopen-2026-10-17/diagnostics/summary.json)
termine ses 58 processus sans échec de données. Les médianes avec le cache de 64 Mio passent de
**3,15 à 1,85 s en bibliothèque** et de **3,14 à 2,23 s en requête**. La mémoire résidente médiane
après ajout augmente de **42,81 à 120,08 Mio** et de **47,53 à 142,92 Mio**. Les douze mesures
par scénario, sous charge non contrôlée, ne qualifient pas les latences extrêmes. Le gain subsiste
après réouverture, mais ne suffit pas à atteindre 100 ms ni à justifier seul un réglage global.
La politique de production reste inchangée ; le frontend et les binaires natifs sont inchangés.

`a1051d8` regroupe maintenant les métadonnées de récupération après l’insertion des nœuds, dans
la transaction existante. Les occurrences cachées et les autres documents restent intacts ; deux
contrats vérifient aussi le rollback complet et la relance. **256 tests catalogue, 194 tests desktop,
Clippy strict et 96/96 cas navigateur** passent. La
[comparaison 50k](../artifacts/v1-finalisation/board-append-batch-2026-10-17/comparison/summary.json)
conserve douze paires par source dans des processus neufs : le p50 baisse de **6,63 % en bibliothèque
et 5,41 % en requête**, avec environ 1,4 Mio de RSS supplémentaires après ajout. Le maximum bibliothèque
augmente de 3,35 à 5,06 s sous charge non contrôlée ; les queues restent non qualifiées. Le regroupement
est conservé, le cache et l’objectif de 100 ms restent inchangés. Le binaire natif est reconstruit,
mais la [tentative ciblée](../artifacts/v1-finalisation/board-append-batch-2026-10-17/native-ui/summary.json)
s’arrête avant tout test, car la session est verrouillée. Le
[diagnostic de focus](../artifacts/v1-finalisation/board-append-batch-2026-10-17/focus-readiness.json)
est prêt via le véritable parcours de persistance et le lanceur de redémarrage existant ; il n’est pas exécuté.

`9818a19` corrige ensuite une perte d’événements de panne lors d’un changement du nombre d’images.
Le propriétaire du polling reste stable pendant les changements de scène ; un statut reçu après
démontage ne déclenche plus de consommation. Les
[cinq nouveaux tests client](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/checkpoint.json)
portent le total à **1 055 tests JavaScript réussis**. Format, lint, typage, React Doctor et **96/96 cas
navigateur** passent. Le banc React production reproduit la perte sur la référence et confirme une
livraison unique sur le candidat, sur 5 000 cycles de changement de scène. Les médianes augmentent
légèrement et certains quantiles restent défavorables ; aucun budget de performance n’est validé.
Le binaire natif est reconstruit. Les
[parcours préparés](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/native-readiness.json)
attendent un nouveau créneau Mac ; aucune campagne native n’est exécutée sur ce commit.

La [nouvelle tentative de focus](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/focus-native/summary.json)
s’arrête avant toute ouverture : le contrôle système signale encore la session verrouillée, **zéro cas exécuté**.
Les parcours de corbeille et de suite générale ne sont pas relancés dans ce créneau.

`dd74dcd` active une [CSP de production et des permissions Tauri minimales](production-content-policy.md).
Les régressions reproduisent les autorisations inutilisées et l’absence de blocage du contenu externe.
`e2eb0bf` conserve aussi le préchargement local de Vite : le cas sans support `modulepreload` échouait
avec zéro chargement réussi, puis passe après ajout de la seule origine applicative à `connect-src`.
Les scripts inline, l’évaluation de texte et les ressources d’une autre origine restent refusés.
Le [bilan de qualification](../artifacts/v1-finalisation/production-csp-2026-10-17/checkpoint.json)
relie **99/99 cas navigateur** sur commit propre, les **1 055 tests JavaScript**, **196 tests desktop**
et Clippy strict aux sources correspondantes. Il distingue les contrôles antérieurs du dernier
ajustement CSP, couvert par les trois nouveaux cas navigateur et les compilations finales.
React Doctor reste à 82/100, sans erreur et avec les 29 avertissements connus.
Les exécutables arm64 de [recette](../artifacts/v1-finalisation/production-csp-2026-10-17/native-build-final/summary.json)
et de [production](../artifacts/v1-finalisation/production-csp-2026-10-17/production-build/summary.json)
sont reconstruits, sans paquet distribué ni qualification WKWebView.
La [campagne préparée](../artifacts/v1-finalisation/production-csp-2026-10-17/native-readiness.json)
couvre sept parcours, dont les miniatures Photo réelles, les événements de sources et les thèmes natifs,
ainsi que les deux phases du diagnostic de focus. Elle attend une nouvelle confirmation de disponibilité.

La [tentative suivante de focus](../artifacts/v1-finalisation/production-csp-2026-10-17/focus-native/summary.json),
à 03:36 UTC, s'arrête également sur le contrôle de session verrouillée, avant ouverture : zéro test exécuté.
La corbeille et la suite native générale ne sont pas lancées. Les
[parcours préparés à jour](../artifacts/v1-finalisation/unsigned-app-2026-10-17/native-readiness.json)
sont désormais liés au binaire de recette reconstruit sur `54b8bd9`.

`54b8bd9` exclut l'ancien exécutable desktop du paquet par défaut, tout en conservant sa compilation
explicite avec `legacy-desktop-binary`. Le test du vrai bundler échoue avant correction lorsqu'une copie
historique existe sur disque, puis passe ; la demande explicite de compatibilité passe aussi.
Le [bilan d'assemblage](../artifacts/v1-finalisation/unsigned-app-2026-10-17/checkpoint.json) relie les
**116 tests du harnais**, les **99/99 cas navigateur** et les reconstructions production/recette sur commit propre.
React Doctor reste à 82/100, zéro erreur et 29 avertissements. Aucun code Rust applicatif n'a changé.
Le `.app` de production corrigé, non signé, contient **14 fichiers**, dont trois exécutables arm64 et ONNX
dans `Contents/Frameworks` ; les octets des composants copiés sont conservés. Le paquet inclut l'icône,
la licence MIT du projet et les sept notices du détecteur. macOS 14 reste un minimum provisoire déclaré,
sans qualification sur cette version. Aucun lancement, installation, signature Developer ID ou notarisation
de ce paquet n'est revendiqué.

L'[inventaire technique des notices](../artifacts/v1-finalisation/unsigned-app-2026-10-17/notice-inventory.json)
collecte **761 fichiers** pour 449 dépendances Rust et 15 paquets JavaScript. Le périmètre Rust inclut
les dépendances de compilation et peut dépasser le contenu réellement embarqué ; le périmètre JavaScript
vient des modules du build Vite de production. **32 paquets** n'ont pas de texte collecté à leur racine.
Cette collecte reste hors du paquet : textes manquants, code tiers inclus dans les crates, modèle embarqué
et obligations propres aux licences doivent encore être examinés avant intégration des notices complètes.

La [collecte élargie et vérifiée](../artifacts/v1-finalisation/distribution-notices-2026-10-17/checkpoint.json)
couvre maintenant **449 dépendances Rust et 25 paquets JavaScript**, en incluant les dépendances normales
et optionnelles des modules Vite. Elle conserve les 761 textes initiaux et rassemble **771 textes à la
racine, sept imbriqués et 70 références aux suppléments**. Un défaut du filtre initial excluait certaines
extensions de licences ; le contrôle de conservation échoue avant correction puis passe sans perte.
Le périmètre reste conservateur : certains composants peuvent être éliminés du binaire final.

Les [sources complémentaires](../third_party/distribution-notices/README.md) couvrent les 32 paquets
initialement sans texte à la racine : **34 fichiers amont vérifiés, 24 contenus distincts** conservés
avec leurs empreintes Git et SHA-256. Aucun paquet de cet inventaire n'est désormais sans matériau collecté,
À ce premier relevé, **14 attributions restaient ouvertes** : la famille Objective-C et `simd_helpers`.
Une déclaration de licence ou un modèle MIT générique ne constitue pas une notice finalisée.
Les cinq archives de sources MPL correspondent au lockfile et à **65 fichiers locaux non modifiés** ;
leurs références sont enregistrées pour préparer la notice de disponibilité.
Cette étape ne modifie ni les 826 entrées de construction suivies, ni les binaires, ni les 14 fichiers
du `.app` non signé. Les notices complètes, leur intégration et la revue des composants imbriqués restent ouvertes.

La [tentative de focus à 04:09 UTC](../artifacts/v1-finalisation/unsigned-app-2026-10-17/focus-native/summary.json)
s'arrête avant ouverture, avec **zéro test exécuté**. Le
[contrôle graphique indépendant](../artifacts/v1-finalisation/unsigned-app-2026-10-17/session-state.json)
confirme le verrouillage et l'écran de connexion au premier plan. La corbeille et la suite native ne sont
pas lancées ; aucun succès de qualification native n'est ajouté. Les sources complémentaires en cours de
préparation sont enregistrées dans le rapport et leurs empreintes restent identiques pendant cette tentative.

L'[examen des composants embarqués](../artifacts/v1-finalisation/embedded-notices-2026-10-17/checkpoint.json)
ajoute une collecte de **dix documents** : bibliothèque standard Rust 1.96.0, licences associées,
fiche et licence du modèle Magika, déclaration du SQLite 3.53.2 embarqué. Les trois exécutables release
portent la même référence source Rust que le toolchain verrouillé. Le modèle correspond au fichier Git
amont et apparaît une fois dans le worker release ; les sources natives examinées correspondent aux
archives Cargo verrouillées. Les notices déjà collectées pour les ponts Swift, BLAKE3, Unicode et `spin`
sont reliées à ces composants. L'inventaire de 140 fichiers candidats dans 15 paquets ne prétend pas
prouver leur présence dans le binaire. À cette étape, les 14 attributions ouvertes, l'intégration des notices et la
qualification du paquet restent à terminer ; aucune source applicative ni aucun binaire n'est modifié.

`c5b209e` ajoute un [collecteur macOS reproductible](../scripts/collect-macos-notices.mjs), hors ligne,
à partir du graphe Cargo, des modules Vite de production et des dépendances npm installées.
Le [bilan vérifié](../artifacts/v1-finalisation/notice-generator-2026-10-17/checkpoint.json) confirme
**138 tests du harnais, dont 22 nouveaux cas, et 99/99 cas navigateur** sur les sources correspondantes.
Le lancement navigateur est complet sur commit propre. Format, lint et typage passent ; React Doctor
reste à 82/100, zéro erreur et 29 avertissements. Une course entre copies de textes identiques est
reproduite par le test puis corrigée par l'écriture ordonnée des fichiers dédupliqués.
Le collecteur refuse une sortie définitive tant que les revues sont ouvertes. Son
[brouillon réel](../artifacts/distribution-notices/draft-jui9pn/NOTICE-DRAFT.md) conserve les **848 références
précédentes**, ajoute **18 références** et vérifie **324 fichiers distincts** pour 474 paquets.
Les empreintes modifiées, références invalides et notices du détecteur manquantes ou dupliquées sont refusées.
Les 826 entrées de construction suivies, les binaires et les 14 fichiers du `.app` restent inchangés ;
à cette étape, la collecte n'est pas intégrée au paquet et les 14 attributions ne sont pas closes.

`7873460` précise les licences et la provenance des notices. La
[revue vérifiée](../artifacts/v1-finalisation/attribution-review-2026-10-17/checkpoint.json) retrouve la
notice MIT historique d'Objective-C et son remplacement dans l'histoire des quatre révisions utilisées.
Le texte est conservé sans inventer d'année ni présenter son titulaire comme l'unique auteur actuel.
MIT est retenue pour quatre crates, Zlib pour les neuf autres qui proposent cette alternative ;
**la réserve amont sur les SDK Apple reste une revue globale bloquante**.
Une attribution par paquet reste ouverte : `simd_helpers`. Ses sept fichiers publiés correspondent à
l'archive verrouillée ; sa source correspond au commit amont. Cargo confirme une macro procédurale,
avec une cible de test distincte. Ce rôle de compilation est affiché et vérifié, sans retirer le paquet
ni son examen de notice de l'inventaire conservateur.

Le [nouveau brouillon](../artifacts/distribution-notices/draft-i0ssxp/NOTICE-DRAFT.md) conserve les
**866 références précédentes**, en ajoute **22**, soit **888 références et 326 textes distincts** pour
474 paquets. Le mode définitif refuse toujours la distribution. **146 tests du harnais, dont 30 cas
collecteur, et 99/99 cas navigateur** passent ; huit cas couvrent les nouveaux choix et leur restitution.
Format, lint et typage passent ; React Doctor reste à 82/100, zéro erreur et 29 avertissements.
Le contrôle initial de preuve excluait à tort la cible de test de `simd_helpers` ; cet échec est conservé,
et le contrôle corrigé distingue les cibles de test du code de la macro. Les 826 entrées de construction,
les binaires et les 14 fichiers du `.app` restent inchangés. Aucun test natif, installation, signature ou
notarisation n'est ajouté à cette qualification.

`5372791` prépare le [contrat pur d'inventaire signé macOS version 2](signed-runtime-inventory-v2.md).
Le [bilan vérifié](../artifacts/v1-finalisation/signed-inventory-v2-2026-10-17/checkpoint.json) compte
**38 tests Rust ciblés** : 26 d'inventaire, dont 15 nouveaux cas, six de disposition et six unitaires
du superviseur. Les fixtures de processus du superviseur ne font pas partie de cette commande.
**146 tests du harnais et 99/99 cas navigateur** passent aussi, avec rustfmt, Clippy, rustdoc,
oxfmt, oxlint et typage ; React Doctor reste à 82/100, zéro erreur et 29 avertissements.

Le parseur exige une ancre externe du manifeste, sépare la provenance ONNX amont des empreintes
après signature, refuse les clés dupliquées et les champs inconnus, et lie l'identité de cache à
l'ensemble des composants. Un vecteur Python indépendant confirme le calcul de l'identité.
Un remplacement entièrement recalculé reste refusé avec l'ancre précédente ; un changement d'ONNX
invalide le cache sans changer le protocole worker. Le parseur version 1 et ses pins sont inchangés.
Un diagnostic Clippy sur un accesseur et une erreur de nom de crate dans le lanceur sont conservés,
puis corrigés sans allowance ni relâchement des tests.

Ce contrat **n'est pas encore branché au lancement**. La revue Astra demandée, le vérificateur natif,
l'ancre compilée, l'environnement du worker et la recette signée restent ouverts. Les binaires et les
14 fichiers du paquet préparé sont inchangés ; 825 des 826 anciennes entrées de construction sont
identiques, le point d'entrée de la crate d'inventaire a changé et deux fichiers Rust ont été ajoutés.
L'ancienne empreinte des sources natives ne correspond donc plus au dépôt : reconstruire et enregistrer
une nouvelle preuve avant la prochaine campagne native, sans écraser les rapports précédents.
Aucune authentification Developer ID, qualification native, installation ou notarisation n'est déduite
de ces tests de contrat.

Les [reconstructions sur `e8b71bb`](../artifacts/v1-finalisation/native-rebuild-2026-10-17/checkpoint.json)
remettent les exécutables production et recette en correspondance avec les sources actuelles.
Le paquet de diagnostic contient 14 fichiers, avec conservation exacte des composants copiés et
architectures arm64 vérifiées. Le paquet précédent est conservé et ses empreintes sont revérifiées.
Les commandes de production et de recette restent distinctes ; l'assemblage ne signe ni ne lance le `.app`.

**Deux intégrations Magika réelles passent**, sans interface : le worker release publie une détection
PNG au catalogue ; sa copie dans une application déplacée charge ONNX depuis `Contents/Frameworks`
et refuse un runtime altéré malgré une copie adjacente valide. Ces essais utilisent le runtime amont
et les contrôles version 1 : ils ne qualifient pas ONNX resigné, Library Validation ou l'application installée.

Les résultats précédents — 38 tests Rust ciblés, 146 tests du harnais et 99 cas navigateur — restent
liés aux mêmes sources de code ; ils ne sont pas rejoués uniquement pour cette reconstruction.
Les [lanceurs natifs préparés](../artifacts/v1-finalisation/native-rebuild-2026-10-17/native-readiness.json)
vérifient les sources, les binaires et le staging du détecteur avant et après chaque parcours.
Leurs scripts sont analysés et la sonde de focus est typée, sans ouvrir l'application.
Focus, corbeille et les sept parcours natifs attendent toujours une nouvelle disponibilité du Mac.
Le parseur d'inventaire signé version 2 reste non activé ; notices finales, signature, installation et
notarisation demeurent ouvertes.

La [tentative de focus sur `c56780f`](../artifacts/v1-finalisation/native-rebuild-2026-10-17/focus-native-next/summary.json)
s'arrête le 17 octobre à 07 h 23, heure de Paris, avant toute ouverture : **zéro test natif exécuté**.
Le [contrôle indépendant CoreGraphics/AppKit](../artifacts/v1-finalisation/native-rebuild-2026-10-17/session-state.json)
confirme une session verrouillée et l'écran de connexion. Corbeille et suite générale ne sont pas lancées.

`2b9bbfb` prépare maintenant le parcours natif de sélection complète : 5 001 fichiers synthétiques
dans deux dossiers temporaires, sélection des identités réelles par le pont E2E existant, puis ajout,
Annuler/Rétablir et réouverture par l'interface. Un lecteur SQLite en lecture seule vérifie chaque
identité de nœud, sa source, son ordre et sa présence dans le profil isolé du lanceur.
Le [bilan de préparation](../artifacts/v1-finalisation/native-large-selection-2026-10-17/checkpoint.json)
compte **150 tests du harnais, dont quatre nouveaux cas, et 99/99 cas navigateur**, avec format,
lint et typage réussis ; React Doctor reste à 82/100, zéro erreur et 29 avertissements.
Le premier contrôle demandait un message d'erreur explicite dans un test ; l'assertion est précisée
sans suppression de règle. Aucun code applicatif, binaire ni fichier du paquet non signé n'a changé.

Le [lanceur natif actualisé](../artifacts/v1-finalisation/native-large-selection-2026-10-17/native-readiness.json)
relie les quatre modes — focus, corbeille, sept cas généraux et ajout 5 001 — à 969 empreintes de
sources et de harnais, ainsi qu'aux binaires et composants conservés. **Le nouveau parcours Tauri
n'a pas été exécuté.** Il ne remplace ni une sélection physique au clavier, ni un redémarrage de
processus, ni une qualification 50k ou du budget de latence. Une session déverrouillée reste nécessaire.

| Lot                     | État actuel                                                                                                                                                                                                                                                                                                                                                                                                                                                             | Prochaine action                                                                                                    |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| P0 Sauvegarde           | `418bb93` et 69 rapports sauvegardés hors du volume de développement ; restauration et empreintes vérifiées.                                                                                                                                                                                                                                                                                                                                                            | Conserver cette sauvegarde ; push après les gates requis.                                                           |
| P1 Référence, F0        | Référence cœur : 862 succès, 3 timeouts, 25 ignorés. Desktop : 196 succès, 10 ignorés par défaut, dont 2 intégrations Magika exécutées séparément avec succès. JavaScript : 1 091 tests cumulés, dont 150 tests du harnais rejoués ; navigateur : 99/99. Catalogue courant : 256 succès, 20 ignorés, sans retry ; timeouts historiques ouverts. Audit npm : zéro vulnérabilité.                                                                                         | Expliquer les timeouts historiques restants et terminer la couverture Rust.                                         |
| P2 Performance, F6      | `a1051d8` : écriture groupée des métadonnées, p50 50k de 2,39 à 2,23 s et de 2,50 à 2,36 s ; environ +1,4 Mio après ajout. Douze paires par source, charge non contrôlée, maximum bibliothèque défavorable. Cache et objectif 100 ms inchangés.                                                                                                                                                                                                                         | Isoler le coût restant des nœuds et index spatiaux ; qualifier les latences extrêmes et les connexions simultanées. |
| P3 Fiabilité native, F1 | 86 tests généraux réussis en deux lots sur `73cecdf` ; premier lancement interrompu par la limite globale. Photo : 4/4 phases ; corbeille ciblée : 2/2. Redémarrage standard toujours rouge : 9 succès, 1 échec de focus, 2 non exécutés.                                                                                                                                                                                                                               | Diagnostiquer le focus via le lanceur éprouvé et conserver une catégorie sûre des erreurs de récupération.          |
| P4 Structure et qualité | `9818a19` conserve les événements worker lors des changements de scène ; cinq tests ajoutés. React Doctor : 82/100, zéro erreur, 29 avertissements complets dont deux faux positifs justifiés ; 18 sur le périmètre modifié.                                                                                                                                                                                                                                            | Qualifier le candidat natif et poursuivre l’examen des 27 diagnostics complets restants.                            |
| P5 Parcours, F2–F5      | Historique 27, commande native et frontend d’ajout complet jusqu’à 50 000 identités implémentés. 1 055 tests JavaScript, 99 cas navigateur et 256 tests catalogue passent. Parcours Tauri 5 001 préparé avec preuve SQLite en lecture seule ; non exécuté, session verrouillée.                                                                                                                                                                                         | Qualifier le parcours Tauri, y compris la sélection hors page, puis traiter le coût des écritures.                  |
| P6 Production, F8       | `e8b71bb` : exécutables production/recette reconstruits, paquet non signé de 14 fichiers arm64, deux intégrations Magika réelles réussies. 150 tests du harnais, 99 cas navigateur. Collecteur : 474 paquets, 888 références, 326 textes ; une attribution par paquet et revue globale SDK Apple ouvertes. Cinq archives MPL vérifiées. Contrat signé v2 préparé : 38 tests Rust ciblés, intégration non activée. Qualification native et distribution signée ouvertes. | Qualifier la CSP native, puis terminer composants signés, notices et paquet autonome.                               |
| P7 Recette macOS, F6–F7 | Pas de candidat installé qualifié sur corpus réel.                                                                                                                                                                                                                                                                                                                                                                                                                      | Performance produit, couleurs, accessibilité, installation, migration et récupération.                              |
| P8 DMG, F8              | Compte et certificat annoncés disponibles ; la recherche depuis l'hôte après déverrouillage ne trouve toujours aucune identité de signature valide dans les trousseaux par défaut.                                                                                                                                                                                                                                                                                      | Résoudre l'accès à l'identité après préparation du paquet, puis signer, notariser et contrôler Gatekeeper.          |
| P9 Windows              | Différé après macOS, sans qualification native actuelle.                                                                                                                                                                                                                                                                                                                                                                                                                | Rejouer les gates sur une machine Windows avant distribution.                                                       |

## Défauts à traiter

- **Reprise multi-source : concurrence corrigée, qualification native encore partielle**. L’échec historique
  retrouve Grille après un seed Photo hors page.
  Le [diagnostic réduit](../artifacts/v1-finalisation/query-resume-2026-10-16/refresh-interleaving/summary.json)
  et les [régressions avant correction](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/tracked-regression-before.log)
  reproduisent l’abandon lors d’un rafraîchissement et l’écrasement ultérieur du signet sauvegardé.
  Le correctif `cd47355` passe les [31 nouveaux cas et les contrôles frontend complets](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/fix-checkpoint.json) :
  les choix utilisateur gagnent, la reprise suit les identités stables et l’échec conserve le signet.
  Le [harnais natif avec barrière](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-baseline-build/summary.json)
  est construit, avec [226 entrées et empreintes binaires vérifiées](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-readiness.json).
  La [comparaison native avant/après](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-fixed-checkpoint.json)
  reproduit Grille après rescan sur `f6a3937`, puis passe les quatre phases sur `c77469d`, sans retry
  ni modification des assertions. Les 226 entrées dynamiques et les binaires sont vérifiés pour chaque parcours.
  Le diagnostic antérieur `f86dede` passait ses deux phases avant les rafraîchissements ; il ne prouve
  donc pas à lui seul le lien causal. La nouvelle comparaison établit le défaut de concurrence contrôlé,
  sans attribuer tous les incidents antérieurs à cette cause. `73cecdf` retire la trace
  `[DEBUG-iv-source-resume]` et conserve la barrière E2E pour la régression permanente. Les quatre phases
  Photo passent à nouveau dans la suite standard. La couverture générale atteint ensuite 86 cas réussis
  en deux lots ; le premier lancement reste incomplet.
- **Focus natif** : la préparation de persistance échoue avant les écritures sur `73cecdf`.
  L’application est inactive, la fenêtre n’est ni key ni main et le document est caché, alors que le
  Mac est encore déverrouillé. L’[analyse](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/focus-analysis.json)
  distingue cet échec du verrouillage ultérieur. Il faut observer l’instance visée par LaunchServices
  et la séquence d’activation ; la cause n’est pas encore établie. Le
  [diagnostic ciblé](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/focus-launch-analysis.json)
  s’arrête avant le démarrage de WebDriver, sans cas exécuté ni état de focus recueilli. Le code 0
  concerne le lanceur Node/open et ne démontre pas un crash natif. Aucun retry d’activation n’est ajouté.
- **Smoke partagé** : le dépôt de dossiers voit quatre images au lieu d'une, puis la reprise de renommage
  et la note ne trouvent pas leur sélection. Avec des profils neufs, dépôt et note passent ; la reprise
  atteint la récupération native puis échoue avec `rename startup recovery failed`.
  Ce même scénario passe dans la nouvelle campagne générale, sans correctif de récupération : l’ancien
  échec reste inexpliqué. Le [prochain diagnostic préparé](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/rename-recovery-next-probe.json)
  doit conserver une catégorie d’erreur sûre à cette frontière, sans exposer les chemins. Les trois cas sont
  séparés en fichiers indépendants, avec leurs assertions et délais conservés : les 34 cas concernés passent.
  L'échec isolé de récupération reste inexpliqué et ouvert malgré ce passage réussi.
- **Rust et performance** : le coût du hachage de test est réduit ; le double ajout 50k passe désormais
  en 37,994 s dans une suite catalogue de 253 succès. Les timeouts historiques du double ajout, de Scale 50k,
  de Translate 50k et du cycle de renommage de 1 000 fichiers restent documentés et non tous expliqués.
  La rétention d'historique, le focus natif et la création de session Chrome conservent aussi
  des échecs intermittents historiques inexpliqués. Un passage réussi ne les ferme pas.

## Preuves principales

- [Disposition du détecteur dans le paquet macOS](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/checkpoint.json) :
  80 fichiers natifs et 441 entrées frontend vérifiés sur `d873cde`. Les régressions du
  [superviseur](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/regression-before/summary.json)
  et du [worker](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/worker-regression-before/summary.json)
  échouent avant correction. Les [46 tests des composants](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/first-core-tests/summary.json)
  passent, avec un test ignoré ; les [194 tests desktop](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/accepted-desktop-tests/summary.json)
  passent, avec dix tests ignorés dans cette commande. Deux de ces derniers sont ensuite activés :
  [détection PNG réelle et publication au catalogue](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/native-detector/summary.json),
  en dossier plat puis en disposition déplacée `MacOS/Frameworks`, avec refus d’un runtime altéré.
  La [compilation de production](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/production/summary.json)
  réussit en 162,33 s ; le [navigateur](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/browser/summary.json)
  passe 96/96. Le [premier refus Clippy](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/first-clippy/summary.json)
  est conservé, puis [corrigé sans allowance](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/accepted-clippy/summary.json).
  Les 1 038 tests JavaScript restent reliés aux [sources inchangées](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/frontend-source-identity.json).
  Cette preuve porte sur le détecteur natif ; elle ne qualifie pas encore l’application complète installée et signée.
- [Protection de la compilation de production](../artifacts/v1-finalisation/distribution-build-2026-10-17/checkpoint.json) :
  442 entrées sources vérifiées sur `609b970`, binaires natifs E2E précédents inchangés.
  La [qualité](../artifacts/v1-finalisation/distribution-build-2026-10-17/quality-accepted/summary.json)
  passe format, lint, types, **1 038 tests JavaScript**, Clippy strict et contrôle de la frontière frontend.
  Les [refus Cargo réels](../artifacts/v1-finalisation/distribution-build-2026-10-17/native-rejections/summary.json)
  couvrent la fonctionnalité E2E et le profil debug ; le code 101 est attendu dans ces deux cas.
  La [compilation de production](../artifacts/v1-finalisation/distribution-build-2026-10-17/production/summary.json)
  produit trois exécutables `arm64` sans bundle, avec empreintes ; le
  [navigateur](../artifacts/v1-finalisation/distribution-build-2026-10-17/browser/summary.json) passe **96/96**.
  La [régression avant correction](../artifacts/v1-finalisation/distribution-build-2026-10-17/native-guard-before.log)
  conserve cinq échecs et deux succès. Les premiers refus de
  [lint](../artifacts/v1-finalisation/distribution-build-2026-10-17/quality-first/summary.json) et de
  [contrat de commande obsolète](../artifacts/v1-finalisation/distribution-build-2026-10-17/quality-final/summary.json)
  restent conservés après correction. Aucune qualification native de ces exécutables de production n’est revendiquée.
- [Campagne native après déverrouillage](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/native-followup-checkpoint.json) :
  435 entrées dynamiques et les deux binaires inchangés, checkout `abc82c2` limité à la documentation
  depuis le build `73cecdf`. [Premier lot](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/native-general/summary.json) :
  80 tests réussis, 38 fichiers complets, timeout global à 15 minutes pendant les thèmes, code 124.
  [Complément](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/native-general-tail/summary.json) :
  six tests réussis dans les quatre fichiers restants ; seuls les thèmes interrompus sont répétés.
  Au total : **86 tests réussis, 42 fichiers couverts**, sans clôture de la campagne interrompue.
  [Corbeille](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/native-trash-available/summary.json) :
  deux phases réussies en 18,45 s, avec restauration exacte après redémarrage.
  [Focus](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/focus-diagnostic/summary.json) :
  échec de lancement avant WebDriver, zéro test et zéro observation ; la préparation statique passait.
  Le smoke de 31 cas, le renommage de 5 001 fichiers avec annulation et la récupération de renommage
  passent cette fois. Les anciens échecs et la qualification du paquet installé restent ouverts.

- [`73cecdf` : régression Photo permanente sans trace temporaire](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/checkpoint.json) :
  435 entrées frontend et harnais vérifiées. [Qualité](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/quality-accepted/summary.json) :
  format, lint, types, **1 000 tests JavaScript**, React Doctor inchangé et contrôles E2E absents de production.
  [Navigateur : 96/96](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/browser/summary.json),
  sans erreur Vite ni réoptimisation, sur commit propre. Les premiers refus
  [de lint](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/quality-first/summary.json)
  et [d’une hypothèse de publication dans le nouveau test](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/quality-final/summary.json)
  sont conservés et corrigés.
  La [campagne native de redémarrage](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/native-restart/summary.json)
  reste rouge : [9 phases réussies, une échouée, deux non exécutées](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/restart-analysis.json).
  Les quatre phases Photo passent ; le défaut de focus et le verrouillage ont des preuves distinctes.
  La suite native générale est ensuite lancée après confirmation de disponibilité du Mac, avec les limites détaillées ci-dessus.

- [`c77469d` : empreinte d’état réservée aux tests](../artifacts/v1-finalisation/append-timeout-2026-10-17/checkpoint.json) :
  timeout original reproduit à 60 secondes, avant la fin de la première empreinte ; trois nouvelles
  régressions vérifient les types, les frontières et les huit tables. Rustfmt, Clippy strict et **253 tests
  catalogue** passent ; 19 diagnostics sont ignorés par défaut. Les 81 fichiers catalogue et 398 fichiers
  frontend correspondent aux preuves. Le [diagnostic final](../artifacts/v1-finalisation/append-timeout-2026-10-17/candidate-final/summary.json)
  mesure le test isolé à 35,807 s, et la [suite complète](../artifacts/v1-finalisation/append-timeout-2026-10-17/full-catalogue/summary.json)
  à 37,994 s pour ce cas, avec le parallélisme par défaut. Le timeout initial et le premier refus Clippy
  restent conservés. Aucun changement de cache, logique applicative ou budget.

- [Comparaison native Photo contrôlée](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-fixed-checkpoint.json) :
  témoin `f6a3937` réussi, variante rescan échouée avec `focus` attendu et `grid` reçu ; cet échec de référence
  reste conservé. Le [candidat compilé sur commit propre](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-fixed-build/summary.json)
  passe ensuite [le témoin](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-fixed-control/summary.json)
  et [le rescan](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-fixed-watch-refresh/summary.json) :
  quatre phases, Photo hors page, sélection complète, ancre, sources surveillées, renderer et retour Grille.
  La trace corrigée montre le rafraîchissement terminé avant la reprise réussie. Les temps sont diagnostiques,
  pas des mesures produit ; la campagne native générale n’est pas remplacée par ces cas ciblés.

- [`15b161b` : quatre comparaisons cache/compteurs SQL](../artifacts/v1-finalisation/board-append-sql-2026-10-17/checkpoint.json) :
  quatre chauffes et six mesures par variante, quarante catalogues neufs par cas ; ordre et Annuler/Rétablir
  exacts, intégrité vérifiée. Les quantiles sont recalculés, 80 fichiers catalogue et 398 fichiers frontend
  reliés aux preuves ; binaires Photo `f6a3937` préservés. [Qualification ciblée](../artifacts/v1-finalisation/board-append-sql-2026-10-17/quality-final/summary.json) :
  cinq tests réussis, un diagnostic ignoré par défaut, rustfmt, Clippy strict et compilation optimisée.
  Le [premier refus Clippy](../artifacts/v1-finalisation/board-append-sql-2026-10-17/quality-first/summary.json)
  est conservé ; visibilité et documentation corrigées sans suppression de règle.
  Les [rapports bruts](../artifacts/v1-finalisation/board-append-sql-2026-10-17/diagnostics/summary.json)
  conservent aussi le p95 requête défavorable. Aucun nouveau passage de la suite catalogue complète ni
  du natif ; leurs défauts restent ouverts. Le [diagnostic du timeout 50k](../artifacts/v1-finalisation/board-append-sql-2026-10-17/next-timeout-diagnostic.json)
  a depuis été exécuté et son résultat figure dans le checkpoint `c77469d` ci-dessus.

- [`e77d11f` : six diagnostics détaillés des écritures](../artifacts/v1-finalisation/board-append-writes-2026-10-16/checkpoint.json) :
  quantiles recalculés depuis les mesures brutes, cinq sous-phases et leurs comptes vérifiés, 79 fichiers
  catalogue et 398 fichiers frontend reliés aux preuves. À 50k, insertion des nœuds à 69–70 % et sources
  à 28–29 % du temps d’écriture ; l’agrégat d’insertion inclut plusieurs index, les triggers et les bornes.
  [Qualification ciblée et Clippy](../artifacts/v1-finalisation/board-append-writes-2026-10-16/quality-final/summary.json),
  [contre-épreuve d’attribution](../artifacts/v1-finalisation/board-append-writes-2026-10-16/attribution-counterproof/summary.json)
  et [suite catalogue : 246 succès, un timeout, 18 ignorés](../artifacts/v1-finalisation/board-append-writes-2026-10-16/quality-first/summary.json).
  Le timeout touche le double ajout 50k ; les timeouts historiques de Scale/Translate restent ouverts.
  Aucun changement de logique de production ni de budget, aucune nouvelle qualification native.

- [`cd47355` : consolidation du correctif Photo](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/fix-checkpoint.json) :
  398 empreintes de fichiers vérifiées ; [format, lint, types, 996 tests JavaScript, React Doctor et frontière de production](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/fix-quality-boundary/summary.json)
  réussis. React Doctor conserve 82/100, zéro erreur et 29 avertissements complets, 18 sur le périmètre modifié.
  [Navigateur : 96/96 cas sur commit propre](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/browser-fix/summary.json),
  sans erreur Vite ni réoptimisation. Les 31 nouveaux cas couvrent les trois étapes I/O, les choix au clavier,
  la révision avancée, les réponses tardives, la borne de reprise et la conservation du signet après erreur.
  La comparaison Tauri ciblée est maintenant acquise sur `c77469d` ; les autres échecs intermittents
  historiques et la campagne générale restent ouverts.
- [`f6a3937` : barrière E2E qualifiée](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/quality-final/summary.json),
  [contre-épreuve de sa mise en attente](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/counterproof/summary.json)
  et [96/96 cas navigateur avant correction applicative](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/browser-baseline/summary.json).
  La réponse native reste inchangée ; seul son retour est retenu une fois, avec expiration explicite.
  Ce binaire a servi à la comparaison native de référence avant construction du candidat corrigé.

- [`83cf53b` : consolidation des six diagnostics optimisés](../artifacts/v1-finalisation/board-append-phases-2026-10-16/fresh-checkpoint.json)
  et [campagne complète](../artifacts/v1-finalisation/board-append-phases-2026-10-16/diagnostics-fresh/summary.json) :
  300, 5 001 et 50 000 éléments, bibliothèque et requête sur deux sources. Empreintes des 79 fichiers du
  périmètre catalogue et des 310 fichiers frontend vérifiées ; quantiles recalculés depuis les mesures brutes.
  Les écritures représentent 92,9 % du temps instrumenté retenu en bibliothèque 50k et 90,2 % en requête 50k.
  Ces phases incluent les triggers spatiaux et les métadonnées de source ; leur répartition interne reste à mesurer.
  [Qualification du montage à catalogues indépendants](../artifacts/v1-finalisation/board-append-phases-2026-10-16/fixture-quality-final/summary.json) :
  format, tests ciblés, Clippy strict et build optimisé passent. La suite catalogue complète reste rouge.

- [Qualification du banc de phases](../artifacts/v1-finalisation/board-append-phases-2026-10-16/quality-final/summary.json) :
  tests ciblés, format, Clippy strict et check desktop passent. La suite catalogue reste rouge :
  244 succès, trois timeouts à 60 secondes, 18 tests ignorés, sans retry.
  [Observation de charge du Mac](../artifacts/v1-finalisation/board-append-phases-2026-10-16/host-observation.json) :
  autour de 40 pendant un timeout ; corrélation observée, cause non établie.

- [Diagnostic natif Photo, deux phases réussies](../artifacts/v1-finalisation/query-resume-2026-10-16/native-diagnostic/summary.json)
  et [trace de reprise](../artifacts/v1-finalisation/query-resume-2026-10-16/native-diagnostic/source-query-resume-verify.json) :
  sources du checkout figé et empreintes binaires inchangées, profil isolé, aucun retry. Reprise terminée à
  285 ms depuis l’enregistrement de la trace ; premier rafraîchissement à 3 764 ms. Ces temps sont diagnostiques.
  Le [scénario d’entrelacement suivant](../artifacts/v1-finalisation/query-resume-2026-10-16/next-interleaving-diagnostic.json)
  dispose désormais de sa comparaison native avant/après, liée ci-dessus.

- [Deux faux positifs React Doctor vérifiés](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/loading-warning-triage.json) :
  `setLoading(false)` et `setPending(false)` dans `use-trash-history.ts` sont dans le `finally` de leur propre
  fonction. Aucune suppression de règle ni modification applicative ; cette vérification ne prouve pas
  l’absence de tout autre défaut dans ce hook.

- [`fce36be` : preuves consolidées du client React de test](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/checkpoint.json),
  [956 tests JavaScript, format, lint, types et React Doctor](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/quality-final/summary.json)
  et [96/96 cas navigateur](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/browser/summary.json).
  Les 310 empreintes vérifiées correspondent au candidat propre ; aucune erreur Vite ni réoptimisation.
  [La mutation du garde de démontage](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/mutation/summary.json)
  fait échouer le nouveau test, puis les neuf cas passent après restauration exacte du hook.
- [Dépendance de test jsdom 29.1.1](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/dependency-delta.json) :
  37 paquets ajoutés uniquement en développement, aucune version existante modifiée, moteurs déclarés compatibles
  avec Node 22.18.0. Exécution vérifiée sur Node 22.23.2 ; [audit npm sans vulnérabilité](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/quality-final/audit.log).
  Les [contrôles de frontière production/E2E](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/quality-final/production-frontend.json) passent.

- [`f13b5ad` : preuves consolidées du raccordement de sélection complète](../artifacts/v1-finalisation/board-source-append-2026-10-16/frontend-checkpoint.json)
  et [96/96 cas navigateur](../artifacts/v1-finalisation/board-source-append-2026-10-16/append-browser-final/summary.json) :
  bibliothèque de 300 identités, requête de 5 001 identités et assertions de sélection hors page, d’ordre,
  d’Annuler/Rétablir et de réouverture. Ce navigateur utilise des adaptateurs synthétiques ; la qualification Tauri reste ouverte.
- [Frontière frontend : format, lint, types, 954 tests JavaScript et React Doctor](../artifacts/v1-finalisation/board-source-append-2026-10-16/frontend-quality-browser-fixture/summary.json),
  [frontière native : format, Clippy strict et 194 tests desktop, 9 ignorés](../artifacts/v1-finalisation/board-source-append-2026-10-16/desktop-boundary-final/summary.json)
  et [contrôles E2E exclus de production](../artifacts/v1-finalisation/board-source-append-2026-10-16/frontend-production-browser-fixture/production-frontend.json).
  Ce rapport antérieur conservait une erreur dans le test de changement de bibliothèque, corrigée et requalifiée dans `fce36be`.
- [Premier parcours navigateur, 95/96](../artifacts/v1-finalisation/board-source-append-2026-10-16/append-browser-first/summary.json) :
  le montage agrégé attendait l’ordre du renderer natif absent du navigateur. `f13b5ad` fournit la sélection depuis
  le catalogue synthétique, sans hydrater les images hors page ni modifier les assertions ou délais du parcours.
- [Sauvegarde indépendante vérifiée](../artifacts/v1-finalisation/recovery-2026-10-16/candidate-418bb93-independent-copy.json).
- [Suite Rust cœur](../artifacts/v1-finalisation/core-quality-2026-10-16/nextest/summary.json),
  [documentation stricte](../artifacts/v1-finalisation/core-quality-2026-10-16/documentation/summary.json)
  et [doc-tests](../artifacts/v1-finalisation/core-quality-2026-10-16/doctests/summary.json) : 41 crates sans exemple exécutable.
- [Politique de dépendances](../artifacts/v1-finalisation/core-quality-2026-10-16/machete-policy/summary.json),
  [audit initial](../artifacts/v1-finalisation/core-quality-2026-10-16/dependency-advisories/summary.json)
  et [audit npm corrigé, tests et bundles](../artifacts/v1-finalisation/core-quality-2026-10-16/npm-quality/summary.json).
- [Navigateur sur `65815a2` : 94 cas réussis](../artifacts/v1-finalisation/core-quality-2026-10-16/npm-browser/summary.json).
- [`f241da1` : navigateur instrumenté, 94 cas réussis](../artifacts/v1-finalisation/query-resume-2026-10-16/browser/summary.json),
  [51 tests ciblés, types, lint, format et React Doctor](../artifacts/v1-finalisation/query-resume-2026-10-16/trace-quality-isolated/summary.json),
  [trace exclue de production](../artifacts/v1-finalisation/query-resume-2026-10-16/trace-quality-isolated/production-frontend.json)
  et [binaire de diagnostic construit](../artifacts/v1-finalisation/query-resume-2026-10-16/native-build/summary.json).
- [Rust desktop sur `f241da1`](../artifacts/v1-finalisation/core-quality-2026-10-16/desktop/summary.json) :
  check et Clippy sur toutes les cibles et fonctionnalités, tests de bibliothèque, documentation stricte.
- [Couverture unitaire frontend sur `f241da1`, 743 tests réussis](../artifacts/v1-finalisation/core-quality-2026-10-16/frontend-coverage/summary.json) :
  47,47 % des lignes et 48,07 % des branches dans le périmètre configuré (hooks, services, stores et contrats).
  Ce rapport n'instrumente pas les E2E et n'introduit aucun nouveau seuil de validation.
- [`2c4f390` : build natif et empreintes](../artifacts/v1-finalisation/session-unlocked-2026-10-16/native-build/summary.json),
  [39 fichiers généraux, 86 cas](../artifacts/v1-finalisation/session-unlocked-2026-10-16/native-general/summary.json)
  et [10 phases de redémarrage](../artifacts/v1-finalisation/session-unlocked-2026-10-16/native-restart/summary.json).
- [Diagnostic des trois cas avec profils indépendants](../artifacts/v1-finalisation/session-unlocked-2026-10-16/smoke-isolated/summary.json).
- [Extraction sans changement des assertions ni des entrées applicatives](../artifacts/v1-finalisation/smoke-isolation-2026-10-16/extraction.json),
  [75 tests du harnais, types, lint et format](../artifacts/v1-finalisation/smoke-isolation-2026-10-16/quality/summary.json)
  et [34 cas natifs ciblés réussis](../artifacts/v1-finalisation/smoke-isolation-2026-10-16/native/summary.json).
- [5 001 fichiers renommés puis restaurés](../artifacts/v1-finalisation/session-unlocked-2026-10-16/native-general/large-query-rename-panel-proof.json).
- [Commande native d’ajout complet : format, Clippy strict, check desktop et 245 tests catalogue](../artifacts/v1-finalisation/board-source-append-2026-10-16/append-quality-final/summary.json) :
  17 tests ignorés ; sources modifiées depuis `b46f7c1`, avec empreintes stables. Les neuf nouveaux scénarios
  couvrent les deux résolveurs, 300 / 5 001 / 50 000 identités, l’atomicité, la capacité et les reçus.
  La qualification du parcours utilisateur et de son budget de performance reste ouverte ; les premiers
  diagnostics optimisés figurent ci-dessus.
- [`2a7b7f4` : preuves consolidées du socle d’historique](../artifacts/v1-finalisation/board-source-append-2026-10-16/presence-checkpoint.json)
  et [94 cas navigateur réussis](../artifacts/v1-finalisation/board-source-append-2026-10-16/presence-browser/summary.json),
  avec sources inchangées, sans erreur Vite ni rechargement de dépendances.
- [Historique de présence : format, Clippy strict et 236 tests catalogue réussis](../artifacts/v1-finalisation/board-source-append-2026-10-16/presence-quality-first/summary.json),
  dont 11 régressions nouvelles ; 17 tests volontairement ignorés. Ces preuves portent sur les sources modifiées
  depuis `f86dede`, avec empreintes stables. Le replay 300 / 5 001 / 50 000 utilise un montage de catalogue
  synthétique ; il ne valide pas encore la future commande de résolution de sélection.
- [Refus réel du schéma 27 par le lecteur 26](../artifacts/v1-finalisation/board-source-append-2026-10-16/reader-compatibility/summary.json) :
  catalogue et mode de journal inchangés ; la migration conserve les historiques legacy.
- [Contrat Moodboards retenu](plans/2026-10-16-board-selection-append-review.md)
  et [revue Astra en lecture seule](../artifacts/v1-finalisation/board-append-review-2026-10-16/astra-review.json).
- [Recherche d'identités de signature depuis l'hôte déverrouillé](../artifacts/v1-finalisation/packaging-2026-10-16/developer-id-unlocked-host.json)
  : zéro identité valide dans la recherche par défaut, sans export de clé ni conservation des noms ou empreintes.

## Exécution et livraison

Toutes les campagnes sont locales, gérées par Portly. Utiliser Node 22.23.2, `.venv/bin/python` et
`.cache/quality-tools/bin` avant les outils globaux. Les tests natifs nécessitent une session macOS déverrouillée.
Les campagnes natives et de performance restent séquentielles ; la charge d'autres projets n'est pas maîtrisée.
La stratégie complète figure dans [quality-strategy.md](quality-strategy.md).

La commande `npm run build:production:desktop` exige un arbre Git propre et un environnement sans
variables E2E ni surcharges Cargo/compilateur ou Tauri recensées par la politique de production.
Seul l’argument facultatif `-- --target <triple Rust>` est accepté. La lancer comme job Portly depuis
la racine du dépôt. Elle compile le worker en release, puis l’application avec `--no-bundle`, vérifie
la provenance Git en fin de compilation et écrit ses rapports assainis sous `artifacts/production-build/`.
Elle ne produit pas encore le DMG.

Les plafonds, délais et budgets restent inchangés. Le DMG exige encore la qualification du paquet installé,
les notices du contenu embarqué et une identité de signature utilisable. Aucune distribution ni publication n'a été effectuée.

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
La dernière suite catalogue donne **246 succès, un timeout et 18 tests ignorés** ; les anciens timeouts
restent ouverts malgré le passage de Scale et Translate dans cette campagne.

Le diagnostic `15b161b` compare maintenant le cache SQLite courant (2 000 Kio) à 64 Mio dans un même
binaire optimisé. À 50k, les médianes passent de **3,16 à 1,74 s en bibliothèque** et de **2,43 à 1,75 s
en requête**, avec les mêmes compteurs SQL. Le p95 requête augmente cependant de **3,13 à 3,67 s** dans
cette série sous charge non contrôlée. À 5 001 éléments, les médianes restent presque identiques.
Le réglage de production reste inchangé : il faut encore vérifier le gain après réouverture du catalogue
et mesurer la mémoire dans des processus neufs. L’objectif de 100 ms reste non atteint.

Le harnais `f6a3937` permet maintenant de retenir une vraie réponse de sélection E2E pendant un rescan ;
il est absent de production. Le correctif applicatif `cd47355` distingue ce rafraîchissement d’un choix
utilisateur, réconcilie la reprise au plus trois fois et protège le signet après un échec.
**996 tests JavaScript, dont 31 nouveaux cas de concurrence, et 96/96 cas navigateur** passent.
La comparaison native contrôlée n’a pas encore été exécutée ; le binaire `f6a3937` reste conservé pour
la référence avant correction. Le défaut natif historique reste ouvert.

| Lot                     | État actuel                                                                                                                                                                                                                                                                           | Prochaine action                                                                                                    |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| P0 Sauvegarde           | `418bb93` et 69 rapports sauvegardés hors du volume de développement ; restauration et empreintes vérifiées.                                                                                                                                                                          | Conserver cette sauvegarde ; push après les gates requis.                                                           |
| P1 Référence, F0        | Référence cœur : 862 succès, 3 timeouts, 25 ignorés. Desktop courant : Clippy strict, 194 tests réussis, 9 ignorés. JavaScript : 996 tests ; navigateur : 96/96. Catalogue récent : 246 succès, 1 timeout, 18 ignorés ; timeouts historiques ouverts. Audit npm : zéro vulnérabilité. | Diagnostiquer le timeout restant et les timeouts historiques, puis terminer la couverture Rust.                     |
| P2 Performance, F6      | Quatre comparaisons SQLite sur `15b161b`. À 50k, médianes améliorées avec 64 Mio, mais p95 requête dégradé à 3,67 s. Compteurs SQL inchangés ; coût mémoire non isolé. Réglage de production et budget inchangés.                                                                     | Vérifier le cache après réouverture, dans des processus neufs ; profiler séparément le timeout 50k.                 |
| P3 Fiabilité native, F1 | Référence native : 83/86 cas généraux, 9/10 phases de redémarrage ; 34/34 cas isolés. Correctif Photo `cd47355` : 31 régressions, 996 tests JS et 96/96 cas navigateur réussis. Comparaison native reprise/rescan encore à faire ; défauts historiques ouverts.                       | Comparer le binaire natif avant/après correction avec rescan contrôlé ; diagnostiquer la récupération de renommage. |
| P4 Structure et qualité | React Doctor complet : 82/100, zéro erreur et 29 avertissements, dont deux faux positifs justifiés. Périmètre modifié : 82/100, zéro erreur et 18 avertissements.                                                                                                                     | Examiner les 27 autres diagnostics complets ; ne pas confondre les deux périmètres.                                 |
| P5 Parcours, F2–F5      | Historique 27, commande native et frontend d’ajout complet jusqu’à 50 000 identités implémentés. 996 tests JavaScript et 96 cas navigateur passent. Diagnostic d’ajout/Annuler/Rétablir terminé aux trois tailles ; double ajout 50k encore en timeout dans la suite catalogue.       | Qualifier le parcours Tauri et traiter le coût des écritures.                                                       |
| P6 Production, F8       | Contrôles E2E exclus du bundle de production ; dépendances npm corrigées et bundles vérifiés. Bundle Tauri désactivé, CSP et intégration ONNX signée encore à faire.                                                                                                                  | Préparer worker, composants signés, CSP, notices et paquet autonome.                                                |
| P7 Recette macOS, F6–F7 | Pas de candidat installé qualifié sur corpus réel.                                                                                                                                                                                                                                    | Performance produit, couleurs, accessibilité, installation, migration et récupération.                              |
| P8 DMG, F8              | Compte et certificat annoncés disponibles ; la recherche depuis l'hôte après déverrouillage ne trouve toujours aucune identité de signature valide dans les trousseaux par défaut.                                                                                                    | Résoudre l'accès à l'identité après préparation du paquet, puis signer, notariser et contrôler Gatekeeper.          |
| P9 Windows              | Différé après macOS, sans qualification native actuelle.                                                                                                                                                                                                                              | Rejouer les gates sur une machine Windows avant distribution.                                                       |

## Défauts à traiter

- **Reprise multi-source** : l’échec historique retrouve Grille après un seed Photo hors page.
  Le [diagnostic réduit](../artifacts/v1-finalisation/query-resume-2026-10-16/refresh-interleaving/summary.json)
  et les [régressions avant correction](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/tracked-regression-before.log)
  reproduisent l’abandon lors d’un rafraîchissement et l’écrasement ultérieur du signet sauvegardé.
  Le correctif `cd47355` passe les [31 nouveaux cas et les contrôles frontend complets](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/fix-checkpoint.json) :
  les choix utilisateur gagnent, la reprise suit les identités stables et l’échec conserve le signet.
  Le [harnais natif avec barrière](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-baseline-build/summary.json)
  est construit, avec [226 entrées et empreintes binaires vérifiées](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-readiness.json).
  Sa comparaison témoin/rescan reste à exécuter, puis à rejouer sur un candidat corrigé.
  Le diagnostic antérieur `f86dede` passait ses deux phases avant les rafraîchissements ; il ne prouve
  donc pas le lien causal avec l’échec historique. L’instrumentation `[DEBUG-iv-source-resume]` reste à retirer après diagnostic.
- **Smoke partagé** : le dépôt de dossiers voit quatre images au lieu d'une, puis la reprise de renommage
  et la note ne trouvent pas leur sélection. Avec des profils neufs, dépôt et note passent ; la reprise
  atteint la récupération native puis échoue avec `rename startup recovery failed`. Les trois cas sont
  séparés en fichiers indépendants, avec leurs assertions et délais conservés : les 34 cas concernés passent.
  L'échec isolé de récupération reste inexpliqué et ouvert malgré ce passage réussi.
- **Rust et performance** : le double ajout 50k dépasse aussi le délai dans la dernière campagne catalogue,
  après un passage antérieur en 37,686 s. Scale 50k, Translate 50k et le cycle de renommage de 1 000 fichiers dépassent
  60 secondes. La rétention d'historique, le focus natif et la création de session Chrome conservent aussi
  des échecs intermittents historiques inexpliqués. Un passage réussi ne les ferme pas.

## Preuves principales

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
  est préparé, pas encore exécuté.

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
  La qualification Tauri et les échecs intermittents historiques restent ouverts.
- [`f6a3937` : barrière E2E qualifiée](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/quality-final/summary.json),
  [contre-épreuve de sa mise en attente](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/counterproof/summary.json)
  et [96/96 cas navigateur avant correction applicative](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/browser-baseline/summary.json).
  La réponse native reste inchangée ; seul son retour est retenu une fois, avec expiration explicite.
  Le binaire compilé est conservé comme référence, sans nouvelle ouverture native à ce stade.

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
  a désormais un harnais implémenté et compilé dans `f6a3937` ; sa comparaison native reste à exécuter.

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

Les plafonds, délais et budgets restent inchangés. Le DMG exige encore la qualification du paquet installé,
les notices du contenu embarqué et une identité de signature utilisable. Aucune distribution ni publication n'a été effectuée.

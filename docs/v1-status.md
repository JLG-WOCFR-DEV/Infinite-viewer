# État de livraison V1

> **V1 gelée depuis le 24 octobre 2026.** Aucun nouveau lot V1 Tauri ne démarre. Seuls continuent les correctifs
> dans les crates Rust que la v2 réutilisera, chacun avec sa régression. L'app Tauri reste la référence fonctionnelle
> jusqu'à la parité de la phase 5 de la v2. La décision et le sort des lots S0 et L1–L9 sont dans
> `docs/plans/2026-10-24-phase-1-fondations.md`, section 1, sur la branche `claude/phase1-plan`.
>
> Le lot S0 (session native, UI de statut et récupération) est **parqué** sur cette branche par le commit qui pose ce
> bandeau, sans fusion (décision D3). Il est rangé tel quel : compilation Rust, tests Rust, Clippy, binaire et
> parcours Tauri n'ont pas été rejoués. La logique de session sera reprise en phase 6 de la v2. Le contenu ci-dessous
> décrit l'état au 20 octobre et n'est plus mis à jour.

Mis à jour le 20 octobre 2026. **La V1 n'est pas qualifiée pour distribution.**
Périmètre confirmé : **Photo, Grille et Moodboards** ; première livraison macOS Apple Silicon,
DMG signé et notarisé, projet sous licence [MIT](../LICENSE). Windows vient ensuite sur une machine réelle.

Le [plan Sol 6.1 / Astra](plans/2026-10-16-v1-execution-sol-6-1.md) conserve les lots P0–P9.
La [roadmap](plans/2026-10-10-v1-finalisation-roadmap.md) définit les exigences F0–F8.
Les résultats détaillés et les échecs antérieurs restent dans les journaux
[du 16 octobre](v1-status-history-2026-10-16.md) et [du 17 octobre](v1-status-history-2026-10-17.md).
Les preuves ci-dessous ont des portées distinctes ; aucun total cumulé ne vaut recette finale.

## Référence actuelle

- **Application** : le candidat E2E arm64 est reconstruit sur `5e061c7`, avec le propriétaire natif de
  checkpoint après installation du board et la sauvegarde atomique caméra/sélection au départ et à la fermeture, sur le schéma 28
  (déclenchements automatiques et reprise intégrée encore absents), coordination native de la croix
  et de Quitter, décision corrélée sur les brouillons, arrêt explicite des workers et propriété native des tâches
  de sources et de fichiers après disparition de l’IPC, drainage des producteurs documentaires
  avant remplacement de scène, protection des brouillons
  de notes, publication des révisions caméra, conservation des pages et registre des écritures
  incertaines des Moodboards, propriété exclusive du catalogue et rejet des publications de fichiers
  obsolètes et conservation des signets sources lors d’une panne temporaire de reprise. Création et édition de notes restent raccordées au catalogue,
  avec placement capturé dans la caméra native. Le texte utilise le worker,
  le cache GPU et le partage des uploads déjà intégrés.
  [Compilation et empreintes du candidat courant](../artifacts/v1-finalisation/session-activation-2026-10-18/native-ready.json).
  Les trois exécutables et dix composants sont vérifiés. Ce candidat n'a pas exécuté la recette Tauri ;
  la visibilité du texte dans une vraie fenêtre reste à qualifier. Les dépendances de texte sont désormais
  utilisées en production : les notices de 492 paquets sont collectées ; les revues restantes et leur
  intégration au paquet restent ouvertes. La mise à jour des notices ne change aucun exécutable.
  Les exécutables production restent sur `984b4a0`, avec le diagnostic de reprise du renommage. [Preuves et empreintes](../artifacts/v1-finalisation/rename-recovery-diagnostic-2026-10-17/checkpoint.json).
  Le `.app` non signé reste celui de `e8b71bb`, avec 14 fichiers ; il doit être réassemblé avec le candidat
  retenu. [Assemblage antérieur et deux intégrations Magika réelles](../artifacts/v1-finalisation/native-rebuild-2026-10-17/checkpoint.json).
  macOS 14 reste un minimum technique provisoire ; ces preuves ne qualifient pas l'application installée ou signée.
- **UI du statut et récupération, travail non committé du 19–20 octobre** : service Effect strict,
  réponses ordonnées, invalidation terminale, reprise/récupération et compteur resynchronisé sous
  identité d’installation. Les gestes et sélections en cours sont protégés ; une projection à
  révision égale ne recrée pas la scène. La revue Astra a été suivie de corrections et régressions.
  [État détaillé et preuves](../artifacts/v1-finalisation/session-ui-2026-10-18/checkpoint.json) :
  123 contrats et 973 tests frontend lors de la suite complète, puis 70 tests ciblés sur les dernières
  corrections. Les 113 assertions navigateur passent ; le vérificateur global reste rouge car un
  document d’audit a changé en parallèle, avec empreintes du code produit inchangées.
  Typage, oxlint, oxfmt et rustfmt passent. React Doctor conserve quatre avertissements de complexité
  déjà présents, sans nouvelle erreur. Les échecs intermittents antérieurs restent ouverts.
  **Compilation Rust bloquée avant les tests** : le blocage se reproduit hors application avec une
  simple dérivation Serde, y compris sans cache incrémental. Cause non établie ; aucune désactivation
  de sécurité ni suppression de cache. Tests application, Clippy, benchmark optimisé et nouveau
  binaire restent à produire. Le parcours Tauri par le bouton Récupérer est préparé, non exécuté.
  La politique automatique reste `None`, la reprise globale et Sources/None restent ouverts.
- **Statut sémantique natif, sources `4828f60`** : lecture et événements partagent une séquence
  décimale vérifiée. Le journal est rapproché de l’installation courante sous host → registre ;
  une capture confirmée ne masque pas une vue modifiée depuis. L’erreur d’origine reste distincte
  de la tentative courante et une récupération incertaine propose la reprise de son propre propriétaire.
  Le signal du statut observe seulement identité et dirty, sans événement par frame ni activation
  de la politique automatique. Une panne d’observation invalide aussi les lectures suivantes.
  [Revue Astra et preuves](../artifacts/v1-finalisation/session-status-2026-10-18/checkpoint.json) :
  375 tests Rust, 123 tests de contrats, 947 tests frontend et 109 cas navigateur réussis ; 22 tests Rust
  ignorés exclus. rustfmt, check sans défauts, Clippy strict, typecheck, oxlint et oxfmt passent.
  React Doctor ne trouve aucune source React modifiée ; aucun nouveau score complet n’est annoncé.
  [768 mesures optimisées](../artifacts/v1-finalisation/session-status-2026-10-18/status-optimized/benchmark.json)
  décrivent le coût scalaire et les lots de notifications ; charge hôte partagée, aucun budget qualifié
  ou relevé. Le signal automatique seul passe de p95 0,044709 à 0,055417 ms par lot de 4 096 appels ;
  hausse descriptive conservée, sans cause établie. Les rapports antérieurs restent dans la [comparaison](../artifacts/v1-finalisation/session-status-2026-10-18/benchmark-analysis.json).
  **À ce commit, UI non raccordée et livraison des événements Tauri non qualifiée ; aucun binaire applicatif reconstruit.**
  Restent l’ordre des réponses frontend, l’invalidation des lectures en vol, la resynchronisation
  sélection/métadonnées à révision égale et les parcours natifs. La politique automatique reste `None`,
  et les régressions de performance, le rouge Photo, Sources/None et la restauration restent ouverts.
- **Récupération native autonome, sources `97bcd01`** : Retry vérifie sauvegarde, board et installation ;
  l’absence d’un propriétaire ne vaut jamais confirmation. Recover normalise la sélection sur la révision
  courante du catalogue et engage une obligation avant de modifier le host. Le rejet initial reste
  retenu jusqu’à confirmation ; demandes identiques coalescées avant admission, producteur indépendant
  de ses demandeurs. Une récupération ne supersède plus une navigation ou fermeture existante.
  [Revue Astra et preuves](../artifacts/v1-finalisation/session-recovery-2026-10-18/checkpoint.json) :
  366 tests Rust, 109 cas navigateur et contrôles stricts réussis ; 21 tests ignorés exclus.
  Les premiers échecs Clippy et de typage E2E sont conservés ; aucun lint global assoupli.
  [Mesures de récupération](../artifacts/v1-finalisation/session-recovery-2026-10-18/recovery-optimized/benchmark.json)
  et [du registre](../artifacts/v1-finalisation/session-recovery-2026-10-18/registry-optimized/benchmark.json)
  conservent leurs échantillons et leur provenance ; aucun budget qualifié ou relevé. À 100k explicites,
  la récupération coûte p95 419,12 ms et maximum 612,59 ms ; coût à traiter avant qualification.
  L’admission immédiate à 100k passe aussi de p95 17,66 à 39,00 ms (maximum 161,97 ms) ;
  nouvelle hausse conservée, sans cause établie sur cette machine partagée.
  **Scénario Tauri préparé, non exécuté ; aucun nouveau binaire applicatif.** La politique automatique
  reste `None`. UI et resynchronisation de sélection à révision égale restent à raccorder,
  ainsi que Sources/None et la restauration. Les écarts de performance et le rouge Photo restent ouverts.
- **Producteur de sauvegarde préparé, sources `a9386d1`** : une intention scalaire regroupe
  les changements pendant une écriture ; contenu prioritaire, réservation avant capture, attente
  sans Activity et producteur engagé conservé. PreparationFailed est distinct d'un propriétaire
  incertain et bloque les tentatives automatiques sans proposer de reprise exacte inexistante.
  Pan obsolète et erreur de frame terminent maintenant leur mouvement, y compris la transition Fit.
  [Revue Astra et preuves](../artifacts/v1-finalisation/session-runtime-2026-10-18/producer-checkpoint.json) :
  350 tests application, 109 cas navigateur et contrôles stricts réussis ; 20 tests ignorés exclus.
  Les dernières corrections Rust sont couvertes par la suite finale et tracées après le navigateur.
  [896 mesures du producteur](../artifacts/v1-finalisation/session-runtime-2026-10-18/producer-optimized/benchmark.json)
  et [1 408 du registre](../artifacts/v1-finalisation/session-runtime-2026-10-18/producer-registry-optimized/benchmark.json)
  conservent les données brutes ; aucun budget qualifié ou relevé. Nouvelle hausse à 50k : admission
  p95 de 5,94 à 16,01 ms, file reserve-release de 7,72 à 20,01 ms. Cause non établie ; écarts ouverts.
  **Politique automatique `None`, aucun déclenchement activé.** Aucun nouveau binaire applicatif ni
  parcours Tauri. Restent récupération explicite, événements/UI de statut, mesure native du délai,
  qualification des interactions, Sources/None et restauration. Le rouge Photo historique reste ouvert.
- **Journal natif des checkpoints, sources `0cfd75c`** : le résultat est enregistré sous le même
  verrou que son propriétaire, avant libération et réveil. Un rejet suspend les nouvelles captures
  View et survit aux commandes de contenu réussies. Une capture plus ancienne ou d'une autre
  installation ne l'efface pas. Le remplacement explicite d'un board supprimé conserve cette erreur
  jusqu'à confirmation de la nouvelle destination, puis la signale comme retirée.
  [Revue Astra et preuves locales](../artifacts/v1-finalisation/session-runtime-2026-10-18/outcomes-checkpoint.json) :
  331 tests application, dont 12 nouveaux tests du journal, 109 cas navigateur et contrôles stricts
  réussis ; 19 tests ignorés exclus. Les corrections Clippy tardives sont couvertes par la dernière
  suite Rust. La lecture IPC expose des séquences décimales exactes, sans caméra ni sélection.
  [1 408 mesures optimisées](../artifacts/v1-finalisation/session-runtime-2026-10-18/outcomes-registry-optimized/benchmark.json)
  décrivent le registre sous charge hôte non maîtrisée ; aucun budget qualifié ou modifié.
  Le p95 en file à 100k monte de 11,63 à 18,23 ms ; ce nouvel écart et les précédents restent ouverts,
  sans cause établie. Le rouge Photo historique reste ouvert. Aucun exécutable applicatif
  nouveau ni parcours Tauri exécuté. Producteur automatique, événements et UI de statut, récupération
  explicite après rejet, Sources/None et restauration restent à raccorder.
- **Suivi natif des modifications, sources `aec81bb`** : chaque installation de board possède
  un compteur vérifié de changements caméra/sélection. Activation, sauvegarde explicite, reprise
  et départ acquittent uniquement la capture écrite ; les changements intervenus pendant l'écriture
  restent à sauvegarder. Révision de contenu et scope ne réinitialisent pas l'identité. Le registre
  réveille les attentes après libération effective d'un propriétaire.
  [Revue Astra et preuves locales](../artifacts/v1-finalisation/session-runtime-2026-10-18/tracking-checkpoint.json) :
  319 tests application réussis, dont neuf nouveaux tests de suivi ; 109 cas navigateur et contrôles
  stricts réussis. Les 19 tests ignorés ne sont pas comptés comme réussis. React Doctor ne relève
  aucun fichier React modifié dans le lot ; aucun nouveau score complet n'est revendiqué.
  [768 mesures optimisées finales](../artifacts/v1-finalisation/session-runtime-2026-10-18/tracking-tracking-benchmark-final/benchmark.json)
  couvrent uniquement le suivi scalaire natif par lots de 4 096 appels ; elles ne qualifient ni frame,
  ni SQLite, ni délai de sauvegarde. Les premières mesures et l'échec Clippy initial sont conservés.
  Aucun exécutable applicatif nouveau ni parcours Tauri exécuté. Déclenchement automatique,
  regroupement des captures, statut autonome, récupération après rejet et restauration restent à intégrer.
- **Ordre des sauvegardes et reprise exacte, sources `910b2de`** : le propriétaire natif réserve
  son emplacement avant capture. Les commandes de contenu, gestes et redimensionnements peuvent
  attendre un checkpoint View avec leur enveloppe originale dans une file bornée. La perte de l'IPC
  ne retire pas le producteur ; le retry reprend le checkpoint identifié, puis la commande inchangée.
  Une incertitude antérieure reste conservée. Refresh et le remplacement du gestionnaire de pointeur
  ne perdent plus la reprise d'un geste ni son état occupé.
  [Revue Astra et preuves locales](../artifacts/v1-finalisation/session-ordering-2026-10-18/checkpoint.json) :
  310 tests application, 69 tests frontend ciblés et 109 cas navigateur réussis ; contrôles stricts
  réussis. Le rouge Photo historique reste ouvert. React Doctor : 80/100, zéro erreur, 35 avertissements ;
  la comparaison sans cache avec la base ne relève aucun problème nouveau dans le lot. Les six
  avertissements supplémentaires concernent des fichiers inchangés, selon l'
  [analyse conservée](../artifacts/v1-finalisation/session-ordering-2026-10-18/react-doctor-analysis.json).
  [640 mesures avant et 1 408 après](plans/2026-10-17-board-lifecycle-review.md#18-réservation-attente-et-reprise-exacte--18-octobre)
  ne qualifient aucun budget. Aucun exécutable applicatif nouveau ni recette native exécutée.
  Le déclenchement automatique, les séquences de modifications, leur regroupement, le statut de
  sauvegarde autonome et la restauration intégrée restent à raccorder.
- **Mode de sauvegarde View, sources `1057c04`** : le catalogue et le registre natif peuvent sauvegarder
  caméra et sélection atomiquement sans avancer la révision de contenu, sa date ou son historique.
  Les commandes déjà préparées gardent leur enveloppe ; `Document` conserve le comportement et les
  octets historiques. Ce mode prépare la sauvegarde automatique, qui reste à raccorder.
  [Revue Astra et preuves locales](../artifacts/v1-finalisation/session-view-mode-2026-10-18/checkpoint.json) :
  314 tests catalogue, 299 tests application, 107 cas navigateur et contrôles stricts réussis.
  Les timeouts antérieurs sont conservés et distingués des reprises terminées. Le rouge Photo reste ouvert.
  [1 024 mesures optimisées et leurs limites](plans/2026-10-17-board-lifecycle-review.md#17-checkpoint-de-vue-sans-nouvelle-révision--18-octobre)
  ne qualifient aucun budget. Aucun binaire applicatif ni parcours natif nouveau : le candidat E2E reste
  celui de `5e061c7`. La réservation et la reprise des commandes bloquées sont traitées par le lot ci-dessus ; restent
  coalescence, statut de sauvegarde autonome, déclenchement natif et restauration intégrée.
- **Activation durable du board** : `5e061c7` conserve la phase native jusqu'au checkpoint de la nouvelle
  installation. Une réserve annulée avant engagement n'écrit rien ; après engagement, la sauvegarde
  reste due malgré supersession, disparition de l'IPC ou erreur après installation. L'UUID natif et
  l'enveloppe restent identiques sur retry ; une synchronisation du même board acquitté n'ajoute pas
  de checkpoint. [Revue, huit nouveaux tests et qualification locale](../artifacts/v1-finalisation/session-activation-2026-10-18/checkpoint.json) :
  298 tests application, 107 navigateur et contrôles stricts réussis. Le rouge Photo historique reste ouvert.
  [512 mesures optimisées et leurs limites](plans/2026-10-17-board-lifecycle-review.md#16-checkpoint-après-installation-native-du-board--18-octobre)
  sont conservées, sans qualification ni modification de budget. La
  [recette native dédiée](../artifacts/v1-finalisation/session-activation-2026-10-18/native-recipe.json) reste non exécutée.
  Déclenchements automatiques, destinations Sources/None explicites et reprise intégrée restent ouverts.
- **Harnais** : `2b9bbfb` prépare l'ajout natif de 5 001 identités réelles dans deux dossiers synthétiques,
  avec vérification SQLite en lecture seule d'Annuler/Rétablir, de l'ordre et de la réouverture.
  [150 tests du harnais et 99/99 cas navigateur sur `984b4a0`](../artifacts/v1-finalisation/rename-recovery-diagnostic-2026-10-17/checkpoint.json),
  format, lint et typage passent. React Doctor : 82/100, zéro erreur, 29 avertissements.
  Les nouveaux scénarios Tauri restent non exécutés. La suite navigateur a passé
  [101/101 cas sur `45771cb`](../artifacts/v1-finalisation/board-text-host-2026-10-17/browser-accepted/counts.json),
  puis terminé à [100 réussis sur 101 sur `24ea156`](../artifacts/v1-finalisation/board-text-host-2026-10-17/browser-final/counts.json).
  Un double-clic Photo laisse le zoom sur « ajuster » au lieu de 100 %. Le frontend est inchangé entre ces
  deux commits ; la cause reste ouverte et les passages ultérieurs ne ferment pas ce rouge.
  Le [diagnostic instrumenté du 18 octobre](../artifacts/v1-finalisation/photo-inspect-probe-2026-10-18/trace-analysis.json)
  observe neuf séquences complètes correctes, avec double-clics reçus et surface stable. Le dixième
  scénario est sauté après un timeout de préparation de 30 secondes ; la campagne reste incomplète.
  Aucun correctif produit ni allongement de délai, et aucune reproduction du défaut de zoom.
  Le candidat `9a78a60` passe ensuite [101/101 cas navigateur](../artifacts/v1-finalisation/board-note-editor-2026-10-17/browser/counts.json),
  avec les neuf changements de fichiers TypeScript décrits ci-dessous. Aucun correctif Photo n’a été appliqué.
  Le lot éditeur de notes `85c7a3a` passe ensuite [105/105 cas navigateur](../artifacts/v1-finalisation/board-note-ui-2026-10-17/browser/counts.json),
  dont quatre nouveaux ; aucun correctif Photo n’est inclus.
  Le candidat `074790c` passe aussi [105/105 cas navigateur](../artifacts/v1-finalisation/source-resume-ownership-2026-10-17/browser-final/counts.json).
  Le candidat `d856f6d` passe ensuite [105/105 cas navigateur](../artifacts/v1-finalisation/viewer-publication-order-2026-10-17/browser/counts.json), sans fermer le rouge historique Photo.
  Les parcours navigateur du rectangle et des notes utilisent une disponibilité native explicitement simulée.
- **Propriétaire natif du catalogue** : `f336391` acquiert un verrou exclusif non bloquant avant migration,
  récupération du renommage/corbeille et démarrage des workers. Le descripteur reste retenu jusqu’à
  la fin du processus, au-delà de l’état applicatif ;
  les commandes récupèrent toutes leur chemin depuis ce propriétaire. Les connexions SQLite internes
  restent multiples. Deux doubles admissions ont été reproduites avant correction, dont une entre deux
  processus. [Preuves ciblées et suites complètes](../artifacts/v1-finalisation/catalog-owner-2026-10-17/checkpoint.json) :
  15 cas dédiés réussis (13 nouveaux) ; suites complètes : 273 tests catalogue et 223 tests application.
  Le test enfant ignoré dans la liste est exécuté explicitement par ses tests parents ; les autres exclusions
  conservent leur statut dans les rapports. Typage, format, oxlint, rustfmt et Clippy strict passent ;
  React Doctor reste à 82/100, zéro erreur et 29 avertissements.
  Le candidat passe 105/105 cas navigateur, sans fermer l'incident historique Photo.
  Les tests couvrent descripteur hérité, arrêt forcé réel, sortie normale, alias symboliques,
  catalogues indépendants et échec de validation. Le verrou reste sur disque et n'est jamais effacé
  selon son âge ou un PID.
  Les liens physiques de bases sont refusés sur Unix ; Windows reste à qualifier, y compris ce cas.
  Le verrou suppose des instances coopérantes ; les anciens exécutables et outils SQLite externes
  ne sont pas soumis à cette admission. Aucun schéma ni checkpoint durable n'est modifié.
  La recette de l'application en fenêtre et le comportement visible d'une seconde instance restent à faire.
  L'arbitre global des intentions et la fermeture système restent ouverts ; le départ documentaire
  est traité par le jalon `7299a26` ci-dessous.
- **Écritures natives des Moodboards** : `2c98473` donne aux commandes, gestes et sauvegardes de caméra
  un registre commun d’enveloppes immuables. Le garde appartient à la tâche native bloquante ; la
  disparition de l’appel IPC ne retire pas l’écriture et ne saute pas son acquittement. Un résultat
  incertain conserve UUID, révision, contenu et reçu éventuel. Les autres écritures du même document
  sont refusées jusqu’à sa réconciliation ; les autres documents restent indépendants. Une réponse
  de geste mise en cache avant une panne ne permet plus de remplacer ou d’annuler cet état incertain.
  Un retry caméra résout la sauvegarde initiale avant de capturer une caméra plus récente ; une caméra
  identique n’avance pas la révision. Le registre ne change pas le schéma et reste en mémoire.
  Le chrome permet désormais d’inspecter le document après refus d’annulation native, en conservant
  le retry et le blocage des mutations/navigation. Deux régressions étaient rouges avant cette correction.
  [Qualification locale et portées](../artifacts/v1-finalisation/board-write-registry-2026-10-17/checkpoint.json) :
  235 tests Rust application réussis (13 ignorés, dont les benchmarks et points d’entrée enfants),
  44 tests frontend et 105 cas navigateur ; 12 nouveaux tests Rust et deux nouveaux tests frontend.
  Le dernier changement Rust après la suite complète ne déplace qu’un point d’échec injecté E2E ;
  les tests ciblés et Clippy toutes fonctionnalités couvrent cette version finale.
  Vérification de compilation hors E2E, rustfmt, Clippy strict, typage, format et oxlint passent ; React Doctor
  reste à 82/100, zéro erreur et 29 avertissements. Le rouge historique Photo reste ouvert.
  [640 mesures optimisées brutes](../artifacts/v1-finalisation/board-write-registry-2026-10-17/optimized/benchmark.json) :
  sauvegarde caméra témoin/registre p95 0,091/0,101 ms, maximum registre 3,62 ms ; admission seule à
  50k/100k exceptions de sélection p95 5,18/15,66 ms. Ces composants excluent IPC, GPU, évaluation
  de la sélection et fermeture ; charge hôte non maîtrisée, aucun budget de bout en bout qualifié ou relâché.
  Le harnais natif vérifie désormais refus concurrents d’annulation, nouveau geste et écriture, refus
  du départ après perte du statut, puis retry exact sans mutation supplémentaire. Il est préparé,
  non exécuté. Les jalons suivants traitent les brouillons et le départ documentaire borné ; restent
  le raccordement à la fermeture système, le drainage des autres activités, l’arbitre des intentions
  et le checkpoint durable.
- **Conservation des pages après sauvegarde caméra** : `5f87a2e` remplace l’invalidation complète
  du viewport par un acquittement natif propre à la caméra. Le reçu SQLite certifie un seul pas de
  révision sans changement de contenu ; seul ce reçu peut avancer le curseur spatial opaque.
  Les nœuds, la vue d’ensemble, les aperçus déjà demandés et la sélection courante restent en mémoire.
  Une caméra inchangée laisse valides les pages en cours ; une caméra committée rejette leurs anciennes
  réponses et poursuit au curseur suivant. Les révisions anciennes, étrangères ou non prouvées sont
  refusées. Un refus d’acquittement conserve l’écriture dans le registre.
  [Qualification locale](../artifacts/v1-finalisation/camera-ack-2026-10-17/checkpoint.json) : quatre
  régressions reproduites rouges avant correction ; sept nouveaux cas application et un cas catalogue.
  Les suites complètes passent 242 cas application (14 ignorés), 274 cas catalogue (22 ignorés) et
  105 cas navigateur. Compilation production, rustfmt, Clippy strict, typage, format et oxlint passent ;
  React Doctor reste à 82/100, zéro erreur et 29 avertissements. Le rouge historique Photo reste ouvert.
  Les rapports optimisés [avant](../artifacts/v1-finalisation/camera-ack-2026-10-17/baseline/benchmark.json)
  et [après](../artifacts/v1-finalisation/camera-ack-2026-10-17/optimized/benchmark.json) contiennent
  chacun 768 échantillons, les percentiles, maxima et empreintes. Les trois fenêtres conservent désormais
  leurs 256, 256 et 1 024 nœuds, contre zéro auparavant. Ces mesures isolent l’acquittement CPU ; elles
  ne qualifient ni l’IPC, ni le GPU, ni une frame complète. Les médianes après correction atteignent
  zéro à la résolution du chronomètre ; aucun coût nul ni facteur d’accélération n’en est déduit.
  Aucun budget n’est modifié.
  Le scénario Tauri vérifie la sauvegarde d’une fenêtre tronquée, sa sélection de 3 003 nœuds et un
  deuxième enregistrement sans révision supplémentaire ; il reste à exécuter. Le schéma, la session
  durable et le déclenchement automatique des checkpoints restent inchangés ; la publication au chrome
  est traitée par le jalon suivant. Le départ documentaire est traité plus bas ; la fermeture système reste ouverte.
- **Publication des sauvegardes caméra** : `41574ae` publie la révision et le résumé de sélection
  depuis le producteur natif après acquittement, puis libère son écriture. Une émission refusée conserve
  le reçu et son identité pour un retry exact. L’écouteur est installé avant la lecture initiale ; cette
  lecture privilégie le document actif natif, même si la dernière notification concerne un autre board.
  Le chrome ne recule plus devant une ancienne réponse de lecture, de liste ou de mutation. Un saut de
  révision déclenche une lecture de métadonnées ; les notifications concurrentes sont regroupées.
  La publication conserve les mutations incertaines et leur retry ; elle ne réactive pas un document quitté.
  L’ouverture ou la création d’un autre board suspend désormais l’ancienne scène avant l’attente de départ.
  [Qualification locale](../artifacts/v1-finalisation/board-publication-2026-10-17/checkpoint.json) :
  sept cas rouges initiaux, puis deux régressions de départ reproduites ; 19 nouveaux tests frontend
  et cinq tests Rust. Les suites complètes passent 899 cas frontend et 247 cas application (15 ignorés).
  Le navigateur passe 105 cas ; le rouge historique Photo demeure ouvert. Compilation production,
  rustfmt, Clippy strict, typage, format et oxlint passent ; React Doctor reste à 82/100, zéro erreur,
  29 avertissements. Les tentatives échouées et les deux exécutions Rust interrompues sont conservées.
  [1 536 mesures optimisées](../artifacts/v1-finalisation/board-publication-2026-10-17/optimized/benchmark.json)
  couvrent 0, 3 003 et 100 000 objets sélectionnés : au plus 237 octets sérialisés, p95 maximal
  0.000375 ms et maximum 0.088125 ms. La mesure isole validation, cache d’une notification et encodage JSON ;
  elle exclut SQLite, livraison Tauri, traitement frontend et GPU. Aucun budget n’est modifié.
  Le scénario Tauri vérifie l’événement réel et la lecture de reconnexion ; il reste non exécuté.
  La session durable, les checkpoints automatiques, la fermeture système et l’arbitre global restent ouverts.
- **Protection des brouillons dans le chrome** : `53671be` conserve le texte modifié quand Échap,
  Annuler ou une demande de navigation ferme l’éditeur. Le dialogue propose « Continuer à écrire »
  avec le focus par défaut, ou « Abandonner le brouillon ». Une seconde touche Échap revient au texte.
  Les commandes ouvrir, fermer et muter attendent cette décision ; une seule demande peut être en
  attente. L’accord d’un ancien éditeur ne vaut pas pour le suivant. Une lecture ou une publication
  découvrant un document supprimé conserve l’éditeur et son texte. L’enveloppe de commande est capturée
  avant l’attente, sans copie supplémentaire des grandes sélections. Une écriture incertaine garde
  son retry et sa barrière de navigation, même lorsque son éditeur est fermé.
  [Preuves et limites](../artifacts/v1-finalisation/board-draft-2026-10-17/checkpoint.json) : perte du
  brouillon reproduite en navigateur ; course entre admission d’une opération et rendu « occupé »
  reproduite en test de hook. Les 15 nouveaux tests unitaires passent dans la suite de 914 tests,
  et le navigateur passe 106 cas. Typage, format, oxlint et React Doctor passent ; score 82/100,
  zéro erreur, 29 avertissements. Le signal de complexité ajouté au dialogue a été corrigé par
  extraction du formulaire. La campagne ciblée de cinq cas, refusée par le minimum existant de deux
  rapports JUnit, reste conservée comme invocation échouée ; le garde du lanceur n’a pas été modifié.
  Les captures [sombre](../artifacts/v1-finalisation/board-draft-2026-10-17/browser/board-note-discard-dark.png)
  et [claire en fenêtre compacte](../artifacts/v1-finalisation/board-draft-2026-10-17/browser/board-note-discard-light-compact.png)
  sont vérifiées. Les sources Rust restent identiques à `41574ae` ; le candidat arm64 est reconstruit.
  Le scénario Tauri enrichi reste non exécuté. Cette protection concerne le workspace du chrome ;
  la croix système, Quitter, les ouvertures externes et le crash nécessitent encore le coordinateur
  natif, l’arbitre global et la session durable. Le défaut historique Photo reste ouvert.
- **Départ documentaire natif** : `7299a26` ferme l’admission avant d’attendre les producteurs déjà
  engagés. Les gestes, sélections, cadrages, entrées caméra, animations et pages rejoignent cette
  barrière. Leurs tâches natives conservent leurs autorisations après disparition de l’appel IPC.
  Le départ réconcilie les enveloppes incertaines, annule les seuls aperçus non validés, fige la caméra,
  sauvegarde, puis change la génération de scène. Une nouvelle destination remplace une ancienne
  ouverture en attente sans invalider ses écritures. Une demande mal formée n’obtient pas d’intention.
  L’attente des activités est bornée à cinq secondes, la préparation à quinze ; ces limites ne sont
  pas des budgets de performance. Un dépassement n’abandonne pas le producteur et son autorisation.
  [Preuves et limites](../artifacts/v1-finalisation/board-departure-2026-10-17/checkpoint.json) :
  invalidation prématurée reproduite rouge ; treize nouveaux tests Rust, suite application à 260
  réussites et 16 ignorés, navigateur à 106 réussites. Compilation production, rustfmt, Clippy strict,
  typage, format et oxlint passent ; React Doctor reste à 82/100, zéro erreur et 29 avertissements.
  Les erreurs initiales de durée de vie dans les tests et les diagnostics Clippy sont conservés.
  La [comparaison alternée](../artifacts/v1-finalisation/board-departure-2026-10-17/paired-registry/summary.json)
  conserve 5 120 échantillons sur le même corpus et le même code de mesure ; le registre antérieur est
  extrait de `3b7d340`, avec cœur et dépendances vérifiés. À 100k exceptions, les p95 des quatre séries
  vont de 9,08 à 10,25 ms avant et de 9,28 à 21,40 ms après ; le maximum après atteint 99,60 ms.
  Ces pointes restent à qualifier. La première comparaison concurrente au navigateur et une référence
  à dépendance incorrecte restent conservées, cette dernière exclue de la comparaison.
  Les [2 048 mesures d’admission et de drainage seul](../artifacts/v1-finalisation/board-departure-2026-10-17/optimized-admission/benchmark.json)
  donnent un p95 d’admission/libération de 0,000083 ms et de 0,003167 ms pour libérer puis drainer
  64 autorisations. Elles excluent le travail des producteurs, SQLite, IPC, GPU et la fermeture complète.
  La charge hôte n’est pas maîtrisée ; aucun budget n’est modifié et aucune conformité globale n’est déduite.
  Le candidat arm64, ses 1 116 sources gardées, trois exécutables et dix composants sont vérifiés.
  Deux nouveaux scénarios Tauri couvrent geste en cours et réponse de commit perdue ; ils restent
  non exécutés, comme le scénario d’ouverture concurrente. Le mode `departure` les regroupe.
  Ce jalon n’interceptait pas la croix système ni Quitter ; leur raccordement est livré par `462b224`
  ci-dessous. L’arbitre global et la session durable restent à réaliser. Le défaut historique Photo et la qualification native restent ouverts.
- **Propriété des tâches sources et fichiers** : `25d5377` ajoute une admission applicative distincte
  de celle des documents : un scan en arrière-plan ne bloque pas la navigation entre Moodboards.
  Les mutations de sources, les scans directs et surveillés, la publication des surveillances et leur
  nettoyage, les exécutions/reprises de renommage, la corbeille et son historique, les métadonnées du
  catalogue, la sauvegarde des couleurs et l’export PNG confirmé possèdent leurs tâches natives
  jusqu’à leur retour. La disparition de l’IPC ne libère plus leurs gardes en cours de travail.
  Le producteur bloquant d’un scan possède aussi son verrou partagé avec renommage et corbeille.
  Une surveillance attendant la réouverture ne compte pas comme activité admise et reprend avec le
  dernier état coalescé ; son retrait annule cette attente.
  [Preuves du lot](../artifacts/v1-finalisation/native-work-drain-2026-10-17/checkpoint.json) :
  deux régressions rouges du drainage du renommage, huit nouveaux cas Rust, 268 réussites et 16 ignorés,
  106 cas navigateur. Compilation production, rustfmt, Clippy strict, typage, format et oxlint passent ;
  React Doctor reste à 82/100, zéro erreur et 29 avertissements. Les erreurs de compilation du test et
  les diagnostics Clippy initiaux sont conservés. Le frontend et les crates du cœur sont inchangés.
  Les [120 475 mesures du composant renommage](../artifacts/v1-finalisation/native-work-drain-2026-10-17/optimized-rename/benchmark.json)
  donnent p95 0,0282 ms, p99 0,0644 ms et maximum 15,95 ms ; elles comprennent admission, verrous,
  tâches et retour, sans opération de fichier ou SQLite. Les
  [2 048 mesures d’admission et de drainage](../artifacts/v1-finalisation/native-work-drain-2026-10-17/optimized-admission/benchmark.json)
  donnent p95 0,000125 ms pour admission/libération et 0,002709 ms pour libérer puis drainer 64 gardes.
  Mesures optimisées avec échantillons bruts, SHA et machine ; charge hôte non maîtrisée, aucun budget
  modifié ou qualifié. Les pointes antérieures du registre documentaire restent ouvertes.
  Ce candidat vérifiait 1 117 sources, trois exécutables arm64 et dix composants. Aucune fenêtre
  native n’avait été ouverte. La croix, Quitter, le dialogue et l’arrêt des workers sont raccordés par
  le lot suivant ; leur recette dans une fenêtre native reste ouverte.
  L’arbitre global et la session durable restent ouverts ; voir la
  [suite du raccordement](../artifacts/v1-finalisation/native-work-drain-2026-10-17/next-closure-notes.md).
- **Fermeture système et Quitter** : `462b224` intercepte les deux événements avec veto synchrone,
  ferme les admissions applicative et documentaire, puis attend la décision sur le brouillon.
  Les demandes répétées partagent une seule tentative ; Quitter promeut la destination et une navigation
  ne peut plus dépasser cette fermeture. Les réponses du chrome portent une identité et une révision
  exacte ; un accord ancien ne peut autoriser l’abandon d’un autre éditeur.
  Après drainage, réconciliation et sauvegarde caméra, les processus Magika et média sont arrêtés
  explicitement. Les autorisations restent retenues dans `Prepared/Closing` jusqu’à sortie effective.
  Un échec révoque cette permission avant restauration du scope et des workers, puis rend l’erreur visible.
  L’analyse facultative, le cache, la copie d’image, la lecture des couleurs, le décodage d’animation
  et la construction persistante du viewport possèdent aussi leur travail après disparition de leur attente.
  Les exports acceptés conservent leur contrat ; un délai dépassé laisse leur producteur continuer.
  [Preuves du lot](../artifacts/v1-finalisation/native-close-2026-10-17/checkpoint.json) : onze nouveaux
  tests Rust, suite application à 279 réussites et 16 ignorés ; huit nouveaux tests frontend, suite à
  922 réussites ; 107 cas navigateur, dont un nouveau. Compilation production, rustfmt, Clippy strict,
  typage, oxfmt et oxlint passent. React Doctor reste à 82/100, zéro erreur et 29 avertissements.
  Les erreurs initiales de compilation et de lint restent conservées. Les captures
  [d’attente](../artifacts/v1-finalisation/native-close-2026-10-17/browser-final/application-close-pending.png)
  et [d’échec](../artifacts/v1-finalisation/native-close-2026-10-17/browser-final/application-close-failed.png)
  sont vérifiées ; les événements de ce parcours navigateur sont simulés.
  Les [3 584 mesures optimisées](../artifacts/v1-finalisation/native-close-2026-10-17/optimized-isolated/benchmark.json)
  isolent admission et coordination : avec 64 paires de gardes, p95 0,003375 ms et maximum 0,004167 ms.
  Elles excluent SQLite, débit du cache, GPU, IPC, arrêt des workers et fermeture complète. La première
  série, concurrente au build et au navigateur, est conservée et exclue des résultats retenus ; la série
  retenue les suit. Les autres charges hôte restent non maîtrisées ; aucun budget n’est changé ou qualifié.
  Le candidat vérifie 1 128 sources, trois exécutables arm64 et dix composants. **Aucun événement
  de fermeture macOS réel n’a encore été qualifié**, aucune session n’a été sondée. La
  [recette restante](../artifacts/v1-finalisation/native-close-2026-10-17/remaining-native-recipe.md)
  couvre notamment croix, Quitter, échecs et processus enfants. La session durable, les checkpoints
  automatiques, l’arbitre global et le défaut historique Photo restent ouverts.
- **Session durable, socle catalogue** : `87ca895` ajoute le schéma 28 après
  [revue complémentaire Astra](../artifacts/v1-finalisation/durable-session-2026-10-17/astra-review.md).
  Le compteur persistant réserve les générations sans changer la destination committée ; caméra,
  sélection et destination sont enregistrées atomiquement. Une ancienne génération ne réécrit rien,
  un retry exact reconnaît son reçu avant de revalider le document courant. Les checkpoints ne modifient
  ni Annuler/Rétablir ni les reçus de contenu. Une caméra identique n'avance pas la révision.
  La lecture distingue absence héritée, none explicite, sources, format inconnu, corruption et document
  absent ; elle ne répare ni n'efface automatiquement. La sélection se normalise à la révision actuelle,
  conserve tombstones et descendants cachés et retire un actif invisible ou supprimé.
  [Preuves du lot](../artifacts/v1-finalisation/durable-session-2026-10-17/checkpoint.json) : 22 nouveaux
  tests Rust, 296 tests catalogue réussis (24 ignorés) et 279 tests application réussis (16 ignorés).
  Cinq scénarios arrêtent réellement un sous-processus : réservation seule, avant caméra, entre caméra
  et session, avant commit et après commit sans réponse. Les deux scénarios pré-commit qui entourent
  l'écriture de session vérifient le rollback intégral ; les reçus et le redo survivent. Le cas 100k est
  sauvegardé puis restauré ; 520 checkpoints conservent les 512 reçus de contenu.
  Les 107 cas navigateur et les contrôles stricts passent ; React Doctor reste à 82/100, zéro erreur,
  29 avertissements. Après ces contrôles, seules trois fixtures Rust ont été ajustées : anciens schémas
  25/26 reconstruits avec retrait des nouvelles tables, et ouverture des connexions avant la barrière
  de concurrence. La suite catalogue complète et Clippy ont été relancés ; le code de production testé
  par application/navigateur est identique. Les trois échecs initiaux de fixtures restent conservés.
  [4 608 mesures optimisées](../artifacts/v1-finalisation/durable-session-2026-10-17/optimized/benchmark.json)
  couvrent 0/1k/100k occurrences, prédicats compact et explicite, avec témoins lecture/sauvegarde existants.
  À 100k, checkpoint avec réservation : p95 49,69 ms compact et 251,87 ms explicite, maximum explicite
  503,90 ms ; lecture/restauration : p95 46,21 et 127,55 ms. Les témoins caméra seuls mesurent un travail
  différent et ne qualifient pas le nouveau parcours. Échantillons bruts, p50/p95/p99/max/n/durée/SHA/machine
  sont conservés ; cette série suit tous les tests/builds du lot, autres charges hôte non maîtrisées.
  **Mesure initiale ; optimisation décrite ci-dessous. Aucun budget relâché ou qualifié.**
  Le candidat vérifie 1 135 sources, trois exécutables arm64 et dix composants. Aucune fenêtre ni sonde
  de session graphique n'a été exécutée. Aucun appel automatique aux nouvelles API n'est raccordé :
  restent propriétaire natif d'enveloppe, fin de mouvement caméra, coalescence, arbitre global et reprise
  sources/board. [Suite du raccordement](../artifacts/v1-finalisation/durable-session-2026-10-17/next-runtime-notes.md).
- **Coût des grandes sélections et des checkpoints** : `1bf6927` remplace les lectures unitaires
  des sélections explicites denses par un parcours du document. Une sonde indexée s'arrête après
  deux fois la taille de la sélection ; les sélections clairsemées conservent leurs accès directs.
  Sur le corpus plat de 100k objets, les lectures principales de sélection passent de 100 000 à deux.
  Un cache limité à une session par connexion évite de décoder à nouveau des octets déjà validés.
  Chaque transaction relit l'horloge et tous les champs persistés, comparés exactement ; document,
  révision et visibilité sont toujours réévalués. Le cache n'est alimenté qu'après commit réussi.
  [Revue Astra en lecture seule](../artifacts/v1-finalisation/session-performance-2026-10-17/astra-review.json) :
  aucun défaut produit identifié ; ajout du cas demandé d'erreur SQLite réelle au commit.
  [Preuves](../artifacts/v1-finalisation/session-performance-2026-10-17/checkpoint.json) : neuf nouveaux
  tests, 305 tests catalogue réussis (25 ignorés), 279 application (16 ignorés), 107 navigateur.
  Les deux coûts ont d'abord été reproduits par tests rouges. Corruption de chaque champ, écriture
  externe, visibilité courante, rollback, réponse perdue et retry exact sont couverts ; les cinq arrêts
  forcés restent verts. Le commit réellement refusé conserve caméra/session, puis le retry inchangé
  réussit une seule fois. Contrôles stricts réussis ; React Doctor 82/100, zéro erreur, 29 avertissements.
  Après la campagne navigateur, seuls qualification explicite de Default, commentaire Rust et tests
  ont changé ; après la suite application, une fixture, le test de commit et le helper du benchmark.
  Le manifeste vérifie ces écarts ; catalogue, Clippy et mesures optimisées couvrent les sources finales.
  [Avant : 4 608 mesures](../artifacts/v1-finalisation/durable-session-2026-10-17/optimized/benchmark.json)
  et [après : 4 864 mesures](../artifacts/v1-finalisation/session-performance-2026-10-17/optimized/benchmark.json) :
  checkpoint explicite 100k avec réservation, médiane 153,14 → 66,28 ms, p95 251,87 → 69,15 ms,
  p99 343,01 → 71,33 ms, maximum 503,90 → 72,07 ms. Une connexion neuve, ouverture comprise,
  mesure p95 97,74 ms et maximum 108,43 ms ; sa lecture/restauration mesure p95 85,85 ms.
  Les témoins compacts restent ouverts : checkpoint p95 49,69 → 57,38 ms et lecture/restauration
  46,21 → 84,30 ms. Autres charges hôte non maîtrisées ; ces campagnes successives ne permettent
  pas d'attribuer les pointes au code. Aucun budget n'est relâché ni qualifié.
  L'[attribution par phase](../artifacts/v1-finalisation/session-performance-2026-10-17/phase-final/phases.json)
  conserve 160 mesures et confirme deux lectures principales, sans nouveau décodage de session.
  Candidat arm64 reconstruit : 1 137 sources, trois exécutables et dix composants vérifiés.
  Aucune fenêtre ni sonde graphique exécutée. Le déclenchement automatique, le propriétaire natif
  d'enveloppes et l'arbitre global restent à raccorder ; le gain catalogue ne qualifie pas leur latence.
- **Propriétaire natif du checkpoint de session** : `d1d5b85` conserve l'enveloppe de session
  jusqu'au commit et à son acquittement natif. L'admission exclut atomiquement tous les producteurs
  d'écritures documentaires pendant ce checkpoint ; un résultat incertain conserve génération, horodatage,
  prédicat et caméra exacts. La disparition de l'IPC ne termine pas son producteur.
  Sauvegarde explicite, départ du board et préparation de Close/Quit utilisent désormais le même
  checkpoint atomique caméra/sélection. L'actif supprimé, masqué ou exclu devient absent avant
  fixation de l'enveloppe ; le prédicat complet reste validé strictement. Un retry ne renormalise pas
  cette enveloppe, même après un Annuler externe qui rendrait l'actif visible.
  La [revue Astra en lecture seule](../artifacts/v1-finalisation/session-native-owner-2026-10-17/astra-review.json) ne relève aucun défaut concret,
  y compris après vérification du refus de publier un ancien reçu lorsque sa revalidation échoue.
  [Preuves du lot](../artifacts/v1-finalisation/session-native-owner-2026-10-17/checkpoint.json) : onze nouveaux tests application, 305 tests catalogue
  réussis (25 ignorés), 290 application (17 ignorés), 107 navigateur. Production, rustfmt, Clippy strict,
  typage, oxfmt et oxlint passent ; React Doctor reste à 82/100, zéro erreur, 29 avertissements.
  Le rouge historique Photo reste ouvert. Après ces suites, seul le benchmark ignoré a changé :
  emprunt des échantillons pour Clippy puis création des données par les commandes publiques du
  catalogue. Le [manifeste d'écarts](../artifacts/v1-finalisation/session-native-owner-2026-10-17/post-test-only-change.json) vérifie les trois versions ;
  aucun code produit n'a changé. Les échecs initiaux, dont la fonction SQLite absente dans l'ancienne
  fixture, restent conservés. Le candidat final est `c7c5912`.
  [1 024 mesures optimisées appariées](../artifacts/v1-finalisation/session-native-owner-2026-10-17/optimized-owner-accepted/benchmark.json)
  incluent connexion neuve, normalisation de l'actif, réservation et transaction, avec et sans registre.
  À 100k, checkpoint avec registre : p95 94,74 ms compact, 749,46 ms explicite, maximum
  explicite 1993,84 ms ; témoin explicite direct p95 631,96 ms. Les médianes explicites sont
  215,02 ms avec registre et 218,85 ms en direct. Les paires alternent leur ordre.
  [640 mesures du registre existant](../artifacts/v1-finalisation/session-native-owner-2026-10-17/optimized-registry/benchmark.json) sont également
  conservées : admission 100k p95 45,96 ms, maximum 103,73 ms. Ces pointes restent ouvertes.
  L'[analyse des mesures](../artifacts/v1-finalisation/session-native-owner-2026-10-17/benchmark-analysis.json) distingue le temps des échantillons
  de la préparation du corpus. Les anciennes fixtures catalogue ne sont pas un avant identique.
  Capture, hôte, GPU, transport de publication, IPC et fermeture réelle sont exclus ;
  les autres charges de la machine restent non maîtrisées. Aucun budget n'est relâché ou qualifié.
  Candidat arm64 reconstruit : 1 141 sources, trois exécutables et dix composants vérifiés.
  Aucune fenêtre ni sonde graphique exécutée. Restent déclenchements automatiques, coalescence,
  ordre des commandes autour des changements de révision caméra, destination installée,
  arbitre global et reprise intégrée. La recette macOS Close/Quit/crash reste nécessaire.
- **Dernière tentative native** : le 17 octobre à 08 h 31, heure de Paris, le garde IORegistry
  a arrêté la campagne avant toute ouverture de l'application ; [zéro test natif exécuté](../artifacts/v1-finalisation/rename-recovery-diagnostic-2026-10-17/available-session-20261017T063136Z/summary.json).
  [CoreGraphics et AppKit](../artifacts/v1-finalisation/rename-recovery-diagnostic-2026-10-17/available-session-20261017T063136Z/coregraphics-observation.json)
  ont confirmé le verrouillage et l'écran de connexion. Le travail catalogue mis de côté pour cette tentative
  a été restauré avec vérification des empreintes. Focus, corbeille et suite générale n'ont pas démarré.
- **Sélection par rectangle, socle catalogue** : `3112637` ajoute la lecture spatiale exacte sur tout le
  document et les modes remplacer/ajouter/inverser. [263 tests catalogue, dont sept nouveaux, et gates locaux réussis](../artifacts/v1-finalisation/board-marquee-catalog-2026-10-17/checkpoint.json) ; 21 tests restent ignorés.
  Les 3 072 mesures optimisées couvrent 1k/10k/50k/100k objets : à 50k, sélection entière p95 68,21 ms,
  inversion de la moitié p95 162,80 ms ; à 100k, respectivement 169,58 et 236,92 ms.
  [Échantillons, percentiles et provenance](../artifacts/v1-finalisation/board-marquee-catalog-2026-10-17/measurement/raw.json).
  Charge hôte non maîtrisée, aucun budget relâché.
- **Geste de sélection et contour GPU** : `c7adadb` implémente le geste, la lecture au relâchement,
  les réponses de sélection sans écriture d'historique, les annulations et la réutilisation d'une réponse acceptée.
  Glisser depuis le fond remplace la sélection ; Maj ajoute, Cmd/Ctrl inverse ; bouton central pour déplacer la caméra.
  [159 tests viewport/renderer, un contrat IPC et 46 tests frontend ciblés](../artifacts/v1-finalisation/board-marquee-gesture-2026-10-17/checkpoint.json)
  passent ; six benchmarks restent exclus de la suite standard. Les lectures GPU couvrent zoom, Retina,
  coordonnées lointaines, thèmes et largeur nulle. Les échecs initiaux et leurs correctifs sont conservés.
  Le harnais navigateur a été corrigé et les tests JSX sont désormais découverts. L'hypothèse d'un défaut
  lié à une bibliothèque vide a été [réfutée par le contrôle ciblé](../artifacts/v1-finalisation/board-marquee-gesture-2026-10-17/browser-readiness-diagnosis.json) ;
  la condition d'activation initiale est conservée. React Doctor reste à 82/100, zéro erreur et 29 avertissements.
  [Mesure GPU optimisée, huit scénarios et 1 024 échantillons](../artifacts/v1-finalisation/board-marquee-gesture-2026-10-17/measurement/raw.json) :
  avec 1 024 objets, p95 1,86 ms en densité 1× et 3,13 ms en 2×
  (témoins sans rectangle : 1,85 et 1,79 ms). Cible hors écran, attente de fin GPU et charge hôte non maîtrisée ;
  cette mesure ne qualifie pas la latence Tauri complète. Aucun budget n'est modifié.
  Le scénario natif sur 1 536 notes et les parcours translation/redimensionnement restent à exécuter.
- **Surfaces natives des notes et groupes** : `ae8231b` ajoute le fond neutre des notes et le cadre
  transparent des groupes dans la scène détaillée, avec géométrie, rotation, ordre et pointage natifs.
  [162 tests viewport/renderer, dont trois nouveaux tests GPU, et gates locaux réussis](../artifacts/v1-finalisation/board-native-surfaces-2026-10-17/checkpoint.json) ;
  sept benchmarks exclus de la suite standard. Un test existant de lecture couleur dépasse 30 secondes,
  sans dépasser son délai. Aucun historique ni schéma persistant n'est modifié.
  [16 scénarios optimisés, 2 048 échantillons](../artifacts/v1-finalisation/board-native-surfaces-2026-10-17/measurement/raw.json)
  couvrent 1 024 objets : scène mixte statique p95 1,68 ms en 1× et 1,63 ms en 2× ; remplacement complet
  de scène et rendu p95 2,08 et 3,11 ms. Charge hôte non maîtrisée, aucun budget changé ; texte,
  décodage et latence Tauri sont exclus. Ce jalon précédait le raccord texte décrit ci-dessous ;
  les commandes de création/édition restent ouvertes.
  Un prototype isolé COSMIC Text 0.19.0 produit un rendu non vide sans glyphe manquant dans quatre cas
  Unicode sur les polices de cet hôte ; il a précédé le module ci-dessous.
- **Préparation native du texte** : `26b87a0` ajoute le module Rust indépendant `board-text`, avec
  tuiles RGBA de 512 × 512 pixels au maximum, texte de 8 Kio, huit travaux acceptés par génération,
  remplacement des travaux obsolètes et notification sans pixels. [Sept tests et gates réussis](../artifacts/v1-finalisation/board-text-2026-10-17/checkpoint-current.json)
  vérifient notamment les jointures exactes en zoom fractionnaire/Retina, le clipping, Unicode, les glyphes
  absents et l'annulation concurrente. Le cache de pixels de glyphes est limité à 1 Mio plus le glyphe en cours ;
  les données des polices système et la mémoire interne des bibliothèques restent distinctes de cette borne.
  [256 mesures CPU sur huit cas](../artifacts/v1-finalisation/board-text-2026-10-17/measurement/raw.json) :
  p95 maximal de 0,69 ms pour les notes courantes et 2,87 ms pour celles de 8 Kio ; initialisation des polices
  observée une fois à 211 ms. `475ba51` ajoute uniquement le benchmark du worker :
  [96 mesures de lots complets](../artifacts/v1-finalisation/board-text-2026-10-17/worker-measurement/raw.json),
  p95 3,29 ms pour huit tuiles multilingues et 9,91 ms pour huit tuiles de notes maximales ; démarrage initial
  observé une fois à 418 ms. Aucun budget modifié, charge hôte non maîtrisée, GPU et latence Tauri exclus.
  Le [rendu CPU synthétique](../artifacts/v1-finalisation/board-text-2026-10-17/measurement/text-preview.png)
  a été inspecté. Le raccord GPU et l'intégration à l'hôte sont décrits ci-dessous ; l'édition reste ouverte.
- **Texte dans le renderer natif** : `436f620` ajoute un cache distinct de 64 tuiles de 128 × 128 pixels,
  avec une bordure de filtrage d'un pixel ; les tuiles sont insérées après leur note dans l'ordre canonique.
  Les coordonnées et rotations restent natives en double précision avant rebasage GPU. Les pixels partagent
  le quota d'upload existant ; le renderer ne conserve aucune file de pixels CPU.
  [70 tests renderer, dont six nouveaux, Clippy strict renderer/application et gates frontend réussis](../artifacts/v1-finalisation/board-text-gpu-2026-10-17/checkpoint.json)
  couvrent vrais glyphes, jointures alpha, recouvrement, rotation, DPI, portée obsolète, saturation du cache
  et absence d'upload sur une scène inchangée ; huit benchmarks sont exclus de la suite standard.
  Les textures de texte occupent au plus 4 Mio, soit 255 852 544 octets de texels avec les textures images
  et détail existantes. Cette borne exclut pilote, buffers, cibles de rendu et mémoire du worker.
  [Huit scénarios optimisés, 1 024 échantillons](../artifacts/v1-finalisation/board-text-gpu-2026-10-17/measurement/raw.json)
  donnent, pour 1 024 objets dont 64 notes, un p95 de 3,15/3,40 ms avec texte résident en 1×/2×,
  et 4,15/3,79 ms lors du remplacement de deux tuiles par frame. Le témoin sans texte atteint un maximum
  de 19,65 ms, conservé. Charge hôte non maîtrisée, aucun budget changé ; ces durées incluent la fin du
  travail GPU et excluent planification du worker, hôte applicatif, présentation en fenêtre et latence utilisateur.
  Ces mesures précèdent le raccord hôte suivant ; elles ne qualifient pas sa planification complète.
- **Texte raccordé à l'hôte** : `45771cb` relie le worker au rendu natif ; `7e3d098`, `db96b14` et
  `24ea156` évitent les calculs répétés de géométrie, les recherches de pages déjà pleines et les
  recouvrements recalculés à chaque résolution. [75 tests renderer, 10 tests d'hôte, trois tests de notification et gates statiques réussis](../artifacts/v1-finalisation/board-text-host-2026-10-17/checkpoint.json).
  Huit benchmarks renderer et un benchmark de planification restent exclus des suites standard.
  Le cache conserve 64 pages de 128 × 128 pixels (4 Mio), qui peuvent accueillir jusqu'à 4 096 petites
  tuiles ; le plan reste borné aux 1 024 notes résidentes et utilise un masque de recouvrement fixe par note.
  Le worker accepte huit travaux par lot, l'hôte garde au plus un résultat en attente et réserve un upload
  au texte avant de servir les images. Une résolution réduite ou une préparation impossible produit un avertissement.
  Les pixels et la caméra ne passent pas par l'IPC ; seuls les changements d'avertissement sont publiés.
  [Douze scénarios optimisés, 1 536 échantillons](../artifacts/v1-finalisation/board-text-host-2026-10-17/measurement-candidates/raw.json)
  couvrent 1/64/1 024 notes, densités 1×/2× et rotations 0°/15°. À 1 024 notes, le p95 du planificateur
  passe de 12,45–30,19 ms dans la première implémentation à 2,84–4,76 ms ; p99 maximal 8,14 ms,
  maximum 13,61 ms dans le dernier rapport. Nombre de tuiles et résolution sont identiques.
  [Rapports avant/après, dont les étapes rouges](../artifacts/v1-finalisation/board-text-host-2026-10-17/planner-comparison.json).
  Charge hôte non maîtrisée, aucun budget modifié. Ces durées excluent worker, réconciliation renderer,
  GPU, SQLite, IPC et présentation : elles ne qualifient pas le temps de frame intégré.
  Le scénario Tauri du texte est prêt ; rendu en fenêtre, démarrage des polices, mémoire totale et commandes
  de création/édition restent à qualifier. Le gate navigateur courant reste rouge sur le parcours Photo.
- **Préparation des commandes de notes** : `9a78a60` expose les tags natifs existants `AddNote` et
  `SetNote` pour une note par opération. Le texte reste inchangé, limité à 8 192 octets UTF-8 ; les
  identités, caractères de contrôle et coordonnées sont validés avant IPC. L’édition conserve la
  révision capturée à l’ouverture et refuse le chemin générique qui pourrait la réactualiser.
  Une réponse perdue conserve exactement le texte, le placement et l’identifiant de l’opération.
  [38 tests ciblés, dont neuf nouveaux, typage, format et lint réussis](../artifacts/v1-finalisation/board-note-editor-2026-10-17/checkpoint.json).
  React Doctor reste à 82/100, zéro erreur et 29 avertissements. Le premier échec de lint des mocks
  est conservé. Cette préparation est désormais complétée par le lot suivant, sans changement du schéma
  ni de l’historique persistant.
- **Éditeur de notes** : `85c7a3a` ajoute la création au centre de la caméra native et la modification
  de la note sélectionnée, avec lecture transactionnelle à révision fixe. Le formulaire Base UI conserve
  le brouillon en cas de conflit ; le rechargement qui l’abandonne est explicite. Après réponse perdue,
  la confirmation réutilise l’opération d’origine. Le texte brut, les espaces, Unicode et le texte vide
  sont conservés. Annuler/Rétablir et réouverture sont couverts en navigateur et au catalogue.
  [Preuves et limites](../artifacts/v1-finalisation/board-note-ui-2026-10-17/checkpoint.json) :
  266 tests catalogue, un test unitaire de placement natif, 41 tests TypeScript ciblés ; format, typage, oxlint
  et Clippy strict passent. React Doctor : 82/100, zéro erreur et 29 avertissements, aucun ajouté.
  Les erreurs initiales de format/lint et Clippy sont conservées avec leurs corrections.
  Huit cas navigateur ciblés puis 105/105 sur le commit propre ; le rouge historique Photo reste ouvert.
  [Captures sombre et claire inspectées](../artifacts/v1-finalisation/board-note-ui-2026-10-17/visual-review.json).
  [4 608 mesures optimisées](../artifacts/v1-finalisation/board-note-ui-2026-10-17/measurement/summary.json)
  couvrent sélection canonique et rectangle, avec 128 échantillons par scénario, p50/p95/p99/max,
  durée, SHA et machine ; aucun budget modifié, ni temps de frame natif qualifié.
  À 50k, inversion de la moitié p95 101,64 ms et maximum 243,42 ms : les coûts des grandes sélections
  restent à traiter. [Rapports précédents et courants](../artifacts/v1-finalisation/board-note-ui-2026-10-17/measurement/comparison.json) ;
  charge hôte non maîtrisée, aucune amélioration causale ni qualification des budgets déduite.
  Le scénario natif création/édition/texte vide/Undo/Redo/réouverture est préparé ; le candidat est
  compilé, aucun test en fenêtre n’est exécuté.
  Les brouillons non enregistrés ne sont pas durables ; leur protection lors de Quitter relève du
  contrat lifecycle amendé. Le texte rendu et les interactions en fenêtre restent à qualifier.
- **Reprise du signet catalogue** : `48af0ee` ajoute quatre tests, dont trois arrêts réels de processus
  avant commit, après écriture du reçu non committé et après commit sans réponse. Ils vérifient caméra
  exacte, retour atomique à l'ancien état, reçu idempotent, Annuler/Rétablir et intégrité.
  [267 tests catalogue et gates locaux réussis](../artifacts/v1-finalisation/board-bookmark-recovery-2026-10-17/checkpoint.json) ;
  22 tests exclus de l'exécution directe, dont le nouveau point d'entrée enfant appelé par ses trois parents.
  Deux tests existants dépassent 30 secondes sans dépasser leur délai. Aucun code produit n'a changé.
  Le [contrat de fermeture et de reprise](plans/2026-10-17-board-lifecycle-review.md) intègre la revue Astra
  autorisée, effectuée en lecture seule : registre natif des résultats incertains, préparation commune
  au départ, révisions monotones, état terminal de fermeture, priorité des intentions et checkpoints
  bornés. Les bornes de délai restent à préciser ; la propriété exclusive du catalogue est désormais implémentée ci-dessus.
  Ces preuves SQLite ne qualifient pas la fermeture Tauri.
- **Conservation du signet sources** : `424f4a3` corrige deux chemins d’effacement sur échec temporaire :
  fin de préparation et changement du chrome pendant l’attente. Le workspace distingue désormais le
  signet à conserver, les données restaurées attendant la fin du parcours, les écritures explicites et
  l’effacement volontaire ou définitivement obsolète. Une ouverture, fermeture ou vue explicitement
  choisie pendant la préparation empêche la reprise tardive de la remplacer.
  [Quatre régressions observées rouges avant correction ; 110 tests ciblés réussis](../artifacts/v1-finalisation/source-resume-ownership-2026-10-17/checkpoint.json),
  dont treize nouveaux cas. Les tests couvrent aussi panne de lecture, refus temporaire du stockage,
  retour Grille incomplet, refresh de fond, démontage et reprise réussie. Typage, format et lint passent ;
  React Doctor reste à 82/100, zéro erreur et 29 avertissements. Le schéma et l’IPC restent inchangés.
  Une campagne complète a révélé deux échecs dans la saisie des tests de notes : `elementClear` vide
  le DOM sans événement input ; un rendu rétablit l’ancien texte, puis la saisie s’y ajoute.
  [Diagnostic reproduit et correction du harnais](../artifacts/v1-finalisation/source-resume-ownership-2026-10-17/note-clear-analysis.json) :
  cinq reproductions sur six avec effacement WebDriver, six remplacements clavier exacts ; le helper
  navigateur/natif utilise désormais Cmd/Ctrl+A, Retour arrière et vérifie la valeur exacte, espaces
  compris, avant sauvegarde. Les huit cas ciblés puis la suite complète passent avec cette correction.
  Les rapports rouges sont conservés ; aucun comportement applicatif ni assertion n’est relâché.
  Les parcours natifs de reprise normale, rescan concurrent et retour de recherche sont préparés,
  non exécutés sur ce candidat. L’arbitre global fichiers/sources/Moodboards et le coordinateur natif
  de fermeture restent à implémenter ; ce correctif ne livre pas l’autorestauration des Moodboards.
- **Ordre des publications de fichiers** : `d856f6d` attribue un numéro de publication sous le verrou
  natif commun, avant de libérer chaque snapshot. Ce numéro couvre réponses, événements, préférences
  et dimensions, même sans changement de séquence de navigation. Une seule frontière d’acceptation
  empêche une réponse de démarrage ancienne de remplacer un fichier plus récent, un ancien événement
  de faire reculer la navigation ou les dimensions, et un doublon de réappliquer le chrome.
  La désactivation renvoie une borne atomique, y compris pour une session jamais affichée ; son
  acquittement tardif conserve un fichier plus récent. Cette borne remplace la collection non bornée
  d’identités retirées. Les événements sont décodés par le même contrat que les réponses IPC.
  [29 tests frontend, 11 tests Rust, dont douze nouveaux cas](../artifacts/v1-finalisation/viewer-publication-order-2026-10-17/checkpoint.json) ;
  deux régressions frontend et l’absence d’ordre natif ont été observées rouges avant correction.
  Compilation de production, Clippy strict, typage, oxlint et format passent ; React Doctor reste
  à 82/100, zéro erreur et 29 avertissements. Les premiers échecs de données de test, lint et du
  garde de formatage sont conservés. [Diagnostic et portée](../artifacts/v1-finalisation/viewer-publication-order-2026-10-17/diagnosis.json).
  Le scénario natif rejoue une vraie publication ancienne après retour aux sources, attend sa
  réception effective et vérifie qu’un nouveau fichier reste ouvrable. Il est préparé, non exécuté.
  Le contrat IPC change ; aucun schéma persistant ni budget de performance ne change. L’arbitre
  global des intentions et la fermeture système restent à implémenter ; le départ documentaire
  est traité par le jalon `7299a26`.
- **Diagnostic de l'ajout catalogue** : 80 essais à 50k et deux préparations terminent sans erreur de données.
  Les p50 témoins valent 1,96 s en bibliothèque et 2,52 s en requête. Le retrait expérimental des quatre
  index de bornes réduit d'environ 12 % et 11 % la médiane des rapports de temps CPU par paire.
  Les durées restent variables : le p50 global bibliothèque augmente de 1,96 à 2,07 s dans cette variante ;
  le retrait combiné des cinq index augmente de 4,50 % la médiane des rapports de durée en requête.
  Huit observations par scénario et une charge non maîtrisée ne qualifient pas les queues de latence.
  Les index de bornes servent au cadrage ; l'ancien index d'ordre sert encore au Canvas historique.
  **Tous les index du produit restent en place ; l'objectif de 100 ms reste ouvert.**
  [Mesures brutes](../artifacts/v1-finalisation/board-index-attribution-2026-10-17/comparison/summary.json)
  et [analyse vérifiée](../artifacts/v1-finalisation/board-index-attribution-2026-10-17/analysis.json).

## Livraison par lot

| Lot                     | Acquis prouvé et limite actuelle                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Travail restant                                                                                                                                                    |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| P0 Sauvegarde           | `418bb93` et 69 rapports sauvegardés hors du volume, restauration vérifiée. Les commits ultérieurs sont locaux.                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | Actualiser la sauvegarde indépendante ; push après les gates requis.                                                                                               |
| P1 Référence, F0        | Catalogue : 267 tests sur `48af0ee`, dont quatre nouveaux ; 22 exclus de l'exécution directe. Dernier harnais : 150 ; navigateur antérieur : 101/101. Viewport/renderer antérieurs : 162 sur `ae8231b` ; renderer courant : 75 et hôte : 10 sur `24ea156` ; navigateur courant : 105/105 sur `d856f6d`, ancien rouge Photo ouvert ; éditeur notes : 41 tests ciblés, catalogue 266 et placement unitaire 1 ; texte : sept sur `26b87a0` ; contrat IPC antérieur : un ; frontend ciblé antérieur : 46. Les campagnes cœur complètes et leurs rouges historiques ne sont pas fermés. | Terminer la couverture Rust et expliquer les timeouts/intermittences ; rejouer les gates finaux sur le candidat figé.                                              |
| P2 Performance, F6      | Écritures de source regroupées dans `a1051d8`. Les diagnostics isolent les coûts d'index sur le même binaire ; objectif catalogue 50k de 100 ms au p95 non atteint.                                                                                                                                                                                                                                                                                                                                                                                                                | Choisir une optimisation avec ses coûts de lecture, mesurer en conditions maîtrisées et qualifier Undo/Redo, groupes, verrous et durabilité.                       |
| P3 Fiabilité native, F1 | Concurrence Photo corrigée, quatre phases natives passées. Couverture générale antérieure : 86 cas en deux lots, premier lancement interrompu. Catégories de reprise du renommage conservées et testées dans `984b4a0`.                                                                                                                                                                                                                                                                                                                                                            | Reproduire et expliquer les échecs de focus et de reprise du renommage ; corbeille et campagne générale déterministe sur le candidat courant.                      |
| P4 Structure et qualité | Polling worker stabilisé, réponses d'aperçu obsolètes rejetées ; régressions ciblées réussies, gate navigateur Photo ouvert. React Doctor conserve 27 avertissements à examiner et deux faux positifs justifiés.                                                                                                                                                                                                                                                                                                                                                                   | Extractions utiles, diagnostics applicables, boucle V1 ciblée ; conserver les gates complets.                                                                      |
| P5 Parcours, F2–F5      | Ajout complet jusqu'à 50 000 identités, historique 27, session 28 avec checkpoint natif explicite/au départ, déclenchements automatiques et reprise intégrée ouverts, sélection native et gestes de translation/taille implémentés. Rectangle, gestes et surfaces notes/groupes testés hors fenêtre ; texte raccordé à l’hôte, planificateur et GPU testés et mesurés séparément ; éditeur de notes implémenté et testé en navigateur/catalogue, recette native préparée ; Tauri texte, 1 536 et 5 001 préparés.                                                                   | Recette Tauri du rectangle, texte des notes et édition notes/groupes, inspection Photo d'occurrence, reprise/fermeture de document, recette des parcours complets. |
| P6 Production, F8       | Exécutables arm64 et paquet de diagnostic ; CSP configurée. Collecte de 492 paquets vérifiée, complétude ouverte. Parseur d'inventaire signé v2 testé mais non activé.                                                                                                                                                                                                                                                                                                                                                                                                             | CSP native, vérification Developer ID et inventaire compilé, worker autonome signé, notices finales et version du paquet.                                          |
| P7 Recette macOS, F6–F7 | Aucun candidat installé qualifié sur corpus réel.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | Formats, couleurs, performance de bout en bout, accessibilité, périphériques, mixed-DPI, veille, installation, migration et récupération.                          |
| P8 DMG, F8              | Compte et certificat annoncés disponibles ; aucune identité valide trouvée dans la recherche par défaut de l'hôte.                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Résoudre l'accès au certificat, signer, notariser, agrafer le ticket, vérifier Gatekeeper et l'installation sur poste propre.                                      |
| P9 Windows              | Différé après macOS ; aucun poste Windows qualifié.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Tests natifs, codecs, fichiers/ACL, WebView2, GPU, accessibilité, installateur et mise à jour sur Windows réel.                                                    |

## Parcours Moodboards encore ouverts

La commande d'ajout complet ne termine pas F3/F4/F5. Le périmètre retenu demande encore :

- **Sélection par rectangle** : le [snapshot natif](../apps/desktop/src-tauri/src/viewport_host/board.rs)
  déclare `marqueeSupported: true` car le geste et le contour sont implémentés. Le
  [lecteur catalogue](../crates/catalog-store/src/board-marquee.rs) couvre les occurrences non résidentes,
  rotations, groupes repliés et images manquantes sans écrire dans l'historique. Le scénario Tauri préparé
  doit encore prouver le parcours natif complet : 1 536 objets, annulation, portée obsolète, réponse perdue
  et reprise sans double inversion. Le navigateur valide le transport et l'interface, le GPU est testé hors écran.
- **Notes et groupes** : les surfaces détaillées sont implémentées et testées sur le GPU hors écran.
  La préparation asynchrone, les régions visibles, le raccord à l’hôte et le partage des uploads avec les
  images sont implémentés et testés hors fenêtre. Création et modification de notes sont raccordées
  et testées en navigateur/catalogue ; restent qualification intégrée, regroupement/verrouillage
  et recette native complète.
  [Preuves et limites actuelles](../artifacts/v1-finalisation/board-text-host-2026-10-17/checkpoint.json).
- **Inspection Photo d'une occurrence** : ouvrir une image du board puis revenir à sa caméra et sa
  sélection, en distinguant transformation de l'occurrence et retouche de l'image.
- **Fermeture et reprise du document** : propriétaire natif de checkpoint, sauvegarde atomique caméra/
  sélection au départ et callbacks de fermeture/Quitter sont implémentés ; leur recette système reste
  ouverte. Le socle SQLite est testé par arrêts forcés. Restent fin de mouvement et sélection, coalescence,
  ordre des commandes autour des révisions caméra, arbitre des intentions,
  reprise intégrée et qualification des coûts. Les contrats et le propriétaire ont été relus par Astra ;
  caméra et sélection restent natives, sans écriture par frame.
- **Composition complète** : sources multiples, sélection hors page, groupes/verrous, occurrences multiples,
  modification, Undo/Redo, fermeture et réouverture dans le même parcours utilisateur navigateur et natif.

Le test 5 001 prépare cette qualification avec un pont E2E de sélection. Il ne prouve ni le clavier physique,
ni un redémarrage de processus, ni les performances 50k. Les autres parcours restent requis.

## Défauts et dépendances qui restent bloquants

- **Focus natif** : échec observé pendant une session déverrouillée sur `73cecdf`, avant les écritures.
  Application inactive, fenêtre ni key ni main, document caché. La cause reste à établir ; le verrouillage
  des tentatives ultérieures constitue un autre obstacle. [Diagnostic](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/focus-analysis.json).
- **Récupération de renommage** : un parcours isolé a échoué avec `rename startup recovery failed`, puis
  passé sans correction. Il reste rouge jusqu'à explication. `984b4a0` conserve maintenant une catégorie
  fermée dans les logs locaux et l'erreur E2E, sans chemins, SQL, identifiants ou chaîne d'erreur brute.
  Les messages publics et l'algorithme de récupération restent inchangés. Deux régressions ont été observées
  rouges avant le changement ; six tests de récupération passent ensuite, dont cinq nouveaux.
  [57 tests Rust ciblés réussis, un test adjacent ignoré](../artifacts/v1-finalisation/rename-recovery-diagnostic-2026-10-17/checkpoint.json)
  préparent la prochaine reproduction native ; ils n'établissent pas la cause de l'incident historique.
- **Double-clic Photo navigateur** : un cas échoue sur `24ea156` après un passage complet réussi sur
  `45771cb`, sans changement frontend. [Rapport rouge conservé](../artifacts/v1-finalisation/board-text-host-2026-10-17/browser-final/counts.json).
  [41 séquences instrumentées réussies](../artifacts/v1-finalisation/photo-double-click-2026-10-17/analysis.json),
  dont une après les six cas Photo précédents, montrent une surface stable et les changements de zoom attendus.
  Elles ne reproduisent pas l’incident et ne le ferment pas : sa cause reste indéterminée.
- **Autres intermittences** : timeouts historiques Scale/Translate 50k et renommage de 1 000 fichiers,
  rétention d'historique et démarrage Chrome. Les passages ultérieurs ne ferment pas ces incidents.
  Le timeout du hachage de test du double ajout a été reproduit et corrigé ; les autres causes restent ouvertes.
- **Runtime signé** : le [contrat à revoir](plans/2026-10-17-signed-runtime-contract-review.md) et le
  [parseur v2](signed-runtime-inventory-v2.md) séparent les pins amont des empreintes finales signées.
  [38 tests Rust ciblés](../artifacts/v1-finalisation/signed-inventory-v2-2026-10-17/checkpoint.json)
  ne prouvent pas l'authentification Developer ID, Library Validation ou le paquet installé.
  La revue Astra demandée et l'intégration native restent à faire.
- **Notices de distribution** : `30711c5` actualise les trois manifestes pour les dépendances de texte.
  [492 paquets, 921 références et 341 textes vérifiés](../artifacts/v1-finalisation/text-notices-2026-10-17/checkpoint.json) :
  467 paquets Rust, 25 npm, les 888 références précédentes conservées et 33 références ajoutées.
  Les 18 nouvelles archives et leurs 816 fichiers publiés correspondent aux sources installées ; les
  empreintes verrouillées des 678 paquets externes précédents sont inchangées. Les cinq archives MPL et
  leurs 65 fichiers sont revérifiés. HarfRust 0.5.2 omet sa licence dans l’archive : le texte MIT provient
  du commit indiqué par l’archive vérifiée, avec contrôle du blob Git et du SHA-256.
  Les 30 tests du collecteur, le format et le lint ciblés passent. `simd_helpers`, la réserve amont sur
  les SDK Apple et les revues globales restent ouverts. Le mode final refuse toujours la collecte ;
  `completeForDistribution` reste faux. Les notices et la disponibilité des sources MPL ne sont pas
  intégrées au paquet. La licence MIT du projet ne ferme pas ces revues.
  Ce lot de notices conservait les sources applicatives, le harnais et les exécutables. Le candidat
  courant est depuis reconstruit sur `5e061c7` avec l’éditeur de notes, la protection de ses brouillons,
  la reprise sources, l’ordre des publications, le registre des écritures incertaines, la conservation
  des pages, la publication des révisions caméra au chrome, le départ documentaire et la fermeture
  système natifs, puis la session durable et son propriétaire de checkpoint explicite/au départ et après installation du board.
  Déclenchements automatiques et reprise intégrée restent ouverts.
- **Recette et signature** : accès à une session Mac déverrouillée et à une identité Developer ID utilisable,
  puis essais du candidat installé. L'absence de poste Windows maintient P9 ouvert.

## Règles de preuve et prochaine exécution

Toutes les campagnes sont locales et passent par Portly. Utiliser Node 22.23.2, `.venv/bin/python` et
les outils verrouillés dans `.cache/quality-tools/bin`. Les tests natifs et les mesures de performance
restent séquentiels ; la charge d'autres projets n'est pas maîtrisée. Voir [quality-strategy.md](quality-strategy.md).

Le candidat E2E `5e061c7` et son lanceur sont prêts ; le gate navigateur Photo reste rouge. À la prochaine session réellement déverrouillée :
lancer le parcours de publication native (mode `publication`), la reprise sources normale et avec rescan, le retour de recherche, la création/édition de notes avec confirmation d’abandon du brouillon et le parcours texte, les trois parcours de geste (rectangle, translation/taille et viewport, ce dernier incluant la sauvegarde caméra et sa publication au chrome, disponible seul en mode `camera`), le diagnostic de focus,
la reprise du renommage, la corbeille, les sept cas natifs préparés, les trois cas du mode `departure`
et l'ajout 5 001, en conservant tous les échecs. Ajouter la campagne spécifique des événements
Close/Quit décrite ci-dessus ; le lanceur hérité ne remplace pas cette recette.
Le [lanceur courant](../artifacts/v1-finalisation/session-activation-2026-10-18/run-native.py)
vérifie les sources, les trois exécutables, les dix composants et la disponibilité de la session avant l'ouverture.
Les anciens lanceurs ne correspondent plus au candidat. La production reste à reconstruire après qualification ;
une modification du code invalide les preuves affectées.

Sans écran, poursuivre les décisions de performance et les fonctionnalités Moodboards manquantes.
Une modification du modèle persistant ou de l'historique exige la revue Astra prévue au plan.
Les budgets, limites, assertions et délais de validation ne sont pas relâchés pour obtenir un résultat vert.

`npm run build:production:desktop` exige un arbre propre et un environnement sans configuration E2E.
La commande produit les exécutables avec rapports assainis ; elle ne livre pas encore le DMG.
La prochaine livraison doit ajouter paquet autonome, notices, signature, notarisation, installation et
recette complète. **Aucune publication ni distribution n'a été effectuée.**

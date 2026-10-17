# Historique du suivi V1 au 16 octobre 2026

Archive du suivi au commit `2c4f390`, avant consolidation de la campagne native déverrouillée.
Le [suivi courant](v1-status.md) fait autorité pour les prochaines actions. Les résultats rouges et les
liens ci-dessous sont conservés comme preuves historiques.

# Suivi antérieur

Mis à jour le 16 octobre 2026. **Photo, Grille et Moodboards restent dans la V1.** La première livraison vise
macOS Apple Silicon par DMG signé et notarisé. Windows sera qualifié ensuite. Le projet est open source sous [licence MIT](../LICENSE), choisie le 16 octobre 2026.

Le [plan d'exécution Sol 6.1 et Astra](plans/2026-10-16-v1-execution-sol-6-1.md) définit les lots et leurs
critères de fin. La [roadmap du 10 octobre](plans/2026-10-10-v1-finalisation-roadmap.md) conserve les exigences
F0–F8 et le journal historique. L'application reste **non qualifiée pour distribution**.

La référence Rust `56dfa0a` comprend le refus des catalogues utilisant un schéma futur (`3c793fc`),
le démarrage Vite à froid (`78bba84`) et l'écriture groupée SQLite (`5547c73`). Le frontend exclut désormais
les contrôles E2E du bundle de production, même en présence des variables d'activation (`497f8e0`).
Le navigateur passe ses 94 cas sur ce commit propre. Le binaire natif a été reconstruit sur cette référence ;
les nouvelles campagnes restent rouges et leurs sources/binaires sont restés inchangés pendant l'exécution.
La sauvegarde privée autorisée porte toujours sur `418bb93`.

| Lot                       | État et preuve actuelle                                                                                                                                                                                                                                        | Prochaine action                                                                                                                                                               |
| ------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| P0 Sauvegarde             | Référence `fa1aad7` restaurée avec 1 015 empreintes identiques et historique reconstitué. Le candidat `418bb93` et 69 rapports supplémentaires sont sauvegardés sur le disque interne, avec vérification après copie autorisée.                                | Vérifier les étapes intermédiaires ; push après les gates requis.                                                                                                              |
| P1 Référence et suivi, F0 | Suite Rust cœur complète sur `56dfa0a` : 862 succès, 3 timeouts, 25 tests volontairement ignorés. Navigateur `497f8e0` : 94 succès, sans erreur Vite ni rechargement de dépendances.                                                                           | Diagnostiquer les trois timeouts et terminer les autres gates Rust/desktop. Le timeout Chrome historique reste inexpliqué.                                                     |
| P2 Performances, F6       | Écriture groupée sur `5547c73` : 37 tests Rust optimisés passent, ainsi que Clippy et rustfmt. Scale 50k passe isolément en 32,056 s mais dépasse 60 s dans la suite complète. Médiane CPU observée : 3 501 → 2 123 ms, six échantillons non contrôlés.        | Confirmer le gain sur machine au repos ; mesurer les coûts restants d'historique et d'index spatial. Objectif 100 ms non atteint, budgets inchangés.                           |
| P3 Fiabilité native, F1   | Sur le binaire `497f8e0`, quatre redémarrages passent leurs deux phases ; un seed échoue au focus. Les 39 fichiers généraux terminent : 59 succès, 20 échecs, un cas non exécuté après échec de hook. Écran verrouillé pendant la campagne générale.           | Qualifier en session déverrouillée ; distinguer focus, dépendances entre cas, densité Grille et renommage 5 001. Les rouges historiques et variantes de crash restent ouverts. |
| P4 Structure et qualité   | React Doctor : 79/100, 1 erreur dans un test et 35 avertissements.                                                                                                                                                                                             | Trier les causes ; extraire les responsabilités sans modification fonctionnelle mélangée.                                                                                      |
| P5 Parcours, F2–F5        | Sources, catalogue de boards et gestes existent ; qualification et fonctions restantes ouvertes.                                                                                                                                                               | Composition hors page, sélection rectangle, notes/groupes, aperçu agrégé, inspection Photo et fermeture/reprise.                                                               |
| P6 Production, F8         | Variables E2E refusées en production ; absence des contrôles vérifiée dans le JavaScript généré, avec contre-épreuve E2E et 94 cas navigateur. Licence MIT confirmée ; bundle désactivé, CSP absente. ONNX signé reste incompatible avec le hash amont actuel. | Préparer composants signés, worker embarqué, CSP, notices et paquet autonome, puis qualifier le paquet installé.                                                               |
| P7 Recette macOS, F6–F7   | Corpus réel, performance produit, accessibilité et matériel restent à qualifier sur le candidat.                                                                                                                                                               | Exécuter la matrice physique et les scénarios d'installation/migration/récupération.                                                                                           |
| P8 DMG, F8                | L'utilisateur indique disposer du compte et du certificat. La recherche du trousseau depuis l'environnement d'exécution ne trouve aucune identité Developer ID.                                                                                                | Résoudre l'accès à la signature après préparation du paquet, puis notariser et vérifier Gatekeeper.                                                                            |
| P9 Windows                | Différé après macOS ; aucune qualification des sources actuelles.                                                                                                                                                                                              | Obtenir une machine Windows et rejouer les scénarios natifs avant toute annonce de compatibilité.                                                                              |

## Preuves conservées

- [Sauvegarde et restauration](../artifacts/v1-finalisation/recovery-2026-10-16/backup-verification.json).
- [Copie indépendante vérifiée du candidat `418bb93`](../artifacts/v1-finalisation/recovery-2026-10-16/candidate-418bb93-independent-copy.json).
- [Découpage de l'historique](../artifacts/v1-finalisation/recovery-2026-10-16/review-history.json).
- [Campagne initiale interrompue et rouges Rust](../artifacts/v1-finalisation/baseline-2026-10-16/quality-initial-summary.json).
- [Suite Rust cœur complète sur `56dfa0a` : 862 succès et 3 timeouts](../artifacts/v1-finalisation/core-quality-2026-10-16/nextest/summary.json).
- [Contrôles auxiliaires Rust sur `c14023e`](../artifacts/v1-finalisation/core-quality-2026-10-16/auxiliary/summary.json) : livraison locale et HDR synthétique réussis ; politique de dépendances en échec faute de cache complet. L'[analyse Machete est invalide malgré son code zéro](../artifacts/v1-finalisation/core-quality-2026-10-16/machete-assessment.json).
- [Gate Machete strict : régressions et contrôles réussis](../artifacts/v1-finalisation/core-quality-2026-10-16/machete-followup/summary.json), après [deux échecs reproduits](../artifacts/v1-finalisation/core-quality-2026-10-16/machete-contract-red.log). Son [rejeu hors ligne](../artifacts/v1-finalisation/core-quality-2026-10-16/machete-offline/summary.json) refuse correctement les métadonnées incomplètes du pilote vendorié ; l'audit de licences révèle deux dépendances Windows BSL-1.0 encore à examiner.
- [Analyse complète Machete et politique de dépendances réussies](../artifacts/v1-finalisation/core-quality-2026-10-16/machete-policy/summary.json), après [relevé des usages indirects du pilote](../artifacts/v1-finalisation/core-quality-2026-10-16/machete-complete/summary.json). Les exceptions exactes et les textes de licence examinés sont documentés dans la [stratégie qualité](quality-strategy.md#dependency-policy).
- [Doc-tests Rust sur `38ff36e`](../artifacts/v1-finalisation/core-quality-2026-10-16/doctests/summary.json) : commande réussie pour 41 crates, sans exemple exécutable. La [documentation privée](../artifacts/v1-finalisation/core-quality-2026-10-16/documentation/summary.json) passe avec `-D warnings`.
- [Audits de vulnérabilités du 16 octobre](../artifacts/v1-finalisation/core-quality-2026-10-16/dependency-advisories/summary.json) : politique Rust réussie, zéro vulnérabilité RustSec et huit avis informatifs conservés ; npm rouge pour `source-map-js` et `smol-toml`.
- [Mise à jour npm limitée aux deux dépendances](../artifacts/v1-finalisation/core-quality-2026-10-16/npm-advisory-update/summary.json), puis [audit à zéro vulnérabilité, 936 tests JavaScript et contrôles frontend réussis](../artifacts/v1-finalisation/core-quality-2026-10-16/npm-quality/summary.json). React Doctor reste à 79/100, avec 1 erreur et 35 avertissements.
- [Conservation des erreurs de nettoyage : trois régressions reproduites](../artifacts/v1-finalisation/rename-cleanup-2026-10-16/red.json), puis [75 tests du harnais, types, oxlint et oxfmt réussis](../artifacts/v1-finalisation/rename-cleanup-2026-10-16/followup/summary.json).
- [Régression E2E en production reproduite](../artifacts/v1-finalisation/production-boundary-2026-10-16/red/summary.json) et [contrôle des deux bundles corrigés](../artifacts/v1-finalisation/production-boundary-2026-10-16/green/production-frontend.json).
- [Navigateur `497f8e0` : 94 cas réussis](../artifacts/v1-finalisation/production-boundary-2026-10-16/browser/summary.json) et [construction native fraîche, avec empreintes](../artifacts/v1-finalisation/production-boundary-2026-10-16/native-build/summary.json).
- [Redémarrages sur `497f8e0` : quatre scénarios complets, un seed en échec](../artifacts/v1-finalisation/production-boundary-2026-10-16/native-restart/summary.json).
- [Campagne générale `497f8e0` complète et rouge](../artifacts/v1-finalisation/production-boundary-2026-10-16/native-general/summary.json), avec [observation limitée au verrouillage de session](../artifacts/v1-finalisation/production-boundary-2026-10-16/native-general/console-observation.json).
- [Garde de session : deux régressions rouges](../artifacts/v1-finalisation/native-session-2026-10-16/red/summary.json), puis [69 tests, types, lint et format réussis](../artifacts/v1-finalisation/native-session-2026-10-16/followup/summary.json) et [refus vérifié sur la session macOS réelle](../artifacts/v1-finalisation/native-session-2026-10-16/host-probe.json).
- [Reproduction isolée des trois timeouts catalogue](../artifacts/v1-finalisation/baseline-2026-10-16/catalogue-isolated-summary.json).
- [Construction native et premier redémarrage](../artifacts/v1-finalisation/baseline-2026-10-16/native-initial-summary.json).
- [Suite native générale initiale complète, avec ses échecs](../artifacts/v1-finalisation/baseline-2026-10-16/native-default-initial/summary.json).
- [Correction APNG : scène courante acceptée avant lecture](../artifacts/v1-finalisation/native-fixture-2026-10-16/apng-green-summary.json).
- [Navigateur du candidat : 94 succès](../artifacts/v1-finalisation/browser-fresh-checkout-2026-10-16/green/summary.json), après [correction du dossier de captures](../artifacts/v1-finalisation/browser-fresh-checkout-2026-10-16/red/summary.json).
- [Échec de focus au redémarrage](../artifacts/v1-finalisation/native-candidate-2026-10-16/restart-focus-red/summary.json).
- [Recette native générale interrompue et conditions machine](../artifacts/v1-finalisation/native-candidate-2026-10-16/general-interrupted/summary.json).
- [Expérience SQLite optimisé dans les tests debug](../artifacts/v1-finalisation/sqlite-dev-diagnostic-2026-10-16/optimized-sqlite-debug-tests.json).
- [Signature ONNX sur copie et minimum macOS](../artifacts/v1-finalisation/packaging-2026-10-16/runtime-signing-diagnostic/summary.json).
- [Régressions de préparation, routage et isolation des tests natifs](../artifacts/v1-finalisation/native-fixture-2026-10-16/summary.json).
- [Première mesure optimisée des phases 50k](../artifacts/v1-finalisation/board-phase-2026-10-16/scale-50000-initial.json), diagnostique seulement.
- [Écriture groupée : comparaison, tests et limites](../artifacts/v1-finalisation/board-phase-2026-10-16/batch-summary.json), avec les rapports bruts [avant](../artifacts/v1-finalisation/board-phase-2026-10-16/batch-before/report.json) et [après](../artifacts/v1-finalisation/board-phase-2026-10-16/batch-after/report.json).
- [37 régressions Rust optimisées et Clippy](../artifacts/v1-finalisation/board-phase-2026-10-16/batch-checks/manifest.json) et [passage du scénario debug 50k](../artifacts/v1-finalisation/board-phase-2026-10-16/batch-final-checks/manifest.json).
- [Navigateur `5547c73` : 90 succès et échec de préparation Moodboards](../artifacts/v1-finalisation/board-phase-2026-10-16/batch-browser/summary.json).
- [Démarrage Vite à froid : cause, correction et limites](../artifacts/v1-finalisation/vite-cold-start-2026-10-16/summary.json), [12 cas ciblés](../artifacts/v1-finalisation/vite-cold-start-2026-10-16/dependencies-green/summary.json) et [qualité corrigée](../artifacts/v1-finalisation/vite-cold-start-2026-10-16/quality-followup/summary.json).
- [Campagne navigateur `78bba84` interrompue : 19 succès, qualification ouverte](../artifacts/v1-finalisation/vite-cold-start-2026-10-16/full-cold-candidate/summary.json), avec [état machine et processus du job](../artifacts/v1-finalisation/vite-cold-start-2026-10-16/full-cold-candidate/host-interruption.json).
- [Diagnostic du focus natif : tests, types et lint](../artifacts/v1-finalisation/native-focus-2026-10-16/quality-followup/summary.json) ; la cause native reste ouverte.
- [Refus des schémas futurs : régressions, migrations, Clippy et rustfmt](../artifacts/v1-finalisation/catalog-version-2026-10-16/quality/summary.json), après [reproduction des trois défauts](../artifacts/v1-finalisation/catalog-version-2026-10-16/red.json).
- [Observation instrumentée du redémarrage : seed et verify passent](../artifacts/v1-finalisation/native-focus-2026-10-16/restart-observation/summary.json), sur le binaire antérieur `8599b0d` ; ce passage ne ferme pas l'échec intermittent.
- [Outils verrouillés vérifiés](../artifacts/v1-finalisation/baseline-2026-10-16/targeted-quality-tools.json).
- [Résultat navigateur de la baseline](../artifacts/v1-finalisation/baseline-2026-10-16/browser-summary.json).
- [Inventaire initial des licences](../artifacts/v1-finalisation/baseline-2026-10-16/license-inventory.json), à rapprocher du paquet final.
- [Diagnostics React Doctor](../artifacts/v1-finalisation/baseline-2026-10-16/diagnostics.json).

La sauvegarde privée du disque interne se trouve sous `~/Backups/Infinite-viewer/2026-10-16-fa1aad7/`.
Elle contient un bundle Git autonome, une restauration contrôlée et les rapports textuels. Les données locales
et les images des rapports ne sont pas incluses dans cette archive de preuves.

Le [contrat d'ajout complet d'une sélection source](plans/2026-10-16-board-selection-append-review.md) est
préparé pour P5 : transaction unique, reçu idempotent, résolution hors page et historique de présence.
La revue Astra en lecture seule a été autorisée et lancée le 16 octobre. L'ajout reste limité
à 256 images résidentes dans l'application actuelle ; la proposition n'est pas une fonctionnalité livrée.

Son audit a révélé que l'ouverture du catalogue acceptait les versions de schéma inconnues. `3c793fc` les
refuse avant configuration ou migration, y compris si une migration connue manque. Les trois nouvelles
régressions passent ; la sélection « migration » passe 15 tests (dont deux nouvelles régressions), avec
un enfant de test de crash volontairement ignoré et appelé par son scénario parent. L'ouverture concurrente
et les contrôles Rust passent. Le format du catalogue courant n'a pas changé.

## Conditions d'exécution

Portly fonctionne avec les permissions d'accès de l'environnement hôte. Utiliser Node 22.23.2, le Python de
`.venv` et placer `.cache/quality-tools/bin` avant les outils globaux : `cargo-llvm-cov 0.8.7` est déjà installé
à cet emplacement, tandis que le chemin global fournit 0.9.0. Les campagnes restent locales et séquentielles.

Les échecs initiaux restent conservés. Un test ciblé réussi ne ferme pas un défaut intermittent sans cause
établie. La livraison exige les preuves du candidat installé, les notices du contenu embarqué et une signature utilisable.

La campagne initiale conserve deux timeouts à 60 s (translation/redimensionnement 50k) et un timeout
intermittent de rétention d’historique. Les essais isolés servent au diagnostic ; ils ne ferment pas ces rouges.
Le rapport initial était incomplet, avec 182 tests non exécutés. La nouvelle campagne Rust cœur sur
`56dfa0a` termine les 865 tests sélectionnés : 862 passent, trois dépassent 60 secondes à leurs deux
tentatives, et 25 tests restent volontairement ignorés. Les timeouts concernent Scale 50k, Translate 50k
et le cycle de renommage de 1 000 fichiers. Le passage isolé de Scale en 32,056 s ne ferme donc pas ce rouge.
La rétention d'historique passe cette fois en 20,545 s ; son intermittence reste inexpliquée. Les délais et
le profil restent inchangés, avec deux threads de test et un groupe natif limité à un test. L'arbre reste
propre durant toute la campagne. Les autres gates, notamment documentation, couverture et desktop, restent ouverts.

Les smoke de livraison locale et de HDR synthétique passent ensuite sur `c14023e`. Le gate Machete a été
durci dans `df764ac` : une erreur d'analyse ne peut plus passer grâce au seul code zéro. Après préparation
explicite des caches principal et vendorié, les deux lockfiles restent identiques. L'analyse complète,
les bans, licences et sources passent hors ligne avec des exceptions limitées et justifiées : deux usages
indirects dans le seul pilote vendorié et BSL-1.0 pour `clipboard-win 5.4.1`/`error-code 3.4.0` seulement.
Les avertissements de versions multiples restent visibles. Les audits de vulnérabilités séparés passent
ensuite pour Rust ; npm révèle deux dépendances transitives de développement vulnérables : `source-map-js 1.2.1`
(élevée) et `smol-toml 1.8.0` (modérée). Le lockfile passe respectivement à `1.2.2` et `1.9.1`, sans changement
des manifests ni des autres versions. Le nouvel audit compte zéro vulnérabilité. Les 743 tests frontend,
111 contrats, 7 tests UI et 75 tests du harnais passent, ainsi que les types, lint, format et bundles de
production/E2E. La lecture TOML réelle de WebdriverIO passe également. La recette navigateur de ce nouveau
lockfile et les notices du paquet final restent à vérifier.

Le contrôle de production reproduit d'abord quatre échecs unitaires et la présence du bridge, des fixtures,
du registre et de WDIO dans le bundle contaminé par les variables E2E. Après correction, ces cinq modules
et l'objet global sont absents du JavaScript de production ; ils restent présents en mode `e2e` explicite,
même sans les overrides. Les sept cas du contrat, les 743 tests frontend et les types passent. React Doctor
reste à 79/100. Le nouveau gate local fait partie des profils `quality` et `full` ; la qualification native
du paquet de production reste distincte et ouverte.

Sur `497f8e0`, les 94 cas navigateur passent, avec un cache Vite neuf propre à la campagne, sans erreur
de précompilation ni rechargement de dépendances. Ce résultat qualifie cette exécution ; il ne résout pas
à lui seul le timeout de création de session observé antérieurement. La construction E2E native est réussie
sur le même commit. Les quatre redémarrages source/query/search/trash passent seed et verify ; le scénario
de persistance échoue avant ses assertions métier, faute de focus. AppKit indique alors une application
inactive, une fenêtre visible mais ni principale ni active, et la WebView est masquée.

La campagne générale suivante termine les 39 fichiers : 26 réussis et 13 en échec. Les JUnit contiennent
80 entrées : 59 succès, 20 échecs (dont un hook) et un cas non exécuté après ce hook. Le relevé effectué
pendant l'exécution constate le verrouillage macOS depuis 16:57:51 UTC, avant les premiers échecs de focus
à partir de 16:57:59. Cette observation explique la session indisponible pendant cette période, mais ne
prouve pas la cause du redémarrage précédent ni de tous les autres échecs. Les rapports restent rouges.

Le harnais vérifie désormais le verrouillage avant la préparation du bundle, chaque lancement de scénario
ou phase de redémarrage, et l'activation explicite. Une session verrouillée ou impossible à lire échoue
immédiatement. Le diagnostic de focus conserve aussi l'état de session observé à l'échec. Deux régressions
échouent avant intégration du garde ; les 69 tests unitaires du harnais, les types, oxlint et oxfmt passent
ensuite. La sonde macOS réelle refuse la session verrouillée sans lancement d'application. Les interactions
natives restent à qualifier après déverrouillage ; aucun réglage de verrouillage ni délai n'a été modifié.

Le renommage de 5 001 fichiers atteint sa sélection complète avec 512 éléments résidents, puis attend
sans succès le témoin `rename-complete` pendant 120 secondes. Le nettoyage échoue ensuite avec
`database is locked`, masquant l'erreur initiale dans le JUnit. Le renommage, le nettoyage et la conservation
des erreurs demandent un diagnostic distinct. Dans le smoke, les erreurs de total, de panneau de renommage
et de note peuvent dépendre de l'état des cas précédents ; elles ne sont pas attribuées au verrouillage.

La régression de masquage est maintenant reproduite en invoquant le scénario réel avec ses frontières
natives simulées. Le harnais conserve l'erreur initiale et les erreurs de nettoyage dans un diagnostic
commun, nettoie les sources successivement et poursuit sur l'autre source en cas d'échec. Une fixture dont
le nettoyage natif échoue reste sur place. Les six nouveaux cas passent, ainsi que les 75 tests du harnais,
les types, oxlint et oxfmt. Le délai de publication de 120 s et la recette native restent ouverts ; ce correctif
ne prouve ni la fin du renommage de 5 001 fichiers ni la disparition de sa contention.

Les trois tests catalogue échouent également en série, sans retry (60 s chacun), sur le même commit.
Un échantillon de pile pendant la translation 50k observe encore l’insertion de la fixture, avant le geste.
La charge des autres projets n’est pas contrôlée ; les phases fixture/opération et les mesures optimisées
doivent être séparées avant de conclure sur la cause ou de modifier le code.

La suite native générale initiale avait exécuté ses 41 fichiers (36 passent, 5 échouent) : ses JUnit contiennent 86 cas,
dont 82 réussis et 4 échoués. Deux autres fichiers échouent au chargement faute des paramètres seed/verify ;
ils ne figurent pas dans ce total de cas. Le redémarrage initial conserve séparément un seed réussi et une
vérification échouée. Les scénarios exclus du lanceur général restent à qualifier par leurs lanceurs dédiés.
Les corrections du lanceur sont enregistrées dans `fc1f7b9` : huit régressions unitaires passent,
les cinq scénarios de redémarrage passent leurs deux phases, et l’enchaînement natif qui contaminait
la vue agrégée passe avec un profil distinct par fichier. Ces essais utilisent encore le binaire natif
construit sur `fa1aad7` ; aucun correctif applicatif n’était nécessaire pour ces causes de préparation.
Le navigateur a depuis été rejoué sur `418bb93` : 94 cas passent après correction du répertoire de captures
qui manquait dans le checkout neuf. Cette preuve historique ne remplace pas la campagne `497f8e0` ci-dessus.

Le démarrage Vite à froid a ensuite révélé deux dépendances découvertes après la navigation : l'injection
StyleX générée et Tooltip du paquet UI lié. `78bba84` les précompile explicitement, isole le cache de chaque
campagne et fait échouer le lanceur si Vite signale une erreur ou un rechargement complet. Cette dernière
condition couvre un faux succès observé : WDIO et les JUnit pouvaient rester verts malgré les erreurs
de compilation consignées par `afterTest`. Sept tests du serveur et 56 tests E2E unitaires passent ;
les 12 cas ciblés démarrent avec un cache vide sans erreur ni rechargement de dépendances.

Sur le commit propre `78bba84`, les trois premiers fichiers navigateur passent, soit 19 cas. La création
de session Chrome du quatrième expire pendant une forte charge machine (74 à 79 pour 10 processeurs
logiques). La campagne a été arrêtée via Portly, code 143. Elle n'est pas qualifiée ; le timeout reste à
expliquer ; les 75 autres cas ont depuis été exécutés dans la nouvelle campagne complète `497f8e0`.
Aucun délai ni budget n'a été augmenté et ce résultat historique reste conservé.
L'ancien retry de connexion WebDriver reste déclaré dans la configuration.

L'instrumentation de l'acquisition du focus consigne les états AppKit et DOM, en conservant la cause
initiale même si une sonde échoue. Le délai reste à cinq secondes et le relevé ne réactive pas la fenêtre.
Trois tests couvrent cette instrumentation ; elle ne constitue ni une correction du focus ni une nouvelle
qualification native. Le binaire E2E a depuis été reconstruit sur `497f8e0`.
L'observation instrumentée passe ses deux phases de redémarrage sur le même binaire `8599b0d` que l'échec
initial. Le problème ne s'est donc pas reproduit pendant cet essai ; il reste ouvert. Les 59 tests unitaires
du harness, ses types, oxlint et oxfmt passent après ajout du diagnostic.

Le profil CPU séparé observe surtout l'exécution des UPDATE SQLite pendant sa fenêtre d'échantillonnage.
Le correctif réutilise les positions et dimensions exactes de l'historique dans un seul UPDATE, en conservant
les triggers spatiaux et le format persistant. Le test ajouté provoque une erreur après la deuxième écriture,
vérifie le rollback de neuf tables, puis la relance du même identifiant d'opération et Annuler/Rétablir.

La comparaison optimisée utilise les mêmes 50 000 nœuds synthétiques, deux échauffements et six mesures.
La médiane CPU Scale passe de 3 501 à 2 123 ms ; son p95 mural passe de 22 732 à 6 170 ms. La charge machine
diffère fortement et Undo/Redo, inchangés, varient aussi. Ces observations ne qualifient donc pas le gain,
les p95/p99 ni l'objectif de 100 ms. L'écart historique initial reste inexpliqué.

Le correctif `8599b0d` lie la lecture à l’acceptation de la scène correspondant à l’image et à ses dimensions,
au lieu de réutiliser le seul état « moteur prêt » de la scène précédente. Neuf tests ciblés et les trois
scénarios Photo natifs passent, dont lecture automatique APNG, récupération GPU, réglages et export.
React Doctor reste à 79/100. Cela ne remplace pas la recette globale ni les mesures sur un candidat optimisé.

Sur `418bb93`, le dernier redémarrage de persistance échoue avant ses assertions de données : la WebView
n'acquiert pas le focus clavier en cinq secondes. Les quatre autres redémarrages passent leurs deux phases.
La suite générale, lancée séparément, termine un scénario Moodboards puis est interrompue pendant le suivant,
après observation d'une charge système de 100,88 / 78,82 / 52,95 sur 1 / 5 / 15 minutes. Le succès ciblé
ne ferme pas la campagne. Notre tâche qualité en attente est arrêtée avant son premier contrôle et notre
application E2E est fermée par son chemin exact ; les autres projets ne sont pas modifiés.

L'expérience qui compile seulement `libsqlite3-sys` avec `opt-level=2` conserve les mêmes trois tests et leurs
délais de 60 secondes, sans retry. L'historique passe en 51,120 s ; Scale et Translate 50k dépassent encore
le délai. Ce réglage n'est pas adopté et le succès de l'historique ne ferme pas son intermittence. Le profil CPU
séparé et la comparaison avant/après de l'écriture groupée sont maintenant conservés ; la campagne contrôlée reste ouverte.

Sur `5547c73`, le navigateur produit 92 entrées JUnit : 90 succès, un échec de hook et un cas marqué ignoré.
Les quatre cas Moodboards ne sont pas validés. Le hook échoue pendant le chargement initial, avec des
réoptimisations Vite et des modules précompilés introuvables dans le journal. Le frontend et les tests E2E
sont identiques à ceux de `418bb93` ; cette piste de chargement à froid reste à reproduire et corriger.

Pour P6, la copie ONNX signée ad hoc passe `codesign --verify --strict` mais son SHA-256 diffère du fichier
amont vérifié. Le chargeur actuel refuserait cette empreinte. L'original reste intact et aucun certificat
Developer ID n'est utilisé dans cet essai. La commande de chargement Mach-O indique `minos 14.0` ; le paquet
qui inclut cette dépendance doit en tenir compte, puis qualifier sa compatibilité réelle.

## Socle d’historique pour l’ajout complet aux Moodboards

Le contrat revu par Astra est implémenté pour la lecture et la restauration de l’historique de présence.
La migration 27 marque cette nouvelle variante persistante sans réécriture des tables ou données existantes.
Chaque entrée exige deux payloads exclusifs : mêmes identités ordonnées, présence avant fausse et après vraie.
Le replay valide les identités, leur appartenance au document, la présence attendue et le nombre exact
de lignes modifiées. Une erreur annule nœuds, index spatial, curseur, révision et reçu dans la même transaction.
Les propriétés de composition et références sources nulles restent conservées ; aucune collecte des nœuds
masqués n’est introduite. Les budgets restent à 2 MiB par snapshot, 32 MiB et 128 entrées pour l’historique.

La [contre-épreuve initiale](../artifacts/v1-finalisation/board-source-append-2026-10-16/presence-red-compiled/summary.json)
compile et reproduit trois échecs sur cinq tests : payload hybride accepté par le lecteur legacy, format
de présence non reconnu et schéma encore à 26. Le premier essai antérieur échouait à compiler le montage
de test et n’est pas une preuve comportementale. Après implémentation, les
[contrôles stricts et la suite catalogue](../artifacts/v1-finalisation/board-source-append-2026-10-16/presence-quality-first/summary.json)
passent : rustfmt, Clippy sur toutes les cibles et fonctionnalités, **236 tests réussis, 17 ignorés**,
avec les délais Nextest existants et sans retry. Les 11 nouvelles régressions couvrent aussi le refus
d’une écriture partielle injectée, la réouverture, la disparition de localisation, les groupes et transformations,
la rétention et les branches abandonnées. Le replay de 300, 5 001 et 50 000 occurrences contrôle les tailles
JSON réelles, les nœuds étrangers à l’opération, la géométrie et l’index spatial. Ce test utilise des occurrences
synthétiques insérées directement et ne prouve pas encore l’ajout complet depuis une sélection utilisateur.

La [vérification avec deux vrais binaires de lecture](../artifacts/v1-finalisation/board-source-append-2026-10-16/reader-compatibility/summary.json)
confirme que le lecteur propre `f86dede` crée un catalogue 26 puis refuse un catalogue 27 avant configuration,
avec contenu du fichier et mode de journal inchangés. Le nouveau lecteur crée un catalogue 27. Les binaires
de développement antérieurs au garde de version restent seulement protégés contre le faux Undo par
l’absence du champ legacy obligatoire `nodes` ; ils ne sont pas déclarés incapables d’ouvrir le catalogue.

Ces validations portent sur le diff de catalogue depuis `f86dede`, avec empreintes des sources inchangées
pendant chaque campagne. La commande `AppendSourceSelection`, sa résolution native complète, ses reçus
et son raccordement frontend restent à réaliser. Le diagnostic natif Photo attend toujours la confirmation
de disponibilité demandée après la campagne précédente. Aucun ancien échec intermittent n’est fermé
par ces succès catalogue.

Le socle est enregistré dans `2a7b7f4`. Sur ce commit propre, la
[suite navigateur complète](../artifacts/v1-finalisation/board-source-append-2026-10-16/presence-browser/summary.json)
passe ses **94 cas dans 11 fichiers**, sans erreur Vite ni rechargement de dépendances. La
[consolidation des preuves](../artifacts/v1-finalisation/board-source-append-2026-10-16/presence-checkpoint.json)
vérifie que les empreintes catalogue correspondent exactement aux sources testées avant commit.
Le frontend, les contrats et les tests E2E sont inchangés depuis `f241da1` ; les diagnostics React Doctor
existants restent ouverts. Format, lint et assainissement des rapports passent également.

## Commande native d’ajout de sélection complète

`AppendSourceSelection` reçoit uniquement le contexte de source et les identités ordonnées. Le chemin
bibliothèque vérifie propriétaire et disponibilité ; le chemin agrégé vérifie aussi révision, profondeur,
filtres et représentation canonique. Il partage la priorité localisation/chemin avec `source_query_items`,
sans reconstruire le rang global de la vue. Les reçus sont consultés avant cette résolution. Une seule
transaction immédiate insère occurrences, preuves de source, historique de présence, révision et reçu.
Le placement est commun au petit ajout existant et au nouveau chemin ; capacité et ordre Z sont lus une
seule fois. La capacité de 100 000 compte toujours les occurrences masquées, sans collecte implicite.

La [contre-épreuve initiale](../artifacts/v1-finalisation/board-source-append-2026-10-16/append-red/summary.json)
refuse le nouveau variant de commande. Après implémentation, le
[premier scénario de 300 identités](../artifacts/v1-finalisation/board-source-append-2026-10-16/append-green-first/summary.json)
passe. La première campagne étendue passe sept cas sur huit ; le cas restant échoue pendant la préparation
d’un état non vérifié qui violait une contrainte SQLite. Ce montage est corrigé en retirant puis restaurant
les clés natives avec leur indicateur de vérification. Les gros montages synthétiques utilisent des requêtes
préparées ; leurs durées ne constituent pas une mesure du scanner ni du parcours produit.

La [campagne finale](../artifacts/v1-finalisation/board-source-append-2026-10-16/append-quality-final/summary.json)
passe rustfmt, Clippy strict sur toutes les cibles et fonctionnalités du catalogue, le check desktop complet
et **245 tests catalogue, 17 ignorés**. Les neuf nouveaux scénarios vérifient : ajout de 300 localisations,
5 001 identités multi-source avec réouverture et disparition d’une source, deux ajouts de 50 000 via les deux
résolveurs, conservation des occurrences masquées et refus à 100 000, rejet d’entrées invalides, filtres et
révisions, changement de représentant canonique, échange de chemins avant rafraîchissement, erreur injectée
après deux insertions, réponse perdue après commit et expiration du reçu. Le scénario double 50 000 passe
en 37,686 secondes dans cette suite debug, sous le délai Nextest inchangé de 60 secondes. Ce temps comprend
le montage et les contrôles ; il ne qualifie aucun budget de performance du produit.

Les sources restent inchangées pendant les campagnes et sont identifiées par leurs empreintes. Le frontend
n’a pas encore changé : l’action reste limitée à 256 images résidentes. Le prochain lot doit capturer
l’intention avant toute attente, reconnaître les refus certains et conserver une tentative antérieure
incertaine quand un reçu expiré produit un conflit. Les parcours navigateur/Tauri d’ajout hors page et les
rapports optimisés des phases restent nécessaires. Le dernier navigateur 94/94 porte sur `2a7b7f4` ; il ne
qualifie pas cette nouvelle commande native. Aucun échec natif historique n’est fermé par ces succès Rust.

## Raccordement frontend de la sélection complète

Le catalogue de `0a109db` correspond aux empreintes testées des 245 tests réussis, 17 ignorés
([checkpoint](../artifacts/v1-finalisation/board-source-append-2026-10-16/append-checkpoint.json)).
`974b6cf` raccorde Photo/Grille à `AppendSourceSelection`, en conservant le contexte bibliothèque ou
requête, les identités ordonnées, les filtres et le tri. La capacité contractuelle est de 50 000 identités ;
le chrome ne résout ni les dimensions ni le placement et ne dépend plus de la page d’images résidente.
La visionneuse autonome ne reprend pas une sélection de bibliothèque masquée pour effectuer cet ajout.

Les [contre-exemples frontend initiaux](../artifacts/v1-finalisation/board-source-append-2026-10-16/frontend-red/summary.json)
reproduisent la mutation d’une commande pendant la lecture de révision, la suppression d’une enveloppe
incertaine lors d’un conflit de relance, et l’absence du nouveau contrat d’entrée. La commande possède
maintenant sa copie avant le premier await. Une réponse perdue conserve les mêmes identifiants, révision
et contenu. Actualiser permet d’inspecter le moodboard visé sans remplacer la demande ; un refus lors
d’une relance n’est pas présenté comme la preuve que la tentative initiale a échoué.

Les refus natifs sont structurés et liés au document et à l’opération. Seuls les refus connus de la phase
`apply_board_operation` sont certains ; une erreur de statut ou de viewport après le reçu reste incertaine.
Effect valide requêtes, réponses et identités. Une réponse malformée garde la demande en attente sans
exposer son détail de décodage dans le message utilisateur. Le message de capacité précise les 100 000
enregistrements conservés, y compris ceux masqués par l’historique.

La [qualification frontend courante](../artifacts/v1-finalisation/board-source-append-2026-10-16/frontend-quality-browser-fixture/summary.json)
passe format, lint, types et **954 tests** : 760 desktop, 112 contrats, 7 UI et 75 tests du harnais.
React Doctor, périmètre modifié, indique **82/100, 1 erreur et 18 avertissements** ; l’erreur préexistante
`use-library-switcher.test.ts` reste ouverte. Ce périmètre ne remplace pas le bilan complet 79/100, 1 erreur
et 35 avertissements. Les [contrôles de production](../artifacts/v1-finalisation/board-source-append-2026-10-16/frontend-production-browser-fixture/production-frontend.json)
vérifient que les adaptateurs et nouvelles observations E2E sont exclus du bundle de production.

La [première qualification Rust](../artifacts/v1-finalisation/board-source-append-2026-10-16/desktop-boundary-first/summary.json)
passe les 194 tests desktop, mais Clippy demande un constructeur const et la suppression de deux unwrap
dans le nouveau test. Ces diagnostics sont corrigés sans allowance : la
[qualification finale](../artifacts/v1-finalisation/board-source-append-2026-10-16/desktop-boundary-final/summary.json)
passe format, Clippy strict toutes cibles/fonctionnalités et **194 tests desktop**, 9 ignorés.

Le [premier navigateur sur `974b6cf`](../artifacts/v1-finalisation/board-source-append-2026-10-16/append-browser-first/summary.json)
passe **95 cas sur 96** : l’ajout bibliothèque de 300 images passe, mais le montage agrégé attend avant
l’ajout un ordre complet normalement fourni par le renderer natif. Le navigateur n’en dispose pas pour
cette requête de 5 001 images hors page. `f13b5ad` prépare donc les identités d’affichage depuis le catalogue
synthétique et les fournit à la sélection, sans hydrater les images hors page dans l’application.
Cette correction conserve les assertions de contenu, d’ordre, de nombre résident, d’Annuler/Rétablir,
de retour à la sélection et de réouverture, ainsi que tous les délais.

La [campagne complète sur `f13b5ad`](../artifacts/v1-finalisation/board-source-append-2026-10-16/append-browser-final/summary.json)
passe **96/96 cas**, sur 12 fichiers, sans erreur Vite ni rechargement de dépendances, avec sources
inchangées. Le [checkpoint consolidé](../artifacts/v1-finalisation/board-source-append-2026-10-16/frontend-checkpoint.json)
relie ce commit propre aux empreintes des contrôles catalogue, desktop, frontend et production.
Ces E2E navigateur utilisent des adaptateurs synthétiques : ils ne qualifient pas le renderer, l’IPC Tauri
ni l’historique SQLite du paquet installé. Les E2E natifs du nouveau parcours, ses mesures optimisées
par phase et les anomalies natives historiques restent ouverts. La disponibilité du Mac pour le diagnostic
Photo demandé précédemment attend toujours une réponse ; aucune nouvelle campagne native n’a été lancée.

## Tests du changement de bibliothèque dans un client monté

Le diagnostic React Doctor `no-prop-callback-in-render` provenait du test : il appelait une callback de
capture pendant `renderToStaticMarkup`, puis utilisait le résultat du hook sans monter ses effets.
Le [bilan initial complet](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/baseline/summary.json)
reproduit cette erreur et 29 avertissements. Le nouveau montage jsdom crée un root React sous StrictMode,
clique un vrai bouton dans `act` et démonte le composant après chaque cas. Les quatre tests purs et les
trois cas de propriété de la bibliothèque sont conservés. Deux cas vérifient l’état en attente, la
sérialisation des clics et le refus d’un résultat reçu après démontage.

La [contre-épreuve par mutation](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/mutation/summary.json)
désactive temporairement le seul incrément de révision au démontage : le test échoue parce que la réponse
tardive remplace la bibliothèque. La restauration exacte du hook rend ses neuf tests verts. Cette preuve
précède uniquement le renommage du helper de test et la clarification d’un intitulé. Le hook livré n’est
pas modifié. La première campagne complète relève une variable masquée dans le nouveau test ; le helper
est renommé sans suppression de règle.

La [qualification finale](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/quality-final/summary.json)
passe format, lint, types, **956 tests** (762 desktop, 112 contrats, 7 UI, 75 harnais), audit npm et frontière
production/E2E. React Doctor atteint **82/100, zéro erreur et 29 avertissements sur le périmètre complet** ;
le périmètre modifié compte 18 avertissements avec le même score. Les avertissements restent à examiner.
Le paquet jsdom 29.1.1 est une dépendance de développement exacte : 37 paquets ajoutés, aucune version
existante modifiée. Leurs moteurs déclarés acceptent le minimum Node 22.18.0 du dépôt ; les tests ont été
exécutés sur Node 22.23.2. L’audit ne relève aucune vulnérabilité.

La [campagne navigateur sur le commit propre `fce36be`](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/browser/summary.json)
passe **96/96 cas sur 12 fichiers**, en 142,8 secondes, sans erreur Vite ni rechargement de dépendances.
Le [checkpoint](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/checkpoint.json) rattache les
310 empreintes vérifiées aux sources de la qualification finale. Cette modification des tests et d’une
dépendance de développement ne corrige pas les défauts natifs historiques ; aucune campagne native
supplémentaire n’a été lancée. Le diagnostic Photo attend toujours la réponse à la disponibilité demandée.

## Diagnostic natif de la reprise Photo après disponibilité confirmée

Le [parcours ciblé](../artifacts/v1-finalisation/query-resume-2026-10-16/native-diagnostic/summary.json)
passe ses **deux phases**, seed puis nouveau processus, en 14,5 secondes, sans retry. Il utilise le checkout
propre `f86dede` dont seuls les documents diffèrent du commit instrumenté `f241da1`, et les binaires déjà
construits dont les empreintes restent inchangées. Le frontend plus récent de la sélection Moodboards
complète n’est donc pas qualifié par cette campagne.

La [trace verify](../artifacts/v1-finalisation/query-resume-2026-10-16/native-diagnostic/source-query-resume-verify.json)
montre la reprise commencée à 53 ms, le chargement de la page 595 terminé à 275 ms, les 600 sélections et
l’index 599 restaurés, puis `resume:complete = true` à 285 ms et Photo à 286 ms. Le premier rafraîchissement
arrive à 3 764 ms, après la reprise. Les compteurs d’intention restent `1:0:0`. Les assertions vérifient
également sources surveillées, filtre, tri, sélection hors page, rendu Photo et retour Grille.

Ce passage ne reproduit pas l’entrelacement du contre-exemple réduit. L’anomalie native historique reste
ouverte ; aucune correction fonctionnelle n’est revendiquée. La prochaine preuve doit imposer un
rafraîchissement pendant la reprise puis vérifier le maintien de l’intention utilisateur. La campagne
est terminée et le Mac a été rendu disponible à l’utilisateur.

## Banc de phases de l’ajout complet

Le nouveau producteur de mesure et ses appels sont compilés uniquement sous `cfg(test)`. Il appelle les
vraies APIs du catalogue et sépare résolution, placement, écritures, historique, reçu/révision et commit.
Le mode avec observation détaillée alterne avec le mode sans lectures d’horloge par phase ; chaque mode
conserve ses échantillons bruts. Les petits temps de placement comprennent le surcoût d’instrumentation.
La méthode précise ces limites et ne qualifie ni l’IPC ni le renderer ni les délais du produit.

Le [premier contrôle](../artifacts/v1-finalisation/board-append-phases-2026-10-16/quality-first/summary.json)
révèle un oubli du montage synthétique : les sources n’étaient pas choisies avant la création de requête.
Le montage utilise maintenant `choose_sources`. Les cinq diagnostics Clippy sont corrigés sans allowance.
Les deux tests du banc passent : nettoyage de l’observation après erreur, refus d’imbrication, échantillons
bruts et exactitude Annuler/Rétablir pour les deux résolveurs. Format, Clippy strict et check desktop passent.

La [suite catalogue complète](../artifacts/v1-finalisation/board-append-phases-2026-10-16/quality-final/summary.json)
termine avec **244 succès sur 247, trois timeouts et 18 tests ignorés**. Le double ajout de 50 000,
Scale 50k et Translate 50k dépassent le délai existant de 60 secondes, sans retry. Le premier cas avait
passé en 37,686 secondes dans une campagne antérieure. La charge du Mac est observée autour de 40 pendant
ce nouveau timeout ; cela ne prouve pas sa cause. Ces échecs restent ouverts. Le banc optimisé peut servir
au diagnostic malgré cette suite rouge : son exécution ne constitue pas un gate de livraison réussi.

Le [premier lancement optimisé](../artifacts/v1-finalisation/board-append-phases-2026-10-16/diagnostics/summary.json)
produit les deux rapports de 300 éléments, puis reste longtemps sur le cas bibliothèque de 5 001 éléments.
Le [prélèvement de pile](../artifacts/v1-finalisation/board-append-phases-2026-10-16/profile-observation.json)
observe les 166 échantillons du thread actif dans `collect → Connection::execute → SQLite`, au site de
suppression SQL du document utilisé par le montage. Ce prélèvement perturbe le cas courant ; celui-ci
n’est pas une référence de performance. La campagne est arrêtée explicitement après 216 secondes, avec
code 143 et les deux premiers rapports conservés ; aucun rapport 50k n’a été produit par ce lancement.

Le montage utilise désormais un catalogue temporaire neuf pour chaque mode d’observation et chaque
itération. Les opérations mesurées restent les vraies APIs catalogue ; l’ouverture, la préparation,
la fermeture SQLite et la suppression du dossier ont leurs temps séparés. Le profil et le schéma du
rapport changent pour éviter une comparaison directe avec le premier montage. La
[contre-épreuve](../artifacts/v1-finalisation/board-append-phases-2026-10-16/fixture-mutation/summary.json)
réintroduit la cascade SQL et vérifie que le test la refuse, même sur trois nœuds. Les trois timeouts
de la suite catalogue restent ouverts ; cette correction concerne le banc de mesure.

## Six diagnostics d’ajout sur catalogues indépendants

La [campagne sur `83cf53b`](../artifacts/v1-finalisation/board-append-phases-2026-10-16/diagnostics-fresh/summary.json)
termine ses six cas en 24 min 33 s, sans retry ni modification des sources. Chaque cas utilise vingt
catalogues temporaires indépendants : quatre chauffes puis six observations pour chacun des deux modes
d’instrumentation. Chaque cycle vérifie l’ordre complet, les identités d’occurrence et la géométrie exacte
après Annuler/Rétablir. Le profil reste diagnostique et la charge du Mac n’est pas maîtrisée.

Durées de l’ajout sans observation détaillée, en millisecondes :

| Source       | Éléments |       p50 | p95 / p99 / maximum | CPU du thread, p50 | Rapport brut                                                                                             |
| ------------ | -------: | --------: | ------------------: | -----------------: | -------------------------------------------------------------------------------------------------------- |
| Bibliothèque |      300 |     24,04 |              151,31 |              16,01 | [JSON](../artifacts/v1-finalisation/board-append-phases-2026-10-16/diagnostics-fresh/library-300.json)   |
| Requête      |      300 |     49,25 |              230,42 |              19,42 | [JSON](../artifacts/v1-finalisation/board-append-phases-2026-10-16/diagnostics-fresh/query-300.json)     |
| Bibliothèque |    5 001 |  1 076,15 |            1 456,49 |             317,74 | [JSON](../artifacts/v1-finalisation/board-append-phases-2026-10-16/diagnostics-fresh/library-5001.json)  |
| Requête      |    5 001 |    431,69 |            1 082,91 |             262,55 | [JSON](../artifacts/v1-finalisation/board-append-phases-2026-10-16/diagnostics-fresh/query-5001.json)    |
| Bibliothèque |   50 000 | 13 918,14 |           19 130,41 |           5 256,56 | [JSON](../artifacts/v1-finalisation/board-append-phases-2026-10-16/diagnostics-fresh/library-50000.json) |
| Requête      |   50 000 |  6 267,60 |           24 845,08 |           5 030,37 | [JSON](../artifacts/v1-finalisation/board-append-phases-2026-10-16/diagnostics-fresh/query-50000.json)   |

Les p95 et p99 coïncident avec le maximum par construction du rang le plus proche sur six
mesures. Cette petite série ne caractérise pas finement le p99 et les différences bibliothèque/requête
ne prouvent pas un avantage intrinsèque d’un résolveur : la charge et l’ordre des campagnes diffèrent.
Les rapports contiennent aussi toutes les observations d’Annuler/Rétablir, les neuf phases, les durées,
les échauffements, le SHA et l’alias machine. Ils ne couvrent ni l’IPC, ni le GPU, ni une composition déjà
remplie, ni le paquet installé. Aucun budget n’a été changé ou déclaré satisfait.

Dans les opérations instrumentées à 50k, la phase d’écriture représente **92,9 %** du temps de phases
retenu en bibliothèque et **90,2 %** en requête. Elle comprend l’insertion des nœuds, les triggers spatiaux,
les métadonnées de source et la création des UUID ; le prochain diagnostic doit distinguer ces coûts.
Le temps CPU médian sans observation détaillée dépasse cinq secondes dans les deux cas. La charge du Mac
contribue potentiellement à l’écart CPU/temps écoulé, mais cela n’établit ni son effet exact ni la cause des
timeouts historiques. La fermeture et suppression des catalogues 50k prennent au maximum 16,19 ms en
bibliothèque et 70,66 ms en requête ; l’ancienne cascade SQL de nettoyage est absente de ce profil.

La [consolidation](../artifacts/v1-finalisation/board-append-phases-2026-10-16/fresh-checkpoint.json)
recalcule chaque quantile et durée depuis les échantillons bruts, vérifie les vingt montages par cas et
les compteurs de phases. Elle vérifie les empreintes des 79 fichiers de qualification catalogue et des
310 fichiers frontend précédemment qualifiés à 96/96 cas navigateur. Hors du module du banc, les sources
catalogue correspondent à celles de la suite complète rouge : **244 succès, trois timeouts, 18 ignorés**.
Le contrôle de mutation reste relié à la source restaurée, avec pour seule différence ultérieure le motif
unitaire explicite demandé par Clippy. La
[qualification finale du montage](../artifacts/v1-finalisation/board-append-phases-2026-10-16/fixture-quality-final/summary.json)
passe format, tests ciblés, Clippy strict et compilation optimisée. Ces preuves ne ferment aucun des
échecs historiques ni la qualification native de l’ajout complet.

## Justification de deux alertes React Doctor et prochain diagnostic Photo

La [vérification de l’arbre syntaxique](../artifacts/v1-finalisation/library-switcher-client-2026-10-16/loading-warning-triage.json)
confirme que les appels signalés aux lignes 35 et 134 de `use-trash-history.ts` sont chacun dans le bloc
`finally` de leur propre fonction. Les gardes conditionnels ne les en font pas sortir. Les deux alertes
`no-loading-flag-reset-outside-finally` sont donc des faux positifs de confiance élevée ; la portée de
cette conclusion est limitée à cette règle. Le code applicatif et sa configuration de lint restent
inchangés. Le score brut reste **82/100, zéro erreur, 29 avertissements**, dont 27 encore à examiner.
Cette courte analyse statique a duré une seconde pendant le dernier diagnostic ; la charge de la campagne
reste explicitement non maîtrisée.

Le [scénario natif suivant](../artifacts/v1-finalisation/query-resume-2026-10-16/next-interleaving-diagnostic.json)
décrit une barrière E2E unique devant la réponse native de réconciliation, suivie d’un rafraîchissement
observé avant libération. Il distingue révision inchangée, révision modifiée et navigation volontaire.
Ce document est une préparation, pas un harnais livré ni une preuve supplémentaire. Le diagnostic natif
déjà terminé reste à **deux phases réussies**, sans explication causale de l’échec historique.

## Reprise Photo : barrière E2E et correction de la concurrence

Le commit `f6a3937` introduit une barrière unique, réservée aux E2E, autour du retour réel de sélection.
Elle consomme un marqueur distinct du signet produit, retient la première réponse jusqu’à libération,
expire explicitement après 15 secondes et s’annule au nettoyage. Les appels suivants ne sont pas bloqués.
Le scénario natif peut injecter un overflow de surveillance puis attendre la fin du rafraîchissement
avant libération ; les assertions Photo, les 600 sélections, l’ancre et le retour Grille sont conservés.
La [qualification](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/quality-final/summary.json)
passe 965 tests JavaScript, les contrôles frontend et 96/96 cas navigateur. La
[contre-épreuve](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/counterproof/summary.json)
retire temporairement l’attente et fait échouer le test, puis restaure exactement la source. Les contrôles
restent absents du bundle de production. Le [binaire natif de référence](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-baseline-build/summary.json)
est construit depuis le commit propre et conservé ; aucune campagne native supplémentaire n’est encore exécutée.

La matrice utilisant les vraies classes workspace, contrôleur et sauvegarde donne initialement
[10 échecs et 3 succès sur 13 cas](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/tracked-regression-before.log).
Un rafraîchissement est confondu avec une nouvelle navigation ; après échec, il peut aussi effacer l’erreur
et permettre la sauvegarde d’une Grille vide. Les déplacements au clavier n’invalident pas tous la reprise.
Ces défauts sont reproduits à la couche domaine ; leur présence ne prouve pas encore la cause de l’ancien échec natif.

`cd47355` distingue l’intention utilisateur du rafraîchissement. La reprise attend le rafraîchissement en
cours et réconcilie de nouveau la sélection sous une révision cohérente, avec trois tentatives au maximum.
Elle conserve les identités hors page et retrouve l’image active à son nouvel ordinal. Un choix explicite
annule la reprise, y compris pendant le chargement de la fenêtre Photo et à la publication finale.
Cette dernière frontière avait encore un [contre-exemple rouge](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/boundary-regression-before.log)
avant l’ajout du contrôle d’intention après l’attente. Une erreur de reprise reste visible et empêche de
remplacer le signet tant qu’aucune intention explicite ne le remplace. Aucun format de signet ne change.

La [qualification finale](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/fix-quality-boundary/summary.json)
passe format, lint, typage, 74 tests ciblés et **996 tests JavaScript** : 802 desktop, 112 contrats,
7 UI et 75 harnais. Les **31 nouveaux cas** couvrent les rafraîchissements aux trois étapes I/O, neuf
commandes utilisateur pendant la sélection ou la fenêtre Photo, une lecture native en cours, la révision
avancée, l’écho de scène, l’erreur tardive, la conservation du signet et la borne de réconciliation.
React Doctor reste à 82/100, zéro erreur, 29 avertissements complets et 18 sur le périmètre modifié.
La [suite navigateur](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/browser-fix/summary.json)
passe **96/96 cas** sur le commit propre, sans retry de campagne, erreur Vite ni réoptimisation.
Deux avertissements WebDriver d’élément périmé sont conservés dans le journal du shell.
La [consolidation](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/fix-checkpoint.json)
vérifie les 398 fichiers qualifiés et les empreintes du binaire de référence.

Le premier contrôle des entrées natives avait comparé les octets Git LF à un script PowerShell CRLF,
conformément aux attributs du dépôt : [échec conservé](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-readiness-initial-failure.json).
Le contrôle corrigé fixe d’abord `.gitattributes`, puis compare les octets de checkout ;
[226 entrées et les deux binaires correspondent](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-readiness.json).
Cela valide la provenance, pas le comportement natif. Prochaine étape : témoin puis rescan sur `f6a3937`,
puis compilation et mêmes parcours sur le correctif. Les défauts natifs historiques et la distribution V1 restent ouverts.

## Attribution des coûts d’écriture des ajouts complets

Le diagnostic `e77d11f` conserve les neuf phases et ajoute cinq sous-phases de `write` : préparation SQL,
identifiants/ordinaux, insertion des nœuds, métadonnées de source et collecte des identités retournées.
Un même intervalle d’horloge alimente le parent et son enfant ; leur somme n’est jamais ajoutée une seconde
fois au temps de l’opération. Les observations détaillées ont un surcoût supplémentaire : le rapport passe
au schéma 3 et au profil `catalogue-append-write-breakdown-diagnostic`. Les séries précédentes sont conservées.

La [qualification](../artifacts/v1-finalisation/board-append-writes-2026-10-16/quality-final/summary.json)
passe rustfmt, les tests ciblés, Clippy strict et la compilation optimisée. Le test réel à trois nœuds vérifie
les comptes, la partition des durées et l’absence de capture dans le mode sans observation, pour les deux
sources et les deux stockages. La [contre-épreuve](../artifacts/v1-finalisation/board-append-writes-2026-10-16/attribution-counterproof/summary.json)
attribue volontairement les métadonnées à l’insertion des nœuds : le test échoue sur six passages au lieu
de trois, puis réussit après restauration exacte. Les compteurs sont exclus du code de production.
La logique SQL, la durabilité, la géométrie et l’historique ne changent pas.

La [suite catalogue complète](../artifacts/v1-finalisation/board-append-writes-2026-10-16/quality-first/summary.json)
compte **246 succès, un timeout à 60 secondes et 18 tests ignorés**, sans retry. Le double ajout 50k reste
rouge. Scale et Translate passent cette fois ; leurs timeouts historiques restent inexpliqués. Ce rapport
contient aussi le refus Clippy initial demandant `Eq` avec `PartialEq`. La qualification finale ajoute ce
seul derive au module du banc ; le lien aux sources de la suite complète est vérifié explicitement.

Les [six diagnostics optimisés](../artifacts/v1-finalisation/board-append-writes-2026-10-16/diagnostics/summary.json)
terminent en 5 min 39 s sur commit propre. Chaque cas conserve six observations après quatre chauffes,
pour chacun des deux modes, sur vingt catalogues temporaires neufs. Annuler/Rétablir vérifie exactement
les identités, l’ordre et la géométrie. Le Mac reste sous charge non contrôlée.

Durées de l’ajout sans observation détaillée, en millisecondes. Les deux dernières colonnes sont les parts
des sommes de durées instrumentées conservées dans le parent `write` ; ce ne sont pas des rapports de percentiles.

| Source       | Éléments |      p50 | p95 / p99 / maximum | CPU du thread, p50 | Insertion des nœuds | Métadonnées source |
| ------------ | -------: | -------: | ------------------: | -----------------: | ------------------: | -----------------: |
| Bibliothèque |      300 |     6,11 |                6,35 |               6,11 |             77,13 % |            15,98 % |
| Requête      |      300 |     7,29 |                7,38 |               7,29 |             77,05 % |            16,09 % |
| Bibliothèque |    5 001 |   129,85 |              145,06 |             127,97 |             76,70 % |            19,20 % |
| Requête      |    5 001 |   151,28 |              154,36 |             147,79 |             76,69 % |            19,25 % |
| Bibliothèque |   50 000 | 2 793,23 |            2 989,71 |           2 630,17 |             69,16 % |            28,73 % |
| Requête      |   50 000 | 2 724,65 |            2 930,07 |           2 633,87 |             70,14 % |            27,84 % |

À 50k, l’insertion des nœuds concentre 69–70 % du temps d’écriture et les métadonnées 28–29 %. Le reste
est surtout la génération des identifiants ; sa contribution est proche de 2 %. L’agrégat d’insertion
comprend les contraintes, les index, les triggers spatiaux et le calcul des bornes : il ne permet pas encore
d’attribuer un coût au seul RTree. Le prochain diagnostic doit distinguer le travail SQLite et la pression
sur ses pages, puis tester les optimisations avec un même protocole. Les délais du test de double ajout
peuvent aussi inclure le montage et ses assertions ; leur origine doit être mesurée séparément.

La différence avec les p95 antérieurs de 19,13 s et 24,85 s ne constitue pas un gain produit établi :
la charge et le profil d’observation ont changé, avec une logique applicative identique. Le budget de
100 ms reste inchangé et non atteint. Six valeurs conservées donnent le même rang au p95, au p99 et au
maximum ; cette série ne caractérise pas finement les queues de distribution.

La [consolidation](../artifacts/v1-finalisation/board-append-writes-2026-10-16/checkpoint.json)
recalcule tous les quantiles, vérifie chaque compte et partition, puis relie les 79 fichiers catalogue
et 398 fichiers frontend aux preuves. La qualification frontend reste celle de `cd47355` : 996 tests
JavaScript et 96/96 cas navigateur. Les deux binaires natifs de référence `f6a3937` sont toujours intacts ;
la comparaison native Photo et la recette native de l’ajout complet restent à exécuter.

## 17 octobre — cache SQLite et compteurs des ajouts complets

Le commit `15b161b` ajoute uniquement un diagnostic sous `cfg(test)` ; aucune politique de cache
applicative n’est modifiée. Le schéma 4 conserve les phases et mesure les compteurs des deux statements
d’insertion. Le mode `compare` alterne les caches et l’observation dans un même binaire optimisé.
Le réglage courant observé est `cache_size=-2000` ; l’alternative vaut `-65536`. Journal WAL,
synchronous NORMAL, temp_store MEMORY, contraintes, triggers et historique restent actifs.

La [qualification finale](../artifacts/v1-finalisation/board-append-sql-2026-10-17/quality-final/summary.json)
passe cinq tests ciblés, rustfmt, Clippy strict et la compilation optimisée. Un diagnostic reste ignoré
hors invocation explicite. Le [premier contrôle](../artifacts/v1-finalisation/board-append-sql-2026-10-17/quality-first/summary.json)
avait refusé les visibilités redondantes et un terme non balisé dans la documentation Rust ; ces erreurs
sont corrigées, sans allowance. La suite catalogue complète n’est pas rejouée : sa dernière campagne
reste à 246 succès, un timeout et 18 ignorés, avec les timeouts historiques toujours ouverts.

Les [quatre cas](../artifacts/v1-finalisation/board-append-sql-2026-10-17/diagnostics/summary.json)
terminent en **11 min 39 s**, sans retry, sur commit propre. Chacun utilise quarante catalogues temporaires,
quatre chauffes et six observations conservées par couple cache/observation. Les identités, l’ordre,
la géométrie, Annuler/Rétablir et l’intégrité sont vérifiés pour chaque catalogue. Le Mac reste sous charge
non maîtrisée ; la moyenne de charge sur une minute passe d’environ 19,5 à 4,9 pendant la campagne.

Durées des ajouts sans observation détaillée, en millisecondes. Avec six échantillons, p95, p99 et maximum
ont le même rang ; ces valeurs ne décrivent pas finement les queues de distribution.

| Source       | Éléments | p50 courant | p50 64 Mio | p95/p99/max courant | p95/p99/max 64 Mio |
| ------------ | -------: | ----------: | ---------: | ------------------: | -----------------: |
| Bibliothèque |    5 001 |      259,93 |     259,32 |              370,92 |             421,72 |
| Requête      |    5 001 |      208,49 |     207,44 |              281,60 |             298,68 |
| Bibliothèque |   50 000 |    3 164,30 |   1 740,31 |            8 164,79 |           3 535,24 |
| Requête      |   50 000 |    2 429,88 |   1 748,98 |            3 131,69 |           3 672,09 |

À 50k, les six paires bibliothèque favorisent 64 Mio : rapports de durée variante/courant de 0,408 à
0,849. Cinq paires requête sur six le favorisent ; la comparaison défavorable atteint 1,511.
À 5 001 éléments, les médianes restent proches et les paires vont dans les deux sens. Les valeurs brutes
défavorables sont conservées ; aucune série n’est remplacée par une relance plus favorable.

Les compteurs sont identiques entre politiques : **335 instructions VM par élément pour l’insertion des
nœuds, 87 pour les métadonnées de source**, aux deux tailles et pour les deux sources. Aucun scan complet,
tri, index automatique ou recompilation n’est compté dans ces deux statements. Cela soutient l’hypothèse
d’un coût sensible au cache à grande taille ; cela n’attribue pas le temps aux seuls défauts de cache ni
aux internes du RTree. Le compteur `runs` ne compte pas les lignes applicatives :
[l’interprétation vérifiée](../artifacts/v1-finalisation/board-append-sql-2026-10-17/sqlite-counter-interpretation.json)
conserve la version et l’empreinte du SQLite embarqué ainsi que les références officielles.

La mémoire est seulement échantillonnée avant/après l’ajout dans le processus partagé par les deux
politiques. À 50k, les relevés après ajout vont de 47,47 à 161,31 Mio en bibliothèque courante, de
118,45 à 161,25 Mio avec 64 Mio ; en requête, de 176,25 à 224,59 Mio et de 189,00 à 229,19 Mio.
La rétention des allocations et la résidence variable empêchent d’en déduire un surcoût isolé ou un pic.
Le cache est configuré avant le seed et la même connexion sert à l’ajout ; le parcours natif ouvre un
catalogue pour chaque commande. **Décision : conserver le réglage de production actuel**, puis comparer
après fermeture/réouverture dans des processus neufs et examiner les connexions simultanées avant
une éventuelle politique limitée aux écritures. Le budget produit de 100 ms reste inchangé et non atteint.

Le [checkpoint](../artifacts/v1-finalisation/board-append-sql-2026-10-17/checkpoint.json) recalcule chaque
quantile et vérifie les partitions, l’alternance et les compteurs. Il relie 80 fichiers catalogue et
398 fichiers frontend à leur qualification et confirme les binaires Photo `f6a3937` inchangés.
Les sources frontend n’ont pas changé : les preuves restent 996 tests JavaScript et 96/96 cas navigateur.
Aucune nouvelle qualification native n’est revendiquée.

Le [prochain diagnostic du timeout](../artifacts/v1-finalisation/board-append-sql-2026-10-17/next-timeout-diagnostic.json)
prévoit des repères constants autour des étapes du double ajout 50k, notamment des deux empreintes
complètes de l’état. Il conserve les 100 000 enregistrements, toutes les assertions et les 60 secondes.
Il est préparé mais n’a pas encore été exécuté.

## 17 octobre — Hachage des tests catalogue et comparaison native Photo

Le [diagnostic du double ajout 50k](../artifacts/v1-finalisation/append-timeout-2026-10-17/first/summary.json)
reproduit le timeout de 60 secondes, sans retry ni modification des données ou assertions. Les repères
montrent deux ajouts de 50 000 identités et leurs annulations terminés ; le test entre dans sa première
empreinte d’état à 48,896 s et expire avant sa fin. La charge machine varie de 9,57 à 24,55 sur une minute.
L’[équivalence du corps du test](../artifacts/v1-finalisation/append-timeout-2026-10-17/instrumentation-equivalence.json)
est vérifiée après retrait des seuls repères de temps.

L’ancien helper allouait une valeur SQLite possédée puis formatait chaque cellule en texte avant de la
hacher. `c77469d` remplace cette étape par des valeurs empruntées et un encodage binaire typé : type SQLite,
octets exacts, longueurs, colonnes, marqueurs de ligne et de fin de table. Les huit requêtes complètes et
leur ordre restent identiques. Les trois nouveaux tests distinguent les types et octets, les frontières
cellule/ligne/table et une mutation réelle de chacune des huit tables, suivie d’un rollback exact.
Les valeurs privées ne sont toujours pas exposées dans les assertions.

La [qualification finale](../artifacts/v1-finalisation/append-timeout-2026-10-17/candidate-final/summary.json)
passe rustfmt, les trois régressions, Clippy strict et le cas 50k isolé en **35,807 s**. Le premier refus
Clippy concernait deux littéraux numériques sans séparateur ; il reste conservé dans
[le premier rapport candidat](../artifacts/v1-finalisation/append-timeout-2026-10-17/candidate/summary.json),
et les littéraux sont corrigés sans allowance.

Le diagnostic explicite sur 100 000 nœuds masqués et 100 000 lignes de source mesure **6 650,95 ms** pour
l’ancien hachage puis **2 410,31 ms** pour le nouveau, dans le même catalogue. Les temps CPU sont
6 098,04 et 2 390,90 ms. C’est une seule paire en debug, avec ordre fixe ancien puis nouveau, et un
petit historique à deux nœuds : aucun quantile produit ou gain global garanti n’en est déduit.

La [suite catalogue complète](../artifacts/v1-finalisation/append-timeout-2026-10-17/full-catalogue/summary.json)
passe **253 tests**, avec **19 ignorés**, sans retry, avec le parallélisme par défaut et le délai de
60 secondes inchangé. Le double ajout termine en **37,994 s**, Scale 50k en 27,575 s et Translate 50k
en 34,883 s. Le [checkpoint](../artifacts/v1-finalisation/append-timeout-2026-10-17/checkpoint.json)
relie les 81 fichiers catalogue et les 398 fichiers frontend aux preuves ; les quatre fichiers modifiés
sont réservés aux tests. La charge diffère de la reproduction initiale : le gain du test complet ne
peut pas être entièrement attribué au hachage. Les timeouts historiques, le coût applicatif des ajouts
et l’objectif produit de 100 ms restent ouverts. Aucun cache ni schéma de production n’est modifié.

La disponibilité du Mac permet ensuite la comparaison Photo. Les deux binaires de référence `f6a3937`
restent identiques entre [le témoin](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-control/summary.json)
et [la variante rescan](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-watch-refresh/summary.json),
avec 226 entrées dynamiques vérifiées. Le témoin passe ses deux phases ; la variante passe le seed puis
échoue avec `focus` attendu et `grid` reçu. Sa barrière est libérée après le rafraîchissement natif :
révision 601 à 2 041 ms, puis reprise terminée à 2 109 ms avec `result: false`, aucune photo active et
aucune sélection. Cet échec de référence est conservé, sans retry.

Le [candidat natif corrigé](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-fixed-build/summary.json)
est compilé en 142,842 s sur le commit propre `c77469d`, qui contient le correctif frontend `cd47355`.
Le worker conserve son empreinte. Les avertissements de découpage du bundle restent dans le log de
compilation ; les assertions et délais du harnais sont inchangés.

Les quatre phases du candidat passent : [témoin](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-fixed-control/summary.json)
et [rescan pendant la reprise](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-fixed-watch-refresh/summary.json).
La trace du second montre le rafraîchissement terminé à 1 968 ms, puis la reprise réussie à 2 489 ms,
à la révision 601 : photo active à l’index 599, 600 identités sélectionnées et cinq images résidentes
autour de la cible hors page. Les assertions natives vérifient aussi l’ancre, le signet, le tri, le filtre,
les sources surveillées, l’image rendue, un nouveau changement de fichier puis le retour en Grille.
Ces durées sont diagnostiques, pas des mesures produit, et le Mac est sous charge variable.

Le [checkpoint avant/après](../artifacts/v1-finalisation/query-resume-interleaving-2026-10-16/native-fixed-checkpoint.json)
vérifie les traces, les rapports et les empreintes. Il confirme les 398 fichiers frontend inchangés par
rapport aux **996 tests JavaScript et 96/96 cas navigateur** de `cd47355`. Le défaut de concurrence
contrôlé est maintenant reproduit puis corrigé en natif. Cela ne prouve pas que tous les incidents
historiques avaient la même cause : retirer la trace temporaire, rejouer la campagne native générale
et traiter la récupération de renommage restent nécessaires. La V1 n’est pas qualifiée pour distribution.

## 17 octobre — Régression Photo permanente et campagne de redémarrage

`73cecdf` retire la trace temporaire de reprise Photo. La suite de redémarrage inclut désormais le
parcours normal et celui interrompu par un rescan. La barrière attend une nouvelle page acceptée,
sans chargement ni erreur, avant de libérer la reprise. Les assertions et délais restent inchangés ;
les rapports des deux variantes sont séparés. Les nouveaux tests vérifient cette attente, l’absence
d’enregistrement en production et la restauration de la méthode originale au nettoyage.

La [qualité frontend](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/quality-accepted/summary.json)
passe le format, le lint, les types et **1 000 tests JavaScript**. React Doctor reste à 82/100,
zéro erreur et 29 avertissements sur le périmètre complet. Le premier refus de lint et la première
hypothèse erronée du nouveau test restent conservés. Le [navigateur](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/browser/summary.json)
passe **96/96**, sur commit propre, sans réoptimisation ni erreur Vite.

La [campagne native](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/native-restart/summary.json)
reste **rouge : 9 succès, 1 échec et 2 phases non exécutées sur 12**. Les quatre phases Photo,
le renommage et la recherche passent. La préparation de persistance échoue avant les écritures :
l’application est inactive, sa fenêtre ni key ni main et son document caché, bien que la session
soit déverrouillée. La vérification de persistance n’est donc pas lancée. Le seed corbeille passe,
puis le Mac se verrouille avant sa vérification. Aucun retry ne transforme cet échec en succès.

L’[analyse du focus](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/focus-analysis.json)
distingue ces deux incidents ; elle ne conclut pas à un défaut de persistance. Le prochain diagnostic
doit observer l’instance visée et la séquence d’activation. Le [checkpoint](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/checkpoint.json)
vérifie les 435 entrées dynamiques et les empreintes des deux binaires sans déclarer la campagne réussie.
La suite native générale reste à lancer lorsque le Mac est disponible. La V1 n’est pas distribuable.

## 17 octobre — Couverture native générale, lancement du diagnostic et corbeille

Après confirmation de disponibilité du Mac, le checkout propre `abc82c2` conserve toutes les sources
et les deux binaires qualifiés sur `73cecdf` ; seuls les documents ont changé depuis la compilation.
La suite générale prévoit 42 fichiers, chacun avec son profil isolé. Le
[premier lancement](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/native-general/summary.json)
termine **80 tests dans 38 fichiers**, sans échec d’assertion, puis Portly atteint la limite globale de
15 minutes pendant les thèmes. Ce délai d’orchestration choisi pour la campagne était trop court ;
les délais de chaque test n’ont pas changé. Le code 124 et l’état initial du rapport sont conservés.

Le [complément ciblé](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/native-general-tail/summary.json)
exécute les trois fichiers non démarrés et répète une seule fois les thèmes, interrompus sans résultat
complet. Ses **six tests passent en 53,35 s**. La couverture cumulée est donc de **86 tests réussis dans
42 fichiers sur deux lots**, avec une première campagne toujours incomplète. Aucun des 38 fichiers
terminés n’est relancé. Les 31 cas du smoke passent, ainsi que la publication et l’annulation exacte
de 5 001 renommages, et la récupération au démarrage. Cette dernière réussit sans correctif : son
ancien échec `rename startup recovery failed` reste inexpliqué et nécessite un diagnostic de catégorie.

Le [diagnostic de focus](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/focus-diagnostic/summary.json)
utilise des observations bornées avant/après une seule activation et conserve la limite de cinq secondes.
Sa préparation passe format, types, syntaxe et une sonde macOS en lecture seule. L’exécution s’arrête
cependant dans `onPrepare` : le lanceur sort avec le code 0 avant que WebDriver soit prêt. Zéro test et
zéro point d’observation sont recueillis ; il n’est pas relancé. L’[analyse](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/focus-launch-analysis.json)
précise que le processus configuré est Node, puis `open -W -n -F` : ce code ne prouve pas un crash de
l’application native. Le défaut de focus antérieur reste ouvert ; la prochaine sonde doit emprunter
le lanceur éprouvé et le helper réel de persistance.

Les [deux phases de corbeille](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/native-trash-available/summary.json)
passent ensuite en **18,45 s**, sur un nouveau profil isolé, avec restauration exacte du fichier et de
ses références par la commande Annuler dans un autre processus. Cela complète la vérification empêchée
par le verrouillage précédent, sans réécrire le résultat rouge de cette ancienne campagne.
Le [checkpoint](../artifacts/v1-finalisation/photo-resume-regression-2026-10-17/native-followup-checkpoint.json)
vérifie les 435 entrées dynamiques et les empreintes des deux binaires pour tous les lots.
La recette sur paquet installé, les défauts intermittents et la distribution restent à terminer.

## 17 octobre — Protection de la compilation de production

`609b970` remplace la chaîne shell de `build:production:desktop` par une entrée contrôlée. Celle-ci
exige un arbre Git propre, refuse les variables E2E et les surcharges Cargo/compilateur ou Tauri
recensées, et accepte seulement une cible Rust facultative. Elle compile d’abord les deux noms du
worker en release, puis l’application avec `--no-bundle`. Un échec arrête la chaîne ; les rapports
assainis gardent les codes de sortie, signaux, durées et commit source. Un changement du checkout
avant la fin empêche de déclarer la compilation réussie.

Le marqueur de distribution active aussi une vérification dans le véritable `build.rs` desktop :
valeur exacte, absence de fonctionnalité E2E, profil release, optimisation et absence d’assertions
debug. Les compilations E2E ordinaires conservent leur fonctionnement lorsque ce marqueur est absent.
Aucune fonctionnalité Cargo mutuellement exclusive n’est ajoutée : les gates `--all-features`
restent utilisables. Les erreurs de politique ne révèlent pas les valeurs des variables rejetées.

La [régression initiale](../artifacts/v1-finalisation/distribution-build-2026-10-17/native-guard-before.log)
compile le `build.rs` avec une petite doublure de `tauri_build` : **cinq refus attendus échouent et
deux cas passent** avant correction. Les sept cas passent ensuite, parmi **38 nouveaux tests ciblés**.
Deux [appels Cargo réels](../artifacts/v1-finalisation/distribution-build-2026-10-17/native-rejections/summary.json)
confirment les refus de la fonctionnalité E2E et du profil debug, avec code 101 et message attendu.
Ces codes sont des résultats négatifs attendus, pas des échecs intermittents masqués.

La [qualification acceptée](../artifacts/v1-finalisation/distribution-build-2026-10-17/quality-accepted/summary.json)
passe format, types, lint, **1 038 tests JavaScript** (805 desktop, 112 contrats, 7 UI, 114 harnais),
Clippy strict et contrôle du frontend produit. React Doctor reste à 82/100, zéro erreur, 29 avertissements
sur le périmètre complet et 18 sur le périmètre modifié. Le
[premier refus de lint](../artifacts/v1-finalisation/distribution-build-2026-10-17/quality-first/summary.json)
est corrigé sans allowance. Le
[contrat de commande devenu obsolète](../artifacts/v1-finalisation/distribution-build-2026-10-17/quality-final/summary.json)
est mis à jour pour l’entrée protégée ; ses propriétés release et d’arrêt après échec sont testées
séparément. Les rapports de ces deux échecs restent conservés.

Sur le commit propre `609b970`, la
[compilation réelle de production](../artifacts/v1-finalisation/distribution-build-2026-10-17/production/summary.json)
réussit en **249,12 s**. L’application et les deux noms du worker sont en `arm64`, avec trois empreintes
SHA-256 enregistrées. La recherche de marqueurs E2E sélectionnés dans l’application et le JavaScript
produit n’en trouve aucun ; cette recherche limitée complète les contrôles de fonctionnalité native
et de frontière de modules frontend, sans constituer une preuve exhaustive à elle seule.

La [suite navigateur](../artifacts/v1-finalisation/distribution-build-2026-10-17/browser/summary.json)
passe **96 tests sur 96 en 213,60 s**, sans erreur Vite ni rechargement de dépendances et avec checkout
inchangé. Le [checkpoint](../artifacts/v1-finalisation/distribution-build-2026-10-17/checkpoint.json)
relie 442 entrées sources aux preuves et vérifie que les deux binaires debug utilisés pour la campagne
native précédente sont inchangés. Cette étape ne lance pas l’application de production : elle produit
des exécutables non assemblés en paquet. CSP, bundle autonome, contrat ONNX signé, recette installée,
signature et notarisation restent à réaliser. Les défauts natifs et timeouts historiques restent ouverts.

## 17 octobre — Résolution ONNX dans la disposition du paquet macOS

Le desktop, le superviseur et le worker supposaient chacun qu’ONNX était voisin de l’exécutable.
Les régressions du [superviseur](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/regression-before/summary.json)
et du [worker](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/worker-regression-before/summary.json)
échouent séparément avant correction. `d873cde` introduit une petite crate sans dépendance, partagée
par ces trois couches : une application macOS résout `Contents/Frameworks` depuis `Contents/MacOS` ;
les dossiers de développement et les autres plateformes conservent la disposition adjacente.
Le contrat d’inventaire reste indépendant des chemins. Aucun schéma ni contrôle d’empreinte n’est relâché.

Les [46 tests des composants](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/first-core-tests/summary.json)
passent, avec un cas ignoré. Ils couvrent la disposition déplacée ou renommée, le refus d’un autre
paquet, des remontées de chemin et des liens symboliques, ainsi que l’arrêt avant lancement après
altération du worker ou du runtime. Clippy signale d’abord une chaîne `map(...).unwrap_or_else(...)`
dans le nouveau test desktop : le [refus](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/first-clippy/summary.json)
est conservé et la chaîne devient `map_or_else`, sans allowance.
[Clippy strict](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/accepted-clippy/summary.json)
et les [194 tests desktop](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/accepted-desktop-tests/summary.json)
passent ensuite ; dix tests sont ignorés par défaut dans cette commande.

Sur le commit propre, le [staging release](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/stage/summary.json)
reconstruit le worker et vérifie ONNX, les licences et les notices. Deux tests desktop ignorés par
défaut sont ensuite [exécutés explicitement](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/native-detector/summary.json) :
**2/2 passent en 15,55 s**, depuis un répertoire courant temporaire hors du dépôt. Le premier conserve
le dossier plat ; le nouveau parcours copie le worker dans une arborescence `.app/Contents/MacOS`
et ONNX dans `Contents/Frameworks`. Le véritable worker reconnaît un PNG et le résultat atteint le
catalogue. Après remplacement atomique du runtime par un fichier altéré, la découverte est refusée,
même avec une copie valide placée dans `MacOS`. Les binaires et sources sont vérifiés par empreinte.

La [compilation de production](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/production/summary.json)
réussit en **162,33 s**, avec application et workers média en `arm64`. Le
[navigateur](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/browser/summary.json) passe
**96/96 en 313,04 s**, sans erreur Vite ni rechargement de dépendances. Les gates frontend passent ;
React Doctor reste à 82/100, zéro erreur et 29 avertissements. Les **441 entrées frontend inchangées**
maintiennent le lien avec la campagne précédente de 1 038 tests JavaScript, sans la relancer.

Le [checkpoint](../artifacts/v1-finalisation/file-type-bundle-layout-2026-10-17/checkpoint.json) relie
80 fichiers natifs aux preuves et conserve les empreintes des anciens binaires d’E2E d’interface.
Cette intégration sans interface valide le détecteur et sa disposition, avec l’empreinte ONNX amont.
Elle ne constitue pas un paquet applicatif installé ni une validation de signature. L’inventaire du
runtime resigné, son authentification native, la CSP, le bundle autonome, la recette installée et
les défauts natifs historiques restent ouverts. Windows n’est pas qualifié par ces tests macOS.

## 17 octobre — Diagnostic du scellement ONNX et contrat proposé

Sur `33cdce4`, une sonde Rust indépendante utilise les wrappers sûrs de Security.framework pour
vérifier un paquet synthétique signé ad hoc. Son main et son worker sont minimaux ; le runtime est
une copie du vrai ONNX arm64. Les composants sont signés de l’intérieur vers l’extérieur, puis un
inventaire JSON est scellé comme ressource. Les [sept scénarios](../artifacts/v1-finalisation/signed-runtime-contract-2026-10-17/first-run/summary.json)
terminent en **5,504 s**, sans UI, sans chargement du runtime et sans accès au certificat Developer ID.

L’intégrité de la référence passe. Les changements d’un octet du worker ou d’ONNX, la modification
ou suppression de l’inventaire et la suppression du runtime sont refusés. Après altération d’ONNX,
recalcul de l’inventaire et resignature ad hoc complète, l’intégrité passe à nouveau ; l’empreinte
externe de l’inventaire diffère. Une exigence Developer ID avec Team ID synthétique refuse les sept
paquets. C’est une preuve de refus ad hoc et de syntaxe, pas d’acceptation du vrai éditeur.
Le runtime amont reste intact ; tous les objets natifs de validation sont recréés entre observations.

Le [contrat proposé](plans/2026-10-17-signed-runtime-contract-review.md) sépare le manifeste amont
version 1 d’un inventaire signé version 2, ancré dans le build principal. Il fixe l’ordre d’assemblage,
les exigences d’éditeur et d’identifiant, les vérifications avant relance et le refus des fallbacks de
développement en distribution. Il explicite la limite des vérifications par chemin face à un écrivain
concurrent et demande une revue avant de modifier la confiance de production. Les fichiers applicatifs,
les pins, les configurations Tauri et les binaires qualifiés précédemment restent inchangés.

## 17 octobre — Réponses tardives du pipeline d’aperçus

Le montage client du vrai hook avec des promesses contrôlées reproduit **cinq échecs et un succès**
[avant correction](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/regression-before/summary.json).
Après démontage, un cache tardif pouvait encore publier un résultat, marquer le cache invalide ou
lancer un décodage. Un identifiant de job reçu après nettoyage n’était pas annulé. Une réponse de
l’ancienne bibliothèque pouvait aussi rappeler le synchroniseur de la nouvelle scène.

`d4705c2` attribue un jeton à chaque requête en attente. Le jeton est invalidé par le remplacement
de la scène, du renderer ou du worker, par la sortie du jeu demandé et par le démontage. Une réponse
obsolète ne poursuit pas ses effets ; un job déjà soumis est annulé dès réception de son identifiant.
Un changement périodique de statut conserve une requête encore utile. La file compte désormais
les requêtes en attente dans ses 24 places. Les erreurs d’annulation sont prises en charge.

Les **12 nouvelles régressions** passent dans les **1 050 tests JavaScript** : 817 desktop, 112 contrats,
7 UI et 114 harnais. Le [premier lint](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/quality-first-lint/summary.json)
signale les types de mocks et deux assertions conditionnelles ; ces défauts de test sont corrigés
sans allowance. Format, lint, types, contrat de scheduling et frontière frontend de production passent.
React Doctor conserve **82/100, zéro erreur et 29 avertissements complets**, contre 18 avertissements
sur le périmètre modifié. Le scanner d’empreintes incluait à tort un cache de résultats Vitest : le
[rapport initial](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/quality-second-tests/summary.json)
reste conservé et l’[audit des sources](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/quality-tests-source-audit.json)
confirme que seul ce cache généré a changé. La suite de tests a terminé avec le code 0 et n’a pas été répétée.

Sur le commit propre, le [navigateur](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/browser/summary.json)
passe **96/96 en 251,90 s**, sans erreur Vite ni réoptimisation. La
[compilation native E2E](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/native-build/summary.json)
termine en **320,20 s**. L’application reconstruite porte l’empreinte
`054a2f3a51249b83ae6b6ecb1fac0af04fd740acd5929bdf123a8e7183b96ad4` ; le worker média conserve
`cc2b0b38075ce83f3e39e801d210433020615e21ce6fe4c3d9c4620dbaa70176`.
Les parcours natifs d’affinement GPU et de navigation Photo agrégée sont préparés, mais non exécutés
pour ce candidat. La disponibilité de 15 minutes accordée pour la campagne précédente est écoulée ;
une nouvelle fenêtre est demandée avant de reprendre le focus. Le Mac était déverrouillé lors du
contrôle de session, ce qui ne prouve pas qu’il était libre pour ces interactions.

Le [banc optimisé](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/benchmark-qualified-scope.json)
monte le vrai hook avec React production et les vrais stores dans JSDOM. Chaque scénario conserve
5 000 observations après 100 chauffes, dans des processus distincts pour la référence et le candidat,
sur le même Mac M4. Les [données brutes](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/benchmark/summary.json)
et les bundles minifiés restent conservés. Le
[complément de provenance](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/benchmark-source-audit.json)
référence explicitement le blob Git du hook de référence, remplacé par le plugin et donc absent de
la liste `watchFiles` de Rolldown.

| Lot de 24 aperçus          | p50 avant / après | p95 avant / après  | p99 après |
| -------------------------- | ----------------- | ------------------ | --------- |
| Cache simulé disponible    | 63,75 / 64,83 µs  | 403,96 / 400,62 µs | 3,43 ms   |
| Soumissions puis démontage | 52,21 / 61,83 µs  | 272,38 / 455,79 µs | 4,29 ms   |

Le p95 de soumission/démontage augmente dans cette série sous charge non contrôlée. Les maxima du
candidat, **166,68 et 129,89 ms**, restent non expliqués ; les mesures ne sont pas un gate produit
réussi. Les ports sont simulés et les polls répétitifs neutralisés : disque, IPC, décodage, GPU et
temps de frame sont exclus. Aucun budget n’est modifié. Le
[checkpoint](../artifacts/v1-finalisation/preview-lifecycle-2026-10-17/checkpoint.json) vérifie
482 entrées de source, les binaires et les rapports assainis. La recette native de ce lot, les échecs
historiques de focus/redémarrage et la qualification de distribution restent ouverts.

## 17 octobre — Ajout 50k après réouverture dans des processus neufs

`682de9b` ajoute le producteur `board_source_append_bench::reopen_probe::optimized_reopened_append_report`,
uniquement sous `cfg(test)`. Le processus de préparation crée et ferme un catalogue synthétique avec
un document vide et la sélection complète inversée. Chaque mesure ouvre une copie indépendante de ce
catalogue dans un autre processus, applique une seule politique de cache et exécute le vrai ajout.
L’ordre des occurrences, leur identité et leur géométrie sont vérifiés après Annuler/Rétablir, puis
après une seconde réouverture. Les fixtures temporaires sont supprimées à la fin.

Les [contrôles Rust](../artifacts/v1-finalisation/board-append-reopen-2026-10-17/quality-first/summary.json)
passent : format, quatre tests ciblés, Clippy strict, **254 tests catalogue réussis et 20 ignorés**,
puis compilation optimisée. Les trois cas 50k historiquement lents terminent cette fois entre
35,35 et 44,99 s ; leur succès actuel n’explique pas les timeouts antérieurs. Les budgets et délais
sont inchangés. Le [contrôle du producteur à 300 éléments](../artifacts/v1-finalisation/board-append-reopen-2026-10-17/preflight/summary.json)
passe ses quatre cas de mesure et ses deux préparations dans six processus distincts.

La [campagne 50k](../artifacts/v1-finalisation/board-append-reopen-2026-10-17/diagnostics/summary.json)
termine en **384,27 s**, avec deux préparations puis 56 mesures dans **58 processus distincts**.
Chaque combinaison source/cache comporte deux échauffements et douze observations conservées.
L’ordre est inversé une itération sur deux. Les fichiers SQLite de préparation restent identiques ;
chaque mesure démarre d’une copie fermée identique pour la source concernée. Aucun observateur de phase
n’est activé, mais les vérifications TLS inactives du build de test restent présentes.

| Source               | Cache             | p50 ajout   | p95 / p99 / maximum | RSS médiane après ajout | Pic RSS médian du processus entier |
| -------------------- | ----------------- | ----------- | ------------------- | ----------------------- | ---------------------------------- |
| Bibliothèque         | Défaut, 2 000 Kio | 3 151,04 ms | 5 032,02 ms         | 42,81 Mio               | 67,30 Mio                          |
| Bibliothèque         | 64 Mio            | 1 847,91 ms | 4 668,43 ms         | 120,08 Mio              | 150,52 Mio                         |
| Requête multi-source | Défaut, 2 000 Kio | 3 143,25 ms | 7 290,12 ms         | 47,53 Mio               | 68,42 Mio                          |
| Requête multi-source | 64 Mio            | 2 226,21 ms | 3 643,99 ms         | 142,92 Mio              | 172,69 Mio                         |

Les quantiles utilisent le rang le plus proche : avec douze observations, p95 et p99 sont le maximum,
pas des estimations solides des queues. La charge moyenne à une minute varie de 6,38 à 17,82 ; elle
n’est pas contrôlée. Le CPU médian de l’ajout diminue aussi, de 2,80 à 1,71 s en bibliothèque et de
2,85 à 1,92 s en requête. Le gain mesuré ne dépend donc pas exclusivement d’une connexion conservée
depuis la préparation, mais cette série ne prouve pas sa stabilité sur une machine au repos.

La mémoire avant ajout est proche de 17,17 Mio dans les quatre cas. Les instantanés RSS encadrent
l’ajout et incluent toutes les allocations du processus ; ils n’isolent pas le cache SQLite.
Le pic fourni par `time -l` inclut en plus les vérifications, Annuler/Rétablir et la seconde réouverture ;
il atteint au maximum **178,83 Mio** dans le cas requête/64 Mio. La préparation a lieu dans un autre
processus, mais les caches de fichiers du système ne sont pas purgés. Le comportement sous plusieurs
connexions simultanées n’est pas qualifié.

Le cache de production reste inchangé. Ce gain ne rejoint pas l’objectif de 100 ms et ne clôt pas P2.
La prochaine optimisation doit isoler les écritures de nœuds, leurs index spatiaux et les métadonnées
de source, sans affaiblir l’historique ni les transactions. Le banc n’ajoute aucun code au produit ;
les sources frontend des 96 tests navigateur et les empreintes des binaires natifs précédents restent
identiques. La recette native des aperçus et la distribution restent ouvertes.

## 17 octobre — Métadonnées de récupération regroupées pour l’ajout complet

Le [profil échantillonné](../artifacts/v1-finalisation/board-append-profile-2026-10-17/analysis.json)
observe le binaire optimisé de référence. La capture bibliothèque ne contient aucune frame explicite
d’ajout : elle ne permet pas d’en attribuer le coût. La capture requête contient 1 060 observations
dans cette fonction, dont 283 avec `pagerStress`, 245 avec `pwrite`, 135 avec `readDbPage`, 130 avec
`pread` et 82 avec `rtreeUpdate`. Ces catégories se recouvrent et mesurent une présence dans les piles,
pas des parts CPU additives. Les durées perturbées par l’échantillonneur ne remplacent pas le banc
sans observation. L’absence de symbole explicite du calcul des bornes n’établit pas un coût nul.

`a1051d8` regroupe les métadonnées de récupération en un `INSERT … SELECT` après les insertions de
nœuds, dans la même transaction immédiate. Le suffixe des nouveaux ordres visibles borne la sélection ;
`present=1` exclut les occurrences cachées après Annuler, dont les ordres peuvent être réutilisés.
Le nombre écrit doit correspondre au nombre demandé, sinon toute l’opération est annulée.
Identités, placement, triggers spatiaux, schéma 27, reçus et historique restent inchangés.
Le cache de production conserve sa valeur par défaut de 2 000 Kio.

Deux contrats passent avant et après l’optimisation : conservation des 14 champs figés des anciennes
occurrences, cachées ou d’un autre document, et rollback des huit tables après un échec `ABORT` ou
une ligne ignorée. Une relance conserve l’identité de l’opération ; Annuler/Rétablir et réouverture
vérifient l’ordre exact. Les [gates catalogue](../artifacts/v1-finalisation/board-append-batch-2026-10-17/quality-first/summary.json)
passent : format, Clippy strict, **256 tests réussis et 20 ignorés**. Les trois cas 50k lents terminent
entre 36,80 et 56,46 s ; les anciens timeouts ne sont pas effacés ni les délais augmentés.

La [comparaison optimisée](../artifacts/v1-finalisation/board-append-batch-2026-10-17/comparison/summary.json)
utilise le banc de réouverture, deux catalogues préparés séparément, puis une copie indépendante et
un processus neuf par observation. Elle termine en **410,39 s** : 58 processus, deux chauffes et douze
mesures conservées pour chacune des quatre combinaisons source/version. L’ordre s’inverse à chaque
itération. Toutes les vérifications d’ordre, géométrie, identité, Annuler/Rétablir et réouverture passent.

| Source               | Version   | p50 ajout   | p95 / p99 / maximum | CPU p50     | RSS médiane après ajout | Pic RSS médian du processus entier |
| -------------------- | --------- | ----------- | ------------------- | ----------- | ----------------------- | ---------------------------------- |
| Bibliothèque         | Référence | 2 389,80 ms | 3 345,69 ms         | 2 290,23 ms | 47,41 Mio               | 80,08 Mio                          |
| Bibliothèque         | Groupée   | 2 231,42 ms | 5 059,49 ms         | 2 134,13 ms | 48,78 Mio               | 80,16 Mio                          |
| Requête multi-source | Référence | 2 495,43 ms | 5 332,67 ms         | 2 366,82 ms | 65,67 Mio               | 99,08 Mio                          |
| Requête multi-source | Groupée   | 2 360,54 ms | 3 955,50 ms         | 2 241,13 ms | 67,11 Mio               | 99,06 Mio                          |

Le p50 baisse de **6,63 % et 5,41 %**, et le CPU p50 de **6,82 % et 5,31 %**. Le candidat est plus
rapide dans 9/12 paires bibliothèque et 10/12 paires requête ; le CPU baisse dans 11/12 et 10/12 paires.
Ce gain limité justifie de conserver le regroupement sans augmenter globalement le cache.
La RSS médiane après ajout augmente néanmoins de 1,38 et 1,44 Mio. Le maximum bibliothèque augmente
de 3,35 à 5,06 s ; ce résultat défavorable reste conservé et non expliqué. La charge moyenne à une
minute varie de 3,90 à 19,16. Douze mesures font coïncider p95, p99 et maximum ; elles ne qualifient
pas la stabilité des latences extrêmes. Les caches de fichiers du système ne sont pas purgés.

La provenance distingue le checkout observé du binaire compilé : les rapports enfants lisent HEAD
au moment de l’exécution, y compris pour la référence. Le rapport parent conserve explicitement
`binarySourceGitSha` et les empreintes : référence `682de9b` / `332641f6…`, candidat `a1051d8` /
`ab5afe15…`. Les 83 entrées de catalogue de chaque version sont vérifiées. Il ne faut pas attribuer
le binaire de référence au HEAD courant indiqué dans son rapport enfant.

L’objectif de 100 ms demeure non atteint et P2 reste ouvert. La comparaison porte sur le catalogue,
sans IPC, rendu, décodage, document préexistant volumineux ni connexions concurrentes. Les durées des
anciennes séries sous des charges différentes ne servent pas de référence à ce gain.

Les [contrôles desktop](../artifacts/v1-finalisation/board-append-batch-2026-10-17/desktop-tests/summary.json)
passent : **194 tests réussis et 10 ignorés**, avec Clippy strict sur toutes les cibles et fonctionnalités.
La [suite navigateur complète](../artifacts/v1-finalisation/board-append-batch-2026-10-17/browser/summary.json)
passe **96/96 en 180.26 s**, sans erreur Vite ni rechargement de dépendances.
Les 482 entrées frontend de la qualification précédente restent identiques ; les 1 050 tests JavaScript
et React Doctor ne sont pas réexécutés pour cette modification Rust.

La [compilation native](../artifacts/v1-finalisation/board-append-batch-2026-10-17/native-build/summary.json)
réussit en **107.98 s**, sur le checkout propre `a1051d8`. Le nouveau binaire
`target/debug/infinite-viewer` porte l’empreinte `fac2294a166ebd7233c57686362945339fa6d45fb878a52052580d1357035522` ;
le worker média reste identique. La [tentative de quatre parcours natifs](../artifacts/v1-finalisation/board-append-batch-2026-10-17/native-ui/summary.json)
est arrêtée par le contrôle préalable de session verrouillée : **zéro cas exécuté**. Elle ne qualifie
ni les aperçus ni la composition native. Le [diagnostic de focus préparé](../artifacts/v1-finalisation/board-append-batch-2026-10-17/focus-readiness.json)
copie le vrai scénario de persistance avec un observateur avant/après son helper d’activation inchangé,
et utilise le lanceur standard à deux processus. Son contrôle TypeScript passe ; il reste non exécuté.
Le verrouillage ne donne aucune explication à l’échec de focus antérieur, observé dans une session déverrouillée.

## 17 octobre — Conservation des événements worker pendant les changements de scène

`9818a19` corrige une perte d’événements dans le suivi des jobs et l’affichage des erreurs du chrome.
`media_worker_poll_events` prélève les enveloppes dans un miroir diagnostique natif. Le hook recréait
sa boucle lorsque le nombre d’images changeait : une ancienne lecture de statut pouvait encore vider
cette file, puis ignorer sa réponse ; une réponse déjà prélevée était également abandonnée après
le remplacement de l’effet. Le dispatcher natif d’images n’est pas modifié par ce correctif.

Les [régressions client avant correction](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/regression-control/summary.json)
montent le vrai hook avec React, ses vrais stores et des ports I/O dont les promesses sont contrôlées.
**Trois cas échouent et quatorze passent** ; le témoin conserve la même génération et reçoit normalement
l’événement. Un [garde isolé après la lecture du statut](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/guard-only/summary.json)
corrige deux cas mais laisse échouer celui de la réponse déjà prélevée. Le test distingue donc
l’arrêt d’une nouvelle consommation de la conservation d’une consommation déjà engagée.

Le correctif maintient le propriétaire de la boucle pendant les changements de scène. L’arrivée
d’images ou le changement de leur nombre, tant qu’il reste positif, réveille son timer ; la fermeture d’une scène laisse la
consommation en cours se terminer et la prochaine itération adapter sa cadence. Le garde après
la lecture du statut empêche une nouvelle consommation après démontage. Un appel déjà en cours
n’est pas dupliqué ; le timer actif de 350 ms et la cadence inactive de 5 s restent inchangés.
Les **17 tests ciblés passent**, dont cinq nouveaux cas : témoin, statut retardé, réponse déjà prélevée,
démontage et réveil d’un timer inactif avec cadence unique. Les contrôles de génération et de séquence
existants restent en place. Cette preuve ne qualifie pas un rechargement complet du WebView avec une
commande native déjà en vol, ni les défauts historiques de focus ou de récupération.

Les [contrôles frontend complets](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/accepted-tests/summary.json)
passent : **1 055 tests JavaScript** (822 desktop, 112 contrats, 7 UI et 114 harnais), format, lint,
typage, contrat de scheduling et séparation du frontend de production. React Doctor conserve
**82/100, zéro erreur, 29 avertissements complets et 18 sur le périmètre modifié**. Le premier lint
signalait une dépendance d’effet inutilisée ; le réveil explicite sur une population non vide la
rend utile sans ajouter d’exception de lint. Aucun source Rust ni contrat IPC n’est modifié.

Le [banc optimisé](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/benchmark/summary.json)
utilise le hook réel, React production, les stores réels et des bundles ESM minifiés. Il conserve
5 000 mesures après 100 chauffes pour chaque scénario et version, sur le Mac M4, avec deux processus
séquentiels et une charge non contrôlée. Le troisième scénario retient une réponse diagnostique pendant
un passage de 24 images à zéro : chaque cycle vérifie que la référence perd l’événement avec deux polls,
et que le candidat le publie exactement une fois avec un seul poll. Les entrées, dont le blob Git du
hook de référence, et les empreintes des bundles sont enregistrées et vérifiées.

| Scénario de 24 aperçus            | p50 avant / après | p95 avant / après  | p99 avant / après | Maximum avant / après |
| --------------------------------- | ----------------- | ------------------ | ----------------- | --------------------- |
| Cache simulé disponible           | 56,33 / 59,79 µs  | 131,58 / 238,08 µs | 1,98 / 2,07 ms    | 5,17 / 6,10 ms        |
| Soumissions puis démontage        | 53,21 / 55,17 µs  | 234,79 / 80,46 µs  | 2,18 / 2,07 ms    | 7,83 / 5,13 ms        |
| Réponse après changement de scène | 63,04 / 66,79 µs  | 208,46 / 97,92 µs  | 1,86 / 2,45 ms    | 9,48 / 4,10 ms        |

Les médianes augmentent de 2 à 4 µs. Le p95 cache et le p99 du changement de scène augmentent aussi ;
les autres quantiles ne prouvent pas un gain général. Le scénario de réponse tardive compare des comportements différents,
puisque le candidat traite l’événement perdu par la référence. Les timers répétitifs sont neutralisés ;
IPC natif, disque, décodage, GPU et temps de frame sont exclus. Le gate de performance produit reste
faux et aucun budget n’est modifié.

La [suite navigateur](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/browser/summary.json)
passe **96/96 en 176.30 s**, sans erreur Vite ni rechargement de dépendances,
sur le checkout propre `9818a19`. La [compilation native E2E](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/native-build/summary.json)
réussit en **173.54 s**. L’application a l’empreinte
`f7aa93e6a85b9a9cb9d0599d43866c25a6b8d14c73dd26040752f3d9e631e771` ; le worker média conserve son empreinte précédente.
Les entrées Rust sont vérifiées identiques à celles des 256 tests catalogue et 194 tests desktop
précédents ; ces tests Rust ne sont pas réexécutés pour ce changement frontend.

Le [checkpoint](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/checkpoint.json)
vérifie les 475 entrées frontend, les données brutes, les deux variantes compilées et les binaires.
La [préparation native](../artifacts/v1-finalisation/worker-poll-lifetime-2026-10-17/native-readiness.json)
relie les quatre parcours ciblés et les deux phases de focus au nouveau binaire. Le diagnostic de
focus reprend exactement les sources déjà vérifiées statiquement, avec les mêmes imports et helpers.
Aucun parcours natif n’est lancé sur ce commit : la fenêtre d’utilisation précédente est écoulée,
et le dernier contrôle natif de la campagne précédente avait trouvé la session verrouillée.
La prochaine compilation de distribution devra intégrer ce commit. Les défauts historiques de focus,
la qualification Tauri de l’ajout complet et le DMG signé restent ouverts.

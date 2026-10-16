# État de livraison V1

Mis à jour le 16 octobre 2026. **Photo, Grille et Moodboards restent dans la V1.** La première livraison vise
macOS Apple Silicon par DMG signé et notarisé. Windows sera qualifié ensuite. Le projet est open source sous [licence MIT](../LICENSE), choisie le 16 octobre 2026.

Le [plan d'exécution Sol 6.1 et Astra](plans/2026-10-16-v1-execution-sol-6-1.md) définit les lots et leurs
critères de fin. La [roadmap du 10 octobre](plans/2026-10-10-v1-finalisation-roadmap.md) conserve les exigences
F0–F8 et le journal historique. L'application reste **non qualifiée pour distribution**.

| Lot                       | État et preuve actuelle                                                                                                                                                                                                         | Prochaine action                                                                                                                                                                |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| P0 Sauvegarde             | Référence `fa1aad7` restaurée avec 1 015 empreintes identiques et historique reconstitué. Le candidat `418bb93` et 69 rapports supplémentaires sont sauvegardés sur le disque interne, avec vérification après copie autorisée. | Vérifier les étapes intermédiaires ; push après les gates requis.                                                                                                               |
| P1 Référence et suivi, F0 | Candidat `418bb93` : 94 tests navigateur passent ; 53 tests unitaires E2E passent avant la correction de préparation des captures. Baseline Rust : 674 succès, 3 rouges, 182 non exécutés après 30 min.                         | Terminer les gates Rust et la recette native dans des conditions exploitables. Les six contrôles suivants, arrêtés pendant leur attente, n'ont pas commencé.                    |
| P2 Performances, F6       | Mesure optimisée 50k sur `6a5fe29` : médiane Scale 2 087 ms murales et 1 664 ms CPU ; seulement trois échantillons, machine non contrôlée. Les rouges Rust restent ouverts.                                                     | Répéter le même binaire puis attribuer les coûts aux phases internes ; aucune qualification ni modification de budget.                                                          |
| P3 Fiabilité native, F1   | Corrections ciblées des fixtures, profils et APNG validées. Dernière matrice : quatre redémarrages passent, un échoue au focus initial. Suite générale interrompue sous forte charge après un scénario Moodboards réussi.       | Diagnostiquer le focus initial et rejouer les 39 fichiers généraux ; 38 restent non terminés dans cette campagne. Les variantes de crash et rouges historiques restent ouverts. |
| P4 Structure et qualité   | React Doctor : 79/100, 1 erreur dans un test et 35 avertissements.                                                                                                                                                              | Trier les causes ; extraire les responsabilités sans modification fonctionnelle mélangée.                                                                                       |
| P5 Parcours, F2–F5        | Sources, catalogue de boards et gestes existent ; qualification et fonctions restantes ouvertes.                                                                                                                                | Composition hors page, sélection rectangle, notes/groupes, aperçu agrégé, inspection Photo et fermeture/reprise.                                                                |
| P6 Production, F8         | Licence MIT confirmée ; bundle désactivé, CSP absente. Le runtime ONNX fourni requiert macOS 14. Une signature sur copie change son hash et contredit la vérification actuelle.                                                 | Définir la validation des composants signés, puis préparer worker embarqué, CSP, notices et paquet autonome.                                                                    |
| P7 Recette macOS, F6–F7   | Corpus réel, performance produit, accessibilité et matériel restent à qualifier sur le candidat.                                                                                                                                | Exécuter la matrice physique et les scénarios d'installation/migration/récupération.                                                                                            |
| P8 DMG, F8                | L'utilisateur indique disposer du compte et du certificat. La recherche du trousseau depuis l'environnement d'exécution ne trouve aucune identité Developer ID.                                                                 | Résoudre l'accès à la signature après préparation du paquet, puis notariser et vérifier Gatekeeper.                                                                             |
| P9 Windows                | Différé après macOS ; aucune qualification des sources actuelles.                                                                                                                                                               | Obtenir une machine Windows et rejouer les scénarios natifs avant toute annonce de compatibilité.                                                                               |

## Preuves conservées

- [Sauvegarde et restauration](../artifacts/v1-finalisation/recovery-2026-10-16/backup-verification.json).
- [Copie indépendante vérifiée du candidat `418bb93`](../artifacts/v1-finalisation/recovery-2026-10-16/candidate-418bb93-independent-copy.json).
- [Découpage de l'historique](../artifacts/v1-finalisation/recovery-2026-10-16/review-history.json).
- [Campagne initiale interrompue et rouges Rust](../artifacts/v1-finalisation/baseline-2026-10-16/quality-initial-summary.json).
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
- [Outils verrouillés vérifiés](../artifacts/v1-finalisation/baseline-2026-10-16/targeted-quality-tools.json).
- [Résultat navigateur de la baseline](../artifacts/v1-finalisation/baseline-2026-10-16/browser-summary.json).
- [Inventaire initial des licences](../artifacts/v1-finalisation/baseline-2026-10-16/license-inventory.json), à rapprocher du paquet final.
- [Diagnostics React Doctor](../artifacts/v1-finalisation/baseline-2026-10-16/diagnostics.json).

La sauvegarde privée du disque interne se trouve sous `~/Backups/Infinite-viewer/2026-10-16-fa1aad7/`.
Elle contient un bundle Git autonome, une restauration contrôlée et les rapports textuels. Les données locales
et les images des rapports ne sont pas incluses dans cette archive de preuves.

## Conditions d'exécution

Portly fonctionne avec les permissions d'accès de l'environnement hôte. Utiliser Node 22.23.2, le Python de
`.venv` et placer `.cache/quality-tools/bin` avant les outils globaux : `cargo-llvm-cov 0.8.7` est déjà installé
à cet emplacement, tandis que le chemin global fournit 0.9.0. Les campagnes restent locales et séquentielles.

Les échecs initiaux restent conservés. Un test ciblé réussi ne ferme pas un défaut intermittent sans cause
établie. La livraison exige les preuves du candidat installé, les notices du contenu embarqué et une signature utilisable.

La campagne initiale conserve deux timeouts à 60 s (translation/redimensionnement 50k) et un timeout
intermittent de rétention d’historique. Les essais isolés servent au diagnostic ; ils ne ferment pas ces rouges.
Le rapport initial est incomplet : les 182 tests non exécutés et les gates suivants restent à exécuter.

Les trois tests catalogue échouent également en série, sans retry (60 s chacun), sur le même commit.
Un échantillon de pile pendant la translation 50k observe encore l’insertion de la fixture, avant le geste.
La charge des autres projets n’est pas contrôlée ; les phases fixture/opération et les mesures optimisées
doivent être séparées avant de conclure sur la cause ou de modifier le code.

La suite native générale a exécuté ses 41 fichiers (36 passent, 5 échouent) : ses JUnit contiennent 86 cas,
dont 82 réussis et 4 échoués. Deux autres fichiers échouent au chargement faute des paramètres seed/verify ;
ils ne figurent pas dans ce total de cas. Le redémarrage initial conserve séparément un seed réussi et une
vérification échouée. Les scénarios exclus du lanceur général restent à qualifier par leurs lanceurs dédiés.
Les corrections du lanceur sont enregistrées dans `fc1f7b9` : huit régressions unitaires passent,
les cinq scénarios de redémarrage passent leurs deux phases, et l’enchaînement natif qui contaminait
la vue agrégée passe avec un profil distinct par fichier. Ces essais utilisent encore le binaire natif
construit sur `fa1aad7` ; aucun correctif applicatif n’était nécessaire pour ces causes de préparation.
Le navigateur a depuis été rejoué sur `418bb93` : 94 cas passent après correction du répertoire de captures
qui manquait dans le checkout neuf. La suite générale complète reste ouverte.

Le premier rapport optimisé sépare ouverture, création de la fixture, Scale, Undo et Redo ainsi que
le temps CPU du thread. Sur trois échantillons retenus après quatre échauffements, Scale consomme environ
1,7 s de CPU ; l’attente machine n’explique donc pas tout le coût. Les p95/p99 d’une si petite série sont
uniquement descriptifs. Ce rapport ne ferme ni l’écart historique ni les budgets de performance.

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
le délai. Ce réglage n'est pas adopté et le succès de l'historique ne ferme pas son intermittence. Les deux
séries optimisées du même binaire et le profil CPU séparé sont préparés, mais restent à exécuter.

Pour P6, la copie ONNX signée ad hoc passe `codesign --verify --strict` mais son SHA-256 diffère du fichier
amont vérifié. Le chargeur actuel refuserait cette empreinte. L'original reste intact et aucun certificat
Developer ID n'est utilisé dans cet essai. La commande de chargement Mach-O indique `minos 14.0` ; le paquet
qui inclut cette dépendance doit en tenir compte, puis qualifier sa compatibilité réelle.

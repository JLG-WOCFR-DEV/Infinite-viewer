# État de livraison V1

Mis à jour le 16 octobre 2026. **Photo, Grille et Moodboards restent dans la V1.** La première livraison vise
macOS Apple Silicon par DMG signé et notarisé. Windows sera qualifié ensuite. Le projet est open source sous [licence MIT](../LICENSE), choisie le 16 octobre 2026.

Le [plan d'exécution Sol 6.1 et Astra](plans/2026-10-16-v1-execution-sol-6-1.md) définit les lots et leurs
critères de fin. La [roadmap du 10 octobre](plans/2026-10-10-v1-finalisation-roadmap.md) conserve les exigences
F0–F8 et le journal historique. L'application reste **non qualifiée pour distribution**.

| Lot                       | État et preuve actuelle                                                                                                                                                                                                      | Prochaine action                                                                                                                                                                   |
| ------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| P0 Sauvegarde             | Commit `fa1aad7`, 1 015 fichiers restaurés avec empreintes identiques sur un autre système de fichiers ; 5 826 rapports textuels conservés. Historique reconstitué en cinq commits jusqu'à `34c69c3`, arbre final identique. | Vérifier les étapes intermédiaires ; push après les gates requis.                                                                                                                  |
| P1 Référence et suivi, F0 | Référence `fa1aad7` propre : 901 tests JS/TS et 94 navigateur passent. Rust : 674 succès, 3 rouges, 182 non exécutés après 30 min. Construction native réussie ; suite générale complète, 36 fichiers passent et 5 échouent. | Terminer les gates Rust restants ; corriger les causes natives puis rejouer les campagnes sur le candidat. Outils verrouillés et format du plan corrigés dans la branche de revue. |
| P2 Performances, F6       | Écart 50k historique conservé. Deux tests 50k dépassent 60 s dans la nouvelle référence chargée ; cause non établie.                                                                                                         | Mesurer le même binaire au repos, puis isoler les coûts catalogue, historique et index.                                                                                            |
| P3 Fiabilité native, F1   | Natif : 82 cas passent, 4 échouent et 2 fichiers ne chargent pas ; le redémarrage séparé échoue aussi. Causes de préparation/isolation à vérifier ; timeout APNG encore inexpliqué. Les rouges historiques restent ouverts.  | Valider le routage des redémarrages, la sélection explicite des dossiers de test et l’isolation du profil ; diagnostiquer APNG, puis rejouer la recette complète.                  |
| P4 Structure et qualité   | React Doctor : 79/100, 1 erreur dans un test et 35 avertissements.                                                                                                                                                           | Trier les causes ; extraire les responsabilités sans modification fonctionnelle mélangée.                                                                                          |
| P5 Parcours, F2–F5        | Sources, catalogue de boards et gestes existent ; qualification et fonctions restantes ouvertes.                                                                                                                             | Composition hors page, sélection rectangle, notes/groupes, aperçu agrégé, inspection Photo et fermeture/reprise.                                                                   |
| P6 Production, F8         | Cible et licence MIT confirmées ; 459 dépendances Rust et 27 npm inventoriées. Bundle désactivé et CSP absente.                                                                                                              | Préparer le paquet autonome, worker embarqué, CSP et notices du contenu embarqué.                                                                                                  |
| P7 Recette macOS, F6–F7   | Corpus réel, performance produit, accessibilité et matériel restent à qualifier sur le candidat.                                                                                                                             | Exécuter la matrice physique et les scénarios d'installation/migration/récupération.                                                                                               |
| P8 DMG, F8                | L'utilisateur indique disposer du compte et du certificat. La recherche du trousseau depuis l'environnement d'exécution ne trouve aucune identité Developer ID.                                                              | Résoudre l'accès à la signature après préparation du paquet, puis notariser et vérifier Gatekeeper.                                                                                |
| P9 Windows                | Différé après macOS ; aucune qualification des sources actuelles.                                                                                                                                                            | Obtenir une machine Windows et rejouer les scénarios natifs avant toute annonce de compatibilité.                                                                                  |

## Preuves conservées

- [Sauvegarde et restauration](../artifacts/v1-finalisation/recovery-2026-10-16/backup-verification.json).
- [Découpage de l'historique](../artifacts/v1-finalisation/recovery-2026-10-16/review-history.json).
- [Campagne initiale interrompue et rouges Rust](../artifacts/v1-finalisation/baseline-2026-10-16/quality-initial-summary.json).
- [Reproduction isolée des trois timeouts catalogue](../artifacts/v1-finalisation/baseline-2026-10-16/catalogue-isolated-summary.json).
- [Construction native et premier redémarrage](../artifacts/v1-finalisation/baseline-2026-10-16/native-initial-summary.json).
- [Suite native générale initiale complète, avec ses échecs](../artifacts/v1-finalisation/baseline-2026-10-16/native-default-initial/summary.json).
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
Le routage corrigé dispose d’une régression unitaire rouge puis verte ; cela ne qualifie pas encore les
nouveaux parcours natifs. Les tests du profil de mesure catalogue passent, mais aucune mesure optimisée
issue de ce nouvel outil n’est encore disponible.

# État de livraison V1

Mis à jour le 16 octobre 2026. **La V1 conserve Photo, Grille et Moodboards, mais n'est pas encore qualifiée pour distribution.**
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

| Lot                     | État actuel                                                                                                                                                                                                            | Prochaine action                                                                                           |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| P0 Sauvegarde           | `418bb93` et 69 rapports sauvegardés hors du volume de développement ; restauration et empreintes vérifiées.                                                                                                           | Conserver cette sauvegarde ; push après les gates requis.                                                  |
| P1 Référence, F0        | Rust cœur sur `56dfa0a` : 862 succès, 3 timeouts, 25 tests volontairement ignorés. Documentation stricte réussie sur `38ff36e`. npm corrigé : zéro vulnérabilité, 936 tests JavaScript et 94 cas navigateur réussis.   | Diagnostiquer les timeouts ; terminer Rust desktop et couverture.                                          |
| P2 Performance, F6      | 37 régressions Rust optimisées passent après écriture groupée. Les mesures 50k restent au-dessus de l'objectif de 100 ms au p95 et sont affectées par la charge machine.                                               | Mesurer les phases sur machine disponible ; expliquer l'écart historique sans modifier les budgets.        |
| P3 Fiabilité native, F1 | `2c4f390` : 83/86 cas généraux et 9/10 phases de redémarrage. Après isolation des fixtures sur `65815a2` : 34/34 cas ciblés réussis. Récupération de renommage intermittente et retour Photo incorrect encore ouverts. | Instrumenter et corriger la récupération de renommage et la reprise multi-source.                          |
| P4 Structure et qualité | React Doctor : 79/100, 1 erreur dans un test et 35 avertissements.                                                                                                                                                     | Corriger ou justifier les diagnostics ; poursuivre les extractions utiles.                                 |
| P5 Parcours, F2–F5      | Revue Astra de l'ajout complet terminée : JSON typé de présence retenu, protections legacy et reçus expirés précisées. L'application reste limitée à 256 images résidentes par ajout.                                  | Implémenter le contrat revu et ses régressions ; terminer les autres parcours Moodboards.                  |
| P6 Production, F8       | Contrôles E2E exclus du bundle de production ; dépendances npm corrigées et bundles vérifiés. Bundle Tauri désactivé, CSP et intégration ONNX signée encore à faire.                                                   | Préparer worker, composants signés, CSP, notices et paquet autonome.                                       |
| P7 Recette macOS, F6–F7 | Pas de candidat installé qualifié sur corpus réel.                                                                                                                                                                     | Performance produit, couleurs, accessibilité, installation, migration et récupération.                     |
| P8 DMG, F8              | Compte et certificat annoncés disponibles ; la recherche depuis l'hôte après déverrouillage ne trouve toujours aucune identité de signature valide dans les trousseaux par défaut.                                     | Résoudre l'accès à l'identité après préparation du paquet, puis signer, notariser et contrôler Gatekeeper. |
| P9 Windows              | Différé après macOS, sans qualification native actuelle.                                                                                                                                                               | Rejouer les gates sur une machine Windows avant distribution.                                              |

## Défauts à traiter

- **Reprise multi-source** : le seed persiste Photo hors page, mais la vérification native retrouve Grille.
  Un [contre-exemple réduit](../artifacts/v1-finalisation/query-resume-2026-10-16/refresh-interleaving/summary.json)
  reproduit l'abandon de la reprise lorsqu'un rafraîchissement arrive pendant la réconciliation de sélection.
  Le lien causal avec l'échec natif reste à instrumenter ; aucun correctif applicatif n'est encore livré.
- **Smoke partagé** : le dépôt de dossiers voit quatre images au lieu d'une, puis la reprise de renommage
  et la note ne trouvent pas leur sélection. Avec des profils neufs, dépôt et note passent ; la reprise
  atteint la récupération native puis échoue avec `rename startup recovery failed`. Les trois cas sont
  séparés en fichiers indépendants, avec leurs assertions et délais conservés : les 34 cas concernés passent.
  L'échec isolé de récupération reste inexpliqué et ouvert malgré ce passage réussi.
- **Rust et performance** : Scale 50k, Translate 50k et le cycle de renommage de 1 000 fichiers dépassent
  60 secondes. La rétention d'historique, le focus natif et la création de session Chrome conservent aussi
  des échecs intermittents historiques inexpliqués. Un passage réussi ne les ferme pas.

## Preuves principales

- [Sauvegarde indépendante vérifiée](../artifacts/v1-finalisation/recovery-2026-10-16/candidate-418bb93-independent-copy.json).
- [Suite Rust cœur](../artifacts/v1-finalisation/core-quality-2026-10-16/nextest/summary.json),
  [documentation stricte](../artifacts/v1-finalisation/core-quality-2026-10-16/documentation/summary.json)
  et [doc-tests](../artifacts/v1-finalisation/core-quality-2026-10-16/doctests/summary.json) : 41 crates sans exemple exécutable.
- [Politique de dépendances](../artifacts/v1-finalisation/core-quality-2026-10-16/machete-policy/summary.json),
  [audit initial](../artifacts/v1-finalisation/core-quality-2026-10-16/dependency-advisories/summary.json)
  et [audit npm corrigé, tests et bundles](../artifacts/v1-finalisation/core-quality-2026-10-16/npm-quality/summary.json).
- [Navigateur sur `65815a2` : 94 cas réussis](../artifacts/v1-finalisation/core-quality-2026-10-16/npm-browser/summary.json).
- [`2c4f390` : build natif et empreintes](../artifacts/v1-finalisation/session-unlocked-2026-10-16/native-build/summary.json),
  [39 fichiers généraux, 86 cas](../artifacts/v1-finalisation/session-unlocked-2026-10-16/native-general/summary.json)
  et [10 phases de redémarrage](../artifacts/v1-finalisation/session-unlocked-2026-10-16/native-restart/summary.json).
- [Diagnostic des trois cas avec profils indépendants](../artifacts/v1-finalisation/session-unlocked-2026-10-16/smoke-isolated/summary.json).
- [Extraction sans changement des assertions ni des entrées applicatives](../artifacts/v1-finalisation/smoke-isolation-2026-10-16/extraction.json),
  [75 tests du harnais, types, lint et format](../artifacts/v1-finalisation/smoke-isolation-2026-10-16/quality/summary.json)
  et [34 cas natifs ciblés réussis](../artifacts/v1-finalisation/smoke-isolation-2026-10-16/native/summary.json).
- [5 001 fichiers renommés puis restaurés](../artifacts/v1-finalisation/session-unlocked-2026-10-16/native-general/large-query-rename-panel-proof.json).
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

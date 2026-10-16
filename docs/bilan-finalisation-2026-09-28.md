# Infinite Viewer — bilan de finalisation du 28 septembre 2026

## Verdict

Le Viewer est une base fonctionnelle avancée, utilisable pour des essais internes encadrés.
Il n'est pas encore qualifié comme application distribuable. La prochaine étape recommandée
est une version candidate du Viewer, avec un périmètre figé.

Ce bilan repose sur l'inspection du dépôt du 28 septembre et sur les preuves du 26 septembre.
Il ne constitue pas une nouvelle exécution exhaustive des tests. HEAD reste `0091fa5` ;
93 fichiers sont modifiés ou non suivis au moment de l'inspection. Les résultats concernent
le travail local, pas le seul commit HEAD.

## Acquis

- Catalogue local, Grille, Canvas, Photo, comparaison, classement, recadrage non destructif,
  renommage réversible, menus et raccourcis existent.
- Le raccordement de la préférence de comparaison et la dérive des gris JPEG Display P3
  ont été corrigés avec des tests de régression.
- Les anciennes réponses de synchronisation ne remplacent plus les réponses récentes
  et ne déclenchent plus de faux diagnostic d'annulation.
- Les vignettes Photo reçoivent leur chemin de cache et sont demandées dès l'entrée à froid,
  dans un rayon borné et avec une priorité inférieure à l'image active.
- L'image Metal et les vignettes ont été observées dans la vraie fenêtre macOS.
  Le double-clic système Ajuster → 100 % → Ajuster fonctionne ; le journal était sans erreur.

Dernières preuves disponibles : 527 tests npm, 55 E2E navigateur, tests natifs ciblés
aperçu/Photo/menus et Photo isolé à froid réussis. Rust desktop : 114 réussis, 1 ignoré.
TypeScript, oxlint, oxfmt, rustfmt, Clippy et 36 validateurs locaux passent dans les journaux.
React Doctor changed : 84/100, 15 avertissements. Les benchmarks optimisés passent sans
assouplissement des budgets ; ils ne prouvent pas la latence d'affichage ni l'endurance.

## Reste à faire, dans l'ordre recommandé

1. **Fermer la qualification native macOS.** Réparer le transport du double-clic WebDriver,
   dont le test reste rouge malgré le bon fonctionnement du geste système. Rejouer les parcours
   complets sur un même binaire : ouverture à froid, navigation rapide, Photo, comparaison liée,
   clavier/menus, recadrage, renommage/Undo et redémarrage. Sortie : suite native fiable,
   sans dépendance à un cache réchauffé ni échec masqué par un retry.
2. **Qualifier les pixels affichés.** Vérifier couleurs sRGB/P3 et profils ICC représentatifs,
   orientations, transparence, grandes images et RAW sur le rendu visible. Éclaircir le bord
   inférieur du rail observé dans les captures : les limites DOM passent, la composition native
   reste à examiner. Sortie : corpus de référence et recette visuelle documentés. Le détail est
   plafonné à 4096 pixels et le RAW utilise les aperçus embarqués ; ces limites doivent être
   acceptées et expliquées, ou faire l'objet d'un chantier distinct.
3. **Mesurer l'usage réel et les reprises.** Première image avec cache vide puis plein,
   raffinement, navigation prolongée, CPU/mémoire au repos, reprise du worker et veille/réveil.
   Sortie : mesures sur un build optimisé identifié, respect des budgets existants et absence
   de croissance mémoire anormale. Les microbenchmarks actuels ne suffisent pas.
4. **Qualifier les plateformes annoncées.** Rejouer Windows sur le même état source ; compléter
   souris/trackpad, multi-écran avec DPI différents et accessibilité native. Sortie : matrice
   macOS/Windows documentée. Une première livraison macOS uniquement réduirait ce périmètre,
   mais ce choix produit n'a pas été acté.
5. **Préparer la distribution.** La configuration actuelle reste en version `0.0.1`, avec
   `bundle.active: false` et une CSP nulle. Finaliser licence/notices, identité, icônes,
   systèmes et architectures supportés, configuration de production, exclusion des outils E2E,
   permissions/CSP, signature/notarisation et installateur. Tester installation propre, mise à
   niveau, conservation des données, retour arrière et désinstallation. Voir la checklist liée.
6. **Figer une version traçable.** Relire et organiser le chantier local, inclure les fichiers
   non suivis nécessaires, réconcilier la documentation historique et créer un commit candidat.
   Attacher à cet état précis les tests, benchmarks et artefacts de distribution. Cela ne
   constitue pas une autorisation de commit, push ou publication dans le cadre de ce bilan.

Les avertissements React Doctor sont à trier par impact : atteindre artificiellement 100/100
n'est pas un critère de sortie. En revanche, une anomalie fonctionnelle confirmée doit être traitée.

## Périmètre à garder séparé

Capture système, annotation, renommage assisté par IA, livraison cloud, développement RAW
et rendu pleine résolution par tuiles ne sont pas nécessaires pour terminer une première
version du Viewer si leurs limites sont explicites. Les inclure transformerait la finalisation
en une nouvelle phase de développement. Le produit complet décrit historiquement reste plus
large que le Viewer aujourd'hui validé.

La décision recommandée est de geler les nouvelles fonctionnalités et de fermer les six lots
ci-dessus. Une date de livraison fiable dépend encore du périmètre OS et de la disponibilité
des moyens de signature ; les preuves actuelles ne permettent pas de promettre un délai court.

## Références

- [Plan détaillé de reprise pour Grok](handoffs/grok-finalisation-2026-09-28.md)
- [Débogage et preuves du 26 septembre](audit-viewer-2026-09-26.md)
- [Checklist de packaging](packaging-checklist.md)
- [Journaux et benchmarks](../artifacts/audit-2026-09-26/)

# Plan de livraison V1 avec Sol 6.1 et Astra

Date : 16 octobre 2026. Périmètre confirmé : **Photo, Grille et Moodboards en V1**, avec une première
livraison **macOS Apple Silicon par DMG signé et notarisé**. Windows vient ensuite, après qualification locale.
Le projet est open source sous licence MIT, choisie le 16 octobre 2026. Le [suivi courant](../v1-status.md) consigne les preuves.

Sol 6.1 réalise les lots. Astra intervient sur une question difficile délimitée, puis Sol reprend
l'implémentation. Le chemin de livraison commence par préserver le travail, établir une référence
reproductible, traiter performances et fiabilité, terminer les parcours et qualifier le paquet installé.

Ce plan complète les exigences F0 à F8 de la
[roadmap du 10 octobre](2026-10-10-v1-finalisation-roadmap.md). Les fonctions déjà réalisées sont conservées ;
les preuves historiques servent au diagnostic et les critères de livraison sont rejoués sur un commit propre.

## Points de départ vérifiés

- Dernier commit : `0091fa5`, le 16 septembre 2026. Avant ajout de ce plan : 180 fichiers suivis modifiés
  et 303 entrées non suivies ; le diff suivi contient 20 111 insertions et 3 569 suppressions.
- `catalog-store/src/lib.rs` compte 17 412 lignes, `renderer-wgpu/src/lib.rs` 4 838,
  `app.tsx` 1 503 et le smoke natif 4 393. L'extraction de plusieurs modules a déjà commencé.
- Les rapports de redimensionnement 50k indiquent 1 275 puis 3 880 ms au p95, avec 16 échantillons,
  un arbre Git modifié et une charge machine non contrôlée. Ils excluent disque durable, IPC et frames GPU.
  Ils établissent un écart observé, sans en établir la cause.
- Le redimensionnement utilise déjà une transaction immédiate et des requêtes préparées, avec des
  écritures par nœud. Ajouter simplement une transaction ne résoudra donc pas le problème.
- La configuration Tauri désactive le bundle, laisse la CSP à `null` et active `macOSPrivateApi`.
- Les derniers succès ciblés et le score React Doctor de 79/100 sont historiques ; ils ne ferment pas
  la recette complète. F3/F4/F5 comportent encore des parcours Moodboards incomplets.

## Modèles et règles d'escalade

| Travail                                                         | Modèle        | Effort proposé                              |
| --------------------------------------------------------------- | ------------- | ------------------------------------------- |
| Inventaire, documentation, classement des rapports              | `gpt-6.1-sol` | `medium`                                    |
| Frontend, extractions mécaniques, tests, packaging courant      | `gpt-6.1-sol` | `high`                                      |
| Diagnostic natif, performances, SQLite, reprise et contrats IPC | `gpt-6.1-sol` | `xhigh`                                     |
| Arbitrage ponctuel d'architecture ou diagnostic bloqué          | `gpt-6-astra` | `xhigh`, puis `max` seulement si nécessaire |

Cette allocation applique la préférence de travail demandée. Les niveaux restent des choix d'exécution,
à ajuster selon les résultats, comme le recommande le
[guide officiel de sélection](https://developers.openai.com/api/docs/guides/model-selection).

Sol sollicite Astra lorsqu'au moins une condition est remplie :

- deux cycles documentés hypothèse → expérience → résultat n'ont pas réduit l'incertitude ;
- l'optimisation impose de modifier le modèle persistant, l'historique Annuler/Rétablir ou la reprise après crash ;
- plusieurs solutions impliquent des compromis entre identité, index spatial, mémoire GPU et durabilité ;
- la revue d'une frontière critique laisse un risque de perte de données ou une contradiction inexpliquée.

Le dossier transmis contient la question exacte, le commit, une reproduction, les rapports avant/après,
les hypothèses éliminées, les invariants et le diff utile. Astra rend un diagnostic ou une décision testable.
Sol réalise ensuite le correctif et ses preuves. Un défaut d'accès, une permission macOS ou un certificat
manquant se traite comme une dépendance externe, pas par un changement de modèle.

## Lots et critères de fin

| Lot | Résultat                                                        | Modèle principal | Dépendances                         |
| --- | --------------------------------------------------------------- | ---------------- | ----------------------------------- |
| P0  | Travail sauvegardé et reconstructible                           | Sol high         | Aucune                              |
| P1  | Référence propre et tableau d'état court                        | Sol high         | P0                                  |
| P2  | Cause des écarts de performance établie et optimisation mesurée | Sol xhigh        | P1                                  |
| P3  | Rouges natifs expliqués et corrigés                             | Sol xhigh        | P1                                  |
| P4  | Modules lisibles et boucle de développement ciblée              | Sol high         | P2 et P3 pour les zones concernées  |
| P5  | Parcours Photo, Grille et Moodboards complets                   | Sol high / xhigh | P2, P3, extractions utiles de P4    |
| P6  | Configuration de production et paquet autonome                  | Sol xhigh        | P1 pour préparer, P5 pour figer     |
| P7  | Recette macOS réelle sur le candidat installé                   | Sol xhigh        | P4, P5, P6                          |
| P8  | DMG signé, notarisé et prêt à publier                           | Sol high         | P7 et éléments de signature         |
| P9  | Qualification et distribution Windows                           | Sol xhigh        | Candidat stabilisé et poste Windows |

P2 et P3 sont indépendants dans leur analyse, mais leurs mesures et tests natifs sont exécutés séparément.
La préparation de P6 peut avancer pendant les corrections. Un seul lot modifie une même zone à la fois.

### P0 Préserver avant de réorganiser

1. Inventorier les modifications suivies, les nouveaux fichiers et les preuves locales utiles, avec empreintes.
2. Créer un point de sauvegarde Git local sur une branche `codex/`, après sélection explicite du contenu.
   Conserver séparément les rapports ignorés nécessaires ; écarter secrets, données utilisateur et caches.
3. Copier cette sauvegarde dans un emplacement privé indépendant du volume de développement, puis vérifier
   sa restauration. Un commit stocké uniquement sur le même disque ne protège pas d'une panne du disque.
4. À partir de cette référence immuable, préparer les commits thématiques dans un checkout séparé :
   outillage, sources, renommage/corbeille, catalogue Moodboards, viewport/renderer, interface et tests.
   Garder ensemble les contrats interdépendants ; éviter de fabriquer des commits intermédiaires incohérents.
5. Vérifier que l'arbre final reconstitué correspond à la sauvegarde. Pousser la branche de reprise après
   les E2E navigateur et les validations natives requises par `AGENTS.md`.

**Fin :** restauration vérifiée hors du volume, aucune modification perdue, référence Git identifiée et
historique relisible. Si les gates interdisent encore le push, la sauvegarde indépendante reste acquise et
le push demeure une action ouverte, sans contourner les règles du dépôt.

### P1 Fixer la référence et simplifier le suivi

Portly est utilisable depuis l'environnement hôte ; l'échec initial venait de l'accès depuis le bac à sable.
Sélectionner Node 22, le Python de `.venv` et l'outil de couverture verrouillé dans `.cache/quality-tools/bin`
avant les campagnes. Le superviseur et les versions exigées par le dépôt restent inchangés.

Rejouer les contrôles locaux sur le contenu sauvegardé : qualité, navigateur, natif macOS et benchmarks
pertinents, avec versions d'outils et identité machine stables. Séparer réussite technique, anomalies
ouvertes et éligibilité des preuves. Un arbre modifié reste diagnostique.

Transformer le suivi en un tableau court : exigence F0–F8, acquis, travail restant, défaut bloquant,
prochaine action, commit et rapport. Conserver le journal historique en archive avec ses liens, puis
faire pointer le README vers cet état courant. Ne pas recopier les anciens totaux de tests comme état présent.

**Fin :** un commit de référence, une liste exhaustive des rouges et une correspondance P0–P9/F0–F8.
L'archivage conserve toutes les preuves et ne ferme aucune anomalie par changement de statut documentaire.

### P2 Diagnostiquer puis optimiser les opérations 50k

Mesurer séparément sélection/préparation, chargement des nœuds, calcul géométrique, historique, écritures,
triggers de l'index spatial, rétention, commit et métadonnées. Examiner les plans SQL, allocations et locks.
Comparer 1, 1 000, 10 000 et 50 000 nœuds, en mémoire puis sur disque, avec le même corpus synthétique.

Utiliser des builds optimisés, une machine au repos, le même alias, un échauffement explicite et des séries
fixées avant exécution. Les 16 échantillons historiques ne suffisent pas à caractériser finement le p99.
Conserver chaque série, y compris les résultats défavorables, avec durée et taille d'échantillon.

Commencer par comparer des répétitions du même binaire. Faire une bisection seulement si des états sources
anciens, complets et reconstruisibles existent. Sinon, conserver l'incertitude historique et effectuer
des expériences A/B à partir du nouveau point de référence ; un hash de rapport ne recrée pas le code perdu.

Choisir ensuite l'optimisation selon le coût observé : ciblage des nœuds affectés, réduction des passes,
écritures SQL groupées, mises à jour d'index ou représentation compacte des transformations. Une modification
de l'historique ou du modèle géométrique déclenche une revue Astra avant sa réalisation.

Garder **moins de 100 ms au p95 pour l'opération catalogue 50k** comme objectif d'optimisation à éprouver,
sans le présenter comme une garantie. Mesurer aussi le retour visuel et le commit durable de bout en bout :
ces trois latences restent distinctes. Si l'objectif exige un changement de modèle, produire ce choix et
ses coûts plutôt que déclarer le problème terminé sur un simple gain relatif.

**Fin :** cause mesurée de la lenteur actuelle, statut explicite de l'écart historique, rapports avant/après,
objectif atteint ou arbitrage produit explicite, et non-régression d'Undo/Redo, crash, reçus, groupes et verrous.
Les budgets existants restent inchangés.

### P3 Fermer la fiabilité native

Tenir une fiche par défaut : résidence de textures incomplète, budget Canvas, focus, capture/couleurs,
compteurs intermittents, corbeille et cohérence des révisions catalogue/host/chrome. Vérifier d'abord lesquels
sont encore ouverts dans les rapports ; les réussites ciblées ne suffisent pas à les fermer.

Reproduire chaque défaut, distinguer application, harness E2E et environnement, ajouter une régression au
niveau utile, puis vérifier le parcours natif. Résoudre les permissions de capture et les conditions de
session macOS avant les mesures physiques. Rejouer worker interrompu, reprise, navigation et changement de mode.

**Fin :** causes et corrections tracées, campagne native complète déterministe, sans retry de validation
ni délai augmenté. Un rouge intermittent demeure rouge jusqu'à son explication et sa correction.

### P4 Réduire la complexité sans changer les contrats

Extraire progressivement de `catalog-store` les migrations, sources, corbeille, historique et documents
encore mélangés dans `lib.rs`, en réutilisant les modules existants. Extraire les responsabilités cohérentes
du renderer, les coordinations par domaine de `app.tsx` et les scénarios du smoke natif. Séparer les commits
mécaniques des changements de comportement ; ne pas chercher une taille arbitraire de fichier.

Cartographier les dépendances avant de définir un périmètre de build V1. Les crates `file-type-*` sont
déjà utilisées par le desktop : leur nom ne prouve pas qu'elles sont supprimables. Conserver cloud,
capture et labs pour leur non-régression, sans les inclure inutilement dans la boucle courante.

`default-members` ne réduit pas les commandes qui utilisent explicitement `--workspace`, comme plusieurs
scripts actuels. Ajouter si utile une sélection V1 explicite aux commandes courantes et conserver les gates
complets locaux. Ce comportement est défini par [Cargo](https://doc.rust-lang.org/cargo/reference/workspaces.html#package-selection).

Trier les diagnostics React Doctor par cause ; corriger les problèmes applicables et documenter précisément
les cas non applicables, sans désactivation globale. Mesurer l'effet réel sur la compilation et la relecture.

**Fin :** responsabilités séparées, APIs stables, gates complets conservés, diagnostics traités et builds
V1 vérifiés. Chaque extraction du viewport/renderer dispose de ses preuves de performance.

### P5 Terminer le périmètre fonctionnel confirmé

Découper les restes F2–F5 en livraisons verticales vérifiables :

1. **Sources et intégrité :** terminer les parcours encore ouverts de dossiers multiples, indisponibilité,
   révocation d'accès, watchers, renommage et corbeille après interruption.
2. **Sélection et composition hors page :** ajouter au board toute la sélection native sans troncature,
   réaliser la sélection par rectangle et conserver groupes, verrous et occurrences multiples.
3. **Notes et groupes :** dessin, édition, regroupement, suppression récupérable et historique cohérent.
4. **Exploration et aperçu :** représentation agrégée pendant les transformations, raffinement des aperçus,
   accès aux zones éloignées et résidence bornée sur les scènes 10k/50k.
5. **Inspection Photo :** ouvrir une occurrence puis revenir au même board, à sa caméra et à sa sélection,
   en distinguant transformation du nœud et retouche de l'image.
6. **Fermeture et reprise :** sauvegarder au départ et à la fermeture de fenêtre, rouvrir après arrêt forcé,
   vérifier migrations et Annuler/Rétablir durable.

Au 17 octobre, `462b224` raccorde fermeture/Quitter et `87ca895` apporte le socle catalogue de session
atomique au schéma 28 après revue Astra. Les arrêts forcés sont testés au niveau SQLite ; l'activation
automatique, son propriétaire natif, l'arbitre des intentions et la recette système restent ouverts.
Le checkpoint de 100k identités explicites atteint p95 251,87 ms dans la mesure locale : améliorer ce
coût avant activation, sans relâcher les budgets. [Contrat, preuves et suite](2026-10-17-durable-session-schema.md).

Sol high réalise le chrome ; Sol xhigh traite catalogue, moteur et reprise. Les frontières de `AGENTS.md`
restent obligatoires : caméra, picking, culling, LOD et animation dans Rust ; worker séparé ; pas de pixels,
de base64 ou de caméra par frame dans l'IPC. Base UI, StyleX, Effect et les thèmes Quiet Gallery sont conservés.

**Fin :** ouvrir des dossiers → parcourir Photo/Grille → classer → composer un board multi-source →
inspecter → modifier → annuler/rétablir → fermer → rouvrir fonctionne en navigateur et en natif, sans perte.

### P6 Préparer une application de production autonome

La licence MIT et Apple Silicon sont confirmées. Le runtime ONNX fourni indique `minos 14.0` : retenir
macOS 14 comme minimum technique provisoire du paquet qui l'inclut, puis auditer les autres dépendances et
qualifier cette cible avant d'annoncer sa compatibilité. Vérifier les éléments de signature. Auditer les licences
des dépendances et préparer notices, icônes, version et identité du paquet.

Créer une configuration release avec bundle actif, CSP minimale testée et capabilities nécessaires.
Vérifier l'absence des commandes, plugins, fixtures et portes de contrôle E2E dans le build de production.
Établir la CSP à partir des ressources réellement requises, puis tester les parcours selon la
[documentation Tauri](https://v2.tauri.app/security/csp/).

Inclure et résoudre le worker média et les ressources nécessaires depuis le paquet installé, hors du dépôt.
Le détecteur optionnel Magika ajoute un second exécutable et ONNX. L'essai de signature sur une copie du
runtime confirme que son empreinte change : la comparaison actuelle avec le hash amont doit évoluer sans
supprimer l'authentification du composant. Préparer pour revue Astra le contrat suivant : vérification amont
avant staging, signature des composants, inventaire final scellé par la signature de l'application, puis
validation native de cette signature et des empreintes avant chargement. Les tests doivent refuser un runtime,
un worker ou un inventaire altéré et conserver le comportement optionnel en cas d'indisponibilité.

Les exécutables vont dans `Contents/MacOS`, les bibliothèques dans `Contents/Frameworks` et les notices dans
`Contents/Resources` ; adapter les résolveurs à ces emplacements. Tauri fournit les mécanismes de
[bundle et de fichiers macOS](https://v2.tauri.app/distribute/macos-application-bundle/). Signer les composants
de l'intérieur vers l'extérieur et vérifier le paquet final selon les
[instructions Apple](https://developer.apple.com/documentation/xcode/creating-distribution-signed-code-for-the-mac/).
La recette doit couvrir les miniatures `ivthumb`, les styles dynamiques et l'IPC avec la CSP de production,
ainsi que le refus d'un build contaminé par les variables ou features E2E.

Évaluer `macOSPrivateApi` pour ce chemin DMG ; son retrait doit dépendre d'un besoin concret de compatibilité
ou de distribution. Le Mac App Store ne fait pas partie de la première livraison choisie.

**Fin :** paquet autonome installable, inventaire de production vérifié, ouverture et worker fonctionnels
sans Node, toolchain Rust ni chemins de développement. Les certificats manquants ne bloquent pas cette préparation.

### P7 Qualifier le candidat macOS

Sur un même commit propre, exécuter les profils qualité, navigateur, natif et performance pertinents.
Qualifier aussi le vrai build de production installé, sans instrumentation E2E qui changerait son comportement.

Vérifier corpus réel de formats annoncés, couleur, orientation, alpha, export, gros fichiers, cache froid/chaud,
disque lent, CPU/mémoire/GPU, repos et endurance. Conserver explicitement les limites RAW Browse et de détail
4096 px tant qu'un chemin haute résolution supplémentaire n'est pas réalisé et prouvé.

Compléter la recette physique : souris, trackpad, raccourcis, VoiceOver, multi-écran/mixed-DPI, resize,
plein écran et veille. Tester installation propre, catalogue existant, migration interrompue, remplacement
par une nouvelle version, récupération et désinstallation. Un rollback ne doit pas rouvrir un schéma incompatible :
prévoir restauration ou refus explicite.

**Fin :** chaque promesse V1 macOS possède une preuve actuelle et les défauts bloquants sont fermés.
Toute modification du candidat relance les validations affectées avant sa qualification finale.

### P8 Livrer le DMG

Signer l'application et ses exécutables embarqués, notariser, agrafer le ticket et vérifier Gatekeeper sur
un poste propre. Contrôler le DMG final, ses checksums, l'installation et le lancement du worker. Fournir
notes de version, limites connues et procédure de mise à jour/récupération.

**Fin :** candidat signé et notarisé testé, relié au commit qualifié, présenté pour acceptation avant
publication. La licence et les moyens de signature doivent être disponibles ; les secrets restent hors des rapports.

### P9 Qualifier Windows ensuite

Reprendre le candidat stabilisé et rejouer localement sous Windows les gates, E2E Tauri/WebView2, fichiers,
permissions/ACL, codecs natifs, GPU, presse-papiers, mixed-DPI, veille et Narrator/NVDA. Préparer et qualifier
l'installateur, sa mise à jour et sa récupération. Les corrections communes sont également revalidées sur macOS.

**Fin :** compatibilité Windows annoncée seulement après preuves sur les sources effectivement livrées.
L'absence d'un poste Windows maintient ce lot ouvert sans empêcher la livraison macOS choisie.

## Discipline commune et premier démarrage

Chaque lot produit un résultat utilisateur ou technique précis, un diff relisible, ses tests utiles et un
état des blocages. Chaque bug corrigé a une régression au niveau le plus bas utile. Les gates requis restent
oxfmt, oxlint, TypeScript, React Doctor, rustfmt, rustc/Clippy et les tests applicables. Les E2E navigateur
précèdent un handoff ou push ; les changements natifs sont vérifiés localement sur chaque OS affecté.

Les builds, tests et benchmarks passent par Portly, après `portly status`, via `portly temp` puis
`portly wait`. Les serveurs sains sont réutilisés. Aucune compilation ni autre campagne ne concurrence
une mesure de performance. Toute automation reste locale ; aucun runner hébergé n'est ajouté.

Les preuves vont sous `artifacts/v1-finalisation/` dans des dossiers distincts par lot et campagne.
Les benchmarks optimisés contiennent p50/p95/p99/max, échantillons, durée, SHA, état des sources et machine.
Les rapports restent assainis, sans secrets, chemins de bibliothèques locales ni octets d'images source.
Les budgets ne sont jamais desserrés implicitement et un retry ne transforme pas un flaky en réussite.

Le premier travail d'exécution est **P0**, suivi de **P1**. Dès la référence obtenue, lancer le diagnostic
**P2** et traiter les anomalies **P3** une par une. Préparer en parallèle logique les notices des dépendances,
la cible Apple Silicon et l'accès à la signature pour qu'ils ne bloquent pas P8 en fin de parcours.

Consigne réutilisable pour un lot : « Exécute Pn de ce plan avec le modèle indiqué. Commence par son état
réel et ses dépendances, conserve les travaux existants, réalise le résultat et ses preuves, puis mets à
jour le tableau d'état. Si un déclencheur Astra apparaît, prépare une question et un dossier ciblés.
Ne déclare le lot terminé que lorsque ses critères de fin sont établis. »

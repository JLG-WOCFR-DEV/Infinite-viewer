# Infinite Viewer — roadmap de livraison Viewer détaillée

> **Priorité révisée le 8 septembre 2026 :** commencer par le
> [plan Photo, Grille et Moodboards](plans/2026-09-08-folder-viewer-plan.md) et sa
> [matrice de validation](plans/2026-09-08-folder-viewer-tests.md). Le parcours Photo dans le dossier immédiat passe
> avant les anciens lots Canvas. Les tableaux ci-dessous conservent les travaux et preuves historiques ; leur ordre
> et leurs affectations ne pilotent plus ce recentrage. Le [handoff Grok](handoffs/grok-folder-viewer.md) précise la reprise.

> Mise à jour : 30 août 2026
>
> Statut : plan opérationnel actif pour terminer le Viewer. La
> [roadmap produit](product-roadmap.md) fixe la direction ; l’ancienne
> [roadmap d’exécution](execution-roadmap.md) conserve le registre technique et les preuves historiques.
>
> Périmètre critique : **Canvas infini ultra-fluide ↔ Grid rapide**. Capture, cloud et fonctions IA produit restent
> gelés jusqu’à la porte V5.

> Reprise du 5 septembre 2026 : après synchronisation des commits Linux à `1ce04b7`, la
> [roadmap macOS — IA et effort](macos-delivery-roadmap.md) fixe le prochain ordre d'exécution. Les consignes V0 de
> commit/push et de rejeu Windows ci-dessous décrivent la situation du 30 août ; les lots fonctionnels V1–V6 restent
> le détail du backlog commun.

## 1. Lecture de la roadmap

Chaque lot sépare deux notions différentes :

- **Effort IA** : profondeur de raisonnement à sélectionner dans Codex (`medium`, `high`, `xhigh`, `max`) ;
- **Charge** : taille d’ingénierie estimée (`E0` à `E5`), preuves comprises.

Le routage suit la [guidance officielle GPT-5.6](https://developers.openai.com/api/docs/guides/latest-model) : Sol pour
la capacité flagship, Terra pour l’équilibre capacité/coût et Luna pour les travaux efficaces à grand volume. Les trois
modèles acceptent les efforts utilisés ici. `max` est réservé aux lots les plus difficiles, orientés qualité et preuve.

### IA

| IA        | Utilisation dans ce projet                                                                                     | Effort habituel    | Ne pilote pas seule                                                  |
| --------- | -------------------------------------------------------------------------------------------------------------- | ------------------ | -------------------------------------------------------------------- |
| **Luna**  | documentation, fixtures, composants UI bornés, accessibilité DOM, tests répétitifs, inventaires                | `medium` ou `high` | GPU, migrations critiques, reprise, filesystem, code natif OS        |
| **Terra** | vertical slices Rust/SQLite/IPC/TypeScript, orchestration, catalogue, intégration E2E                          | `high` ou `xhigh`  | décision d’architecture GPU/OS irréversible sans revue Sol           |
| **Sol**   | architecture, rendu, performance, précision numérique, reprise, packaging, sécurité filesystem et revue finale | `xhigh` ou `max`   | tâches mécaniques à grand volume lorsqu’elles sont délégables à Luna |

### Effort IA

| Niveau   | Quand l’utiliser                                                                            |
| -------- | ------------------------------------------------------------------------------------------- |
| `medium` | modification documentaire ou mécanique dont le contrat est déjà fixé                        |
| `high`   | tâche bornée multi-fichier avec tests et quelques choix locaux                              |
| `xhigh`  | intégration multi-couche, concurrence, migrations ou nombreux cas limites                   |
| `max`    | architecture, GPU, corruption/perte de données, reprise OS, performance ou release critique |

### Charge d’ingénierie

| Charge | Fourchette indicative | Preuve minimale                                     |
| ------ | --------------------: | --------------------------------------------------- |
| E0     |               0,5–2 h | diff relu et décision consignée                     |
| E1     |               0,5–1 j | test ou validation ciblée                           |
| E2     |                 2–4 j | régression au plus bas niveau + gate de couche      |
| E3     |              1–2 sem. | vertical slice, navigateur et E2E natif si Tauri    |
| E4     |              2–4 sem. | fault injection, benchmark et matrice macOS/Windows |
| E5     |              4–8 sem. | programme composé, toutes les portes vertes         |

Ces durées représentent une charge, pas un délai calendaire. Un lot garde son état ouvert tant que sa preuve n’est pas
verte, même si son code paraît terminé.

## 2. Chemin critique

```text
V0 Baseline propre
  ↓
V1 Contrat Grid ↔ Canvas
  ├─────────────┐
  ↓             ↓
V2 Canvas      V3 Grid
infini         rapide
  └──────┬──────┘
         ↓
V4 Hardening et scale
         ↓
V5 Viewer 0.1 interne
         ↓
V6 Viewer 1.0 distribuable
```

V2 et V3 sont parallélisables seulement après V1. Les lots qui modifient `viewport_host`, les contrats de layout ou le
modèle de sélection restent séquencés afin d’éviter deux implémentations concurrentes du même état.

## 3. V0 — baseline Viewer propre

**Objectif :** obtenir un candidat unique, propre et reproductible avant toute nouvelle architecture.

**Charge de phase :** E3. **Pilote de phase :** Sol `xhigh`. **État :** candidat macOS techniquement vert ; preuve sur
SHA propre, publication et replay Windows encore ouverts.

### État vérifié au 30 août 2026

- **Terminés techniquement sur macOS :** V0.1 à V0.8. Portly supervise les commandes ; l'arbre Windows a été préservé ;
  la reprise GPU reconstruit le device en place, y compris lorsque la WebView est occultée ; le benchmark mesure le
  temps CPU du thread pour les opérations et reste vert sans relâcher les budgets ; le corpus média, le navigateur, le
  profil natif complet et le profil local `full` passent 49/49. Le
  [manifeste local](../artifacts/validation/local-gates-full.json) conserve cependant `evidenceEligible: false` tant que
  ce vaste working tree validé n'est pas transformé, avec autorisation, en SHA candidat propre puis rejoué.
- **Non exécutés sans autorisation :** V0.9. Aucun commit ni push ne sera créé implicitement dans l'arbre de travail de
  l'utilisateur.
- **À rejouer sur Windows :** V0.10 et V0.11. Une validation macOS ne sera pas présentée comme une validation Windows.

| ID    | Travail                                                                                                     | IA pilote → revue | Effort IA | Charge        | Dépend de                | Preuve de sortie                                                                                  |
| ----- | ----------------------------------------------------------------------------------------------------------- | ----------------- | --------- | ------------- | ------------------------ | ------------------------------------------------------------------------------------------------- |
| V0.1  | restaurer Portly.app ou son exécutable afin de réactiver les gates supervisées                              | Terra → Sol       | `high`    | E1            | humain si réinstallation | `portly status` répond ; un job temporaire trivial termine avec son vrai code de sortie           |
| V0.2  | inventorier les fichiers modifiés et les répartir par tranche fonctionnelle sans écraser le travail Windows | Luna → Terra      | `high`    | E1            | V0.1 non bloquant        | manifeste local des tranches ; aucun fichier utilisateur perdu                                    |
| V0.3  | figer le périmètre V0 et geler Capture, IA produit, Delivery et nouveaux codecs                             | Luna → Sol        | `medium`  | E0            | V0.2                     | liste explicite inclus/exclus reliée à cette roadmap                                              |
| V0.4  | reproduire puis corriger le scénario device-loss → reprise/veille actuellement rouge                        | Sol → Terra       | `max`     | E3            | V0.2                     | test de régression natif au plus bas niveau ; E2E viewport vert sans retry transformant le statut |
| V0.5  | fermer les maxima rouges `input-replay`, Compare et scheduler sans relâcher les budgets                     | Sol → Terra       | `xhigh`   | E2            | V0.2                     | rapports rouges conservés ; nouveaux rapports optimisés verts avec mêmes budgets                  |
| V0.6  | corriger les régressions introduites par le group drag et les formats étendus                               | Terra → Sol       | `xhigh`   | E2            | V0.4, V0.5               | Rust/TS ciblés, E2E group drag et corpus média verts                                              |
| V0.7  | exécuter format, lint, types, React Doctor, tests unitaires, navigateur et Rust sur macOS                   | Terra → Sol       | `high`    | E1            | V0.1, V0.4–V0.6          | manifeste local complet, arbre propre, SHA et machine identifiés                                  |
| V0.8  | exécuter le profil natif et les benchmarks optimisés macOS                                                  | Sol → Terra       | `xhigh`   | E2            | V0.7                     | rapports p50/p95/p99/max éligibles et aucun budget rouge                                          |
| V0.9  | créer des commits cohérents, rejouer les gates sur le SHA propre, puis publier seulement après validation   | Terra → Sol       | `high`    | E1            | V0.8 technique           | manifeste éligible, historique relisible et push seulement après autorisation explicite           |
| V0.10 | rejouer exactement le même SHA sous Windows x64                                                             | Sol → Terra       | `xhigh`   | E2 + matériel | V0.9, machine Windows    | WebView2, Vulkan, worker, HEIC/WIC, restart et benchmarks verts au même SHA                       |
| V0.11 | réconcilier la vérité documentaire et les manifestes Mac/Windows                                            | Luna → Sol        | `medium`  | E1            | V0.10                    | aucune revendication extrapolée d’un OS à l’autre                                                 |

**Porte V0 :** arbre propre, mêmes sources sur les deux OS, aucun test flaky converti en succès et aucun rapport rouge
sur le chemin Grid/Canvas.

## 4. V1 — contrat réversible Grid ↔ Canvas

**Objectif :** garantir que Grid et Canvas sont deux projections du même catalogue et du même contexte utilisateur.

**Charge de phase :** E4. **Pilote de phase :** Terra `xhigh`, revue Sol `xhigh`.

| ID   | Travail                                                                                                  | IA pilote → revue | Effort IA | Charge | Dépend de  | Preuve de sortie                                                                                     |
| ---- | -------------------------------------------------------------------------------------------------------- | ----------------- | --------- | ------ | ---------- | ---------------------------------------------------------------------------------------------------- |
| V1.1 | écrire l’ADR du contexte partagé : root, board, requête, filtres, sélection, actif, caméra et ancre Grid | Sol → Terra       | `xhigh`   | E2     | V0         | invariants, transitions et cas de restauration décidés avant le code                                 |
| V1.2 | ajouter l’identité `rootId/boardId` aux commandes sémantiques nécessaires sans état caméra par frame     | Terra → Sol       | `xhigh`   | E2     | V1.1       | schémas Effect/TypeScript et Rust bornés ; aucun board complet dans IPC                              |
| V1.3 | persister une caméra Canvas par root/board et la restaurer après redémarrage                             | Sol → Terra       | `xhigh`   | E3     | V1.2       | tests Rust de version/migration + E2E deux processus                                                 |
| V1.4 | persister l’ancre Grid et révéler l’actif sans perdre la position précédente                             | Terra → Sol       | `high`    | E2     | V1.2       | aller-retour profond dans une Grid 10k sans saut de contexte                                         |
| V1.5 | préparer scène, page et previews avant de publier le changement de layout                                | Terra → Sol       | `xhigh`   | E3     | V1.3, V1.4 | aucune frame vide ou page radiale périmée pendant la transition                                      |
| V1.6 | ajouter un acquittement natif `sceneRevision/frameIndex/layout` après présentation correcte              | Sol → Terra       | `max`     | E3     | V1.5       | mesure clic/entrée OS → première frame native correcte ; l’attribut DOM ne termine plus le benchmark |
| V1.7 | conserver sélection multiple, actif, filtres, recherche, Focus et layout de retour                       | Terra → Sol       | `xhigh`   | E3     | V1.5       | tests de transitions complets, y compris actifs hors fenêtre                                         |
| V1.8 | polir le switcher minimal, les tooltips et les raccourcis sans texte redondant                           | Luna → Terra      | `high`    | E2     | V1.7       | clavier, focus visible, ARIA et presets Minimal/Image seule verts                                    |
| V1.9 | exécuter 100 bascules profondes Grid ↔ Canvas sur corpus 10k                                             | Terra → Sol       | `xhigh`   | E2     | V1.6–V1.8  | zéro perte d’état ; p95 ≤ 150 ms, p99 ≤ 200 ms, max ≤ 250 ms jusqu’à la frame correcte               |

**Porte V1 :** la bascule ne déclenche ni scan ni redécodage obligatoire, l’actif reste visible et chaque layout
retrouve sa position après fermeture/réouverture.

## 5. V2 — Canvas réellement infini

**Objectif :** permettre de voir tout le board, puis de zoomer vers n’importe quelle zone, sans charger tout le board en
textures ou en objets React.

**Charge de phase :** E5. **Pilote de phase :** Sol `max`, intégration Terra `xhigh`.

| ID    | Travail                                                                                    | IA pilote → revue | Effort IA | Charge | Dépend de    | Preuve de sortie                                                                 |
| ----- | ------------------------------------------------------------------------------------------ | ----------------- | --------- | ------ | ------------ | -------------------------------------------------------------------------------- |
| V2.1  | décider l’index spatial persistant, les extents, les révisions et les positions par défaut | Sol → Terra       | `max`     | E2     | V1           | ADR avec coûts de migration, concurrence, suppression, missing et crash recovery |
| V2.2  | ajouter migrations SQLite, index spatial et rollback N−1                                   | Terra → Sol       | `xhigh`   | E3     | V2.1         | base vide/N−1, rollback, FK, `quick_check`, faults et concurrence verts          |
| V2.3  | matérialiser ou rendre interrogeables les positions spirale jamais déplacées               | Terra → Sol       | `xhigh`   | E3     | V2.2         | chaque asset du board possède une position déterministe visible dans Fit board   |
| V2.4  | implémenter la requête rectangle monde + overscan root/board-scopée                        | Terra → Sol       | `xhigh`   | E3     | V2.2, V2.3   | complexité bornée par résultats ; p95 catalogue 50k ≤ 10 ms                      |
| V2.5  | produire des deltas sémantiques entrés/sortis/modifiés avec fencing de génération          | Terra → Sol       | `xhigh`   | E3     | V2.4         | aucun board complet par Tauri ; réponses périmées rejetées                       |
| V2.6  | rendre la scène et le spatial hash incrémentaux                                            | Sol → Terra       | `max`     | E4     | V2.5         | déplacement groupe sans reconstruction intégrale par item et par mouvement       |
| V2.7  | compacter le draw aux visibles et écrire seulement les sous-plages GPU modifiées           | Sol → Terra       | `max`     | E4     | V2.6         | draw count/candidats bornés ; ≤ 2 uploads et 8 MiB par frame                     |
| V2.8  | ajouter rebasing/origine caméra pour conserver la précision des grandes coordonnées        | Sol → Terra       | `max`     | E3     | V2.6         | picking, rendu et drag concordent à ±1e6 et ±1e9, zoom min/max et DPI mixte      |
| V2.9  | créer un LOD overview représentant tous les nœuds sans toutes les textures                 | Sol → Terra       | `max`     | E4     | V2.4, V2.7   | Fit board 10k/50k sans trous ; détails résidents ≤ 1 024                         |
| V2.10 | implémenter Fit board et Fit selection à partir des extents globaux                        | Terra → Sol       | `high`    | E2     | V2.9         | p95 ≤ 250 ms à 10k ; cible provisoire ≤ 500 ms à 50k                             |
| V2.11 | optimiser déplacement groupé et commit atomique/coalescé                                   | Sol → Terra       | `xhigh`   | E3     | V2.6         | 100 nœuds fluides ; 1 000 nœuds bornés ; reprise après fermeture forcée          |
| V2.12 | ajouter lasso natif et sélection au-delà de la fenêtre résidente                           | Sol → Terra       | `xhigh`   | E3     | V2.4, V2.6   | lasso déterministe, picking/rendu sans divergence                                |
| V2.13 | ajouter Undo/Redo des mutations de board                                                   | Terra → Sol       | `xhigh`   | E3     | V2.11, V2.12 | journal/reprise et redémarrage sans position perdue                              |
| V2.14 | ajouter une minimap optionnelle fondée sur extents/overview                                | Luna → Terra      | `high`    | E2     | V2.9, V2.10  | masquable ; clic/reveal exact ; aucune dépendance aux textures détaillées        |
| V2.15 | produire gates 10k, 50k et stress 100k avec rapports optimisés                             | Sol → Terra       | `xhigh`   | E3     | V2.7–V2.14   | p50/p95/p99/max, RAM/VRAM, durée, SHA et machine ; rouges conservés              |

**Porte V2 :** au zoom minimum, chaque nœud est représenté au moins par l’overview ; en zoomant, les bonnes images
arrivent pour la zone spatiale réelle et non pour une tranche voisine dans l’ordre radial.

## 6. V3 — Grid réellement rapide

**Objectif :** parcourir le même ensemble filtré dans une projection dense, stable et utilisable intégralement au
clavier.

**Charge de phase :** E3 à E4. **Pilote de phase :** Terra `high`, UI Luna `high`, revue Sol `xhigh`.

| ID   | Travail                                                                  | IA pilote → revue | Effort IA | Charge | Dépend de  | Preuve de sortie                                                            |
| ---- | ------------------------------------------------------------------------ | ----------------- | --------- | ------ | ---------- | --------------------------------------------------------------------------- |
| V3.1 | figer le contrat d’ordre Grid pour root/recherche/filtres/tri            | Terra → Sol       | `high`    | E2     | V1         | même requête = mêmes indices globaux et mêmes transitions                   |
| V3.2 | étendre sélection, plage et Select all au-delà des pages chargées        | Terra → Sol       | `xhigh`   | E3     | V3.1       | opérations bornées ou représentées sémantiquement, sans 100k IDs dans React |
| V3.3 | révéler l’actif et restaurer l’ancre avec pagination asynchrone clôturée | Terra → Sol       | `high`    | E2     | V3.1, V3.2 | actif visible après Canvas/Focus/Search et résultats périmés rejetés        |
| V3.4 | ajouter densités de vignettes et raccourcis configurables                | Luna → Terra      | `medium`  | E1     | V3.1       | préférences persistées ; aucune image DOM                                   |
| V3.5 | intégrer tri et filtres dans le chrome minimal                           | Luna → Terra      | `high`    | E2     | V3.1       | toolbar/palette accessibles, masquables et sans surface décorative          |
| V3.6 | optimiser layout, culling et pagination Grid aux changements de densité  | Sol → Terra       | `xhigh`   | E3     | V3.4       | aucune reconstruction non bornée ; frame budgets conservés                  |
| V3.7 | fermer navigation clavier, focus virtuel et annonces accessibles         | Luna → Terra      | `high`    | E2     | V3.2, V3.3 | Axe, clavier, Narrator/VoiceOver préparés ; stable `data-testid`            |
| V3.8 | benchmarker ouverture chaude, navigation et sélection sur 10k/50k        | Terra → Sol       | `high`    | E2     | V3.3, V3.6 | placeholder < 100 ms ; première Grid 1k < 500 ms ; navigation sans saut     |

**Porte V3 :** aucun élément Grid n’est rendu par `<img>` dans le DOM ; la navigation et la sélection ne sont plus
limitées à la fenêtre de 1 024 assets.

## 7. V4 — hardening, LOD et matériel réel

**Objectif :** transformer les vertical slices en comportement fiable à l’échelle et sur les deux plateformes.

**Charge de phase :** E5. **Pilote de phase :** Sol `max`.

| ID    | Travail                                                             | IA pilote → revue | Effort IA | Charge        | Dépend de  | Preuve de sortie                                                                         |
| ----- | ------------------------------------------------------------------- | ----------------- | --------- | ------------- | ---------- | ---------------------------------------------------------------------------------------- |
| V4.1  | définir seuils LOD zoom-aware, hystérésis, cooldown et latest-wins  | Sol → Terra       | `max`     | E3            | V2, V3     | tests de transitions et absence de thrash aux oscillations min/max                       |
| V4.2  | ajouter LOD 1280/2560 et tuilage pleine résolution                  | Sol → Terra       | `max`     | E4            | V4.1       | time-to-sharp médian < 150 ms après geste ; aucune image pleine taille dans atlas global |
| V4.3  | lier le cache à l’identité source et préparer la déduplication      | Terra → Sol       | `xhigh`   | E3            | V4.1       | modification/remplacement invalide exactement les entrées concernées                     |
| V4.4  | durcir scheduler, annulation, decode et uploads sous pression       | Sol → Terra       | `xhigh`   | E3            | V4.1–V4.3  | backlog borné, aucune croissance monotone et worker récupérable                          |
| V4.5  | créer un soak 60 s avec 2 000 éléments visibles texturés            | Sol → Terra       | `xhigh`   | E3            | V4.4       | frame/input p50/p95/p99/max, dropped frames, RAM/VRAM, queues et aucune frame blanche    |
| V4.6  | mesurer entrée OS → frame présentée sous Windows                    | Sol → Terra       | `max`     | E3            | V4.5       | souris, Ctrl-wheel et Precision Touchpad chronométrés sur Win32/Vulkan                   |
| V4.7  | fermer le chemin input/present macOS et le trackpad réel            | Sol → Terra       | `max`     | E4            | V4.5       | gestes réels, cadence de présentation et latence mesurées sans extrapoler Windows        |
| V4.8  | tester mixed-DPI, déplacement d’écran, device-loss et veille réelle | Sol → Terra       | `max`     | E4 + humain   | V4.6, V4.7 | mêmes scénarios verts physiquement sur macOS et Windows                                  |
| V4.9  | forcer profils mémoire 256 MiB GPU et disque/cache lents            | Sol → Terra       | `xhigh`   | E3            | V4.4       | dégradation LOD propre, pas d’allocation non bornée ; cache disque ≤ 2 GiB               |
| V4.10 | valider VoiceOver, Narrator et NVDA sur le parcours central         | Luna → Terra      | `high`    | E2 + humain   | V3.7, V4.8 | annonces, focus et grandes sélections utilisables                                        |
| V4.11 | lier manifestes et rapports par hash, SHA, machine et état Git      | Luna → Sol        | `high`    | E1            | V4.5       | rapport écrasé ou périmé refusé ; artefacts expurgés                                     |
| V4.12 | exécuter trois runs optimisés par OS au même SHA                    | Sol → Terra       | `max`     | E3 + matériel | V4.6–V4.11 | aucune flakiness, aucun budget rouge et rapports comparables                             |

**Porte V4 :** le terme « ultra rapide » est appuyé par une mesure OS → frame présentée et non seulement par un temps
de commande IPC ou un changement d’attribut DOM.

## 8. V5 — Viewer 0.1 interne

**Objectif :** fermer le parcours utilisateur complet du Viewer avant signature publique.

**Charge de phase :** E4. **Pilote de phase :** Terra `xhigh`, revue finale Sol `max`.

| ID    | Travail                                                                             | IA pilote → revue | Effort IA | Charge | Dépend de             | Preuve de sortie                                                                    |
| ----- | ----------------------------------------------------------------------------------- | ----------------- | --------- | ------ | --------------------- | ----------------------------------------------------------------------------------- |
| V5.1  | figer un corpus réel raster/AVIF/JXL/JP2/PSD/SVG/RAW-preview/HEIC                   | Terra → Sol       | `xhigh`   | E3     | V4                    | licence/empreinte de chaque fixture et zéro donnée utilisateur                      |
| V5.2  | fermer HEIC/WIC Windows et les échecs codec absent/corrompu                         | Sol → Terra       | `xhigh`   | E3     | V5.1, Windows         | scanner → SQLite → worker → renderer natif vert                                     |
| V5.3  | éprouver watcher, fichiers manquants, disque lent et source modifiée                | Terra → Sol       | `high`    | E3     | V5.1                  | original intact, identité conservée et UI de reprise explicite                      |
| V5.4  | vérifier collections, favoris, notes, labels et géométrie après redémarrage         | Terra → Sol       | `high`    | E2     | V5.3                  | deux processus Tauri conservent l’état exact                                        |
| V5.5  | valider presets Minimal/Image seule/Complet, thèmes, polices et raccourcis          | Luna → Terra      | `high`    | E2     | V4.10                 | strict minimum récupérable par raccourci ; tooltips/ARIA complets                   |
| V5.6  | corriger Compare sous budgets ou le masquer de la version 0.1                       | Sol → Terra       | `xhigh`   | E2     | V4.12                 | décision appuyée par benchmark ; aucun rouge caché                                  |
| V5.7  | écrire le scénario natif produit complet                                            | Terra → Sol       | `xhigh`   | E3     | V5.2–V5.6             | dossier → Grid → Canvas → Fit board → déplacement → Grid → Focus → redémarrage vert |
| V5.8  | produire les bundles internes non signés macOS/Windows                              | Sol → Terra       | `xhigh`   | E3     | V5.7, B12/B13 décidés | démarrage, catalogue, worker, migrations et profils isolés verts                    |
| V5.9  | tester installation interne, migration, désinstallation et conservation des données | Sol → Terra       | `max`     | E3     | V5.8                  | aucun original/catalogue perdu ; rollback documenté                                 |
| V5.10 | publier le truth snapshot Viewer 0.1                                                | Luna → Sol        | `medium`  | E1     | V5.9                  | version, SHA, OS, limites et preuves alignés                                        |

**Porte V5 :** une personne peut installer le candidat interne, ouvrir un dossier réel, voir tout le board, parcourir la
Grid et retrouver son état après redémarrage sur macOS comme sur Windows.

## 9. V6 — Viewer 1.0 distribuable

**Objectif :** transformer le candidat interne en release installable, maintenable et récupérable.

**Charge de phase :** E5 + délais externes. **Pilote de phase :** Sol `max`, décisions humaines obligatoires.

| ID   | Travail                                                                 | IA pilote → revue      | Effort IA | Charge        | Dépend de         | Preuve de sortie                                                             |
| ---- | ----------------------------------------------------------------------- | ---------------------- | --------- | ------------- | ----------------- | ---------------------------------------------------------------------------- |
| V6.1 | décider licence, identifiant bundle, canaux et politique de mise à jour | humain assisté par Sol | `xhigh`   | E1 + décision | V5                | décisions signées, aucune valeur inventée par l’implémentation               |
| V6.2 | construire signature, notarisation et DMG macOS                         | Sol → Terra            | `max`     | E4            | V6.1, certificats | installation Gatekeeper, migration, update et désinstallation verts          |
| V6.3 | construire signature et installateur Windows                            | Sol → Terra            | `max`     | E4            | V6.1, certificats | SmartScreen/installation, migration, update et désinstallation verts         |
| V6.4 | implémenter updater, rollback et migration de données                   | Sol → Terra            | `max`     | E4            | V6.2, V6.3        | coupure réseau/crash/version N−1 récupérables                                |
| V6.5 | ajouter crash reports locaux ou opt-in, expurgés                        | Terra → Sol            | `xhigh`   | E3            | V6.1              | aucun chemin bibliothèque, nom ou contenu utilisateur transmis implicitement |
| V6.6 | auditer licences, permissions, secrets, dépendances et stockage         | Sol → Terra            | `max`     | E3            | V6.1–V6.5         | audit local vert ; aucune publication accidentelle de crate interne          |
| V6.7 | finaliser VoiceOver/Narrator/NVDA et documentation utilisateur          | Luna → Sol             | `high`    | E3 + humain   | V6.2, V6.3        | parcours central complet sans souris                                         |
| V6.8 | exécuter la matrice release candidate                                   | Sol → Terra            | `max`     | E4 + matériel | V6.2–V6.7         | corpus, performances, énergie, install/update/rollback et récupération verts |
| V6.9 | publier la release uniquement après acceptation humaine                 | humain assisté par Sol | `xhigh`   | E1            | V6.8              | binaires signés, checksums, notes et limites publiés ensemble                |

## 10. Ce qui reste gelé jusqu’à V5

| Programme                                         | Reprise proposée                                                                  | IA pilote        | Effort IA |
| ------------------------------------------------- | --------------------------------------------------------------------------------- | ---------------- | --------- |
| IA de classement/recherche/renommage              | après Viewer 0.1, local-first et consentement explicite pour tout backend distant | Terra, revue Sol | `xhigh`   |
| Capture ScreenCaptureKit/WGC                      | après Viewer 0.1, helper natif séparé                                             | Sol              | `max`     |
| Annotation avancée                                | après capture stable                                                              | Terra, revue Sol | `xhigh`   |
| Delivery pCloud/S3/R2/Filen                       | après politique secrets et distribution                                           | Terra, revue Sol | `xhigh`   |
| Canvas avancé : stacks/groupes/composition        | après V2/V4, sans retarder la Grid et la release                                  | Terra, revue Sol | `xhigh`   |
| Nouveaux codecs, PDF et développement RAW capteur | après corpus et budgets Viewer 0.1                                                | Terra, revue Sol | `xhigh`   |

Les fonctions déjà présentes restent couvertes par non-régression. « Gelé » signifie aucune expansion de périmètre,
pas suppression du code existant.

## 11. Ordre de lancement concret

La prochaine séquence est strictement :

1. `V0.9` — après autorisation explicite, découper les changements validés en commits cohérents, rejouer le profil
   `full` sur le SHA propre, puis publier le candidat si le manifeste devient éligible ;
2. `V0.10` — rejouer exactement ce SHA sous Windows x64, sans extrapoler les résultats macOS ;
3. `V0.11` — réconcilier les preuves et fermer la porte V0 ;
4. `V1.1–V1.2` — figer le contrat partagé Grid ↔ Canvas et ses identités ;
5. `V1.3–V1.6` — restaurer caméra/ancre et mesurer jusqu'à la première frame native correcte ;
6. `V1.7–V1.9` — fermer les transitions, le chrome minimal et le benchmark de 100 bascules.

V2 et V3 ne démarrent pas avant le contrat V1. Les fonctions Capture, cloud et IA produit restent gelées jusqu'à V5.

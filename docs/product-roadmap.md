# Infinite Viewer — roadmap produit vivante

> **Recentrage demandé le 8 septembre 2026 :** le
> [plan Photo, Grille et Moodboards](plans/2026-09-08-folder-viewer-plan.md) définit désormais l’ordre de travail de ce
> chantier : ouverture d’une photo et parcours de son dossier, fluidité, grille spatiale, puis documents moodboards.
> Les états et preuves ci-dessous restent historiques ; les nouveaux lots ne sont pas encore implémentés.

> Mise à jour : 30 août 2026
>
> Statut : source de vérité stratégique. La
> [roadmap de livraison Viewer détaillée](viewer-delivery-roadmap.md) affecte chaque lot à Luna, Terra ou Sol avec son
> niveau de raisonnement, sa charge, ses dépendances et sa preuve. La [roadmap d’exécution](execution-roadmap.md)
> conserve le registre technique et les preuves historiques.

## 1. Promesse centrale

> **Pan and zoom across an infinite canvas to see the whole board, or switch to a clean grid to browse fast.**

Infinite Viewer est d’abord un viewer local extrêmement rapide. Le produit doit permettre de parcourir la même
bibliothèque selon deux représentations complémentaires, sans import supplémentaire ni rupture de contexte :

- **Canvas** : espace libre, pan/zoom continu, placement persistant et vue d’ensemble du board ;
- **Grid** : grille dense, ordonnée, filtrable et pilotable au clavier pour parcourir vite.

La sélection, l’image active, la recherche, les filtres, les collections et les métadonnées appartiennent au catalogue,
pas au layout. Passer de Canvas à Grid ne recharge pas les fichiers, ne réindexe pas la bibliothèque et ne perd jamais
le contexte utilisateur.

Le renommage, la capture et l’assistance IA restent des extensions du flux. Ils ne doivent plus retarder la fermeture
du Viewer.

## 2. Principes non négociables

- **Image d’abord.** Quiet Gallery reste discret, dense et personnalisable jusqu’à une vue image seule.
- **Deux vues, un seul état.** Grid et Canvas partagent catalogue, sélection, Focus, filtres et ordre de navigation.
- **Infini ne signifie pas tout charger.** Le catalogue interroge les bornes spatiales ; seuls les éléments visibles et
  leur overscan résident dans la scène active.
- **Rust dans le chemin critique.** Caméra, pan/zoom, inertie, culling, picking, LOD, layout et animation ne migrent pas
  dans React.
- **IPC sémantique et borné.** Aucun pixel, aucune image base64, aucun board complet et aucun état caméra par frame ne
  traverse Tauri.
- **Originaux protégés.** Classement et transformations restent non destructifs. Toute mutation filesystem est
  prévisualisée, confirmée, journalisée et récupérable.
- **Local-first et privé par défaut.** Le Viewer, le catalogue, les boards et les retouches fonctionnent hors ligne.
- **Performances prouvées.** Chaque changement de viewport, catalogue spatial, cache, scheduler ou rendu conserve un
  rapport optimisé p50/p95/p99/max, durée, mémoire, machine et SHA.
- **Plateformes assumées.** Un succès macOS ne prouve pas Windows, et inversement.

## 3. État actuel

| Domaine       | Acquis dans le candidat courant                                                                                                | Frontière à fermer                                                                                                                               |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| Moteur Viewer | caméra, pan/zoom/inertie, culling, picking et layouts Grid/Canvas/Compare/Focus natifs Rust ; parcours 10k et résidence bornée | rejouer les preuves propres au même SHA macOS/Windows et fermer la récupération device/veille actuellement instable                              |
| Canvas        | pagination native bornée, positions libres persistantes et commit groupé disponible dans le working tree                       | remplacer l’ordre radial de catalogue par une vraie requête spatiale, puis ajouter Fit board, minimap, lasso et interactions de groupe complètes |
| Grid          | fenêtre virtuelle, navigation clavier, recherche, sélections et Focus global                                                   | rendre la bascule Grid ↔ Canvas mesurée, instantanée et sans perte de contexte sur un grand catalogue                                            |
| Média         | large couverture raster, AVIF/AV1, JPEG XL, JPEG 2000, PSD/PSB, SVG/SVGZ, RAW avec aperçu embarqué et HEIC natif macOS         | preuve HEIC/WIC Windows, corpus réels plus larges, RAW sans aperçu et formats explicitement non pris en charge                                   |
| Organisation  | collections, favoris, notes, labels, notes FTS, géométrie non destructive et renommage récupérable                             | ergonomie de board, historique utilisateur et validation physique des retouches sur les deux OS                                                  |
| Interface     | presets Minimal, Image seule et Complet, palettes macOS/Shadcn, thèmes, polices, tailles, raccourcis et contrôles masquables   | polissage final sur écrans réels, VoiceOver/Narrator/NVDA et densités extrêmes                                                                   |
| Distribution  | exécutable de développement et profils locaux                                                                                  | bundle, licence, signature, notarisation, installateur, migration et mise à jour                                                                 |
| Capture et IA | contrats exploratoires seulement                                                                                               | hors chemin critique du Viewer 1.0                                                                                                               |

Une fonction « présente en source » n’est pas terminée sans compilation et test sur sa plateforme. Le working tree
courant doit donc être stabilisé et rejoué avant que les éléments ci-dessus deviennent une nouvelle baseline.

## 4. Roadmap pour la suite — Viewer first

Les efforts IA et les charges d’ingénierie sont distincts. Sol pilote les invariants GPU, filesystem et OS ; Terra les
vertical slices Rust/IPC/catalogue ; Luna le chrome, les tests, les fixtures et la documentation. Le détail tâche par
tâche vit dans la [roadmap de livraison](viewer-delivery-roadmap.md).

| Ordre | Jalon                                 | IA pilote               | Effort IA de phase | Charge de phase         | Résultat utilisateur                                                               |
| ----: | ------------------------------------- | ----------------------- | ------------------ | ----------------------- | ---------------------------------------------------------------------------------- |
|     0 | **V0 — candidat propre**              | Sol, intégration Terra  | `xhigh`            | E3                      | le Viewer actuel devient reproductible au même SHA macOS/Windows                   |
|     1 | **V1 — contrat Grid ↔ Canvas**        | Terra, revue Sol        | `xhigh`            | E4                      | la bascule conserve état, caméra, ancre et première frame native correcte          |
|     2 | **V2 — Canvas réellement infini**     | Sol, intégration Terra  | `max`              | E5                      | tout le board est représenté avec index spatial, overview, Fit et résidence bornée |
|     3 | **V3 — Grid réellement rapide**       | Terra + Luna, revue Sol | `high`             | E3–E4                   | la même bibliothèque se parcourt, se trie et se sélectionne sans limite de page    |
|     4 | **V4 — hardening et LOD à l’échelle** | Sol                     | `max`              | E5                      | 50k/100k, matériel réel, LOD, mémoire et entrée OS→frame sont prouvés              |
|     5 | **V5 — fermeture du Viewer 0.1**      | Terra, revue Sol        | `xhigh`            | E4                      | le parcours whole-board complet fonctionne après installation et redémarrage       |
|     6 | **V6 — Viewer 1.0 distribuable**      | Sol + humain            | `max`              | E5 + décisions externes | bundles signés, mise à jour, rollback et accessibilité sont validés                |

### V0 — candidat propre

Ce jalon est le seul travail immédiat avant de figer le contrat Grid ↔ Canvas :

1. inventorier et découper les changements actuellement non commités sans perdre les travaux Windows ;
2. fermer le scénario natif device-loss → reprise qui reste rouge ;
3. produire une preuve optimisée propre au SHA courant ;
4. rejouer le même SHA sur Windows, notamment HEIC/WIC, WebView2 et rendu Vulkan ;
5. conserver tout rouge et tout rapport historique — aucun retry ne transforme une instabilité en succès.

### V1 — contrat Grid ↔ Canvas

Grid n’est pas un second catalogue et Canvas n’est pas un mode d’import. La bascule change uniquement la projection
native :

- le root, la requête, les filtres, la sélection et l’image active sont communs ;
- Canvas conserve une caméra par bibliothèque/board et Grid son ancre de ligne, y compris après redémarrage ;
- Grid → Canvas centre l’actif seulement lors de la première entrée, puis restaure la caméra connue ;
- Canvas → Grid révèle l’actif sans perdre la position précédente de la Grid ;
- Focus revient au layout d’origine avec la même position logique ;
- aucune bascule ne déclenche de scan ni ne recrée une preview déjà valide ;
- le benchmark commence à l’entrée réelle et se termine à la première frame native correcte — un attribut DOM ne
  constitue pas une preuve de rendu.

### V2 — Canvas réellement infini

Le Canvas courant sait déplacer et persister des images, mais son chargement profond reste dérivé d’un ordre radial.
Pour devenir réellement infini du point de vue utilisateur, il faut :

- stocker les rectangles de nœuds et leurs révisions dans un index spatial transactionnel ;
- matérialiser ou rendre interrogeables les positions par défaut des images jamais déplacées ;
- interroger le catalogue par rectangle monde, niveau de détail, board et racine ;
- retourner seulement les deltas entrés/sortis de la fenêtre active ;
- calculer les bornes globales du board sans charger tous les nœuds ;
- représenter tous les nœuds au zoom minimum par un LOD overview borné, tout en gardant au plus 1 024 assets détaillés
  dans la fenêtre active ;
- ajouter Fit board, Fit selection, zoom au curseur, lasso et déplacement groupé avec un seul commit en fin de geste ;
- mettre à jour l’index, les instances et les sous-plages GPU incrémentalement plutôt que reconstruire toute la scène à
  chaque mouvement ;
- conserver les coordonnées catalogue en `f64` et rendre relativement à une origine caméra/rebasée afin que picking et
  affichage restent précis aux grandes distances ;
- réconcilier déplacement, suppression, renommage et fichier manquant sans casser l’identité du nœud.

**Critère perceptible :** après un Fit board, l’utilisateur voit la composition entière ; il peut zoomer vers n’importe
quelle zone et obtenir les bonnes images, pas une tranche voisine dans un ordre artificiel.

### V3 — Grid réellement rapide

La Grid projette le même ensemble filtré dans un ordre déterministe. Elle reste entièrement native côté layout/rendu,
offre plusieurs densités de vignettes, révèle l’actif et permet navigation, plages et Select all au-delà de la seule
page chargée. Elle n’utilise aucune image DOM et ne doit pas attendre la fin d’un scan pour devenir utile.

### V4 — hardening et qualité d’image

Le mouvement gagne toujours sur la netteté instantanée : pendant un geste rapide, une LOD basse valide est préférable
à un blocage. À la fin du geste, la meilleure LOD disponible remplace progressivement l’aperçu sans flash ni texture
périmée. Le plein format n’entre jamais dans l’atlas global lorsqu’un tuilage borné suffit. La minimap reste optionnelle
et arrive après Fit board, l’index spatial et le LOD overview. Le soak final utilise au moins 2 000 éléments visibles
texturés, oscille entre les zooms extrêmes et mesure l’entrée OS jusqu’à la frame présentée sur macOS comme sur Windows.

## 5. Budgets de référence

Les budgets existants ne sont pas desserrés par cette roadmap. Tout nouveau scénario doit être ajouté à côté des
rapports historiques, rouges compris. Les chiffres ci-dessous sont des SLO produit ; les garde-fous workstation plus
larges restent visibles tant qu’ils ne mesurent pas encore l’entrée OS jusqu’au rendu présenté.

| Mesure                                                     |                                                 Cible produit |
| ---------------------------------------------------------- | ------------------------------------------------------------: |
| Frame time p50 / p95 / p99                                 |                                  ≤ 5 ms / ≤ 8,33 ms / ≤ 12 ms |
| Input réel → frame présentée                               |                            < 16 ms à 120 Hz ; < 24 ms à 60 Hz |
| Pan/zoom continu                                           | 120 Hz sur écran compatible ; aucune chute répétée sous 90 Hz |
| Placeholder après ouverture                                |                                                      < 100 ms |
| Première Grid d’une bibliothèque indexée de 1 000 éléments |                                                      < 500 ms |
| Bascule chaude Grid ↔ Canvas, corpus 10k                   |                      p95 ≤ 150 ms, p99 ≤ 200 ms, max ≤ 250 ms |
| LOD exacte après fin du geste                              |                                              médiane < 150 ms |
| Requête spatiale moteur, scène 50k                         |                             p95 ≤ 2 ms dans le smoke optimisé |
| Requête catalogue board 50k                                |                        p95 ≤ 10 ms et résultat détaillé borné |
| Fit board chaud                                            |          p95 ≤ 250 ms à 10k ; cible provisoire ≤ 500 ms à 50k |
| Recherche FTS, catalogue 100k                              |                                < 100 ms sur requêtes usuelles |
| Résidence détaillée                                        |     ≤ 1 024 assets, ≤ 24 jobs, ≤ 2 uploads et 8 MiB par frame |
| Soak pan/zoom 60 s                                         |                      working set ≤ 1 GiB, croissance ≤ 64 MiB |
| Mémoire GPU dédiée                                         |                            pic ≤ 640 MiB, croissance ≤ 32 MiB |
| Renderer au repos                                          |                                     zéro frame supplémentaire |

Les rapports incluent p50, p95, p99, maximum, nombre d’échantillons, durée, SHA, état propre/sale, OS, GPU, fréquence
et échelle d’écran. Les machines plus lentes peuvent produire une observation distincte, jamais un budget silencieusement
relâché.

## 6. Définition de « Viewer terminé »

Le Viewer peut être déclaré terminé seulement si les affirmations suivantes sont toutes vraies :

1. un dossier réel s’ouvre et devient navigable progressivement sans attendre la fin du scan ;
2. Canvas permet de cadrer tout le board, puis de pan/zoom vers n’importe quelle zone avec une résidence bornée ;
3. Grid parcourt rapidement le même contenu et la bascule conserve exactement le contexte ;
4. Focus, Compare, sélection, collections, favoris, notes et retouches survivent au redémarrage ;
5. les fichiers pris en charge passent un corpus réel et les fichiers non pris en charge échouent proprement ;
6. l’interface peut afficher le strict minimum sans rendre les réglages inaccessibles ;
7. les gates propres et physiques passent au même SHA sur macOS et Windows ;
8. une version installable, migrable et désinstallable ne perd ni catalogue ni original.

## 7. Après le Viewer 1.0

Ces programmes restent documentés, mais sortent du chemin critique :

- **Renommage assisté** : terminer l’historique et les diagnostics, puis ajouter OCR/Magika et suggestions locales ;
- **IA optionnelle** : classification, recherche sémantique et propositions de noms, jamais appliquées sans aperçu et
  confirmation ; backend distant uniquement après consentement explicite ;
- **Similarité visuelle locale** : Vision (macOS) pour les variantes proches, heure et couleurs pour les séries, d’après
  le banc S0 ; V-JEPA est abandonné. Voir le jalon S de la [roadmap v2](plans/2026-10-27-v2-roadmap.md) ;
- **Capture native** : helper séparé ScreenCaptureKit/WGC, capture écran/fenêtre/région, clipboard et annotation ;
- **Flux unifié** : inbox de captures, export et livraison distante derrière des adaptateurs bornés ;
- **Canvas avancé** : stacks, groupes, duplication, rotation de nœud et composition, après preuve du socle spatial.

## 8. Priorité courante

```text
Maintenant  V0 — candidat propre et même SHA macOS/Windows
Ensuite     V1 — contrat réversible Canvas ↔ Grid
Puis        V2 — Canvas spatial, LOD overview et Fit board
En parallèle V3 — Grid réellement rapide
Après       V4–V5 — matériel réel, stress et fermeture Viewer 0.1
Enfin       V6 — distribution Viewer 1.0
Hors chemin critique jusqu’à V6 : Capture et IA
```

## 9. Règles de décision

- Une optimisation sans rapport reproductible ne modifie pas un budget.
- Une fonctionnalité Canvas qui exige le board complet dans React ou à travers IPC est refusée.
- Une action qui casse la continuité Canvas ↔ Grid est un bug de modèle, pas un détail d’interface.
- Toute modification de fenêtre, WebView, IPC, worker, viewport ou permission exige une preuve E2E native.
- Toute mutation de catalogue ou filesystem exige un test de reprise au plus bas niveau utile.
- Une fonction secondaire peut être masquée ou repoussée ; la fluidité du Viewer ne peut pas l’être.

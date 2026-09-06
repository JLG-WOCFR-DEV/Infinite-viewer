# Atlas — analyse des comportements d’affichage

6 septembre 2026 · Rapport préalable à l’implémentation · Infinite Viewer, sources examinées à `b43b8ca`.

J’ai traité la demande précédente principalement comme une simplification du thème. Le besoin porte aussi sur
le modèle d’interaction : une grille de consultation familière, utilisable au clavier, et un canvas organisé
qui laisse respirer les images. Les tests du lot U1 valident son implémentation ; ils ne démontrent pas que
ces comportements correspondent à la référence. Cette analyse corrige le cadre du prochain travail.

## Sources et niveau de preuve

| Référence | Fichier fourni                     | Durée   | Apport                                                                                                          |
| --------- | ---------------------------------- | ------- | --------------------------------------------------------------------------------------------------------------- |
| A         | `ssstwitter.com_1788688697363.mp4` | 57,02 s | Grid, taille des vignettes, aperçu, 100 %, Canvas, sélection, réorganisation, Infinity, fonds et barre latérale |
| B         | `2h2ckIiSb9muXQU-.mp4`             | 12,75 s | Bibliothèque de fonds d’écran, aperçu, menu contextuel et action macOS depuis l’aperçu ou la grille             |

Les deux fichiers sont sans piste audio. Analyse de toute leur durée par prélèvements à une seconde,
complétés par des prélèvements à 250 ms sur A de 0 à 42 s et sur tout B : 290 captures au total, dont des
instants répétés entre les deux passes. Les planches chronologiques et les captures examinées sont conservées
dans `artifacts/reference-analysis/atlas-behaviors-2026-09-06/`.

**Observé** signifie visible dans ces extraits. **Demandé** désigne les exigences explicites de Jérôme.
**Proposé** désigne le contrat recommandé pour Infinite Viewer. Une vidéo ne révèle pas les touches physiques,
le nombre exact de clics, l’algorithme de placement, la persistance après redémarrage ni les performances
de l’application. La cadence de l’encodage vidéo n’est pas une mesure de fluidité du moteur.

## 1. Parcours observé, dans l’ordre

| Étape | Passage             | Comportement et état observable                                                                                                                                            |
| ----- | ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1     | A 00:00–00:02       | Changement important de taille des vignettes ; les rangées se recomposent. État final ordonné, images séparées. Des croisements existent pendant la transition.            |
| 2     | A 00:02–00:09       | Sélections et ouvertures/fermetures rapides de plusieurs images ; retour à leur emplacement dans la grille. Navigation visuellement continue.                              |
| 3     | A 00:09–00:15,50    | Aperçu ajusté, passage annoncé « 100% size », exploration du détail puis retour à l’aperçu et à la grille. Trois états distincts sont lisibles.                            |
| 4     | A 00:15,75–00:18,75 | Passage en Canvas, rectangle de sélection puis déplacement de plusieurs images vers un amas séparé ; les images restantes se réorganisent.                                 |
| 5     | A 00:19–00:21       | Nouvelle sélection multiple et extraction ; réorganisation animée, puis composition espacée. Le chevauchement de la transition n’est pas l’état final.                     |
| 6     | A 00:21,25–00:24,75 | Ouverture d’une image depuis le Canvas, retour dans son voisinage agrandi et déplacement bidimensionnel de la vue.                                                         |
| 7     | A 00:25–00:27,75    | Une image est déplacée vers un autre ensemble. Recouvrement visible pendant le glisser ; insertion finale avec des espaces au-dessus et au-dessous.                        |
| 8     | A 00:28–00:41,50    | Infinity : mosaïque parcourue dans les deux axes, avec les mêmes allers-retours vers l’aperçu et le 100 %. Son caractère réellement infini n’est pas prouvé par l’extrait. |
| 9     | A 00:41,75–00:52    | Retour à Grid et changement de fond via un menu contextuel. Six choix nommés ; composition des images conservée lors des changements de fond.                              |
| 10    | A 00:52–00:57       | Barre latérale masquée ; la grille occupe la largeur libérée et recompose ses rangées. Le réglage de taille reste affiché à ×0,8.                                          |
| 11    | B 00:00–00:05,50    | Vignette → aperçu → menu contextuel → fond d’écran macOS modifié → retour à la bibliothèque. Parcours direct, sans panneau de réglages intermédiaire.                      |
| 12    | B 00:05,50–00:12,75 | Défilement puis répétition de l’action depuis des vignettes. La grille et sa position restent disponibles après chaque action.                                             |

## 2. Grid : une bibliothèque à parcourir

![A 00:04 — rangées justifiées, proportions conservées et sélection visible](/Volumes/Dev/Code/Image-viewer/artifacts/reference-analysis/atlas-behaviors-2026-09-06/video-a/frame-004.000.jpg)

### Ce que montre la référence

- **Des rangées justifiées** : les images d’une rangée partagent une hauteur, leurs largeurs suivent leurs
  proportions, et les rangées remplissent la largeur disponible. Leur nombre d’images varie.
- Les portraits restent étroits et les panoramas larges. Les contenus examinés ne sont pas forcés dans un
  recadrage carré. La hauteur peut changer d’une rangée à l’autre pour ajuster la composition.
- Le réglage de taille change la densité et la répartition en rangées. Ce n’est pas seulement une caméra qui
  éloigne un tableau inchangé : à petite taille, davantage d’images deviennent consultables dans la largeur.
- La suppression de la barre latérale redistribue aussi les rangées, à réglage de taille identique.
- Le déplacement de consultation est vertical dans les passages Grid montrés. Les vignettes entrent et
  sortent par les bords de la zone de contenu ; la navigation latérale et les commandes restent disponibles.
- Une bordure marque l’image sélectionnée. Le rapport retient ce comportement ; le bleu d’Atlas n’impose pas
  de remplacer le jaune d’état choisi pour Infinite Viewer.
- Les vignettes sont peu entourées de chrome : pas de carte épaisse ni de bloc de métadonnées permanent.
  Le titre du fichier et ses dimensions sont révélés dans l’aperçu.

### Contrat proposé pour Infinite Viewer

La grille représente une liste ordonnée de résultats, avec une position de défilement, une image active et
une sélection. Sa taille de vignette est un réglage de densité. Au premier affichage, elle présente des images
lisibles dans la largeur utile, sans demander à l’utilisateur de retrouver un petit ensemble au milieu du vide.

Un changement de densité, de largeur ou de panneau doit conserver l’image active et une ancre de défilement.
Ouvrir puis fermer une image doit ramener au contexte de consultation, avec l’élément retrouvé et sélectionné.
La grille doit pouvoir se parcourir entièrement au clavier, y compris au-delà des éléments déjà chargés.

## 3. Clavier : comportement demandé, raccourcis à spécifier

L’utilisation du clavier est une exigence explicite. Les vidéos ne montrent pas de visualiseur de touches :
il serait incorrect de présenter la table suivante comme la liste des raccourcis d’Atlas.

| Entrée                     | Contrat proposé                                                                                                                            |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| Clic                       | Rend la vignette active et la sélectionne ; l’ouverture ne doit pas être un effet du simple passage du pointeur.                           |
| Gauche / Droite            | Élément précédent / suivant dans l’ordre de lecture ; franchissement des rangées déterministe.                                             |
| Haut / Bas                 | Rangée précédente / suivante, en conservant autant que possible l’axe horizontal de départ.                                                |
| Maj + flèches              | Étend une plage depuis une ancre stable, selon l’ordre du catalogue.                                                                       |
| Cmd + clic                 | Ajoute ou retire un élément de la sélection sans perdre les autres.                                                                        |
| Cmd + A                    | Sélectionne les résultats du contexte courant, au-delà de la page chargée.                                                                 |
| Page précédente / suivante | Déplace la consultation d’environ une hauteur de vue et conserve un actif cohérent. Prévoir les combinaisons Fn sur les claviers compacts. |
| Début / Fin                | Accès explicite aux limites du résultat ; les combinaisons macOS doivent être documentées sans entrer en conflit avec l’édition de texte.  |
| Espace                     | Ouvre/ferme un aperçu rapide de l’actif. Comportement proposé à distinguer de l’ouverture persistante.                                     |
| Entrée ou double-clic      | Ouvre la vue de consultation de l’image. Proposition à harmoniser avec les éventuelles commandes de renommage.                             |
| Échap                      | Ferme d’abord le menu ou l’aperçu au premier plan, puis rend le focus à son origine. N’efface pas simultanément la sélection sous-jacente. |

**Subtilité décisive :** dans une grille justifiée, Haut/Bas ne peuvent pas être un simple décalage de
« nombre de colonnes ». Ce nombre varie selon les rangées. La destination doit être déterminée dans la rangée
voisine par sa position visuelle, en gardant une abscisse d’intention pour éviter une dérive en zigzag.

La navigation doit révéler l’actif avec le défilement minimal nécessaire. Une touche maintenue doit rester
prévisible pendant le chargement de nouvelles pages. La sélection, l’image active et le focus clavier sont
trois états liés mais distincts. Les champs de recherche, les menus et l’édition de texte conservent leurs
propres touches ; le viewport ne doit pas les intercepter.

## 4. Canvas : placer librement tout en gardant une composition lisible

![A 00:17,25 — sélection multiple et amas distincts dans le canvas](/Volumes/Dev/Code/Image-viewer/artifacts/reference-analysis/atlas-behaviors-2026-09-06/video-a-canvas/frame-017.250.jpg)

### La marge de sécurité est une règle de placement

Oui : **les compositions stabilisées montrées conservent un espace positif entre les images**. À A 00:26,50,
l’image déplacée occupe une rangée entre deux autres rangées ; elle n’est pas simplement déposée sur le dessus
d’une autre image. Les espaces continuent d’exister horizontalement et verticalement.

![A 00:26,50 — insertion stabilisée avec espace au-dessus, au-dessous et entre voisins](/Volumes/Dev/Code/Image-viewer/artifacts/reference-analysis/atlas-behaviors-2026-09-06/video-a-canvas/frame-026.500.jpg)

Autour de cette image, les intervalles visibles sont de l’ordre de 25–35 pixels dans cette capture encodée
à 1148 × 720. C’est un repère visuel approximatif, pas une valeur CSS ni une mesure de points macOS.
Dans la vue éloignée de A 00:17,25, les intervalles sont plus petits à l’écran. On ne doit donc pas déduire
une marge fixe en pixels d’écran à tous les niveaux de zoom.

### Les autres subtilités observées

- Plusieurs amas peuvent être séparés par de grands espaces. Le canvas permet de composer un ensemble et
  d’en isoler d’autres, en conservant une vue d’ensemble.
- Le rectangle de sélection est visible à A 00:16,75–00:17 et A 00:19,25. Les éléments concernés reçoivent
  un contour. On peut manipuler plusieurs images ensemble.
- Après extraction, les images restantes se rapprochent et retrouvent une disposition organisée. L’espace
  laissé par le déplacement ne reste pas nécessairement un trou aux coordonnées d’origine.
- L’insertion d’une image dans un voisinage déclenche une réorganisation. Le placement est donc assisté ;
  la position du pointeur seule ne décrit pas tout le résultat.
- Le déplacement de la vue conserve la géométrie relative hors réorganisation. Il faut distinguer déplacer
  la caméra, déplacer une sélection et modifier la composition.
- Ouvrir une image depuis un amas puis revenir conserve un contexte spatial. Dans le passage 00:21–00:23,
  le retour présente le voisinage agrandi ; l’extrait ne prouve pas une restauration exacte de la caméra
  éloignée utilisée auparavant.
- Le nombre affiché reste à 55 pendant ces manipulations : l’effet montré est un changement de disposition,
  sans création ou suppression visible d’images.

### Ne pas confondre état final et manipulation

À A 00:25,50–00:26,00, l’image en cours de glisser recouvre temporairement ses voisines. À 00:20,00, des images
se croisent aussi pendant une réorganisation. Ces passages existent dans la référence ; promettre qu’aucun
pixel ne se superpose à aucune frame serait une autre exigence.

Le contrat proposé est : **le glisser exprime une intention de placement ; le résultat déposé et stabilisé
respecte la marge de sécurité**. Un aperçu transitoire au premier plan peut suivre le pointeur, mais ne doit
pas devenir un chevauchement persistant. La vidéo ne permet pas de savoir si Atlas utilise des forces,
un algorithme de rangement, des groupes internes ou une autre méthode.

### Règles à rendre testables

1. Chaque image possède un rectangle réel de placement, incluant sa taille et son orientation affichées.
2. Une marge logique `g > 0` sépare les rectangles des images voisines après stabilisation. Tester les
   rectangles agrandis de `g/2` sur chaque bord permet de vérifier cette contrainte pour les paires concernées.
3. Les rapports portrait, paysage et panorama comptent dans le placement ; espacer seulement les centres
   ne protège pas contre le chevauchement des grandes images.
4. Les déplacements multiples conservent les identités et la sélection ; leur disposition interne peut
   être organisée. La référence ne suffit pas à imposer une conservation rigide de toutes leurs distances.
5. Un dépôt trop proche d’un voisin trouve une place valide ou annonce un refus clair ; il ne laisse pas
   discrètement un empilement. Le déplacement automatique des voisins doit rester compréhensible et borné.
6. La réorganisation se stabilise sans oscillation et reste annulable en une action, avec toutes les images
   qu’elle a déplacées. Undo est une exigence proposée ; son exécution n’est pas démontrée ici.
7. Un zoom ou un déplacement de caméra, sans édition du contenu, ne relance pas un rangement global.
8. La règle doit tenir à l’import, après déplacement, restauration et modification des dimensions utiles.

La valeur de `g` et la stratégie exacte d’insertion restent à régler sur un petit scénario visuel. Une
marge exprimée dans le repère du canvas, projetée par le zoom, est une base cohérente avec les vues observées.

## 5. Aperçu, image ajustée et inspection à 100 %

![A 00:10 — image entière ajustée à la zone disponible](/Volumes/Dev/Code/Image-viewer/artifacts/reference-analysis/atlas-behaviors-2026-09-06/video-a/frame-010.000.jpg)

L’image active se transforme visuellement depuis sa vignette vers la zone de consultation. Les autres
images s’atténuent pendant la transition, puis laissent place à l’aperçu. Au retour, le mouvement indique
l’endroit où retrouver l’image. Ce lien visuel est montré dans Grid, Canvas et Infinity.

L’aperçu ajusté affiche l’image entière en respectant son ratio et en laissant une marge autour. L’inspection
« 100% size » est un autre état : la zone de détail occupe la fenêtre, le chrome se retire et le déplacement
explore une portion du fichier. Dans A 00:10–00:12, l’affichage du détail se déplace dans plusieurs directions.
Les boutons de fenêtre restent visibles : cela ne prouve pas l’entrée dans un Space plein écran macOS.

Le passage à 100 % ne doit pas être confondu avec la taille des vignettes de Grid ni avec le zoom du Canvas.
Pour notre app, il faut nommer et stocker séparément ces trois intentions. La fidélité réelle pixel source /
pixel écran devra être vérifiée sur Retina ; un badge dans une vidéo n’en est pas une preuve technique.

Le déclencheur exact des aperçus rapides reste indéterminé. La vidéo montre des ouvertures et des fermetures,
mais ne justifie pas d’implémenter un agrandissement automatique au simple survol. Préserver une sélection
stable pendant le déplacement du pointeur reste la proposition la plus sûre pour un viewer au clavier.

## 6. Infinity est une troisième vue distincte dans Atlas

![A 00:31 — mosaïque Infinity parcourue dans les deux axes](/Volumes/Dev/Code/Image-viewer/artifacts/reference-analysis/atlas-behaviors-2026-09-06/video-a/frame-031.000.jpg)

Le sélecteur porte bien trois noms : **Grid, Canvas, Infinity**. Infinity montre une mosaïque dense et
régulière que l’on déplace dans les deux axes. Les images restent séparées, tandis que le contenu peut passer
sous le chrome. Les aperçus et l’inspection à 100 % y restent accessibles.

Ce comportement ne doit pas être attribué automatiquement au Canvas éditable. La vidéo ne démontre ni une
répétition cyclique du catalogue ni l’absence mathématique de limites ; des images similaires existent déjà
dans la bibliothèque. Ajouter une troisième vue à Infinite Viewer serait une décision de périmètre distincte,
pas un prérequis pour corriger Grid et Canvas.

## 7. Détails du chrome et du second extrait

Le bas de la fenêtre regroupe un sélecteur de vue stable et des commandes contextuelles. Les contrôles restent
accessibles pendant la consultation ; leur contenu change selon le mode ou la sélection. Le titre de la
collection et son nombre d’images restent discrets en haut. La vidéo montre la fonction de certains contrôles,
mais pas celle de toutes les icônes : aucune action cachée n’est déduite de leur seule forme.

À A 00:43, le menu de fond propose White, Light Grey, Grey, Dark Grey, Super Dark et Black. Ce choix concerne
le support visuel des images et doit être distingué du modèle de disposition. Le chrome adapte son contraste.
À A 00:53, masquer la barre latérale libère réellement la largeur pour la grille. La présence de transparence
dans Atlas est une observation ; elle ne remplace pas la direction Quiet Gallery déjà choisie pour notre app.

![B 00:02 — actions du fichier depuis l’aperçu](/Volumes/Dev/Code/Image-viewer/artifacts/reference-analysis/atlas-behaviors-2026-09-06/video-b-detail/frame-002.000.jpg)

Le second extrait apporte surtout le **parcours d’action depuis l’image** :

- Le menu contextuel propose Open, Open With, Copy, Show in Finder, Set as Desktop Wallpaper, Like,
  Move to, Add to et Remove.
- L’action de fond d’écran est montrée depuis l’aperçu à B 00:01,50–00:02,50 et 00:04,25–00:05.
- La même action est accessible directement depuis une vignette à B 00:07,25–00:08,25, puis répétée plus bas.
- La modification du bureau est visible derrière l’app. L’utilisateur reste dans sa bibliothèque ou son
  aperçu, sans détour imposé vers un inspecteur ou une page de préférences.
- Après retour à la grille, la consultation reprend près de l’image utilisée. Le défilement continue.

Ce parcours justifie une surface d’actions cohérente entre vignette et aperçu. Il ne vaut pas demande d’ajouter
immédiatement toutes ces fonctions, notamment la modification du fond d’écran. Les variations de cadrage de
l’extrait B peuvent provenir du montage ; elles ne prouvent pas une règle automatique de taille de fenêtre.

## 8. Écarts confirmés dans Infinite Viewer

Cette comparaison est une lecture des sources du dépôt, pas une nouvelle session de tests de l’app.

| Sujet                       | Source examinée                                                             | Écart concret                                                                                                                                                      |
| --------------------------- | --------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Géométrie Grid              | `crates/renderer-wgpu/src/lib.rs:1074` et constante `GRID_COLUMNS` ligne 28 | 12 colonnes fixes, cellules de 184 × 196 unités et images contenues dans 160 × 164. Cela n’exprime pas les rangées justifiées et adaptatives de la vidéo.          |
| Flèches                     | `apps/desktop/src/hooks/use-application-shortcuts.ts:300`                   | Gauche et Haut envoient tous deux `-1` ; Droite et Bas `+1`. Le déplacement vertical visuel est absent de cette branche.                                           |
| Placement Canvas initial    | `crates/renderer-wgpu/src/lib.rs:1096`                                      | Position radiale à angle d’or, largeur dépendant d’une graine, hauteur liée au ratio. Aucune vérification de marge entre rectangles dans ce calcul.                |
| Position Canvas enregistrée | `crates/renderer-wgpu/src/lib.rs:933`                                       | Le rectangle enregistré est repris directement. Cela ne crée pas une garantie de non-chevauchement.                                                                |
| Déplacement Canvas          | `apps/desktop/src-tauri/src/viewport_host.rs:83`, puis `:972`               | Translation des rectangles par le delta du pointeur, puis enregistrement à PointerUp. Pas de résolution des collisions ni de rangement des voisins dans ce chemin. |
| Portée de U1                | `docs/macos-theme-u1.md`                                                    | Typographie, chrome, menus et composition Metal ont été traités. Ce lot ne remplace pas le contrat fonctionnel décrit ici.                                         |

Les bases de sélection, d’aperçu et de rendu existent ; il faut les reprendre à partir du comportement cible.
Le placement, la caméra, le picking, le culling et les animations du viewport doivent rester dans le moteur.
Le chrome React peut exposer les commandes et la sémantique accessible, sans recevoir une caméra à chaque frame.

## 9. Scénarios d’acceptation du prochain lot

| Scénario                                                      | Résultat attendu                                                                                      |
| ------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| Grille mêlant portraits, paysages et panoramas                | Ratios conservés, rangées lisibles, marges régulières, aucune image masquée par une autre à l’arrêt.  |
| Changer la densité, redimensionner, masquer la barre latérale | Recomposition dans la largeur utile ; actif et ancre conservés.                                       |
| Haut/Bas entre rangées de longueurs différentes               | Destination dans la rangée voisine, proche de l’axe d’intention, sans déplacement latéral arbitraire. |
| Navigation maintenue au-delà de la page chargée               | Aucun saut, perte de sélection ou résultat périmé ; actif visible.                                    |
| Maj + flèches, Cmd + clic et Cmd + A                          | Plages et ensemble global cohérents avec le résultat filtré.                                          |
| Grille → aperçu → 100 % → aperçu → grille                     | Bonne image, distinction des zooms, retour de focus et contexte de consultation conservé.             |
| Rectangle de sélection puis déplacement multiple en Canvas    | Bons éléments manipulés ; recomposition compréhensible ; marge respectée après stabilisation.         |
| Déposer une image sur un voisin ou dans un espace insuffisant | Placement final valide ou refus explicite ; aucun empilement silencieux.                              |
| Ajouter un panorama ou un portrait très allongé               | Contrainte évaluée sur les dimensions réelles, pas seulement sur les centres.                         |
| Annuler puis rétablir une réorganisation                      | Toutes les positions affectées et la sélection sont restaurées de façon déterministe.                 |
| Pan/zoom sans édition, puis aller-retour entre vues           | Aucun rangement intempestif ; les états propres à chaque vue ne s’écrasent pas.                       |
| Menu contextuel ou recherche ouverts pendant la navigation    | Les touches restent dans le bon contexte ; fermeture et retour de focus prévisibles.                  |

Les vérifications clavier et VoiceOver doivent être faites sur l’implémentation. Les vidéos ne permettent
pas d’évaluer la sémantique accessible, les annonces, la réduction des animations ou les cas d’erreur.

## 10. Ordre recommandé

1. **Figer le contrat de consultation** : grille justifiée, densité, défilement, actif, sélection, aperçu et
   séparation des trois intentions de zoom. Transformer les scénarios ci-dessus en critères de sortie.
2. **Livrer la grille et le clavier ensemble** : la géométrie des rangées détermine la navigation verticale.
3. **Livrer le Canvas assisté** : placement avec marge, sélection multiple, insertion/extraction et annulation
   de toutes les positions modifiées. Régler la marge et la stabilité sur le scénario A 00:25–00:27.
4. **Polir les transitions et les actions contextuelles** après validation des états et du placement.

Infinity et les fonctions macOS supplémentaires restent des sujets distincts. La prochaine implémentation
doit être évaluée sur la consultation et l’organisation des images décrites ici, au-delà de leur habillage.

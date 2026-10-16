# Améliorations Photo et inspection du viewer

L’accord du 5 octobre porte sur les six pistes proposées après la comparaison avec
[Zeiger](https://zeigerviewer.com/). L’objectif est de les réaliser dans la direction
Quiet Gallery existante, puis de vérifier les parcours réels. L’intégration Apple Photos
reste une étape ultérieure.

## Résultats attendus

- [x] Photo cohérent : Ajuster, Remplir et 100 %, navigation qui conserve Remplir, commandes
      discrètes accessibles au clavier, retour fiable depuis Image seule.
- [x] Inspection : grille de pixels optionnelle au fort zoom, pipette HEX et RGB, distinction
      explicite entre pixels source et aperçu réduit.
- [x] Raccourcis : recherche par action, aide contextuelle, profils personnalisables et
      infobulles qui reflètent les touches choisies, conventions AZERTY et QWERTY vérifiées.
- [x] Actions fichier : copier l’image, son nom ou le fichier depuis un menu contextuel
      compact, en conservant les actions existantes de révélation et d’ouverture.
- [x] Images animées : GIF, APNG et WebP avec lecture, pause, sélection de frame et vitesse.
- [x] Export non destructif : enregistrer une copie après recadrage ou rotation et disposer
      de réglages de couleur avec un export fidèle à l’aperçu.

## Architecture et validation

La caméra, le picking, le choix des LOD et l’animation restent natifs. Les décodages et
exports passent par le worker séparé. Les commandes Tauri renvoient des métadonnées et
des références, jamais des pixels ou du base64. Les préférences et contrôles de chrome
restent dans React et Zustand, avec Base UI et StyleX.

Chaque étape doit comporter des tests au niveau utile, puis des parcours navigateur et
macOS. La vérification native Windows doit être indiquée explicitement si aucun hôte
Windows n’est disponible. Les changements de rendu, viewport, cache ou scheduler exigent
des rapports JSON optimisés avec quantiles, maximum, nombre de mesures, durée, SHA Git
et identité de machine. Aucun budget de performance ne doit être assoupli.

## État au 5 octobre

Les trois premiers axes sont implémentés et vérifiés en navigateur et sur macOS :
Remplir natif et conservé à la navigation, Image seule réversible, 28 raccourcis
personnalisables, recherche par action et touche, aide adaptée au mode, grille à partir
de huit pixels écran par texel affiché et pipette HEX/RGB avec transparence et précision
source/aperçu. Le déplacement conserve l’image active ; les éditeurs gardent leurs touches.
La pipette conserve son curseur et réserve le clic principal à la lecture, avec déplacement
au bouton central. Les tests de coordonnées couvrent recadrage et quatre rotations.

Les six axes sont implémentés et vérifiés : les animations et l’export avec couleur
complètent les quatre premiers. Les preuves finales sont dans
`artifacts/zeiger-comparison/verification-playback-edit-stage.json`. La validation native
Windows reste indisponible sur cet hôte macOS.

Les contrôles finaux passent : oxlint, oxfmt des fichiers concernés, TypeScript desktop
et E2E, 499 tests desktop, 52 contrats, 7 composants UI et 44 tests de support E2E
(602 au total), workspace Rust et doctests, Clippy avec avertissements interdits,
sept parcours Photo navigateur et trois parcours Photo natifs macOS. React Doctor 0.9.13 a été exécuté sur toute l’application : 81/100,
25 avertissements de complexité, maintenance et performance restent à traiter.

La vérification a utilisé une copie temporaire des sources et dépendances, car certains
processus bloquaient sur des lectures du volume original ou du cache npm. Les sommes
SHA-256 des fichiers concernés ont été comparées au worktree ; le binaire natif a été
recompilé après les corrections. Les preuves figurent dans
`artifacts/zeiger-comparison/verification-photo-stage.json` et les rapports JUnit voisins.

## Mesures d’inspection

Les rapports optimisés `benchmark-inspection-before.json` et
`benchmark-inspection-after.json` mesurent un rendu GPU sans fenêtre : encodage,
soumission et attente de fin GPU, avec une texture synthétique de 64×64 texels dans un
viewport de 1024×1024 pixels. Ils excluent la présentation OS et l’IPC. Chaque scénario
compte au moins 625 mesures et une seconde, après 32 échauffements, et conserve p50,
p95, p99, maximum, SHA et machine. La provenance et le runner sont joints.

Sans grille, p95 passe de 1,649 ms à 1,694 ms (+2,7 %). Avec grille, p95 est de 1,721 ms ;
la lecture d’un texel atteint p95 1,648 ms et maximum 9,757 ms. Ces mesures courtes
restent comparatives ; aucun budget existant n’a été assoupli. Les rapports antérieurs
sur Remplir et le replay CPU sont conservés séparément.

Les autres modifications présentes avant cette demande sont conservées. Les captures
`04-shortcut-search-dark.png` et `05-shortcut-search-light.png` montrent la recherche.

## Étape fichier

Le menu Photo s’ouvre au clic droit ou avec Maj F10. Il regroupe copie de l’image, du
nom, du fichier et du chemin, puis révélation et ouverture. Sa cible reste celle choisie
à l’ouverture ; les touches du menu ne changent pas l’image active. Les confirmations et
échecs sont visibles et annoncés. Le portail conserve le thème clair ou sombre ; les
modes Grille, Canvas et Comparaison gardent leurs interactions existantes.

La copie d’image décode la source complète, orientée et normalisée en sRGB, dans le
worker séparé. Depuis l’étape retouche, elle applique aussi la rotation, le recadrage,
la couleur et la frame choisie dans Photo. Une lease fichier validée reste côté Rust, puis est libérée après copie.
Les formats qui ne fournissent qu’un aperçu embarqué réduit refusent la copie complète.
La copie de fichier utilise la liste native de fichiers du presse-papiers ; le nom utilise
le nom exact du fichier. Aucun pixel ou base64 n’est renvoyé par une commande Tauri.

Les six parcours navigateur et les deux parcours macOS passent. Le test macOS vérifie
le nom, la référence fichier et les dimensions source de l’image, puis restaure le contenu
pris en charge du presse-papiers précédent. Une régression teste que Tauri a priorité sur
l’adaptateur navigateur E2E. Lors de cette étape, les tests desktop passent (496 dans 76 fichiers),
ainsi que TypeScript, oxlint, oxfmt, rustfmt, le workspace Rust et Clippy. React Doctor
reste à 81/100 avec les 25 avertissements déjà relevés ; le nouveau menu n’ajoute pas
d’avertissement. Les preuves et sommes SHA-256 se trouvent dans
`artifacts/zeiger-comparison/verification-copy-stage.json`, avec les JUnit et captures
`06-photo-context-menu-dark.png` et `07-photo-context-menu-light.png`.

## Animation et export

La lecture GIF, APNG et WebP utilise les frames compositées du worker, leurs délais et
leur nombre de boucles. L’horloge et les textures restent natives. React affiche un
échantillon des métadonnées toutes les 350 ms ; aucun pixel ni caméra par frame ne
transite en IPC. Les commandes proposent lecture/pause avec Espace, choix d’une frame
et vitesses 0,25×, 0,5×, 1×, 2× et 4×. L’aide Photo décrit Espace pour les animations.
La pipette et le recadrage mettent la lecture en pause ; Image seule masque le contrôle
en gardant sa position. La frame affichée est restaurée après une perte du GPU.

L’inspecteur défilable propose exposition de −4 à +4 EV, contraste et saturation de
0 à 200 %, aperçu, enregistrement, annulation et réinitialisation. Le shader et
l’export partagent le calcul en lumière linéaire sRGB, avec alpha conservé. La copie
et l’export capturent la recette affichée et mettent l’animation en pause. Le PNG
exporté est une image statique de la frame choisie en RGBA8 sRGB. La publication
refuse tout fichier déjà présent, y compris l’original ; un test vérifie ces refus.

L’ouverture hors catalogue ne charge plus une scène de catalogue vide. Ses rotations
et recadrages restent dans la session du dossier et survivent aux snapshots de
dimensions et de présentation. Le catalogue conserve sa persistance habituelle. Les
couleurs enregistrées d’un fichier ouvert directement sont retrouvées à la réouverture
par une empreinte du chemin natif, sans divulguer ce chemin. Un déplacement du fichier
change cette clé. Les tests macOS exportent une frame transparente en gris, puis sa
rotation et son recadrage carré, et comparent les octets de l’original.

Le décodage animé est borné à 16 millions de pixels source, 4 096 frames et 128 Mio
de frames RGBA. L’aperçu démarre à 1 024 pixels sur le grand côté, puis se réduit si
nécessaire pour respecter le budget. Les formats dépassant ces limites signalent
un échec de lecture. L’export refuse aussi les formats dont le worker ne dispose que
d’un aperçu embarqué réduit. Le test natif utilise une destination synthétique dans
la même implémentation d’export ; le dialogue système de sauvegarde n’est pas automatisé.

## Mesures du rendu animé

Les rapports `benchmark-playback-before.json` et `benchmark-playback-after.json`
sont optimisés, avec au moins 1 024 mesures et trois secondes par scénario, après
32 échauffements. Ils conservent quantiles, maximum, durée, SHA et machine. Le runner
et sa provenance sont joints. Les rapports courts d’une seconde sont conservés sous
`benchmark-playback-short-*.json` ; ils ne sont pas remplacés par les mesures prolongées.

| Mesure GPU sans fenêtre                  |      p50 |      p95 |
| ---------------------------------------- | -------: | -------: |
| Rendu statique avant                     | 1,557 ms | 4,503 ms |
| Rendu statique après                     | 1,553 ms | 3,449 ms |
| Couleur active                           | 1,566 ms | 2,250 ms |
| Upload animé RGBA 1 024×1 024 et mip     | 5,964 ms | 8,846 ms |
| Lot de 1 000 avances de l’horloge native | 15,04 µs | 54,54 µs |

La série courte donne un p95 statique de 1,755 ms avant et 2,137 ms après (+21,8 %),
alors que la médiane baisse de 1,597 à 1,528 ms. La variabilité entre les séries
empêche de conclure à une amélioration ou régression GPU avec ces p95. Le scénario
animé inclut un transfert de 4 Mio et son mip, l’encodage, la soumission et l’attente
GPU ; il exclut la présentation OS et l’IPC. Ces mesures ne ferment pas les portes
CPU frame, input-to-photon, mémoire ou Windows. Aucun budget existant n’a été modifié.

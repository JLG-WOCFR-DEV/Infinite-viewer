# Plan d'amélioration de l'app v2 : de la mire à la première photo

Date : 10 novembre 2026. Branche `claude/phase1-plan`, à `9171bb9`. Ce plan suit la
[roadmap v2](2026-10-27-v2-roadmap.md) et l'[ADR 0035](../adr/0035-gpui-chrome-native-hdr-viewport.md). Il est écrit
pour être exécuté par des sessions Opus, un lot par session. D15 est décidée : les lots C1 et A1 peuvent commencer.

## 1. Constat

L'app v2 s'ouvre, affiche son chrome, une mire de calibration et le résumé du catalogue. **Elle n'affiche encore
aucune photo.** Tout ce qu'il faut pour en afficher une existe, mais rien n'est branché :

| Brique                                 | État                                                          |
| -------------------------------------- | ------------------------------------------------------------- |
| Décodage f16 Rec.2020 (`media-decode`) | Fait, 46 images du corpus au critère 3                        |
| Worker et client (`media-transport`)   | Faits et testés ; l'app ne lance pas le worker                |
| Cache d'aperçus (`preview-cache`)      | Fait ; l'app ne l'ouvre pas                                   |
| Couche native HDR (`viewport-surface`) | Faite ; elle ne dessine que la mire                           |
| Caméra et gestes (`viewport-engine`)   | Présents, sans GPUI ni Tauri ; l'app ne les utilise pas       |
| Renderer du V1 (`renderer-wgpu`)       | wgpu 29 et RGBA 8 bits : pas réutilisable tel quel pour la v2 |

Les mesures de P2.6 montrent trois faiblesses à traiter avant un usage réel :

- **Mémoire :** un décodage de 100 MP monte à 5,0 Gio pour une image de 0,8 Gio. Le worker en fait 2 à la fois, soit
  environ 10 Gio dans le pire cas. Aucun budget n'existe.
- **Vitesse :** le PQ coûte 2 à 3 fois le 8 bits dans le même codec à 100 MP (JPEG XL 2,8 s contre 1,5 s, HEIC 3,0 s
  contre 1,0 s). Le JPEG 2000 16 bits prend 7,1 s.
- **Outillage :** la suite `fast` ne tourne dans un worktree qu'après une mise en place à la main, et le profil vert
  ne dit pas si les tests du corpus ont tourné.

## 2. Proposition : une tranche verticale

La roadmap est horizontale : le renderer complet (phase 3), puis le moteur (phase 4), puis le chrome (phase 5). Avec
cet ordre, l'app ne montre rien d'utile avant la phase 5.

Ce plan propose d'abord une **tranche verticale** : ouvrir une photo, l'afficher juste en HDR, zoomer, passer à la
suivante. Elle prend dans les phases 3, 4 et 5 le strict nécessaire, et laisse le reste à sa place. C'est la
décision D15, **prise le 10 novembre 2026**.

**Sortie du plan.** Sur macOS, avec le build `release-v2-thin` :

1. Une photo ouverte depuis le Finder, par glisser-déposer ou par ⌘O s'affiche dans la couche native.
2. Sur un écran EDR, les hautes lumières dépassent le blanc SDR ; sur un écran SDR, elles sont compressées sans
   écrêtage dur. Erreur de luminance sous 1 % dans la marge de l'écran, ΔE2000 moyen sous 1 en SDR.
3. Ajuster, 1:1, zoom au curseur et déplacement fonctionnent, sans état de caméra dans une vue GPUI.
4. Précédente et suivante parcourent le dossier, ou la source du catalogue choisie.
5. Le temps entre la commande d'ouverture et les premiers pixels est mesuré et publié (p50, p95, p99, maximum).
6. Les gates de la phase 1 tiennent toujours : 99 % des images du redimensionnement dans la transaction, 0 événement
   reçu par la couche, instantané AX et parcours de focus à jour.

**Hors périmètre :** les tuiles et le vrai 1:1 à 100 MP, BC7 et BC6H, la Grille, Compare, l'inspecteur, les
Moodboards, toute écriture dans le catalogue, Windows et Linux au-delà de `scripts/v2-cross-clippy.sh`.

## 3. Lots

Les tailles sont des estimations en jours d'agent.

### Piste A : voir une photo

#### A1. Lancer le worker depuis l'app — 2 j

- **Travail.** Un service d'images dans `apps/viewer-gpui`, hors de l'état du chrome. Il lance le worker à la
  première ouverture avec `DecodeClient::spawn(ClientOptions::beside_executable())`, hors du fil de l'interface. Il
  le relance une fois s'il meurt. Le chrome ne reçoit qu'un état sémantique : nom, dimensions, encodage, en cours,
  prêt ou erreur typée.
- **Fait quand.** Un test d'intégration avec le vrai worker décode une fixture. Le worker tué en plein décodage
  donne une erreur, et le décodage suivant réussit. Aucun type de pixels n'apparaît dans `shell.rs`. L'alias
  `cargo v2-build` construit aussi le worker.
- **État au 10 novembre 2026 : fait**, commit `f69971c`.
  - `apps/viewer-gpui/src/image_service.rs` garde le client du worker et les pixels du dernier décodage. Le
    worker démarre à la première demande, jamais au lancement, et chaque demande passe par
    `cx.background_executor()`.
  - Si le worker est mort, la demande suivante le relance une fois. Un lancement raté rend
    `ViewerError::WorkerUnavailable`. La demande pendant laquelle il meurt rend `ViewerError::WorkerDied` et n'est
    pas rejouée, car le fichier peut être ce qui l'a tué. Les autres échecs ont leur variante : `Undecodable`,
    `DecodeTimedOut` et `ImageTransport`.
  - Le chrome reçoit `ImageState` : nom du fichier, dimensions, codec, profondeur, puis « en cours », « prêt » ou
    l'erreur. Un test lit `shell.rs` et y refuse `DecodedImage`, `decoded_image`, `media_transport` et les types
    voisins. Chaque demande porte un ticket : seule la dernière garde ses pixels et atteint la barre d'état.
  - `--decode <fichier>` est la commande de diagnostic, sans raccourci. La barre d'état montre l'état dans un
    `Label` nommé par son texte (`status-image`).
  - Six tests d'intégration lancent le vrai binaire du worker, que `cargo v2-test` construit avec ses points
    d'arrêt. La fixture AVIF 256 × 48 en 10 bits du dépôt est décodée. Un worker tué à mi-écriture donne
    `WorkerDied`, et la demande suivante réussit sur un worker relancé. Un test sans fenêtre suit le décodage de
    « en cours » à « prêt ». Huit passages de suite sont verts.
  - L'instantané AX gagne une ligne, le `Label` de l'image, car son test pose maintenant un état décodé. Le
    parcours de focus macOS et le dump `NSAccessibility` ne devraient pas changer : le nouvel élément n'est pas
    focusable, et sans `--decode` la barre d'état est inchangée. Ils n'ont pas été régénérés, car ils viennent de
    `npm run quality:v2`.
  - Passent : `cargo fmt`, `cargo v2-clippy`, le Clippy du V1, `cargo v2-test`, les deux
    `scripts/v2-cross-clippy.sh`, `npm run format:check` et la suite `fast` (7 groupes sur 7, arbre propre).
    `cargo v2-build` produit les deux binaires côte à côte.
  - Reste ouvert :
    - Le temps de premier rendu, la mémoire au repos, la taille du binaire, le parcours de focus et le dump AX
      macOS ont été remesurés le 14 novembre 2026 : tous dans leur budget ou identiques à leur version suivie.
      Voir « Profil vert complet du 14 novembre 2026 ».
    - Une demande bloque un fil du pool de GPUI pendant le décodage, jusqu'à 2 minutes pour 100 MP. A5 et son
      décodage d'avance pourront demander un fil dédié.
    - Le fichier de session (`decode-worker.session`, dans le dossier de données) n'a pas de test avec deux
      crashs simultanés de l'app et du worker. Le transport le couvre déjà de son côté.

#### A2. Brancher le cache d'aperçus — 1 j

- **Travail.** Ouvrir `PreviewCache` dans le dossier de données (`identity::Paths`), avec les valeurs de D13. À
  l'ouverture d'un fichier : si l'aperçu est en cache, l'afficher tout de suite, puis le remplacer par l'image
  complète. Sinon décoder, afficher, puis écrire l'aperçu.
- **Fait quand.** Un test montre que la deuxième ouverture donne des pixels sans attendre le worker. Le budget
  disque est respecté. L'aperçu garde la marge HDR de l'image complète.
- **État au 10 novembre 2026 : fait**, commit `c79567e`.
  - Le cache vit dans le dossier de caches de l'OS, pas dans le dossier de données : `~/Library/Caches/<bundle>/previews`
    sur macOS, `%LOCALAPPDATA%` sur Windows, `$XDG_CACHE_HOME` ou `~/.cache` ailleurs. Il se reconstruit, donc il
    n'a pas sa place dans les sauvegardes. Avec `INFINITE_VIEWER_PREVIEW_DATA_DIR`, il reste sous ce dossier.
  - Une demande a trois étapes, toutes hors du fil de l'interface. `ImageService::preview` hache le fichier et lit
    son aperçu ; `decode` décode l'image complète, en même temps ; `store_previews` écrit l'aperçu une fois l'état
    « prêt » affiché. Le cache ne s'ouvre qu'à la première demande, jamais au lancement.
  - Le chrome reçoit un nouvel état, `ImageState::Preview` : « nom · aperçu 2 048 × 1 365 px · encodage · décodage
    en cours… ». L'image complète le remplace, et un aperçu arrivé après elle est ignoré.
  - Si le décodage échoue alors qu'un aperçu est affiché, la barre d'état dit l'erreur et l'aperçu reste l'image
    courante.
  - Le cache ne fait jamais échouer un décodage. S'il ne peut pas s'ouvrir, se lire ou s'écrire, l'app l'écrit
    dans son journal et continue sans lui.
  - Un fichier modifié entre le hachage et la fin du décodage n'est pas mis en cache : la clé ne nommerait plus
    les bons pixels. La comparaison porte sur la taille et la date du fichier.
  - `preview-cache` gagne `PreviewKey::of_reader`, qui hache le fichier sans le charger en mémoire, et
    `PreviewCache::contains`.
  - Neuf tests d'intégration avec le vrai worker, dans `apps/viewer-gpui/tests/image_previews.rs`. La deuxième
    ouverture rend les pixels d'un service dont le worker ne peut pas démarrer. Un aperçu réduit à 64 px garde la
    description de travail (donc la marge HDR), l'encodage de la source et la gain map. Deux aperçus pour un
    budget d'un seul : le plus ancien part. Trois défauts introduits exprès font échouer quatre de ces tests.
  - Reste ouvert :
    - Le hachage lit tout le fichier avant de répondre : pour un TIFF de 1 Gio, l'aperçu arrive après cette
      lecture. Le temps n'est pas mesuré ; A5 le mesurera avec le temps d'ouverture.
    - Une demande occupe maintenant deux fils du pool de GPUI, puis un troisième pour l'écriture.
    - L'aperçu d'une image plus petite que 2048 px est l'image entière : le cache l'écrit quand même.
    - Le temps de premier rendu, la mémoire au repos et la taille du binaire ont été remesurés le
      14 novembre 2026, dans leur budget. Voir « Profil vert complet du 14 novembre 2026 ».

#### A3. Passe d'image dans la couche — 4 j

- **Travail.** Nouveau crate `crates/viewport-renderer`, sur `wgpu-v2`, sans GPUI. Une passe `ImagePass` :
  - texture `Rgba16Float` en Rec.2020 linéaire, avec ses mipmaps ;
  - passe de sortie selon `SurfaceChoice` et `DisplayHeadroom` : 1,0 vaut le blanc SDR, les valeurs montent jusqu'à
    la marge de l'écran, et le reste est compressé par l'opérateur de D19 ;
  - gain map appliquée par `GainMap::apply` avec la marge courante, et refaite quand la marge change ;
  - texture plafonnée à un nombre de pixels (proposition : 64 MP). Au-delà, l'image est réduite et la barre d'état
    le dit. Le vrai 1:1 à 100 MP attend les tuiles.
- La mire reste accessible par la commande de diagnostic, car l'autotest s'en sert.
- **Fait quand.** Des tests de rendu hors écran, avec la relecture existante (`render_offscreen`, `analyse`),
  vérifient les mires PQ, HLG et sRGB de `v2-conformance` aux seuils de la sortie du plan. Avec une marge de 1,0,
  aucune valeur ne dépasse 1,0. Le gate « readback deeper than 8 bits » passe encore.
- **État au 10 novembre 2026 : fait**, commit `8d2aab3`. **M7 n'a pas été fait avant ce lot** : la passe de rendu
  n'en dépend pas, mais la façon d'héberger la couche reste à confirmer par M7.
  - `crates/viewport-renderer` a deux parties. `prepare` est du calcul CPU, hors du fil de l'interface : il
    applique la gain map pour la marge de l'écran, réduit l'image au budget de texture et prémultiplie l'alpha.
    `ImagePass` téléverse la texture `Rgba16Float`, calcule ses mipmaps sur le GPU et dessine.
  - L'image est ajustée entière et centrée dans le viewport, jamais agrandie, sur un fond de la couleur du
    thème. La caméra vient au lot A4.
  - **Hautes lumières (D19, appliquée telle que proposée, à valider à l'œil).** Courbe EETF de la BT.2390, du
    pic de l'image vers le pic de l'écran, sur la plus grande composante Rec.2020 : la teinte est gardée. Une
    image qui tient dans la marge de l'écran passe sans aucun changement. Le pic de l'image est celui que sa
    description de travail déclare.
  - **Écart avec le critère « aucune valeur ne dépasse 1,0 ».** Il tient dans l'espace de travail Rec.2020, pas
    dans l'espace de sortie. Une couleur saturée hors sRGB a une composante au-dessus de 1,0 en sRGB étendu sans
    être plus lumineuse, et un écran à large gamut la montre telle quelle. Limiter dans l'espace de sortie
    assombrissait ces couleurs : la mire ProPhoto sortait à ΔE 2,9. Les sorties SDR (`Srgb`, `DisplayP3`)
    écrêtent toujours à [0, 1].
  - **Gain map.** Appliquée par la référence CPU de `decoded-image` pour la marge courante. Le shell redemande la
    préparation quand la marge change ; il la relit toutes les 500 ms.
  - **Budget de texture.** 64 MP et le plus grand côté que l'appareil alloue. Au-delà, l'image est réduite par
    moyenne de surface et la barre d'état dit « affichée réduite à … px ».
  - **Ce que la couche montre.** La mire tant que rien n'a été ouvert, comme en phase 1 ; l'image dès ses premiers
    pixels, aperçu compris ; l'image précédente pendant qu'une nouvelle se décode ; le fond seul si une ouverture
    échoue sans aperçu. La commande « Mire : afficher ou masquer » remet la mire par-dessus une image. La
    relecture de l'autotest dessine toujours la mire.
  - **Tests.** Huit tests de rendu hors écran sur le vrai GPU, lus en retour, et six tests de préparation :
    - les 8 mires de `v2-conformance`, décodées par la référence et dessinées à 1:1, gardent les seuils du
      critère 3 (ΔE2000 sous 1, erreur de luminance sous 1 %) ;
    - une rampe de 0 à 8 fois le blanc suit la référence BT.2390 de `color-core` à 1 % près, pour des marges de
      1 à 16, sans jamais dépasser le pic de l'écran ni décroître ;
    - une gain map suit la référence CPU pour trois marges ;
    - les encodages de sortie (PQ, sRGB et P3 étendus ou non), l'alpha prémultiplié, les mipmaps, le centrage.
  - **Dans la vraie app.** Lancée sur une fixture avec gain map, son journal montre le décodage, l'écriture de
    l'aperçu puis « image uploaded » dans la couche native. Je n'ai pas regardé l'écran : aucun test automatique
    ne vérifie encore les pixels de la vraie fenêtre. Le lot A4 doit rejouer l'autotest avec une image affichée.
  - Reste ouvert :
    - La logique de l'hôte (image remplacée, résultat périmé, repli) n'a pas de test sans fenêtre : elle a besoin
      de la couche native. À couvrir par l'autotest d'A4.
    - Le téléversement se fait sur le fil de l'interface : 192 Mo pour 24 MP. Non mesuré.
    - La préparation copie les pixels une fois (octets pour le GPU) : un pic transitoire de la taille de l'image.
    - Les couleurs hors du gamut d'une sortie SDR sont écrêtées par canal. `color-core` a un `soft_clip` qui
      désature au lieu d'écrêter ; il n'est pas branché.
    - Sans image ouverte, le viewport montre encore la mire. Un état vide de produit reste à dessiner, avec A5.
    - Le profil vert a été rejoué le 14 novembre 2026, vert. Voir « Profil vert complet du 14 novembre 2026 ».

#### A4. Caméra et gestes — 2 j

- **Travail.** Utiliser `Camera`, `ViewportController`, `fit_camera_to_world_rect` et `zoom_at` de
  `viewport-engine`. GPUI reçoit les entrées dans l'élément du viewport et envoie des commandes sémantiques au
  moteur. L'état de la caméra vit dans l'hôte du viewport. Ajuster par défaut, 1:1, zoom au curseur par pincement
  et molette, déplacement au glisser, double-clic entre ajuster et 1:1. Le chrome affiche le pourcentage de zoom.
- **Fait quand.** Tests du moteur : le point sous le curseur ne bouge pas pendant un zoom. Test sans fenêtre : les
  commandes changent le libellé de zoom. Autotest : les gates de redimensionnement tiennent avec une image
  affichée. Un premier rapport JSON donne la latence entre l'entrée et l'affichage, sans budget pour l'instant.
- **État au 10 novembre 2026 : fait**, commit `c40969a`. M7 n'est toujours pas fait.
  - **La vue vit dans le moteur.** `viewport-engine` gagne `PhotoView`, bâti sur sa caméra et son contrôleur :
    ajuster, 100 %, zoom autour d'un point, déplacement. C'est un ajout pur : rien du V1 ne change. L'hôte du
    viewport la détient ; le chrome lui envoie des commandes (`PhotoViewCommand`) et affiche le zoom qu'elle rend.
  - **Règles de la vue.**
    - L'ajustement montre la photo entière, sans jamais l'agrandir au-delà de 100 %, et suit la taille de la
      fenêtre. 100 % vaut un pixel de la source pour un pixel physique, quelle que soit l'échelle de l'écran.
    - Le zoom va de l'ajustement à 800 %. La photo ne peut pas sortir du viewport : elle reste centrée sur un axe
      où elle est plus petite que lui, et le couvre sur les autres.
    - Quand l'image complète remplace son aperçu, ce qui est à l'écran ne bouge pas. Une autre photo est ajustée.
  - **Gestes et commandes.** Glisser déplace ; le double-clic va de l'ajustement à 100 % sous le pointeur, et
    retour ; la molette et le pincement zooment sous le pointeur ; le défilement à deux doigts déplace, et zoome
    avec ⌘ ou Ctrl. Les raccourcis du registre du V1 sont branchés : `+` et `-`, ⌘0, ⌘1 et `Z`. Les commandes
    sont dans la palette et le menu Présentation.
  - **Barre d'état.** « ajusté · 20 % » ou « zoom 141 % ».
  - **Présentation.** Une commande qui déplace la photo présente une image tout de suite, sans attendre la
    peinture de GPUI. Le renderer reçoit le rectangle de la photo (`ImagePass::set_placement`).
  - **Tests.**
    - Moteur, 12 tests : le point sous le curseur ne bouge pas pendant un zoom ni au double-clic ; bornes du
      zoom et du déplacement ; 100 % exact aux échelles 1 et 2 ; passage de l'aperçu à l'image sans saut.
    - Renderer, 1 test GPU de plus : l'image est dessinée où la caméra la place, agrandie ou en partie hors champ.
    - App sans fenêtre, 3 tests avec le vrai worker : les commandes changent le libellé ; l'ajustement suit la
      fenêtre ; double-clic, molette et défilement pilotent la vue.
  - **Autotest avec une image.** `scripts/v2-gates.py autotest-image` rejoue le scénario de la phase 1 avec une
    image générée de 3000 × 2000 sur la couche, puis envoie 122 commandes à la caméra. Il est dans le profil
    `v2`, sur macOS seulement pour l'instant : la mémoire partagée du worker est POSIX. Passage du 10 novembre,
    machine chargée (charge 20 sur 10 cœurs), **13 contrôles sur 13** :
    - redimensionnement : 236 images sur 236 dans la transaction, 113 sur 113 pour la mise en page seule ;
    - 0 événement reçu par la couche, test de clic 400 sur 400 ;
    - image affichée, et 122 commandes présentées.
  - **Premier rapport de latence, sans budget.** De la commande au retour de la présentation, mesuré dans l'app :
    p50 0,20 ms, p95 0,41 ms, p99 1,5 ms, maximum 3,2 ms, sur 122 commandes. Ce n'est pas le délai jusqu'à
    l'écran : ni la remise de l'événement par l'OS ni le compositeur n'y sont. Le rapport est
    `artifacts/v2/local-gates/autotest-image-gate-macos.json`.
  - Reste ouvert :
    - Pas d'inertie après un glisser. L'animation entre ajuster et 100 % est faite depuis : voir A7.
    - Un glisser qui sort du viewport s'arrête au bord : GPUI ne livre les mouvements qu'au-dessus de l'élément.
    - L'agrandissement au-delà de 100 % est lissé (filtrage linéaire), pas en pixels nets.
    - Le pincement n'a pas de test : le harnais ne le simule pas.
    - L'autotest ne vérifie pas les pixels de l'image, seulement qu'elle est sur la couche.
    - Après un redimensionnement, le libellé de zoom suit avec une image de retard.
    - Le profil vert complet a été rejoué le 14 novembre 2026, vert.

#### A5. Ouvrir et parcourir un dossier — 2 j

- **Travail.** Ouvrir… (⌘O) par le panneau système, glisser-déposer sur la fenêtre, chemin en argument, « Ouvrir
  avec » du Finder. Précédente et suivante dans le dossier, triées comme le Finder. Extensions prises dans la liste
  de `media-decode`. Le titre de la fenêtre porte le nom du fichier. Les erreurs s'affichent dans le viewport, avec
  un nom accessible. La photo suivante est décodée d'avance, dans la limite du budget de B1.
- **Fait quand.** Tests sans fenêtre du parcours et de l'état d'erreur. Instantané AX et parcours de focus mis à
  jour, chaque différence expliquée. Le temps d'ouverture d'un JPEG de 24 MP est mesuré (sortie 5).
- **État au 10 novembre 2026 : fait en partie**, commit `33d0e4a`. Deux points du lot ne sont pas faits : le
  décodage d'avance et « Ouvrir avec » du Finder.
  - **Ouvrir.** ⌘O ouvre le panneau système, pour un fichier ou un dossier. Un fichier ou un dossier déposé sur
    la fenêtre s'ouvre. Le dernier argument de la ligne de commande aussi ; `--decode` reste accepté. Un dossier
    s'ouvre sur sa première image.
  - **Parcourir.** La photo s'affiche tout de suite ; son dossier est listé ensuite, hors du fil de
    l'interface. ← et → vont à la précédente et à la suivante, et s'arrêtent aux deux bouts. Un déplacement
    demandé avant la fin du listage est appliqué à son arrivée. La barre d'état donne la place : « 3 / 57 ».
  - **Le parcours réutilise `viewer-session`,** le crate de session du V1, sans le modifier : listage du dossier,
    ordre, navigation. Les fichiers cachés, les dossiers et ce qui n'est pas une image candidate sont écartés ;
    un fichier ouvert exprès est gardé quel que soit son nom.
  - **Écart avec « triées comme le Finder ».** L'ordre est la politique versionnée du V1 : les nombres sont
    comparés comme des nombres (`IMG_2` avant `IMG_10`), mais le texte octet par octet, donc les majuscules
    passent avant les minuscules. Le Finder ignore la casse. Voir D21.
  - **Écart avec « extensions prises dans la liste de `media-decode` ».** Cette liste n'existe pas : `media-decode`
    reconnaît les formats par leur contenu. Les extensions sont celles de `viewer-session`, sans codec lié.
  - **Titre et accessibilité.** Le titre de la fenêtre porte le nom du fichier. Le viewport s'appelle « Photo :
    nom » pour les technologies d'assistance, ou « Photo illisible : nom ».
  - **Erreurs.** Un fichier illisible, un dossier sans image ou un dossier illisible le disent à la place de la
    photo, dans un libellé nommé. Le dossier reste parcourable depuis un fichier illisible.
  - **Tests.** 6 tests du parcours, 6 tests du shell sans fenêtre avec le vrai worker : place dans le dossier,
    suivante et précédente au clavier, fichier illisible, panneau d'ouverture et son annulation, dossier vide,
    déplacement demandé avant le listage.
  - **Instantanés.** L'instantané AX sans fenêtre change d'une ligne : le viewport s'appelle « Photo :
    Plage.avif » quand il montre une photo. L'instantané macOS (27 nœuds) et le parcours de focus (18 étapes) de
    la vraie app sont rejoués et n'ont aucun écart ; les deux autotests passent.
  - **Temps d'ouverture (sortie 5), premier rapport sans budget.** `scripts/v2-gates.py measure-open` ouvre dix
    fois le JPEG généré de 24 MP du banc. De la commande aux premiers pixels sur le GPU, build `release` :

    | Cas                             | p50    | p95    | p99    | Maximum |
    | ------------------------------- | ------ | ------ | ------ | ------- |
    | Décodage à chaque ouverture     | 334 ms | 356 ms | 362 ms | 363 ms  |
    | Aperçu en cache, montré d'abord | 49 ms  | 52 ms  | 54 ms  | 54 ms   |

    Le rapport est `artifacts/v2/local-gates/open-time-macos.json`. La présentation qui suit et l'écran n'y sont
    pas. La machine était chargée.

  - **Non fait.**
    - **Décodage d'avance de la photo suivante.** Fait le 14 novembre 2026, voir « Préchargement » ci-dessous.
    - **« Ouvrir avec » du Finder.** Il faut un bundle qui déclare ses types de documents : c'est du packaging
      (phase 7). Le binaire de développement n'en a pas.
  - **Préchargement, fait le 14 novembre 2026**, commit `155c14b`.
    - **Ce qui est gardé.** À côté de la photo affichée, le service d'images garde deux images décodées au plus,
      dans 512 Mio : la photo que la session montrera ensuite, décodée pendant qu'on regarde l'actuelle, et celles
      qu'on vient de quitter. La direction suit le dernier déplacement, comme le prévoit `viewer-session`.
    - **Une photo gardée est rendue sans le worker,** si le fichier n'a pas changé depuis. Une demande pour une
      photo dont le décodage d'avance tourne encore l'attend, au lieu de décoder deux fois le fichier.
    - **Rien n'est décodé d'avance** à côté d'une photo trop grande pour que ses voisines tiennent (plus de 64 MP).
      Le budget du worker (B1) borne ce qui se décode en même temps.
    - **Le décodage d'avance part quand la photo courante est à l'écran.** Lancé dès la fin du décodage, il
      concurrençait son envoi au GPU.
    - **Mesure,** dossier de 9 JPEG générés de 24 MP, sans cache d'aperçus, avec et sans préchargement en
      alternance, six lancements chacun, machine chargée (charge de 35 à 59) :

      | Mesure                                | Sans     | Avec     |
      | ------------------------------------- | -------- | -------- |
      | Passage à la photo suivante, médiane  | 341 ms   | 116 ms   |
      | Passage à la photo suivante, pire cas | 587 ms   | 160 ms   |
      | Première ouverture, médiane           | 372 ms   | 378 ms   |
      | Pic de mémoire de l'app               | 1,32 Gio | 1,51 Gio |

      Rapport du gate, deux lancements chacun, pris à `155c14b` sur la même machine chargée :
      `artifacts/v2/local-gates/browse-time-macos.json` (p50 117 ms contre 624 ms, p95 154 ms contre 1 234 ms).
      Commande : `python3 scripts/v2-gates.py measure-browse`, publiée, sans budget.

    - **Tests.** 8 avec le vrai worker : voisine rendue sans décodage, photo quittée gardée, fichier modifié
      redécodé, demande qui attend le décodage d'avance, décodage d'avance abandonné ou en échec, budget et nombre
      de voisines, et les mêmes parcours depuis l'interface. 1 pour la photo à précharger selon la direction.
    - Reste ouvert :
      - **Mémoire de l'app (D20).** 1,32 Gio de pic en feuilletant des photos de 24 MP sans préchargement, pour une
        image de 0,18 Gio. Traité le même jour, voir « Mémoire de l'app » ci-dessous. Ces deux chiffres étaient
        d'abord écrits 1,36 et 1,55 Gio : des Mio divisés par 1000 au lieu de 1024.
      - **Pas d'annulation.** Un décodage d'avance devenu inutile allait au bout, et la demande suivante attendait
        derrière lui. Traité le 15 novembre 2026, voir « Annulation » ci-dessous : résolu pour le PNG et le TIFF,
        pas pour le JPEG XL ni le JPEG 2000.
      - **Worker tué par la photo d'avance.** Si elle fait mourir le worker pendant qu'une autre photo se décode,
        cette autre photo échoue aussi, sans nouvel essai.
      - Une seule photo d'avance ; la fenêtre de `viewer-session` en prévoit jusqu'à quatre.
      - Les 512 Mio sont une valeur de départ, pas une décision mesurée.
  - **Mémoire de l'app, fait le 14 novembre 2026**, commit `c290648`.
    - **Le constat,** avec `footprint`, une photo de 24 MP affichée et rien de préchargé : 678 Mio au repos, dont
      la texture et ses mipmaps (251), les pixels décodés que le worker a écrits en mémoire partagée (184), et
      deux blocs évitables de 183 Mio.
    - **Le tampon d'envoi de wgpu.** `write_texture` copie ce qu'on lui donne dans un tampon de même taille, relâché
      quand on interroge le périphérique une fois la copie faite. Plus rien ne l'interrogeait une fois la photo
      affichée : le tampon restait aussi longtemps qu'elle. La texture s'écrit maintenant par bandes de 32 Mio,
      chacune soumise puis attendue.
    - **La copie prémultipliée.** Préparer une image recopiait tous ses pixels pour y multiplier l'alpha. Un pixel
      opaque est déjà sa forme prémultipliée : une image opaque sans gain map part au GPU depuis là où elle est.
      Une image translucide est prémultipliée en une copie au lieu de deux.
    - **L'envoi a quitté le fil d'interface.** Attendre le GPU n'y a pas sa place : la tâche de fond prépare et
      envoie la texture, et le fil d'interface ne fait plus que l'échanger. Il ne copie plus 184 Mio à l'arrivée
      de chaque photo.
    - **Mesure,** mêmes conditions qu'au-dessus, machine chargée (charge de 26 à 37) :

      | Mesure                                     | Avant    | Après    |
      | ------------------------------------------ | -------- | -------- |
      | Une photo de 24 MP affichée, au repos      | 678 Mio  | 518 Mio  |
      | Pic en feuilletant, sans préchargement     | 1,32 Gio | 1,11 Gio |
      | Pic en feuilletant, avec préchargement     | 1,51 Gio | 1,28 Gio |
      | Photo suivante avec préchargement, médiane | 116 ms   | 108 ms   |

      Le temps « après » compte l'attente du GPU, que le temps « avant » ne comptait pas : il s'arrêtait à la
      fin des appels d'envoi. Rapport : `artifacts/v2/local-gates/browse-time-macos.json`, pris à `c290648`,
      qui porte maintenant la mémoire avec une photo affichée (`one_photo_shown`).

    - **Tests.** 2 nouveaux : une image opaque est lue là où elle est, une translucide est copiée et
      prémultipliée comme avant ; une image envoyée en plusieurs bandes depuis un autre fil arrive entière, sur
      le vrai GPU, et une texture envoyée pour une autre passe est refusée.
    - Reste ouvert :
      - **Les 518 Mio restants** sont la texture en f16 avec ses mipmaps (251) et les pixels décodés gardés à
        côté (184). Une image SDR 8 bits tiendrait dans une texture quatre fois plus petite, et les pixels d'une
        image sans gain map ne servent plus au rendu une fois la texture faite. Les deux changent la conception
        du rendu : à décider (D20).
      - **Le pic** garde l'ancienne et la nouvelle texture ensemble pendant le changement de photo, pour ne pas
        montrer de vide.
      - `half` est compilé avec sa prise en charge de `bytemuck`, pour lire des f16 comme des octets sans code
        `unsafe`. Aucun téléchargement : la crate était déjà verrouillée.
  - **Annulation, fait le 15 novembre 2026**, commit `1272702`.
    - **Ce qui déclenche.** Une demande pour une autre photo abandonne les décodages d'avance en cours : la session
      va ailleurs. Une demande qui attendait le décodage d'avance de sa propre photo, puis qu'une demande plus
      récente a remplacée, n'en relance pas un : elle répond « remplacée » (`ViewerError::Superseded`), que le
      shell n'affiche jamais.
    - **Protocole 2.** Une commande `cancel` et un événement `cancelled`. L'appel de l'hôte répond tout de suite.
      Son créneau reste pris jusqu'à la réponse du worker pour cette tâche : sans cela, une tâche abandonnée
      pouvait retirer le nom d'une région qu'un nouveau bail venait de créer sous le même créneau.
    - **Où le worker s'arrête.**
      - Tout de suite, tant que la tâche attend un fil de décodage ou le budget mémoire. La file des tâches et
        l'attente du budget se quittent maintenant.
      - Avant chaque bande, pour les formats décodés une bande à la fois : PNG non entrelacé et TIFF en bandes.
      - Sinon, une fois le codec terminé. Un codec lancé ne s'interrompt pas : nous l'appelons en une fois, pour
        toute l'image.
      - Une tâche abandonnée ne laisse aucune région.
    - **Mesure,** `scripts/v2-cancel-measures.py`, fichiers générés de 100 MP, un décodage à la fois, médiane de
      trois passages. « Derrière » est le temps d'un second décodage demandé 300 ms après un premier.
      `artifacts/v2/bench/cancel-100mp.json` :

      | Format       | Seul    | Derrière | Derrière un décodage abandonné | Arrêt du premier |
      | ------------ | ------- | -------- | ------------------------------ | ---------------- |
      | PNG 16 bits  | 1,18 s  | 1,86 s   | 1,09 s                         | 16 ms            |
      | TIFF f32     | 1,04 s  | 1,88 s   | 0,97 s                         | 9 ms             |
      | JPEG         | 1,57 s  | 2,62 s   | 2,41 s                         | 0,74 s           |
      | JPEG XL PQ   | 2,83 s  | 6,12 s   | 5,19 s                         | 2,40 s           |
      | JPEG 2000 PQ | 20,40 s | 43,24 s  | 39,71 s                        | 20,72 s          |

      Machine chargée (charge moyenne de 35 à 28) : les temps absolus sont gonflés, les rapports entre colonnes
      tiennent. Un premier passage sous une charge de 54 à 79 est gardé à côté (`cancel-100mp-run1.json`) ; il
      dit la même chose avec plus de bruit.

    - **Ce que cela donne.** Pour le PNG et le TIFF, la photo suivante n'attend plus : elle arrive comme si elle
      était seule. Pour le JPEG, le JPEG XL et le JPEG 2000, le gain est de 8 à 15 % : on économise la conversion,
      pas le codec. Le cas que ce plan citait, JPEG XL et JPEG 2000 de 100 MP, n'est donc pas résolu.
    - **Tests.** 12 nouveaux : la file des tâches (4), l'attente du budget quittée en tête ou au milieu de la file
      (2), la conversion arrêtée avant sa bande suivante (1), le worker parlé ligne à ligne, abandonné depuis la
      file, depuis le budget et après son codec (1), le client (2), le service d'images (2).
    - **Un test instable corrigé au passage.** `decodes_are_admitted_in_the_order_they_asked` a échoué une fois,
      sous une charge de plus de 40. Son petit décodage tenait à côté du grand : les deux étaient admis ensemble,
      et le test lisait une course entre leurs fils. Le petit ne tient plus à côté du grand, donc l'ordre lu est
      celui de l'admission. Huit passages de suite verts ensuite.
    - Passent : `cargo fmt`, `cargo v2-clippy`, le Clippy du V1, `cargo v2-test` (333), les deux
      `scripts/v2-cross-clippy.sh`, `npm run format:check`.
    - **Suite `fast` : rouge une fois, verte une fois, sur le même commit.** Au premier passage, un test du V1,
      `large-query-rename-cleanup.test.ts`, a dépassé son délai de 5 s sous une charge de 60 ; rien de ce lot ne
      le touche. Au second passage, 8 groupes sur 8. Ce test dépend donc du temps : il reste à corriger, et le
      second passage ne vaut pas preuve à lui seul.
    - Reste ouvert :
      - D24 est traité juste après, voir « Arrêt du worker (D24) » ci-dessous.
      - Une demande au premier plan remplacée par une plus récente va toujours au bout, et sa photo est gardée
        comme voisine. L'abandonner aussi aiderait quand on garde la flèche enfoncée.
      - Le profil vert n'a pas été rejoué après ce lot.
  - **Arrêt du worker (D24), fait le 17 novembre 2026**, commit `d3fb6d9`. Décidé par l'utilisateur.
    - **Principe.** Un codec lancé ne s'interrompt pas. `DecodeClient::stop_given_up` attend 100 ms que le worker
      réponde pour les décodages abandonnés, puis tue le worker si l'un d'eux tourne encore et qu'aucun décodage
      voulu ne tourne à côté : on ne perd alors rien de voulu. Le client est fini (`WorkerStopped`), et le service
      d'images en démarre un autre à la demande suivante. Un fichier décodé une bande à la fois s'arrête dans les
      100 ms et garde son worker.
    - **Où.** Dans le fil du décodage d'avance abandonné, et avant chaque décodage. Une demande qui croise l'arrêt
      entre deux étapes recommence une fois au lieu de rapporter un fichier fautif. Un client ne retire plus le
      fichier de session du worker qui l'a remplacé.
    - **Mesure,** `scripts/v2-cancel-measures.py`, 100 MP, trois passages, charge de 100 au départ et de 32 à la
      fin : les chiffres absolus sont très bruités (`cancel-d24-100mp.json`). Photo suivante, en secondes :

      | Format       | Seule | Derrière, sans arrêt | Derrière, worker remplacé |
      | ------------ | ----- | -------------------- | ------------------------- |
      | PNG 16 bits  | 3,1   | 5,7                  | 1,5 (jamais remplacé)     |
      | TIFF f32     | 1,7   | 3,8                  | 0,9 (jamais remplacé)     |
      | JPEG         | 1,5   | 2,4                  | 2,1                       |
      | JPEG XL PQ   | 6,9   | 10,7                 | 5,5                       |
      | JPEG 2000 PQ | 21,2  | 55,3                 | 25,9                      |

      La colonne du milieu sous cette charge n'est pas comparable à celle de la mesure précédente. Ce qui tient : le
      worker remplacé ramène la photo suivante à peu près à son temps seule, relance comprise, pour JPEG XL et
      JPEG 2000, ce que l'arrêt coopératif ne faisait pas.

    - **Tests.** 2 nouveaux sur le vrai worker (arrêté quand il ne fait que cela ; laissé en paix à côté d'un
      décodage voulu) ; le test du service d'images attend maintenant deux lancements.
    - Passent : `cargo fmt`, `cargo v2-clippy`, le Clippy du V1, `cargo v2-test` (335), les deux
      `scripts/v2-cross-clippy.sh`, `npm run format:check`, la suite `fast` (8 groupes sur 8).
    - **Profil vert rejoué le 17 novembre 2026** au commit `b1added`, arbre propre : 12 étapes sur 12, 335 tests,
      corpus présent (46 images tiennent le critère 3, 0 échoue, chemin du worker : 61 identiques, 0 différente).
      Dump AX et parcours de focus identiques ; atomicité 236/236 et 114/114. Premier rendu p50 210,1 ms (budget 250),
      p95 299,3 ms (600), mémoire au repos 56,9 Mio (64), app 22,65 Mo (25), worker 8,53 Mo (10). Charge moyenne de
      15 au lancement et de 29 à la fin (l'émulateur Android tournait), donc ces temps restent pessimistes.
    - Reste ouvert : le temps de relance du worker n'est pas isolé ; les mesures de l'arrêt sont à refaire machine
      au repos.
  - Reste ouvert :
    - Un dépôt de plusieurs fichiers n'ouvre que le premier.
    - Le panneau d'ouverture ne filtre pas les types de fichiers.
    - Pendant le listage d'un très gros dossier, la place n'est pas encore affichée ; ce temps n'est pas mesuré.
    - Le profil vert complet a été rejoué le 14 novembre 2026, vert.

#### A6. Parcourir une source du catalogue — 1 j

- **Travail.** Choisir une source dans la barre latérale fait parcourir ses photos par précédente et suivante, en
  lecture seule par `catalog-store`. Ce n'est pas la Grille : pas de vignettes.
- **Fait quand.** Test sans fenêtre avec un catalogue de test. Aucun fichier `-wal` ou `-shm` n'apparaît en plus de
  ceux que la lecture seule crée déjà.
- **État au 10 novembre 2026 : fait**, commit `49db9ad`.
  - Choisir une source dans la barre latérale lit ses photos dans le catalogue, hors du fil de l'interface, et
    ouvre la première. ← et → parcourent la source, et la barre d'état donne la place. Ouvrir ensuite un fichier
    revient au dossier de ce fichier.
  - La lecture passe par `CatalogStore::open_read_only` et `list_browse_assets`, par pages de 2000. Les photos
    que le catalogue sait manquantes sont écartées. Un fichier que le disque a perdu depuis reste listé, et le
    dit à son ouverture.
  - **Ordre.** C'est l'ordre de parcours du catalogue, par nom caractère par caractère, celui de la grille du
    V1 : « c 10 » y passe avant « c 2 ». Le parcours d'un dossier, lui, est naturel. Les deux suivent le V1, mais
    ne se ressemblent pas : voir D21.
  - **Aucune écriture.** Un test lit trois fois une source et vérifie qu'aucun fichier n'apparaît à côté du
    catalogue en plus de ceux que la lecture du résumé y laisse déjà, et que le catalogue reste identique octet
    pour octet.
  - **Tests.** 4 tests : la liste d'une source et ses cas limites, l'absence d'écriture, et deux tests du shell
    sans fenêtre avec le vrai worker (clic sur une source puis parcours ; source vide puis fichier ouvert).
  - Reste ouvert :
    - Se déplacer au clavier dans la table des sources ouvre chaque source traversée.
    - Toute la liste d'une source est gardée en mémoire : un chemin par photo. Non mesuré sur une source de
      100 000 photos.
    - La barre latérale ne liste que les sources déjà scannées par le V1 ; les tests la remplissent à la main.
    - Les contrôles sur la vraie app (autotests, instantanés macOS) n'ont pas été rejoués depuis A5.

#### A7. Caméra à ressort (M1) — 1 j

- **Origine.** Lot M1 du plan mouvement de la branche `motion-renderer` (`docs/motion-and-canvas-plan.md`, commit
  `8695169`), bâti sur le V1. La v2 fait foi depuis le 29 novembre 2026 : le lot est porté ici, sur `PhotoView`.
- **Travail.**
  - **Moteur.** `viewport-engine/src/motion.rs` (`CameraFlight`) est un ressort critique exact : il ne dépend pas
    de la cadence et ne dépasse jamais la cible. Le zoom est interpolé en log2, et le centre suit le zoom : un point
    qui garde sa place à l'écran aux deux bouts la garde pendant tout le vol. À 18 rad/s, 95 % du trajet est
    couvert en environ 260 ms.
  - **`ViewportController::fly_to_camera`.** Le vol part de la pose affichée. Redemander la même destination ne
    change rien ; une autre destination courbe le vol sans perdre sa vitesse. Une transition minutée en cours est
    remplacée, et l'inverse. Toute manipulation directe arrête le vol là où il est. Le contrôleur gagne aussi
    `land_flight`, `is_flying` et `flight_target`. C'est un ajout pur : les transitions minutées du V1 ne
    changent pas.
  - **`PhotoView::apply_with(command, PhotoMotion)`.** `Travel` fait voler Ajuster, 100 %, la bascule et les pas
    de zoom vers la vue exacte que la même commande donne d'un coup. Des pas donnés pendant un vol s'additionnent.
    Les bornes ne s'appliquent qu'aux deux bouts. Glisser, la molette et le pincement arrêtent le vol là où il
    est. Un redimensionnement ou une autre photo le font atterrir. `apply` reste instantané.
  - **Gate de mouvement.** Le shell fait voler une commande donnée au pointeur (double-clic, menu, boutons). Au
    clavier (`window.last_input_was_keyboard()`), elle arrive d'un coup : une action fréquente ou faite au clavier
    ne s'anime pas.
  - **Mouvement réduit.** `viewport_surface::reduce_motion()` lit le réglage macOS. Il est appliqué au démarrage à
    GPUI (`cx.set_reduce_motion`) et à la vue, puis relu toutes les 500 ms avec la marge HDR, pour suivre un
    changement fait en cours de session. Avec lui, tout arrive d'un coup et un vol en cours atterrit.
  - **Présentation.** Une boucle tenue par le moteur (8,33 ms, pas plus de 50 ms par pas) présente chaque image du
    vol par `present_async`, sans images GPUI. Le chrome est redessiné une seule fois, à l'atterrissage, avec le
    zoom final.
- **Tests.**
  - `viewport-engine` : 4 tests du ressort et 5 du contrôleur (le vol atterrit exactement, une manipulation
    directe l'arrête, redemander ne relance pas, bornes de zoom, transition minutée et vol se remplacent).
  - `tests/photo_view_motion.rs`, 8 tests : le vol du double-clic atterrit sur la vue instantanée ; le détail
    sous le pointeur ne glisse pas ; retour à l'ajustement ; des pas qui s'additionnent ; un glisser arrête le
    vol ; mouvement réduit ; redimensionnement et nouvelle photo ; une commande sans effet ne vole pas.
- Reste ouvert :
  - La boucle suit une minuterie, pas la synchro de l'écran (`CAMetalDisplayLink`). À mesurer sur un écran
    ProMotion avant d'en faire un budget.
  - Pas d'inertie après un glisser, ni d'élastique aux bornes du zoom.
  - Le réglage du mouvement réduit n'est lu que sur macOS.
  - L'autotest ne mesure pas encore un vol : ses 122 commandes restent instantanées.

#### A8. Présentation de la photo en HDR (M2)

- En vue ajustée, `viewport-renderer` trace un rectangle arrondi anticrénelé et son ombre dans la passe image.
  L’anneau suit le contour lorsque le panneau photo a le focus. Le rayon et le flou diminuent pour les petites images.
- Le survol se teste sur le rectangle au repos. La photo monte de deux points au plus, dans la marge disponible.
  Avec « Réduire les animations », seule l’ombre réagit au survol. Le zoom d’inspection et le glisser conservent
  les coordonnées exactes de la caméra.
- La première texture d’une demande apparaît en fondu en lumière linéaire. Une texture de meilleure résolution
  ou recalculée pour une nouvelle marge HDR poursuit le même fondu. Le moteur partage la boucle de présentation
  du lot A7 pour la caméra, le survol et l’opacité.
- La texture et les mipmaps restent en Rec.2020 linéaire prémultiplié, en f16. Les couleurs du thème sont converties
  vers les primaires de sortie. La composition précède l’encodage PQ, sRGB ou P3.
- Le test GPU `fitted_surface_composites_in_hdr_and_inspection_keeps_exact_pixels` relit les pixels du rendu.
  L’exemple `bench_photo_surface` mesure la durée d’une image jusqu’à la fin du travail GPU sur une cible HDR 1080p.

#### A9. Grille, Canvas, Focus et Compare (M3)

- La barre de vues s’ouvre avec la session photo. La Grille et le Canvas présentent jusqu’à 24 photos par page.
  Le Canvas répartit les images en colonnes selon leurs proportions et conserve son déplacement et son zoom.
  L’édition des positions appartient au M4.
- Un clic sélectionne la photo et un double-clic la suit jusqu’en Focus. Compare affiche la photo active et
  sa voisine. « Fixer la référence » garde la seconde photo pendant la navigation. Maj-clic permet aussi de
  choisir cette référence dans la Grille, y compris avant de changer de page.
- Les vues partagent les rectangles affichés au moment du changement. La photo active part en premier, puis
  ses voisines démarrent par anneaux de 50 ms, jusqu’à huit anneaux. Le clavier et le mouvement réduit
  appliquent directement la destination.
- Les vignettes HDR sont préparées hors du fil d’interface, à 768 px de côté maximum. Le moteur compose
  les photos en f16 linéaire puis encode la scène pour l’écran. Focus reprend la texture de la photo ouverte.

#### A10. Édition du Canvas (M4)

- Sur la page de 24 photos, glisser une photo déplace la sélection. Maj-clic ajoute ou retire une photo.
  Maj-glisser depuis le fond trace un rectangle de sélection. Les quatre poignées redimensionnent le groupe
  en conservant les proportions. Échap interrompt le geste et glisser sur le fond déplace la caméra.
- Chaque geste validé ajoute une étape à l’historique du dossier ou de la source. Les boutons Annuler et
  Rétablir et leurs raccourcis fonctionnent après réouverture. Le journal SQLite réside dans les données de
  la v2. Les positions utilisent les coordonnées du Canvas et les chemins natifs des photos.
- Au-delà de 24 photos, le Canvas ouvre la collection dans son ensemble. Un R-Tree SQLite en mémoire,
  construit hors du fil d’interface, indexe les rectangles de la session et suit les modifications du journal.
  Une requête par rectangle monde alimente la vue. Au-delà de 96 candidats visibles, elle regroupe les photos
  en 12 × 8 cellules au maximum. Chaque cellule prend la couleur dominante de sa photo représentative.
  Double-cliquer sur une cellule la cadre. Le zoom, le déplacement de caméra et Ajuster permettent de naviguer
  entre l’ensemble et le détail. Les décodages portent sur les représentants ou les photos visibles.
- Le test GPUI ouvre un dossier de 50 000 entrées AVIF et vérifie le zoom, le déplacement et Annuler.
  Le benchmark optimisé `canvas_index` chronomètre séparément les requêtes de détail et de vue d’ensemble.
- Pendant le déplacement, les bords et les centres de la sélection s’accrochent à ceux des photos et cadres
  visibles à moins de 6 pixels logiques. Les guides disparaissent au relâchement ou à l’annulation du geste.
- « Nouveau cadre » entoure la sélection ou, si elle est vide, le centre de la vue. Saisir un titre et valider
  avec Entrée ou « Enregistrer ». Cliquer sur le titre pour le renommer, encadrer la sélection actuelle ou
  supprimer le cadre. Les cadres annotent une zone fixe du Canvas. Leur historique est commun à celui des photos.

### Piste B : mémoire et vitesse de décodage

#### B1. Budget mémoire du worker — 2 j

- **Travail.** Le worker estime le coût d'un décodage à partir de l'en-tête, avant de décoder. Il admet les
  décodages selon un budget total au lieu d'un nombre fixe de 2. Un décodage seul passe toujours. Valeur : D17.
- **Fait quand.** Un test montre que deux images de 100 MP ne se décodent pas en même temps. Le rapport de
  `scripts/v2-decode-measures.py` est publié avant et après.
- **État au 11 novembre 2026 : fait**, commit `d25168f`. D17 est décidée le même jour : 6 Gio.
  - **Estimation.** `media_decode::probe` lit le format et la taille d'un fichier avec le lecteur d'en-tête de
    chaque codec, sans décoder. Le coût est le nombre de pixels fois un facteur par format : les pics mesurés
    sur le worker en P2.6, en octets par pixel, arrondis d'environ 5 % vers le haut. De 22 pour un JPEG à 58
    pour un JPEG XL.
  - **Admission.** Le worker admet un décodage s'il tient dans ce que laissent ceux qui tournent. Un décodage
    seul passe toujours, quel que soit son coût : le budget borne ce qui tourne ensemble, il ne refuse jamais
    un fichier. Les décodages sont admis dans l'ordre des demandes, pour qu'un gros ne soit pas doublé sans fin
    par des petits. Un fichier dont l'en-tête est illisible compte pour tout le budget : il passe seul.
  - **En attente, un décodage ne garde rien.** Son fichier est relâché, puis relu à l'admission.
  - **Réglage.** `--memory-budget <octets>` sur le worker ; 6 Gio par défaut. L'app ne le règle pas encore.
  - **Ce que font 6 Gio avec deux images de 100 MP.** Les formats lourds s'attendent l'un l'autre : PNG
    16 bits, TIFF flottant, EXR, JPEG XL, JPEG 2000. Les formats légers se décodent encore ensemble, car leur
    paire tient dans le budget : JPEG, PNG 8 bits, AVIF, HEIC. Le critère du lot ne vaut donc que pour les
    formats lourds, ce qui est le but d'un budget en octets plutôt qu'en nombre.
  - **Mesure avant et après,** deux PNG 16 bits générés de 100 MP demandés ensemble au worker
    `release-v2-thin` :

    | Mesure                  | Avant    | Après, deux passages |
    | ----------------------- | -------- | -------------------- |
    | Pic du worker, un seul  | 3,17 Gio | 2,61 puis 3,17 Gio   |
    | Pic du worker, la paire | 6,17 Gio | 3,17 puis 3,17 Gio   |

    Les temps ne sont pas comparables : la charge de la machine a doublé entre les passages (17, puis 26 à 35).
    Le 2,61 Gio du premier passage « après » est du bruit, sous pression mémoire. Rapports :
    `artifacts/v2/bench/measures-b1-before.json`, `measures-b1-after-1.json` et `measures-b1-after-2.json`.

  - **Tests.** 6 tests de l'estimation : chaque fixture du dépôt qui se décode est sondée avec le même nombre de
    pixels, toutes familles confondues ; l'estimation couvre le pic mesuré de chaque format sans le dépasser de
    plus de 12 %. 5 tests du budget avec de vrais fils : attente, ordre, départ groupé. 1 test d'intégration :
    avec un budget d'un octet, le vrai worker décode quand même tout, l'un après l'autre.
  - Reste ouvert :
    - Les facteurs viennent d'images générées. Un fichier qui se compresse beaucoup moins bien coûte un peu
      plus que son estimation.
    - Les formats de l'`image` crate jamais mesurés (BMP, GIF, TGA…) prennent le facteur du TIFF flottant, le
      plus élevé de la famille.
    - Le pic d'un seul décodage n'a pas changé : c'est le lot B2.
    - Le décodage d'avance de l'app (lot A5) s'appuie sur ce budget depuis le 14 novembre 2026.

#### B2. Réduire le pic par format — 3 j

- **Travail.** Convertir par bandes, directement dans la région partagée, pour que les samples de la source et le
  f16 ne coexistent plus. `Prepared::convert_row` le permet déjà. Ordre : PNG 16 bits, TIFF flottant, EXR, puis
  JPEG XL et JPEG 2000 si leur décodeur le permet.
- **Fait quand.** Le pic à 100 MP est mesuré avant et après par format. Cible proposée : 2 Gio au plus pour PNG
  16 bits, TIFF et EXR, à confirmer par la mesure. Critère 3 inchangé (46 images), octets du V1 identiques.
- **État au 11 novembre 2026 : fait**, commits `afbad3f` et `8fc4c2a`. La cible de 2 Gio est tenue pour PNG
  16 bits, TIFF flottant et EXR. JPEG XL et JPEG 2000 ne sont pas atteints.
  - **Ce qui a changé.** Le pic d'un décodage était la somme des samples du codec, de l'image f16 et de la région
    partagée. Cinq changements, du plus général au plus particulier :
    1. Le worker convertit directement dans la région partagée (`RegionWriter`). L'image f16 n'existe plus qu'une
       fois. Vaut pour tous les formats : 0,75 Gio de moins à 100 MP.
    2. Le fichier est relâché dès que le codec a fini.
    3. PNG non entrelacé et TIFF en bandes simples sont décodés et convertis par bandes d'un mégapixel
       (`RowSource`). Les samples de l'image ne sont plus jamais tous en mémoire.
    4. Une image tournée est convertie bande par bande, chaque bande posée à sa place. Avant, tourner demandait
       une seconde copie de l'image entière. Vaut pour tous les formats, donc pour les photos en portrait.
    5. Un EXR en demi-flottants RVB sans alpha garde ses demi-flottants : 6 octets par pixel au lieu de 16.
  - **Pics à 100 MP,** un décodage dans le worker `release-v2-thin`, en Gio :

    | Fichier généré         | Avant        | Après        | Tourné, avant | Tourné, après |
    | ---------------------- | ------------ | ------------ | ------------- | ------------- |
    | PNG 8 bits             | 2,04         | 1,20         |               |               |
    | PNG 16 bits P3 (ICC)   | 3,17         | 1,69         | 3,92          | 1,70          |
    | PNG 16 bits PQ (cICP)  | 3,17         | 1,69         |               |               |
    | TIFF flottant 32 bits  | 4,10         | 1,88         | 4,85          | 1,89          |
    | EXR demi-flottants     | 3,50         | 1,82         |               |               |
    | JPEG                   | 1,85         | 1,11         | 2,60          | 1,11          |
    | WebP sans perte        | 2,26         | 1,51         |               |               |
    | AVIF 10 bits           | 2,39         | 1,64         |               |               |
    | HEIC sRGB, puis PQ     | 2,25 et 2,29 | 1,52 et 1,54 |               |               |
    | JPEG XL sRGB, puis PQ  | 4,38 et 5,05 | 4,20 et 4,30 |               |               |
    | JPEG 2000 8 et 16 bits | 4,62 et 4,65 | 4,61 et 4,65 |               |               |

    Après, les pics varient peu d'un passage à l'autre (PNG 16 bits : de 1,53 à 1,70 Gio sur six passages), sauf
    JPEG XL et JPEG 2000, dont le codec alloue selon l'ordonnancement de ses fils (JPEG 2000 : de 3,87 à 4,62 Gio,
    avant comme après). Rapports :
    `artifacts/v2/bench/measures-b2-before-turned.json` (worker compilé à `200d362`), `measures-b2-after.json`
    et `measures-b2-after-24mp.json` (à `8fc4c2a`, arbre propre). `measures-b2-step1.json` isole les
    changements 1 et 2.

  - **Temps.** Aucun format n'est nettement plus lent. Ancien et nouveau worker en alternance sur le même fichier
    de 100 MP, trois passages chacun, charge de la machine entre 20 et 34 ; meilleur temps en secondes :

    | Fichier       | Avant | Après |
    | ------------- | ----- | ----- |
    | PNG 8 bits    | 1,1   | 1,2   |
    | PNG 16 bits   | 0,8   | 0,7   |
    | TIFF flottant | 1,2   | 0,6   |
    | EXR           | 0,9   | 0,7   |
    | JPEG          | 1,2   | 1,1   |
    | WebP          | 3,6   | 2,3   |
    | HEIC          | 2,9   | 1,9   |
    | JPEG XL       | 4,5   | 4,0   |
    | JPEG 2000     | 11,9  | 11,7  |

    Le PNG 8 bits perd 0,1 s au meilleur temps ; ses médianes sont égales (1,19 et 1,20 s). Rapport :
    `measures-b2-old-new-timing.json`. Pour un JPEG tourné de 100 MP, deux passages donnent 1,5 et
    2,0 s avant, 1,7 et 2,6 s après : pas de gain de temps, peut-être une légère perte, dans le bruit de la
    charge.

  - **Mêmes pixels, au bit près.** Le chemin du worker (`decode_staged` puis `convert_into`) est comparé au
    décodage en une étape, que mesure le critère 3 :
    - toutes les fixtures du dépôt, les 8 mires et les sources du banc, dans les tests ;
    - le corpus : 61 fichiers identiques, 11 refusés par les deux chemins, 0 différent
      (`v2-decode-conformance staged <dossier>`, nouvelle sous-commande) ;
    - critère 3 : le rapport `artifacts/v2/conformance/b2-corpus.json` est identique à celui de P2.6, hors durées ;
    - V1 : 180 lignes de `v1-preview-hashes` identiques entre `200d362` et la tête (corpus et sources du banc).
      `PIPELINE_VERSION` ne bouge pas : aucun aperçu en cache ne change.
  - **Budget (B1).** La sonde dit lequel des deux chemins prend un PNG, un TIFF ou un EXR (`Probe::lean`), et ses
    facteurs sont les pics mesurés ici, le plus grand de 24 MP et 100 MP, arrondi de 5 % ou plus : 13 octets par
    pixel pour un JPEG, 22 pour un PNG 16 bits, 27 pour un TIFF en bandes, 21 pour un EXR en demi-flottants,
    49 pour un JPEG XL, 53 pour un JPEG 2000. Avec les 6 Gio de D17, deux PNG 16 bits, deux TIFF ou deux EXR de
    100 MP se décodent maintenant ensemble, et quatre JPEG. JPEG XL, JPEG 2000 et les chemins « image
    entière » s'attendent toujours.
  - **Tests.** 23 nouveaux : écriture en place de la région (3) ; égalité des deux chemins sur fichiers (9, dont
    PNG et TIFF sur plusieurs bandes, les 8 orientations, un PNG entrelacé, un PNG et un TIFF coupés au milieu
    de leurs pixels) ; bandes et orientations en boîte blanche (3) ; EXR (2) ; sonde (2) ; mires et sources du
    banc (3) ; un fichier coupé sur le vrai worker (1) : la région ne survit pas à l'échec.
  - **Erreur corrigée en route.** Le premier commit avait supprimé par accident deux tests existants de la
    sonde. Le second les rétablit tels quels ; la comparaison des noms de tests avec `200d362` ne montre plus
    que deux renommages voulus.
  - Reste ouvert :
    - **JPEG XL et JPEG 2000** restent au-dessus de 4 Gio : la mémoire est dans le codec, que ce lot n'atteint
      pas. La baisser demande de décoder par régions ou par tuiles. Le JPEG 2000 passe par un codec partagé
      avec le V1, gelé.
    - **Le fichier reste en mémoire** pendant un décodage par bandes : 0,56 Gio des 1,69 du PNG 16 bits, 1,12
      des 1,88 du TIFF. Lire le fichier au fil de l'eau l'enlèverait. La sonde et la détection de format
      prennent aujourd'hui le fichier entier.
    - **PNG :** environ 0,4 Gio au-delà du fichier et de la région ne sont pas expliqués. Pas de profil fait.
    - **Chemins non allégés,** qui gardent les facteurs de P2.6 : PNG entrelacé ; TIFF en tuiles, en plans ou
      CMJN ; EXR avec alpha ou en flottants 32 bits.
    - **Tourner une image se fait sur un seul fil :** 0,5 à 0,9 s de plus à 100 MP.
    - **D17 :** les 6 Gio n'ont pas bougé. Les nouveaux facteurs laissent passer plus de décodages à la fois ;
      baisser le budget est une décision qui te revient.
    - Le PSD de 100 MP est toujours refusé (D18).

#### B3. Vitesse du PQ et du JPEG 2000 — 2 j

- **Travail.** Profiler d'abord. Hypothèse pour le PQ : la conversion vers le linéaire se fait pixel par pixel avec
  des puissances. Si le profil le confirme, passer par une table ou par du SIMD. Pour le JPEG 2000, voir si le
  décodeur peut travailler par tuiles en parallèle.
- **Fait quand.** Benchmark JSON avant et après, sur la même machine. Critère 3 inchangé. Octets du V1 identiques
  (`v1-preview-hashes`). Sans gain mesuré, le lot se clôt par le profil et une explication.
- **État au 12 novembre 2026 : fait**, commits `4526f81` et `674268d`. Le JPEG XL en PQ se décode près de 3 fois
  plus vite (883 → 316 ms à 24 MP) et tous les formats convertis par nos propres boucles y gagnent. Le temps
  d'horloge du JPEG 2000 et du HEIC en PQ ne bouge pas : il est hors de notre code.
  - **Le profil d'abord** (`sample`, un décodage de 100 MP par format). L'hypothèse du plan n'était juste qu'à
    moitié :
    - **JPEG XL PQ :** oui, des puissances, et deux fois. `jxl-oxide` encode son rendu en PQ, puis nous le
      relinéarisions avec deux puissances f64 par échantillon : 36 % du décodage. S'y ajoutait l'entrelacement
      des plans, un échantillon à la fois sur un seul fil : 23 à 32 %.
    - **HEIC PQ :** non. 90 % du temps est dans `CGContextDrawImage` : ColorSync applique lui-même la courbe PQ
      (`vTransformTRC_PQ_EOTF_PlanarF_vec`), sur un seul fil.
    - **JPEG 2000 :** 77 à 95 % dans le décodeur d'entropie de `hayro-jpeg2000`, sur un seul fil. Le 16 bits a
      plus de plans de bits que le 8 bits, d'où l'écart. Le décodeur n'a ni option de parallélisme ni décodage
      par tuiles.
    - **Trouvaille non prévue :** pour un JPEG, la conversion de couleur coûtait plus de processeur que le
      décodeur lui-même. Chaque échantillon passait par un appel de fonction, qui divisait un code que les
      tables ne lisent jamais.
  - **Ce qui a changé.**
    1. Une boucle de conversion par type d'échantillon, sans appel ni division par échantillon. Vaut pour tous
       les formats. Mêmes pixels, au bit près.
    2. Un signal flottant non linéaire (JPEG 2000, JPEG XL, TIFF 32 bits) lit une courbe échantillonnée en 16 385
       points et interpolée, au lieu de calculer ses puissances. Hors de [0, 1], la courbe exacte reste.
    3. JPEG XL : la même courbe pour le PQ, et les plans lus directement sur tous les cœurs quand ils sont
       exactement ce qu'écrirait le flux de `jxl-oxide` (image droite, plans flottants, alpha au plus ; la
       première ligne du flux le confirme). Mêmes échantillons, au bit près.
  - **Ce qui change dans les pixels.** Seul le point 2 déplace des valeurs. Un test le borne : la courbe
    interpolée reste à moins de 2 % d'un pas de f16 de la courbe exacte, et sur 300 000 valeurs aléatoires par
    signal, 57 au plus changent, d'un seul pas de f16, jamais plus. `v2-decode-conformance hashes <dossier>`,
    nouvelle sous-commande, hache l'image décodée de chaque fichier : sur 159 fichiers (mires, fixtures, corpus,
    sources du banc), 12 sont refusés avant comme après, 15 changent, tous des signaux flottants non linéaires (8
    JPEG 2000, 5 JPEG XL, 2 TIFF 32 bits), et les 132 autres sont identiques au bit près. `PIPELINE_VERSION` passe
    à 2 : les aperçus en cache sont refaits.
  - **Mesures.** Un rapport pris avant et un autre pris après ne se comparent que machine au repos, et elle ne
    l'était pas (charge de 6 à 60 pendant le lot). `scripts/v2-decode-compare.py`, nouveau, fait tourner l'ancien
    et le nouveau binaire en alternance sur le même fichier, chacun passant en premier une fois sur deux, et
    relève le temps d'horloge du décodage et le temps processeur du processus. Ancien binaire : `4526f81`.
    À 24 MP, 6 passages chacun, charge de 6 à 14 (WebP et EXR : 12 passages, mesurés seuls) :

    | Fichier généré         | Horloge, meilleur temps (ms) | Processeur, médiane (s)   |
    | ---------------------- | ---------------------------- | ------------------------- |
    | JPEG                   | 183 → 144                    | 1,15 → 0,61               |
    | PNG 8 bits             | 239 → 183                    | 1,26 → 0,68               |
    | PNG 16 bits P3 (ICC)   | 129 → 88                     | 1,15 → 0,56               |
    | PNG 16 bits PQ (cICP)  | 136 → 84                     | 1,12 → 0,55               |
    | PSD                    | 189 → 135                    | 1,21 → 0,62               |
    | WebP sans perte        | 426 → 345                    | 1,67 → 1,05               |
    | TIFF flottant 32 bits  | 82 → 72                      | 0,89 → 0,77               |
    | EXR demi-flottants     | 143 → 128                    | 1,40 → 1,20               |
    | AVIF 10 bits sRGB / PQ | 224 → 178 / 199 → 172        | 2,47 → 1,92 / 2,38 → 1,85 |
    | HEIC sRGB              | 217 → 211                    | 1,09 → 0,97               |
    | HEIC PQ                | 789 → 787                    | 2,30 → 2,16               |
    | JPEG XL sRGB           | 459 → 184                    | 2,92 → 2,44               |
    | JPEG XL PQ             | 883 → 316                    | 8,52 → 3,83               |
    | JPEG 2000 8 bits       | 1 317 → 1 126                | 4,97 → 2,96               |
    | JPEG 2000 16 bits PQ   | 1 860 → 1 732                | 6,22 → 4,25               |

    À 100 MP, 4 passages, charge de 12 à 30 : JPEG XL PQ 5,4 → 1,7 s d'horloge (39,8 → 16,8 s de processeur),
    JPEG XL sRGB 2,2 → 0,85 s, JPEG 2000 16 bits 13,5 → 9,7 s (31,7 → 21,5 s de processeur), PNG 16 bits
    0,46 → 0,32 s, HEIC PQ 3,5 → 3,1 s. Aucun format ne consomme plus de processeur. Rapports :
    `artifacts/v2/bench/compare-b3-24mp.json` et `compare-b3-100mp.json` ; WebP, EXR et HEIC sont repris seuls
    dans `compare-b3-24mp-webp-alone.json`, `compare-b3-24mp-exr-alone.json` et
    `compare-b3-100mp-webp-alone.json`, leurs lignes des deux premiers rapports étant faussées par la charge.
    `measures-b3-before.json` et `measures-b3-after.json` existent aussi, pris à des charges différentes : ils
    ne servent que pour les pics de mémoire, inchangés.

  - **Le plan disait « le PQ coûte 2 à 3 fois le 8 bits ».** En JPEG XL, c'est maintenant 1,7 fois à 24 MP (316
    contre 184 ms). En HEIC, toujours 3,7 fois : ce n'est pas notre code. En JPEG 2000, 1,5 fois.
  - **Vérifications.** Critère 3 : 46 images passent, 0 échoue, mêmes verdicts qu'avant ; 7 lignes bougent, de
    0,0002 au plus (`artifacts/v2/conformance/b3-corpus.json`). Chemin du worker : 61 fichiers du corpus
    identiques au décodage en une étape, 11 refusés par les deux, 0 différent. V1 : les 180 hachages de
    `v1-preview-hashes` communs avec `200d362` sont identiques. Binaires : app 22 263 880 octets, worker
    8 528 472, sous leurs budgets. 61 suites de tests v2, 310 tests, dont 6 nouveaux (courbe interpolée 4,
    plans JPEG XL 2).
  - **Trois fausses pistes de mesure, pour qui refera ces mesures.** L'ancien binaire toujours en premier
    donnait au nouveau une machine déjà chargée : les formats décodés sur un fil paraissaient plus lents. Le
    temps processeur lui-même gonfle quand la charge pousse les fils sur les cœurs économes. Et le dernier
    fichier d'une longue série est mesuré sur une machine chaude. D'où l'alternance, les médianes, et les
    reprises isolées.
  - Reste ouvert :
    - **JPEG 2000 :** le temps d'horloge reste celui du décodeur d'entropie, sur un fil. Aller plus vite
      demande un autre décodeur (OpenJPEG décode sur plusieurs fils) : une dépendance native et un
      téléchargement, donc une décision (D22). Le codec est partagé avec le V1.
    - **HEIC PQ :** ColorSync convertit le PQ sur un fil. Deux pistes non essayées : dessiner l'image par
      bandes sur plusieurs fils, ou demander les pixels dans l'espace de la source et linéariser nous-mêmes.
      La seconde change le rendu des couleurs et demande de repasser le critère 3.
    - **AVIF :** notre conversion YUV vers RVB coûte plus de processeur que libdav1d. Non touchée.
    - **JPEG XL :** les images en entiers (sans perte) gardent le flux de `jxl-oxide`, un échantillon à la fois.
    - **Temps d'horloge à refaire machine au repos :** `target/b3-base/` garde l'ancien binaire, sinon le
      reconstruire à `4526f81`. Le profil vert du 14 novembre 2026 ne les donne pas : il ne compare pas deux
      binaires, et la machine était chargée.

### Piste C : outillage

#### C1. Environnement reproductible — 0,5 j

- **Travail.** `scripts/setup-worktree.sh` lie les `node_modules` de la racine et des quatre workspaces, et vérifie
  le `.venv`. `scripts/validate-local.mjs` contrôle d'abord la version de Python et les modules, et s'arrête sur
  une ligne claire. Rien n'est téléchargé.
- **Fait quand.** Dans un worktree neuf, le script puis `npm run verify:local -- --profile fast` passent.
- **État au 10 novembre 2026 : fait**, commit `c6c8288`. Dans un worktree neuf coupé de ce commit,
  `sh scripts/setup-worktree.sh` a lié les cinq `node_modules`, puis la suite `fast` a passé 7 groupes sur 7, sans
  PATH modifié, par `portly temp`, arbre propre. Le script refuse un `package-lock.json` différent de celui du dépôt
  principal et ne télécharge rien. Les contrôles Python suivent une seule règle, dans
  `scripts/python-environment.mjs` : `INFINITE_VIEWER_PYTHON` ou `ATLAS_PYTHON`, puis le `.venv` du checkout, puis
  celui du dépôt principal, puis `python3`. `validate-local.mjs` et `run-local-gates.mjs` vérifient une fois
  Python 3.11 ou plus, `jsonschema` et `PIL`, et s'arrêtent sur une ligne qui cite `requirements-dev.txt`. Le
  `python3` 3.9 de Portly, forcé en essai, donne bien cette seule ligne. Deux tests de régression,
  `python-environment` et `setup-worktree`, sont dans `validate-local.mjs`. Les liens sont ignorés par `.gitignore`.
  Reste ouvert : les liens ajoutés à la main dans `.git/info/exclude` le 7 novembre sont devenus inutiles, mais
  ce fichier est partagé par tous les worktrees, et ce lot n'y a pas touché.

#### C2. Les gates disent ce qu'ils ont couvert — 1 j

- **Travail.** Le profil `v2` enregistre le nombre de tests lancés et sautés, et si le corpus était présent. Un
  test qui dépend du corpus l'annonce quand il est sauté.
- **Fait quand.** `local-gates-v2.json` porte ces trois valeurs. Un passage sans corpus se voit dans le rapport.
- **État au 14 novembre 2026 : fait**, commit `b4e139b`, à une réserve près : le profil `v2` complet n'a pas été
  relancé, donc aucun `local-gates-v2.json` ne porte encore ces valeurs. Le relevé est prouvé par ses tests et par
  un passage réel de ses deux étapes nouvelles, sans celles qui ouvrent l'app.
  - **Un trou trouvé en route.** La liste de paquets du profil avait dérivé de celle des alias `cargo v2-*` :
    `media-transport`, `decode-worker` et `preview-cache` n'étaient ni lintés ni testés par le profil vert. Ils y
    sont revenus, et le contrat d'automatisation compare maintenant les deux listes.
  - **Tests comptés.** Le lanceur lit le résumé de Nextest : tests lancés, réussis, échoués, sautés. Une étape de
    test qui réussit sans résumé échoue : un vert dont on ignore la couverture est ce que ce lot supprime.
  - **Gate du corpus,** `python3 scripts/v2-gates.py corpus`, nouvelle étape du profil sur tous les OS :
    - le critère 3 sur chaque photo, par le harnais de la phase 2 ;
    - le chemin du worker contre le décodage en une étape, au bit près ;
    - échec si une image manque le critère 3, diffère, ou n'a pas l'empreinte du manifeste ; sur macOS avec le
      corpus entier, échec aussi sous 46 images au critère 3, le niveau de fin de phase 2.
  - **Sans corpus,** le gate sort avec le code 77 et dit ce qu'il n'a pas vérifié. Le lanceur marque l'étape
    « sautée », jamais « réussie », et le profil reste vert : l'absence se voit, elle ne bloque pas.
  - **Dans le rapport,** `coverage` porte `testsRun`, `testsSkipped` et `corpus`, qui vaut `present`, `partial`
    (des fichiers manquent), `absent` ou `not-run` (une étape antérieure a échoué). S'y ajoutent le nombre
    d'images et les comptes du critère 3. La console finit par les mêmes faits, en deux lignes.
  - **Passage réel des deux étapes,** par le lanceur : 310 tests lancés, 310 réussis, 1 sauté, sur les 11 paquets ;
    corpus présent, 68 images, 46 au critère 3, 0 échec, 61 identiques par le chemin du worker. Sans la variable :
    étape sautée, « photo corpus ABSENT ».
  - **Tests.** Contrat d'automatisation : formes du résumé de Nextest (réussi, interrompu, coloré, instable, sans
    résumé), sens de chaque code de sortie, relevé de couverture dans les cas présent, partiel, absent et
    interrompu, et les mêmes chemins avec de vrais processus. Auto-test des gates : 12 cas du gate du corpus.
  - Reste ouvert :
    - Le premier profil vert complet avec ce relevé a tourné le 14 novembre 2026 : 321 tests, corpus présent.
      Lance-le toujours avec `INFINITE_VIEWER_V2_CORPUS` défini, sinon il dira que les photos n'ont pas été
      vérifiées.
    - Seul le profil `v2` compte ses tests. Les profils du V1 ne le font pas.
    - Le gate du corpus demande `djxl` et `ffmpeg`, comme le harnais : quatre fichiers leur sont comparés.

#### C3. Octets du V1 vérifiés dans `fast` — 1 j

- **Travail.** Le critère 2 de la phase 2 n'a été prouvé qu'une fois, à la main. Versionner les hachages de
  `v1-preview-hashes` sur les fixtures du dépôt, et les comparer dans un test. Couvrir aussi
  `decode_image_with_cancel`, sauf le JPEG 2000, qu'il lit maintenant.
- **Fait quand.** Le test échoue si un codec change un octet du V1. Le fichier ne contient que des hachages.
- **État au 14 novembre 2026 : fait**, commits `c84c60f` (correction du V1) et `412137b`.
  - **Le test,** `crates/media-worker/tests/v1_bytes.rs`, décode chaque fixture du dépôt par le V1 : les deux
    aperçus que montre le viewer (4096 et 512 px) et l'image entière. Il compare leurs hachages à ceux du relevé
    `tests/v1-bytes/macos-aarch64.txt` : 36 fixtures, 108 lignes, des noms et des hachages seulement. Un refus
    est relevé comme tel, pour qu'un refus qui devient un décodage se voie aussi.
  - **Dans `fast`,** nouvelle étape, 23 s une fois compilée. Une différence est nommée par fixture et par
    chemin. Sur une plateforme sans relevé, le test est ignoré et l'étape le compte comme sauté.
  - **Preuve qu'il mord.** Un seul bit changé dans le codec PSD fait échouer 15 chemins ; un relevé auquel il
    manque une ligne, ou qui en a une de trop, échoue aussi.
  - **Contre `7203cb0`, avant la phase 2 :** 104 hachages sur 108 sont identiques. Les 4 autres sont l'image
    entière des fixtures JPEG 2000, refusée alors et décodée maintenant, comme prévu. Le critère 2 est donc
    rejoué, et étendu à l'image entière. Les hachages sont les mêmes en compilation debug et optimisée.
  - **Un défaut du V1 trouvé par le test, et corrigé.** Demander l'image entière d'un RAW ou d'un SVG faisait
    agrandir la source jusqu'à 65 535 px de côté, 17 Go de pixels pour une source carrée, avant de répondre
    « pleine résolution indisponible ». Les deux fixtures concernées, de 32 et 40 px, ne revenaient jamais. Le
    défaut date d'avant la phase 2. La réponse est la même et arrive maintenant avant le travail ; les aperçus
    ne changent pas. Test de régression : le refus vient en moins de 5 s pour un DNG, un SVGZ et un SVG.
  - Reste ouvert :
    - Un seul relevé existe, pour macOS sur Apple Silicon. Sous Linux et Windows le test est ignoré tant que
      personne n'y a enregistré le sien.
    - Les fixtures HEIC et AVIF passent par ImageIO : une mise à jour de macOS peut changer leurs octets. Le
      relevé se refait alors avec `INFINITE_VIEWER_V1_BYTES_UPDATE=1`, et le commit dit pourquoi.
    - Le dépôt n'a pas de fixture PNG, WebP, GIF ni BMP : ces chemins du V1 ne sont pas couverts.
    - Effet de bord de la correction : un RAW dont l'aperçu embarqué est illisible répond maintenant « pleine
      résolution indisponible » au lieu d'une erreur de décodage, pour une demande d'image entière.
    - Le V1 agrandit toujours un petit aperçu de RAW jusqu'au côté demandé (32 px vers 4096 px). C'est son
      comportement, relevé tel quel ; le plafond de 4096 px le rend sans danger.

#### C4. Monter gpui-kit de 0.8.0 à 0.9.1 — 1 j, après accord

- **Travail.** Un changement à part, comme le veut l'ADR 0035. Vérifier que le patch D5 s'applique à la version de
  GPUI que la 0.9.1 épingle. Comparer démarrage, mémoire et taille avant et après.
- **Fait quand.** Profil vert avant et après, avec les deux rapports bruts. Ce lot télécharge des crates : il
  attend l'accord explicite.
- **État : fait le 15 novembre 2026**, commit `c904f7f`, rien n'est poussé. Téléchargement accordé le 14 novembre.
  - **Versions.** `gpui-kit` 0.8.0 → 0.9.1, qui épingle `gpui-pre` 0.3.12 (zed `d2a4fb6`) au lieu de 0.3.9. `wgpu`
    reste à 30.0.1. 58 crates téléchargées, depuis crates.io seulement.
  - **Le V1 ne bouge pas.** Son arbre de dépendances et de fonctionnalités est identique avant et après
    (4 076 lignes de `cargo tree`, aucune différence). La résolution par défaut montait les crates ICU de 2.3 à
    2.4, et le V1 les partage : `icu_segmenter` est retenu à 2.3.0 pour l'éviter. Le gate des octets du V1 passe.
  - **Patch D5 : il s'applique encore, mais sur un renderer réécrit.** GPUI est passé à `objc2-metal` et dessine
    maintenant ses images courantes dans le drawable que lui donne un `CAMetalDisplayLink`. Le patch est la même
    règle au même endroit, la fin de `MetalRenderer::draw`. L'autotest le confirme : 114 images de mise en page
    sur 114 et 236 images de redimensionnement sur 236 dans la transaction de l'hôte, comme avant.
  - **Un second patch, imprévu.** `gpui-pre-macos` 0.3.12 appelle trois fois `Option::map_or_default`, que Rust
    1.96 n'a pas : 1.97.1 le refuse, 1.99.0 l'accepte. La chaîne d'outils est épinglée à 1.96.0 et partagée avec
    le V1 gelé, donc elle ne bouge pas. `third_party/gpui-pre-macos` reprend la crate publiée avec ces trois
    appels écrits `.map(..).unwrap_or_default()`. Il part dès que la chaîne d'outils monte (D23, décidée).
  - **Ce que l'API a cassé chez nous.**
    - `KeyBinding::new` demande une chaîne statique aux modificateurs explicites, et ne résout plus
      `secondary-` : il aurait paniqué au démarrage. Le keymap de l'app charge ses raccourcis par l'app
      (`KeyBinding::load`), qui résout `secondary-` selon l'OS. La table de `ui-kit` écrit `cmd` ou `ctrl`.
    - `ScrollWheelEvent` et `on_scroll_wheel` s'appellent `ScrollEvent` et `on_scroll`.
  - **Profil vert avant et après,** tous deux 12 étapes sur 12, 321 tests, corpus présent, mêmes comptes pour
    le critère 3 (46) et le chemin du worker (61 identiques, 0 différente). Dump AX et parcours de focus
    identiques à leurs versions suivies. Rapports bruts : `artifacts/v2/c4-gpui-kit-0.9.1/before/` et `after/`.
  - **Démarrage, mémoire et taille.** Les deux profils ont tourné sous des charges différentes, donc leurs temps
    ne se comparent pas. La comparaison vient de lancements alternés des deux binaires `release-v2-thin`, vingt
    chacun, l'ordre alternant aussi (`artifacts/v2/c4-gpui-kit-0.9.1/compare-startup.json`) :

    | Mesure                          | 0.8.0    | 0.9.1    |
    | ------------------------------- | -------- | -------- |
    | Premier rendu, p50              | 194,6 ms | 194,4 ms |
    | Premier rendu, p95              | 306,0 ms | 243,6 ms |
    | Mémoire au repos, p50           | 57,9 Mio | 58,0 Mio |
    | Binaire de l'app, sans symboles | 22,28 Mo | 22,63 Mo |

    Le démarrage et la mémoire ne changent pas. Le binaire prend 0,35 Mo et reste à 2,4 Mo de son budget. La
    machine était chargée (charge moyenne de 23 à 44) : le p95 dit la charge, pas la version.

  - Passent : `cargo fmt`, `cargo v2-clippy`, le Clippy du V1, `cargo v2-test` (321), les deux
    `scripts/v2-cross-clippy.sh`, `npm run format:check`, la suite `fast` (8 groupes sur 8, arbre propre) et le
    profil vert.
  - Reste ouvert :
    - D23 est décidée le 15 novembre 2026 : le patch de `gpui-pre-macos` reste, la chaîne d'outils ne bouge pas.
    - La courte passe VoiceOver que l'ADR 0035 demande à chaque montée de version : elle te revient.
    - M3 à l'écran, pour confirmer de visu que la couture ne revient pas avec le nouveau lien d'affichage.
    - Les notices de distribution ne partent que des paquets du V1 : rien n'est à régénérer, et la v2 reste à y
      ajouter avant de la distribuer.

### Piste D : ce qui te revient

Ces points ne sont pas pour Opus :

- **M7 d'abord**, puis M1 à M6 et la passe VoiceOver A1 à A11. M7 seul peut rouvrir l'architecture, donc il passe
  avant A3.
- Le dossier HEIC de R1, pour clore les critères 3 et 4 de la phase 2.
- D2, D12, D13, et les décisions de la section 6.

### Piste E : spike Native Shell — 3 j au plus, si D16 est oui

GPUI Kit est déjà la base du chrome. La question est d'y ajouter ou d'y substituer Native Shell (NSH), version 0.4.0,
de la même équipe. NSH dessine avec les vues de chaque OS (AppKit, GTK 4, Win32), et se laisse aussi embarquer dans
une app GPUI Kit.

Le spike répond à sept questions, sur une branche jamais fusionnée :

1. La couche de `viewport-surface` peut-elle être une vue native enregistrée dans une fenêtre NSH, avec l'EDR ?
2. Le redimensionnement est-il atomique sans le patch D5 ?
3. VoiceOver annonce-t-il les contrôles sans l'aide de `forward_accessibility_focus` ?
4. Démarrage, mémoire au repos et taille : mieux ou moins bien que 163 ms, 56,3 Mio et 21,5 Mo ?
5. Peut-on écrire le chrome en Rust seul, sans moteur JavaScript dans le binaire ?
6. Les tests sans fenêtre couvrent-ils ce que couvrent `ui_kit::testing`, l'instantané AX et le parcours de focus ?
7. Les backends GTK 4 et Win32 compilent-ils depuis le Mac, comme le fait `v2-cross-clippy.sh` ?

**Sortie :** un rapport avec ces sept réponses et une recommandation. Un non à la question 1 ou 5 clôt le spike.

### Profil vert complet du 14 novembre 2026

`INFINITE_VIEWER_V2_CORPUS=… npm run quality:v2`, au commit `6c0e005`, arbre propre. Le premier passage complet
depuis le lot A1.

- **Résultat : vert, 12 étapes sur 12, en 9 min 15 s.** Rapport : `artifacts/validation/local-gates-v2.json`.
- **Ce qui a été couvert.** 321 tests lancés, 321 réussis. Un test est sauté par le lanceur : une mesure de
  `media-transport` marquée `ignore`, qui prend 800 Mo de mémoire partagée. Corpus présent, 68 images, aucune
  manquante.
- **Corpus.** Critère 3 : 46 images le tiennent, 0 échoue, 3 sont à lire avec leur tolérance, 1 n'est pas
  mesurable. Chemin du worker : 61 images décodées à l'identique, 11 refusées des deux côtés, 0 différente.
- **Couche native.** Les deux autotests passent, sans image puis avec une image et la caméra : 236 images de
  redimensionnement sur 236 présentées dans la transaction de l'hôte, aucun événement reçu par la couche, 179
  présentations asynchrones en 3 s, 122 commandes de vue présentées.
- **Accessibilité.** Le dump `NSAccessibility` (27 nœuds) et le parcours de focus (18 pas) sont identiques à
  leurs versions suivies. Le doute laissé par A1 et A2 est levé.
- **Budgets,** sur le binaire `release-v2-thin` :

  | Mesure                           | Valeur               | Budget | 26 octobre (phase 1) |
  | -------------------------------- | -------------------- | ------ | -------------------- |
  | Premier rendu, p50               | 225,3 ms             | 250 ms | 163,6 ms             |
  | Premier rendu, p95               | 407,2 ms             | 600 ms | 206,4 ms             |
  | Premier rendu, p99 et maximum    | 464,7 ms et 479,1 ms | sans   | —                    |
  | Mémoire au repos, p50            | 58,2 Mio             | 64 Mio | 57,2 Mio             |
  | Binaire de l'app, sans symboles  | 22,28 Mo             | 25 Mo  | 24,40 Mo             |
  | Binaire du worker, sans symboles | 8,53 Mo              | 10 Mo  | —                    |

  20 lancements, 5 relevés de mémoire. Rapport brut : `artifacts/v2/local-gates/startup-memory-size-macos.json`.

- **La machine n'était pas au repos.** Charge moyenne de 15 au lancement et de 37 à la fin : un émulateur
  Android tournait, et le profil compile lui-même pendant cinq minutes. Les budgets tiennent malgré cela, mais le
  premier rendu est à 25 ms de son budget en p50. Cette exécution ne dit pas quelle part des 62 ms de plus
  qu'en phase 1 vient de la charge et quelle part vient de ce que l'app lie depuis (worker, cache, renderer). À
  refaire machine au repos avant de conclure, dans un sens ou dans l'autre.
- **Reste ouvert :**
  - Le temps de premier rendu machine au repos, pour savoir s'il a réellement monté depuis la phase 1.
  - Les vérifications humaines M1 à M7 et VoiceOver A1 à A11 : le profil ne les remplace pas.
  - Le profil ne mesure ni le temps d'ouverture d'une photo, ni la navigation, ni la mémoire avec une photo
    affichée : ce sont `measure-open` et `measure-browse`, publiés sans budget.

## 4. Ordre et parallélisme

```text
C1 ──▶ A1 ──▶ A2 ──▶ A3 ──▶ A4 ──▶ A5 ──▶ A6
        │
        └──▶ B1 ──▶ B2
C2, C3 et B3 : à tout moment, un seul lot à la fois par ensemble de fichiers
C4 et E : après A6, avant la phase 5
```

- B1 et B2 touchent `decode-worker` et `media-decode` ; A3 et A4 touchent le renderer et l'app. Ils peuvent aller
  en parallèle, dans des worktrees séparés.
- B2 et B3 touchent tous deux `media-decode` : l'un après l'autre.
- Total de la piste A : environ 12 jours d'agent. Pistes B et C : environ 9,5 jours.

## 5. Règles pour l'exécutant

`AGENTS.md` et l'ADR 0035 s'appliquent en entier. S'y ajoutent des règles que ces documents ne portent pas :

- **Rien n'est poussé, rien n'est téléchargé sans accord explicite**, crates compris. Les branches de spike et de
  Codex ne sont jamais fusionnées.
- **Le V1 est gelé.** Seules les corrections de crates passent, chacune avec son test de régression. Un lot qui
  touche un codec partagé prouve que les octets du V1 n'ont pas bougé.
- **Un budget ne bouge jamais sans les rapports bruts d'avant et d'après, et une décision humaine.**
- **Commandes longues :** `portly temp '<commande>' --path <chemin absolu> --timeout 30m`, puis `portly wait`. Les
  tâches temporaires n'héritent pas de l'environnement : passer `--corpus` ou `INFINITE_VIEWER_V2_CORPUS` dans la
  commande.
- **Comparer deux versions du décodage :** `scripts/v2-decode-compare.py`, l'ancien et le nouveau binaire en
  alternance. Sur une machine chargée, lire le temps processeur, pas le temps d'horloge.
- **Journaux :** `portly wait` ne rend que les 500 dernières lignes. Le code de sortie fait foi ; pour compter ou
  relire des tests, rediriger la sortie de la commande vers un fichier.
- **Suite `fast` :** dans un worktree neuf, `sh scripts/setup-worktree.sh` une fois, puis
  `npm run verify:local -- --profile fast`. Le PATH n'a plus à être modifié : la suite prend le `.venv` du checkout
  ou du dépôt principal.
- **Profil vert :** `npm run quality:v2`, seulement quand l'utilisateur dit que la machine est au repos. Un test
  instable reste rouge.
- **Avant de commiter un lot :** `cargo fmt`, `cargo v2-clippy`, Clippy du V1, `cargo v2-test`, les deux
  `scripts/v2-cross-clippy.sh`, `npm run format:check`, la suite `fast`.
- **Artefacts :** sous `artifacts/v2/`, sans chemin local, sans secret et sans octet d'image.
- **Chaque lot met à jour ce plan :** état du lot, mesures, et ce qui reste ouvert.

## 6. Décisions attendues

| #   | Décision                                           | Proposition                                                                                                                                                                                                                                                    |
| --- | -------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D15 | Tranche verticale avant le renderer complet        | **Décidée le 10 novembre 2026 : oui.** La piste A passe avant les tuiles, BC7 et les 100 000 vignettes                                                                                                                                                         |
| D16 | Spike Native Shell                                 | Oui, borné à 3 jours, après A6 et avant la phase 5 ; pas de bascule avant son rapport                                                                                                                                                                          |
| D17 | Budget mémoire du worker                           | **Décidée le 11 novembre 2026 :** 6 Gio, un décodage seul toujours admis                                                                                                                                                                                       |
| D18 | PSD de 100 MP, refusé par la limite de `psd-codec` | Laisser en place tant que le V1 existe : la limite est partagée                                                                                                                                                                                                |
| D19 | Opérateur de compression des hautes lumières       | Appliquée telle que proposée en A3 (EETF BT.2390 sur la plus grande composante Rec.2020) ; à valider à l'œil                                                                                                                                                   |
| D20 | Budget de mémoire avec une photo affichée          | Mesuré le 14 novembre 2026 : 518 Mio pour une photo de 24 MP, après suppression de 160 Mio évitables. Garder 64 Mio pour la fenêtre vide ; fixer un budget « une photo affichée » demande de choisir entre texture f16 pour tout et texture 8 bits pour le SDR |
| D21 | Ordre des photos d'un dossier                      | Garder les deux ordres du V1 tant qu'il existe : naturel et sensible à la casse dans un dossier, par nom simple dans une source. Un ordre unique, comme le Finder, demande une politique v2                                                                    |
| D22 | Décodeur JPEG 2000 sur plusieurs fils              | Garder `hayro-jpeg2000` pour l'instant : OpenJPEG irait plus vite, mais c'est une dépendance native à télécharger et le codec est partagé avec le V1                                                                                                           |
| D23 | Rust 1.96 et GPUI 0.3.12                           | **Décidée le 15 novembre 2026 : garder le patch** de trois lignes de `gpui-pre-macos` tant que le V1 est gelé ; le retirer quand la chaîne d'outils monte à 1.99 ou plus                                                                                       |
| D24 | Arrêter un codec déjà lancé                        | Tuer et relancer le worker quand la tâche abandonnée est la seule en cours ; sinon rester à l'arrêt coopératif, qui ne gagne rien sur JPEG XL et JPEG 2000                                                                                                     |
| C4  | Téléchargement de gpui-kit 0.9.1 et de ses crates  | **Accordé le 14 novembre 2026, lot fait le 15.**                                                                                                                                                                                                               |

## 7. Risques

| Risque                                                    | Parade                                                                                |
| --------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| M7 échoue : pas d'EDR à travers une fenêtre non opaque    | M7 passe avant A3 ; un échec rouvre l'ADR 0035, et rend le spike E prioritaire        |
| Une image affichée casse l'atomicité du redimensionnement | A4 rejoue les gates de la phase 1 avec une image, pas seulement avec la mire          |
| La texture de 64 MP et ses mipmaps pèsent trop sur le GPU | Plafond en pixels dès A3 ; mesure de mémoire de D20 ; tuiles en phase 3               |
| La tranche verticale crée du code que la phase 3 jettera  | `ImagePass` reste une passe parmi d'autres ; les tuiles la remplacent sans toucher A4 |
| Le PQ lent ne vient pas de la conversion                  | B3 commence par un profil, et peut se clore sans changement de code                   |
| NSH est jeune : version 0.4.0                             | Le spike épingle une version et reste hors de la branche principale                   |

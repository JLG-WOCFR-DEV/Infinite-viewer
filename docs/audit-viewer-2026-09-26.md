# Infinite Viewer — bilan de débogage du 26 septembre 2026

Base Git : `0091fa58ab0a508e0ac30a0a1aee6aed6bbe2c8f`, avec un chantier local non commité
important déjà présent. Les résultats portent sur ce checkout, pas sur HEAD seul. Aucun commit,
push, changement de dépendances ou publication pendant ce bilan.

## Diagnostic produit

Le Viewer dispose d'un périmètre fonctionnel conséquent : catalogue local, Grille/Canvas/Photo,
comparaison, classement, recadrage non destructif, renommage réversible, raccourcis et menus natifs.
L'architecture sépare toujours le chrome React, le moteur Rust/wgpu et le worker média.

Le besoin immédiat est de stabiliser et qualifier ces parcours. La capture système, l'annotation
et l'assistance IA au renommage restent des chantiers distincts. Le bundle de distribution est
toujours désactivé dans la configuration Tauri.

Les anciens bilans ne décrivent plus exactement le code : des vignettes Photo, un réglage
Zoom/Défilement de la molette et une comparaison à détail lié sont maintenant présents. Leur
présence dans le code ne vaut pas qualification native. Le présent bilan conserve ces choix
existants et ne réouvre pas leur conception.

## Défauts reproduits et corrections

### Comparaison : préférence perdue entre le store et l'application

`app.tsx` consommait `stores.compareLinked`, absent de `useApplicationStoreBindings`.
Le typecheck échouait deux fois ; le test ajouté rendait `undefined` au lieu de `true`.
La préférence du store est maintenant exposée par le hook. Le bouton et la synchronisation
native peuvent consommer la même valeur. Aucun état caméra n'est déplacé vers React.

Régression au niveau du vrai hook avec React et les stores réels, sans mock du sélecteur :
`apps/desktop/src/hooks/use-application-store-bindings.test.ts`.
Preuves : `compare-binding-before.log`, `compare-binding-after.log`, `typecheck-after.log`.

### Contrôles locaux : deux attentes devenues obsolètes

Le validateur du recadrage exigeait l'ancien couple `draft/setDraft`, alors que le brouillon
est maintenant associé à une localisation. Il vérifie désormais cet état et son filtrage par
localisation, en conservant Apply/Cancel, l'aperçu non destructif et les fixtures géométriques.

Le validateur qualité exigeait un lancement de Vite par CLI supprimé lors de la correction
d'isolation du serveur. Il vérifie désormais le serveur possédé par le runner : écoute locale,
port strict réellement alloué, transmission au navigateur et fermeture. Le lancement WDIO
direct par Node et l'absence de shell restent vérifiés. Les quatre tests du serveur passent.

Les deux validateurs échouaient avant leur correction et passent après. Aucun seuil de
performance ni règle de lint n'a été assoupli.

### Couleur : dérive des gris dans la conversion JPEG Display P3

Le test ajouté au convertisseur réel reproduit une perte de vert : `[15, 15, 15, 127]`
devient `[15, 14, 15, 127]`. La matrice utilisait `1` au lieu de `1.0420569547` pour
le coefficient vert→vert. Ce terme provient de la composition Display P3→XYZ→sRGB
des [matrices de référence W3C](https://www.w3.org/TR/css-color-4/#color-conversion-code).

Correction limitée à ce coefficient dans `crates/media-worker/src/color_convert.rs` ; le
travail couleur préexistant est conservé. La régression couvre les 256 gris et la conservation
de l'alpha. Le défaut a été reproduit dans `color-before.log` avant correction ; les 41 tests
du worker passent après correction (`color-after.log`).
Cela ne qualifie ni tous les profils ICC ni la chaîne écran complète.

## Reprise locale sans Grok — corrections complémentaires

Après la demande de reprise sans Grok, deux défauts supplémentaires ont été reproduits puis corrigés.

- **Synchronisations concurrentes :** le chrome acceptait les retours de requêtes anciennes.
  Trois tests reproduisaient le faux signal d'annulation, l'écrasement d'un résultat récent et
  l'envoi tardif d'une scène ancienne. `viewport-sync-runner.ts` suit maintenant la génération
  courante et ignore les retours périmés, sans filtrer les messages d'erreur. Une erreur de la
  requête courante reste visible et conserve le mécanisme de reprise. Les cinq tests passent.
- **Vignettes Photo absentes au premier décodage :** l'ingestion native persistait l'aperçu mais
  n'informait plus le store de son chemin. Le rail restait donc sur le nom du fichier. La notification
  `viewport://preview-cached` transporte uniquement identité, révision géométrique et chemin relatif.
  Le listener est installé avant la soumission des décodages ; les métadonnées périmées, les chemins
  impropres et les doublons sont ignorés. Sept tests couvrent le raccordement au rail et ces exclusions.
  L'E2E natif échouait avant correction sur les trois images non chargées ; il passe après reconstruction.

Une reprise isolée de Photo a ensuite échoué : le test précédent avait bénéficié du cache
rempli par la spec d'aperçu. Ce rouge est conservé dans `rail-bounds.log` et n'est pas requalifié
en succès. La régression `scheduling.test.ts` reproduit la demande limitée aux indices 0 et 1,
alors que le rail affiche aussi 2 à 8. La planification ajoute maintenant les vignettes du rail
à 160 px, en priorité `cache`, sans doublonner les LOD déjà demandés ni changer la limite de
24 jobs. Rail masqué : aucun travail supplémentaire. Photo isolé à froid passe après ce second
correctif (`rail-cold-after.log`). Le test vérifie aussi que les cellules restent dans les limites
de leurs conteneurs ; l'aspect de bord inférieur vu dans les captures reste à distinguer de la
composition native, sans correction de mise en page spéculative.

Le benchmark `photo-scheduling.json` mesure cette fonction compilée/minifiée, après échauffement
V8, sur 512 éléments et 20 000 échantillons par scénario : p95 10,125 µs rail masqué et 10,542 µs
rail visible (6 puis 20 candidats). Il couvre uniquement la génération de candidats, pas le coût
du décodage ni le temps d'affichage. Aucun budget de performance n'a été modifié.

Recette système à 00:57–00:58 UTC : l'image Metal et les trois vignettes sont visibles ; deux
vrais doubles-clics produisent Ajuster → 100 % immersif → Ajuster. Le journal affiche **0 erreur**,
6 décodages réussis et aucun échec worker. Les deux avertissements proviennent du plugin E2E.
La capture WebDriver seule ne montre toujours pas les pixels de la surface Metal ; le contrôle
Computer Use est distinct. Le défaut du transport double-clic WebDriver reste ouvert et n'a pas
été masqué par le test natif ciblé.

Contrôles de cette reprise : 527 tests npm (434 desktop, 47 contrats, 7 UI, 39 infrastructure),
55 E2E navigateur, 4 tests natifs répartis sur aperçu/Photo/menus. Rust desktop all-features :
114 réussis, 1 ignoré préexistant. Clippy workspace passe. React Doctor changed retrouve 84/100,
15 avertissements, après suppression d'une allocation de Promise inutile dans l'initialisation d'un ref.
Les validateurs de planification et de Photo compilent désormais aussi leurs imports locaux (le rayon du rail est partagé),
et conservent leurs assertions de visibilité et de budget en ajoutant le cas Photo à froid.
Les six scénarios du benchmark release passent (`release-debug-after.json`), budgets inchangés ;
les mêmes limites de mesure sur checkout sale s'appliquent.
Les 36 validateurs locaux, oxlint, oxfmt, rustfmt et diff-check finaux passent (Portly
`tmp_336a0dd4`). Aucun serveur de recette n’est laissé ouvert.

## Vérifications actuelles

Les jobs sont supervisés localement par Portly. Journaux sous `artifacts/audit-2026-09-26/`.

| Contrôle                           | Résultat                                                                                             |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------- |
| TypeScript                         | Vert après correction du raccordement de comparaison                                                 |
| Tests npm initiaux                 | 420 desktop + 47 contrats + 7 UI + 39 infrastructure = 513 exécutions vertes                         |
| Régression comparaison             | Rouge avant, verte après                                                                             |
| oxlint / oxfmt                     | Verts après correction du test et des validateurs                                                    |
| React Doctor                       | 81/100, aucune erreur, 22 avertissements ; score inchangé après le raccordement                      |
| E2E navigateur                     | 55/55 sur l'état corrigé stable                                                                      |
| React Doctor latest, scope changed | 84/100, 15 avertissements ; périmètre différent du scan précédent                                    |
| Benchmark moteur release           | Six scénarios passent avant/après, budgets inchangés ; `release-baseline.json`, `release-after.json` |
| Rust workspace initial             | 778 tests réussis, 4 ignorés préexistants, avant le correctif couleur                                |
| Rust worker après correctif        | 41 tests réussis, dont la nouvelle régression couleur                                                |
| Reconstruction Tauri               | Verte, binaire de ce checkout reconstruit                                                            |
| Tauri macOS ciblé                  | 11 réussis / 12 ; aperçu, Photo et menus verts, double-clic WebDriver rouge                          |
| Clippy workspace                   | Vert, all-targets/all-features, `-D warnings`                                                        |

Recette système du bundle reconstruit via Computer Use, 26 septembre vers 00:36 UTC :
l'image d'exemple est réellement visible dans la fenêtre Metal. Deux doubles-clics système
font Ajuster → 100 % immersif → Ajuster avec restauration du chrome. Le défaut automatisé
reste distinct : `tauri-plugin-wdio-webdriver` 1.4.0 émet Click dans PointerUp, sans DoubleClick
dans son gestionnaire actions. Aucun mock ni retry n'a transformé la suite native en succès.

La recette fait apparaître une erreur de diagnostic : « Viewport synchronization failed:
viewport scene was superseded by a newer request ». L'image reste visible et nette, GPU 512×384,
5 décodages réussis, aucun échec worker. Ce cas d'annulation obsolète doit être traité précisément
dans le diagnostic ; ne pas masquer globalement les erreurs de synchronisation. Les cellules
du rail Photo montrent encore les noms dans cette recette : le chemin des vignettes est à vérifier.
Le job Portly de recette `tmp_e21d6253` a été arrêté avant passation.

Les benchmarks identifient ce Mac Apple M4, 24 Gio, Darwin 27.0.0. Le premier rapport
`release-before.json` réutilisait à tort l'ancien libellé Darwin 25 du handoff ; il est conservé
mais remplacé comme référence par `release-baseline.json`. Les rapports restent diagnostiques :
checkout non commité et autres projets actifs. Ils ne mesurent pas la conversion ICC ni le délai
entrée→photon et ne constituent pas une preuve de livraison à un commit propre.

Le premier passage navigateur a été interrompu après une modification du hook pendant le test :
le rechargement à chaud a invalidé l'ordre des hooks. Son journal est conservé dans `browser.log`.
Le passage `browser-after.log` part du code corrigé stable. Ce premier passage n'est pas une
preuve d'instabilité du produit installé.

Le contrôle de confidentialité lancé pendant l'écriture des journaux a rencontré des chemins
de workspace non encore expurgés. Après la fin des jobs et l'expurgation, les 36 validateurs locaux,
dont artifact-safety, passent. Format et diff-check finaux passent aussi (Portly `tmp_4cdfc49e`).

## Ce qui reste nécessaire pour terminer

1. Réparer le transport du double-clic automatisé (le faux signal d'annulation est corrigé ci-dessus),
   puis obtenir une suite native macOS fiable sur l'ouverture, l'aperçu puis le détail, Photo,
   la comparaison, les menus et le clavier. Les échecs historiques de double-clic WebDriver
   et les différences entre scénario isolé et suite restent à distinguer des défauts produit.
2. Qualifier les couleurs, orientations, transparences et grandes images sur le rendu réellement
   visible. Une texture résidente ne prouve pas les pixels à l'écran. Le convertisseur JPEG P3
   existant n'est pas un moteur ICC général ; le détail est plafonné à 4096 et le RAW utilise
   les aperçus embarqués.
3. Mesurer le parcours complet et les sessions longues : première image, raffinement, navigation
   rapide, mémoire/CPU au repos et reprise worker. Les microbenchmarks ne prouvent pas ces latences.
4. Rejouer Windows sur le même contenu puis réaliser la recette matérielle : trackpad/souris,
   multi-écran/DPI, veille et VoiceOver/NVDA. Ce Mac ne prouve pas ces portes Windows.
5. Réconcilier la documentation et figer un état source qualifié avant packaging et distribution.
   Les avertissements React Doctor sont à trier selon leur impact mesuré ; ce ne sont pas tous
   des bugs utilisateur.

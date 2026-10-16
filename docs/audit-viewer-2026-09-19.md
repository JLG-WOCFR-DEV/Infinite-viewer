# Infinite Viewer — bilan, références et mesures prioritaires

19 septembre 2026. Base lue : `0091fa58ab0a508e0ac30a0a1aee6aed6bbe2c8f`.
Travail local non commité déjà présent dans le worker média, laissé intact.

Suite décidée : [trois profils d’entrée et roadmap Astra → Grok](plans/2026-09-19-viewer-polish-ai-roadmap.md).
Le choix du profil reste à Jérôme ; cette roadmap remplace les choix d’entrée provisoires ci-dessous.
Les constats ci-dessous décrivent la baseline de l’audit. Les correctifs et leurs nouvelles preuves
sont suivis séparément dans le [journal d’implémentation](viewer-polish-execution.md).

## Décision proposée

Conserver l’architecture et Quiet Gallery. Concentrer le prochain jalon sur **ouvrir → voir net →
zoomer → parcourir → revenir au même endroit**, avec les mêmes intentions sur macOS et Windows.
Le produit a déjà beaucoup de fonctions ; sa prochaine amélioration doit se sentir dans ces cinq gestes.
Reporter l’extension du périmètre capture, cloud, IA et nouveaux modes jusqu’à la qualification de ce parcours.

L’interface observée est calme, compacte et cohérente dans ses surfaces. Le moteur séparé, les opérations
non destructives, les caches bornés, les générations de requêtes et les tests constituent de bons choix.
En revanche, **la fluidité native et la netteté ne sont pas certifiées par cet audit** : le parcours visuel
capturé concerne le chrome navigateur. Le rendu Metal, le trackpad physique et Windows restent à qualifier.

## Périmètre et preuves du jour

- Lecture du code frontend, des entrées natives Windows, du moteur d’inspection, du scheduler et des plans existants.
- Cinq captures neuves à 1280 × 720 dans le navigateur intégré, sauvegardées puis réinspectées.
- Tests locaux lancés exclusivement par Portly. Aucun changement du code applicatif, aucune publication.
- Recherche sur les sites et dépôts officiels ; les fonctions concurrentes sont documentées, pas benchmarkées ici.
- Aucun ancien résultat de performance ni ancienne capture n’est présenté comme une preuve de l’état courant.

| Vérification                           | Résultat du 19 septembre                                                                                                                  |
| -------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| oxlint                                 | 0 avertissement, 0 erreur ; 267 fichiers                                                                                                  |
| oxfmt                                  | Vert ; 361 fichiers avant ajout de ce rapport                                                                                             |
| TypeScript                             | **Rouge** dans `packages/ui/src/contrast.test.ts` : types `node:fs`, `node:path`, `node:url` non disponibles                              |
| Tests npm                              | 447 exécutions vertes : 359 desktop, 46 contrats, 7 UI, 35 infrastructure E2E ; certains tests de packages sont aussi inclus dans desktop |
| E2E navigateur                         | **49/49** : clavier 4, shell 40, thème 5 ; code de sortie 0                                                                               |
| React Doctor 0.9.13                    | 81/100 ; 0 erreur, 19 avertissements, 13 fichiers affectés, 169 fichiers analysés                                                         |
| Sonde raccourcis                       | Reproduit les défauts AZERTY et de réservation détaillés ci-dessous                                                                       |
| Rust, Tauri natif, performance release | Non exécutés pendant cet audit ; aucune conclusion de réussite                                                                            |

Le premier lancement E2E a échoué : le port 1420 hébergeait une autre application. Le runner a accepté
sa réponse HTTP avant de découvrir l’absence d’Infinite Viewer. Le rapport rouge est conservé. Le second
lancement utilise explicitement le port 15431 ; c’est une correction de configuration identifiée,
pas une répétition destinée à masquer un test instable.

Preuves : [dossier local](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19),
[E2E](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19/browser.log),
[types et lint](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19/lint-types.log),
[unitaires](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19/unit.log),
[React Doctor](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19/react-doctor.json),
[sonde clavier](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19/shortcut-probe.json).

## Ce que l’application possède réellement

| Domaine         | Acquis observés dans le code                                                                                                    | Limite à conserver visible                                                                          |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| Architecture    | Tauri pour le shell ; React/Base UI/StyleX pour le chrome ; caméra, géométrie, picking et rendu Rust/wgpu ; worker séparé       | Ne pas déplacer le moteur dans React pour accélérer des développements UI                           |
| Consultation    | Grille justifiée, Canvas, Photo, comparaison 2–6, inspection Ajuster/100 %, navigation, tri, filtres, collections               | Plusieurs modèles se côtoient ; le parcours Photo doit rester évident                               |
| Qualité d’image | Première preview, palier dimensionné à l’écran, détail plafonné à 4096, orientation et géométrie non destructive                | Échelle caméra 100 % ne signifie pas que les pixels source complets sont disponibles                |
| Fiabilité       | Requêtes invalidées par génération, worker relançable, annulation, cache et uploads bornés                                      | Vérifier la latence complète et la récupération en conditions natives                               |
| UX              | Profil Minimal par défaut, erreurs/progression accessibles, réglages persistants, aide `?`, éditeurs protégés, Échap en couches | Les raccourcis et les adaptateurs de gestes ne partagent pas encore un contrat entièrement cohérent |
| Distribution    | Socle de validation locale et nombreuses fixtures                                                                               | `bundle.active` reste faux ; le dépôt n’est pas une preuve d’application distribuable               |

Le README conserve un bilan général daté du 29 août ; des sections d’`implementation-status.md`
décrivent encore des paires 160/640 alors que le chemin Photo utilise désormais un palier écran.
Les roadmaps Q0–Q5 et G0–G8 sont utiles, mais leurs états doivent être réconciliés avec le code et un
unique manifeste de qualification. Un lot « codé » ne vaut pas une recette native validée.

## État de l’art : ce qui compte pour ce produit

Il faut distinguer le viewer de dossiers, la bibliothèque d’inspiration et le tableau de références.
Ils partagent le zoom et la navigation, mais n’ont ni le même modèle d’import ni les mêmes raccourcis.

| Référence officielle                                                                                                    | Faits retenus                                                                                                                                                                                          | Application proposée à Infinite Viewer                                                                                                                              |
| ----------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Atlas for Mac — notes 1.6 à 1.6.8](https://atlasformac.com/release-notes), dernière entrée visible le 7 septembre 2026 | Ancrage sous le pointeur, correction de l’inertie transformée en zoom, protection de la saisie et des touches système, Undo/Redo, ouverture/fermeture immédiates, caches allégés sous pression mémoire | Tester la continuité du contexte, la priorité des entrées et les sessions longues ; garder nos surfaces neutres                                                     |
| [Eagle 4.0 Build 22](https://www.eagle.cool/blog/post/eagle4-build22), 27 mars 2026                                     | Amélioration du zoom/pan haute résolution et des jointures de tuiles ; parsing GIF annoncé environ 5× plus rapide ; plugins désactivables                                                              | Prioriser qualité du détail et maîtrise des travaux annexes. Le facteur 5× est une annonce Eagle, pas notre mesure                                                  |
| [Eagle Build 20](https://en.eagle.cool/blog/post/eagle4-build20), 3 mars 2026                                           | Corrections de scrollbar incapable d’atteindre la dernière page et de grille justifiée avec peu d’éléments ; préférences indépendantes                                                                 | Ajouter les petites collections, la dernière rangée et les extrêmes de scroll à la recette                                                                          |
| [qView 7.1 et 7.0](https://github.com/jurplel/qView/releases)                                                           | Option explicite pour le comportement trackpad, correction de fausses détections Logitech ; corrections ICC multi-écran/CMJN et erreurs affichées dans le viewport                                     | Ne pas faire dépendre le geste d’une heuristique invérifiable ; échec discret mais explicite ; tests couleur par écran                                              |
| [qimgv](https://github.com/easymodo/qimgv)                                                                              | Molette pour précédent/suivant et Ctrl+molette pour zoom par défaut ; raccourcis configurables, panneau de vignettes et vue dossier                                                                    | Preuve qu’il n’existe pas de convention universelle de molette ; choisir notre défaut et l’expliquer                                                                |
| [ImageGlass 10 — releases](https://github.com/d2phap/ImageGlass/releases)                                               | La release 10.0.6.906 corrige notamment boutons latéraux de souris, écran noir plein écran, profil écran et fuite mémoire des métadonnées de vignettes                                                 | Recette avec souris réelle, plein écran, profils écran et longue navigation. Ne plus le considérer comme une référence uniquement Windows : v10 est multiplateforme |
| [Oculante](https://github.com/woelper/oculante)                                                                         | Viewer Rust, chargement multithread, cache configurable, histogramme, canaux RGBA, mode Zen                                                                                                            | Référence de pipeline et d’outils d’inspection révélés à la demande                                                                                                 |
| [nomacs](https://nomacs.org/docs/getting-started/introduction/)                                                         | Comparaison par zoom et pan synchronisés, voire superposition                                                                                                                                          | Une comparaison utile doit comparer le même détail, pas seulement juxtaposer des images                                                                             |
| [PhotoQt](https://photoqt.org/)                                                                                         | Personnalisation des touches et gestes ; plus de 140 formats annoncés ; v5.4.1 affichée                                                                                                                | Référence de configurabilité, sans reproduire toute sa surface de réglages. Notes détaillées 5.4.1 non récupérées                                                   |
| [Loupe](https://apps.gnome.org/Loupe/)                                                                                  | Consultation, métadonnées et retouches simples                                                                                                                                                         | Référence de sobriété du périmètre visible                                                                                                                          |
| [BeeRef](https://github.com/rbreu/beeref)                                                                               | Agencement, redimensionnement, rotation et recadrage de références ; images embarquées dans un fichier SQLite                                                                                          | Référence pour Canvas, en gardant explicite notre modèle d’originaux laissés sur place                                                                              |

Les notes Eagle sélectionnées ne sont pas présentées comme sa toute dernière version. Les pages
consultées n’autorisent aucune conclusion comparative du type « notre application est plus rapide ».

Pour l’open source, privilégier l’étude des comportements, des cas limites et des tests avant une
nouvelle dépendance. [qView](https://github.com/jurplel/qView), qimgv, nomacs et BeeRef déclarent GPL-3.0 ;
PhotoQt déclare GPLv2 ou ultérieure. Oculante annonce MIT avec certains éléments GPL, notamment des LUT.
Consigner la licence du composant exact avant toute reprise de code ou d’actif ; cette veille n’en importe aucun.

## Constats prioritaires, causes et critères de sortie

### A — P0 qualification : les portes ne sont pas toutes vertes

**Certain, exécuté.** Le `tsconfig` UI n’inclut que `vitest/globals`, alors que le test de contraste
importe des modules Node. Corriger le périmètre de types de test, sans élargir inutilement le runtime UI.
Le runner E2E doit réserver un port libre et vérifier l’identité de l’application, pas seulement HTTP 200.

**Sortie :** typecheck intégral vert ; test du runner avec un serveur étranger répondant sur le port ;
échec immédiat explicite, sans lancer les assertions sur cette autre application. Conserver les rapports rouges.
Source : [configuration UI](/Volumes/Dev/Code/Image-viewer/packages/ui/tsconfig.json:4) et
[runner navigateur](/Volumes/Dev/Code/Image-viewer/tests/e2e/scripts/run-browser-e2e.mjs:135).

### B — P1 clavier : disposition, touches réservées et découverte

**Certain, sonde sur les fonctions du produit.** `eventKeyToken` prend les lettres dans `event.code` :
`key=z/code=KeyW` devient `w` ; `key=,/code=KeyM/Meta` devient `primary+m`. Le raccourci affiché peut
donc diverger de la touche pressée. La ligne numérique physique peut être un choix intentionnel pour
noter les images, mais elle doit rester distincte des lettres et ponctuations sémantiques.

Autre défaut reproduit : F11 est normalisé en `f11`, tandis que la liste réservée contient `F11`.
Les affectations ⌘Q et ⌘M sont acceptées par le validateur. Enfin Meta et Control sont fusionnés ;
cette représentation ne suffit pas à distinguer proprement ⌃⌘F sur Mac.

**Mesure :** un registre commun d’actions, contextes, plateformes, disponibilités, touches réservées
et libellés, utilisé par l’exécution, les préférences, l’aide, la palette et les menus applicatifs.
Conserver les protections IME/champs/menu déjà présentes. Définir des menus natifs métier : aucune
construction explicite de tels menus n’a été trouvée dans le shell actuel ; ne pas confondre cela
avec l’absence de tout menu fourni par Tauri.

**Sortie :** QWERTY, AZERTY français et pavé numérique ; accents/AltGr ; IME ; touches maintenues ;
préférences et fenêtres secondaires. Toute combinaison acceptée fonctionne dans son contexte et
correspond exactement au libellé affiché. Les réservations système sont refusées avec une raison.
Source : [normalisation](/Volumes/Dev/Code/Image-viewer/apps/desktop/src/shortcut-bindings.ts:37),
[exécution](/Volumes/Dev/Code/Image-viewer/apps/desktop/src/hooks/use-application-shortcuts.ts:112).

### C — P1 gestes : divergence WebView/Windows et classification fragile

**Certain dans le code, effet physique à rejouer.** Le WebView classe certains grands deltas verticaux
entiers comme molette de souris, donc comme zoom. Une détection basée sur l’amplitude peut se tromper
pendant un geste de trackpad. `pointerWheelMode` propose Auto/Souris/Trackpad, mais n’est raccordé
ni au store ni à un réglage visible. Le chemin Windows natif pan sans Ctrl et zoom avec Ctrl,
sans appliquer ce même choix ni la sensibilité frontend. Il ne faut pas annoncer une parité acquise.

**Mesure :** politique d’entrée commune, adaptateurs natifs, classification stable pendant un geste,
réglage explicite utilisable si Auto échoue. Définir séparément Photo, Grille et Canvas. Ne jamais
reclasser la fin d’une inertie quand un modificateur est pressé après le début du geste.

**Sortie :** souris crantée, souris à défilement libre, Magic Mouse, trackpad Mac et Precision Touchpad
Windows ; pinch sans double application, ancre fixe sous le curseur, limites sans saut, inversion du
geste immédiate, panneaux qui défilent sans zoomer l’image.
Sources : [classification WebView](/Volumes/Dev/Code/Image-viewer/apps/desktop/src/hooks/use-viewport-input.ts:32),
[overlay Windows](/Volumes/Dev/Code/Image-viewer/apps/desktop/src-tauri/src/windows_viewport_overlay.rs:367).

### D — P1 fluidité : mesurer la chaîne complète et réduire les réveils inutiles

**Mécanismes observés ; impact temporel non mesuré.** La visibilité est sondée toutes les 250 ms,
les événements worker toutes les 350 ms en activité, le pourcentage Photo toutes les 120 ms.
Le passage worker à 5 secondes exige `assetCount === 0` : une bibliothèque statique non vide garde
le rythme actif même sans travail. Ces cadences ne mesurent pas la latence réelle, mais justifient
une instrumentation avant de retoucher les animations.

**Mesure :** tracer entrée → sélection → demande/cache → décodage → upload → première présentation →
détail net. Favoriser des notifications sémantiques regroupées et un vrai état idle, sans caméra par
frame dans l’IPC. Suspendre le travail visuel non utile quand la fenêtre est masquée ; reprendre proprement.
Conserver la priorité de l’actif, l’annulation des voisins obsolètes et les plafonds GPU.

React Doctor signale deux recherches `includes` dans des boucles de sélection : coût potentiellement
quadratique avec une sélection globale. Utiliser les ensembles/indices adéquats après benchmark 50k,
sans changer l’ordre de sélection. Son conseil de paralléliser tous les `await` du scheduler est à
**écarter en l’état** : la sérialisation documente une priorité et une limitation de charge.

**Sortie :** rapports release p50/p95/p99/max, effectif, durée, SHA, identité machine non personnelle,
cache froid/chaud et état d’alimentation. Valider aussi le CPU de tout le groupe Tauri/WebView/worker.
Sources : [cadence worker](/Volumes/Dev/Code/Image-viewer/apps/desktop/src/hooks/media-worker-poll-scheduling.ts:11),
[sélection](/Volumes/Dev/Code/Image-viewer/apps/desktop/src/stores/library-selection.ts:76),
[store](/Volumes/Dev/Code/Image-viewer/apps/desktop/src/stores/use-library-store.ts:228).

### E — P1 image : un 100 % honnête et des couleurs qualifiées

**Limite structurelle confirmée.** Le renderer plafonne le détail à 4096 pixels de grand côté. Sur une
source plus grande, une caméra à l’échelle 100 % peut encore afficher une représentation réduite.
Le verdict technique de sous-échantillonnage existe dans les diagnostics ; l’utilisateur a besoin
d’un état simple et exact. Le RAW actuel utilise un aperçu JPEG embarqué, pas le développement capteur.

**Mesure :** distinguer échelle et qualité disponible ; annoncer discrètement la preview limitée,
puis planifier le décodage par régions/tuiles comme un chantier distinct. Garder la première image
rapide et remplacer sa qualité sans flash ni changement d’échelle. Vérifier ICC sRGB/P3/Adobe RGB/CMJN,
alpha prémultiplié, orientations EXIF et changement de profil écran. Le travail couleur non commité
du worker est en cours : cet audit ne le certifie pas et ne le remplace pas.

**Sortie :** corpus synthétique déterministe et corpus réel autorisé ; preuves visuelles natives à
1×/2× DPI, Ajuster et 100 %, détails >4096 ; pas de pixels source privés dans les artefacts.
Source : [plafond renderer](/Volumes/Dev/Code/Image-viewer/crates/renderer-wgpu/src/lib.rs:42).

### F — P2 UX : moins de décisions esthétiques, davantage de repères

**Observé, captures 1–5.** Garder les surfaces opaques, le texte compact, les panneaux rétractables
et le jaune d’activité. L’accueil explique bien le respect des originaux. Les modes uniquement
iconographiques demandent cependant d’apprendre leurs symboles. Ajouter les noms au survol et au
focus, et rendre le mode courant explicite sans réinstaller une barre lourde.

Les préférences mettent tôt en avant deux styles, quatre polices et deux compositions. Faire
remonter les réglages utiles au parcours : suivre le système, confort de lecture, gestes, qualité/cache.
Ranger les variantes esthétiques en personnalisation avancée. Unifier les mots visibles en français :
Photo, Grille, Canvas/tableau selon décision éditoriale ; éliminer le mélange Photo/Focus et Grid/Grille.

L’aide `?` s’ouvre et Échap restitue bien le focus dans le parcours testé. Mais elle omet favoris et
rotation, présents dans les huit raccourcis éditables ; « Classement 0–9 » n’explique ni les notes ni
les couleurs. Le bouton Fermer de l’aide montre un anneau bleu navigateur : brancher le token de focus
jaune au lieu de supprimer l’indicateur. Les captures seules ne prouvent pas la conformité a11y.

Le « Filmstrip » est actuellement un rail de **noms**, activé par défaut. Le composant ne contient
pas de miniatures, donne `tabIndex=-1` à toutes ses cellules et force `scrollIntoView({behavior:'smooth'})`.
La navigation générale par flèches existe, mais l’accès direct au rail et le mouvement réduit restent
à traiter. À court terme, le nommer « Images voisines » ; pour un vrai filmstrip, utiliser des vignettes
bornées issues du pipeline autorisé, avec un seul point d’entrée clavier et une navigation interne.

**Sortie :** mêmes tâches à 1024 × 700 et texte 130 %, clair/sombre, clavier seul, mouvement réduit,
VoiceOver/NVDA natifs. Une action fréquente reste découvrable même si le chrome est masqué.
Source : [rail Photo](/Volumes/Dev/Code/Image-viewer/apps/desktop/src/components/photo-filmstrip.tsx:78).

## Contrat d’interaction proposé

Ces choix sont une recommandation pour Infinite Viewer, pas une « norme universelle ». Apple souligne
lui-même que les raccourcis peuvent varier avec la langue et la disposition ; ses menus sont une
référence de découverte. Le plein écran ⌃⌘F est documenté par
[Aperçu](https://support.apple.com/en-euro/guide/preview/cpprvw0003/mac).

| Intention            | Contrat proposé                                                                                                                               |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| Ouvrir               | ⌘O / Ctrl+O ; action native, visible dans Fichier et la palette                                                                               |
| Ajouter un dossier   | ⌘⇧O / Ctrl+Shift+O, libellé distinct ; pas de scan de grande racine implicite                                                                 |
| Recherche / commande | ⌘F / Ctrl+F pour rechercher ; ⌘K / Ctrl+K pour les commandes                                                                                  |
| Précédent / suivant  | ← / → en Photo ; navigation géométrique en Grille ; pas de bouclage par défaut                                                                |
| Aperçu / Photo       | Espace pour l’aperçu réversible ; Entrée ou double-clic pour Photo, selon le contrat déjà installé                                            |
| Ajuster / 100 %      | Conserver ⌘0 / Ctrl+0 et ⌘1 / Ctrl+1 du produit ; Z bascule. Ce mapping n’est pas revendiqué identique à Aperçu                               |
| Zoom clavier         | Ajouter ⌘+ / ⌘− et Ctrl+ / Ctrl− ; garder +/− sans modificateur dans le viewport, pavé numérique inclus                                       |
| Molette souris Photo | Zoom ancré au pointeur par défaut ; réglage explicite pour préférer précédent/suivant                                                         |
| Trackpad Photo       | Deux doigts déplacent l’image agrandie ; pincement zoome ; pas de changement d’image involontaire en fin de geste                             |
| Grille               | Molette/deux doigts défilent ; zoom explicite règle la taille des vignettes et préserve une ancre par identité                                |
| Canvas               | Scroll/pan et zoom restent distincts ; drag d’image ne finit pas en ouverture. Un éventuel Espace+drag doit être arbitré avec l’aperçu Espace |
| Fenêtre              | ⌃⌘F sur Mac, F11 sous Windows ; préserver les commandes système fermer/minimiser/quitter                                                      |
| Corbeille            | ⌘⌫ sur Mac ; Suppr sous Windows ; annulation observable. Jamais suppression définitive par défaut                                             |
| Sortie               | Échap ferme d’abord menu/dialogue/outil/diaporama, puis inspection, puis Photo ; restaure sélection, filtre, ordre et ancre                   |
| Annulation           | ⌘Z / Ctrl+Z nomme l’action ; ⌘⇧Z / Ctrl+Shift+Z rétablit si applicable ; l’éditeur de texte garde sa propre pile                              |
| Découverte           | Aide `?`, menus et infobulles issus du même registre, affichant la combinaison réellement enregistrée                                         |

Ne pas convertir aveuglément tous les Ctrl en Cmd. Le modificateur logique de commande est une
abstraction d’intention ; Control, Command, Alt/Option et leurs combinaisons doivent rester représentables.

## Ordre d’exécution recommandé

| Lot                        | Travail borné                                                                                    | Preuve de sortie                                                                                |
| -------------------------- | ------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------- |
| V1 — base fiable           | TypeScript de test, runner E2E sans confusion de port, état documentaire unique                  | Quality gates verts ou exceptions locales précisément justifiées ; journaux non contradictoires |
| V2 — clavier prévisible    | Normalisation par disposition, réservations OS, registre et commandes ouvrir/rechercher          | Unitaires de régression + navigateur + Tauri local sur chaque OS affecté                        |
| V3 — gestes cohérents      | Politique Grille/Photo/Canvas, réglage souris/trackpad, adaptation Windows, stabilité des phases | Recette physique Mac/Windows, pinch, inertie, double-clic, panneaux et reprise de focus         |
| V4 — latence et sobriété   | Instrumentation complète, idle chargé, sélection 50k, demande/présentation du détail             | JSON optimisés, budgets inchangés, anciennes et nouvelles mesures comparables                   |
| V5 — consultation aboutie  | Nommage, aide complète, filmstrip honnête, focus et mouvement réduit, qualité 100 % annoncée     | Captures natives et parcours clavier ; couleur/netteté vérifiées                                |
| V6 — qualification produit | Assemblage du parcours, packaging et reprise après incident                                      | Même SHA propre qualifié par OS ; installation et usage quotidien vérifiés                      |

Le tuilage source, le RAW développé et la comparaison synchronisée sont des lots ultérieurs séparés.
Ils ne doivent pas devenir un prétexte pour reporter les défauts de clavier ou pour présenter un aperçu
4096 comme un affichage pleine résolution.

## Mesurer sans transformer des seuils en promesses

Conserver les [budgets existants](/Volumes/Dev/Code/Image-viewer/docs/performance-budgets.md) : CPU frame
p95 ≤8,33 ms, p99 ≤12 ms ; objectif entrée→photon <16 ms à 120 Hz ; placeholder <100 ms ; grille
chaude 1000 éléments <500 ms ; uploads bornés ; mémoire en plateau. Ce sont des **cibles**, pas les
résultats de cette session. Une métrique CPU seule ne prouve ni 120 FPS ni la latence écran.

La mesure de première image nette manque au contrat produit : enregistrer séparément placeholder,
première preview et netteté au niveau demandé, puis fixer des seuils par taille/format/support à partir
d’une baseline release. Les tolérances de plusieurs secondes des corpus decode sont des garde-fous
techniques ; elles ne suffisent pas à qualifier une navigation agréable.

Recette minimale : 10k/50k fichiers ; sélection globale ; navigation maintenue puis inversion ;
JPEG 24–60 MP, PNG alpha, HEIC, AVIF/JXL, RAW à aperçu, très grand panorama ; SSD chaud/froid et volume
lent ; 1×/2× DPI ; fenêtre masquée puis affichée ; 10 minutes de navigation ; perte du worker ;
fichier supprimé/renommé à l’extérieur ; cache invalide ; fermeture/réouverture.

Pour comparer Atlas, Eagle ou qView, utiliser les mêmes fichiers, affichage, cache et matériel,
publier le protocole et les échantillons bruts. Aucune nouvelle valeur ne justifie de relâcher un
budget sans les deux rapports et une explication. Le working tree sale actuel produit au mieux des
diagnostics ; une preuve de livraison exige un SHA propre et un manifeste éligible.

## Parcours visuel du jour

1. **Accueil — sain pour le chrome.** L’intention et le respect des originaux sont lisibles ; modes iconographiques à mieux faire découvrir.
2. **Apparence — sain, à simplifier.** Hiérarchie régulière, nombreuses décisions esthétiques avant les gestes essentiels.
3. **Contrôles — à clarifier.** Bonnes options Photo ; terminologie technique et absence de réglage du périphérique.
4. **Raccourcis — partiel.** Huit commandes éditables ; l’exhaustivité et la validation des collisions ne sont pas acquises.
5. **Aide clavier — fonctionnelle, incomplète.** Ouverture et Échap vérifiés ; actions manquantes et focus bleu observé.
6. **Ouvrir les exemples → Photo native — non qualifié.** Le bouton ne change pas le contenu dans le preview navigateur sans Tauri ; aucune capture d’image native n’est revendiquée.

Les captures ne contiennent ni bibliothèque personnelle ni pixels d’images source. Elles documentent
l’interface navigateur, sans extrapoler sa netteté ou sa fluidité au viewport GPU.

![1 — Accueil](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19/01-accueil.png)

![2 — Apparence](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19/02-preferences.png)

![3 — Contrôles](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19/03-controles.png)

![4 — Raccourcis](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19/04-raccourcis.png)

![5 — Aide clavier](/Volumes/Dev/Code/Image-viewer/artifacts/audit-2026-09-19/05-aide-clavier.png)

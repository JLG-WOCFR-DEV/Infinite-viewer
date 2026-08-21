# Infinite Viewer — revue d’architectures de référence

> Revue au 9 août 2026. Ces projets servent de références de comportement, d’architecture et de mesure. Leur code
> n’est pas copié : ShareX, Tinycast, OBS, Flameshot et Asyar utilisent des licences copyleft incompatibles avec une
> réutilisation aveugle dans un produit dont la licence reste à décider.

## Verdict court

| Projet                                                                                    | À reprendre                                                                                                            | À ne pas reprendre                                                                                                        |
| ----------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| [ShareX](https://github.com/ShareX/ShareX)                                                | modèle de tâches après capture, matrice des destinations et erreurs actionnables                                       | moteur de capture historique, dépendance GDI et détails GPL-3.0                                                           |
| [Tinycast](https://github.com/abue-ammar/tinycast)                                        | couches `pure → effect → observable state → view`, composition root, budgets byte-costed, documentation par invariants | cible macOS récente uniquement, thème sombre/Liquid Glass et politiques produit propres à Tinycast                        |
| [Sol](https://github.com/ospfranco/sol)                                                   | inventaire des services macOS et frontière native sémantique                                                           | React Native/JSI, poids du bridge et transport d’illustrations en base64                                                  |
| [Asyar](https://github.com/Xoshbin/asyar)                                                 | index borné, snapshots, watcher maîtrisé, benchmark externe de tout le groupe de processus, branches OS explicites     | migration React→Svelte, API WebKit privées, promesse « léger » non démontrée par ses propres mesures                      |
| [OBS](https://github.com/obsproject/obs-studio)                                           | cas limites ScreenCaptureKit et Windows Graphics Capture, durée de vie des surfaces                                    | architecture de studio/streaming et code GPL-2.0                                                                          |
| [GPUI](https://gpui.rs/) / [GPUI Component](https://longbridge.github.io/gpui-component/) | licence Apache-2.0, chrome GPU dense, rappel qu’un toolkit UI n’est pas un viewport                                    | remplacer React _et_ wgpu ; dépendance git pré-1.0 ; a11y/E2E à reconstruire ; voir [comparatif](gpui-vs-react-chrome.md) |

La cible Infinite Viewer reste donc : orchestration Rust, React limité au chrome, renderer wgpu natif, SQLite durable,
worker média séparé et petits adaptateurs natifs différents sur macOS et Windows. GPUI a été évalué le 18 août 2026
comme chrome alternatif et **rejeté** pour la première livraison : ce n’est pas le fallback Tauri (Slint/egui, shell
seulement).

## Ce qu’Asyar démontre réellement

Asyar est une référence proche parce qu’il combine Tauri 2, Rust et une WebView sur macOS, Windows et Linux. Son dépôt
est actif et ses backends plateforme sont séparés par `cfg` et dépendances cibles. Sa licence effective est GPL-3.0
(`LICENSE` et `Cargo.toml`), même si une phrase du README mentionne AGPL-3.0 ; on le traite donc comme une référence
copyleft sans importer de code.

### Recherche et index

Son [architecture File Search](https://github.com/Xoshbin/asyar/blob/main/docs/explanation/file-search.md) apporte cinq
idées directement transférables :

1. le coût d’une requête est borné par construction : maximum de candidats, budget d’opérations du fuzzy matching et
   top-N par heap plutôt que tri global ;
2. l’index en mémoire utilise une struct-of-arrays et des arènes de chaînes, avec matérialisation des chemins seulement
   pour les résultats retenus ;
3. le matcher est réutilisé et la requête suivante resserre le jeu précédent ;
4. les tests CI portent sur les comptes d’opérations, stables, tandis que le temps mur reste un benchmark release ;
5. un snapshot versionné rend le redémarrage immédiat, puis un rescan différentiel s’exécute en arrière-plan.

Infinite Viewer ne doit pas remplacer FTS5 par cette arène sans profil : notes, métadonnées et mutations durables sont
mieux servies par SQLite. En revanche, la fenêtre paginée, le classement borné, les caches de requête et les tests de
complexité doivent suivre cette discipline.

### Scan et watcher

Asyar applique les exclusions avant tout `stat`, partage la même liste entre scan initial et watcher, coalesce les
événements dans une fenêtre bornée et transforme une perte d’événements ou une file trop grande en rescan contrôlé.
Il évite aussi le cache par défaut de son debouncer, qui pouvait parcourir tout le répertoire surveillé et entretenir
une boucle de rescans.

Pour Infinite Viewer, cela devient la suite de V01 : snapshot de scan identifié, annulation coopérative, watcher par
racine, coalescer borné, seuil de débordement et rescan déterministe. Le watcher ne peut jamais appliquer une mutation
filesystem sans passer par la même politique d’exclusion que le scanner.

### Mesure de la performance

Le [harness Asyar](https://github.com/Xoshbin/asyar/tree/main/benchmarks) mesure de l’extérieur le délai
raccourci→fenêtre visible, le démarrage froid→utilisable, le groupe de processus complet, le CPU caché et la taille du
bundle. C’est une meilleure preuve produit qu’un timer interne seul.

Ses chiffres publiés montrent aussi pourquoi il faut conserver les données brutes : sur la machine annoncée, Asyar
affiche la fenêtre plus vite que Raycast, mais consomme environ 435,6 MB et 3,20 % d’un cœur au repos. « Rapide à
apparaître » ne signifie donc pas automatiquement « léger ». Infinite Viewer adopte le protocole, pas la conclusion
marketing.

### Intégration macOS

Asyar synchronise un `NSPanel`, sa géométrie et les frames WebKit pour éviter les flashes. C’est instructif pour un
launcher, mais son [cycle de rendu](https://github.com/Xoshbin/asyar/blob/main/docs/explanation/launcher-rendering-lifecycle.md)
emploie des sélecteurs WebKit privés et `macos-private-api`. Infinite Viewer ne doit pas en faire une dépendance de sa
capture ou de son viewer : compatibilité OS, signature et distribution seraient inutilement fragilisées.

Les techniques transférables sont les générations qui invalident les opérations obsolètes, les watchdogs bornés, la
mise à jour atomique de géométrie et l’absence de relayout WebView sur un chemin chaud.

## Capture native recommandée

### macOS

- Pour une image fixe sur macOS 14+, utiliser
  [`SCScreenshotManager`](https://developer.apple.com/documentation/screencapturekit/scscreenshotmanager).
- Réserver `SCStream` à l’enregistrement, au flux continu ou à un chemin de compatibilité explicitement mesuré.
- Découvrir écrans et fenêtres avec `SCShareableContent`, filtrer via `SCContentFilter`, et isoler TCC dans un sibling
  capture.
- Construire overlay et sélection région dans AppKit ; encoder et publier atomiquement côté natif.
- Retourner au viewer un chemin, une empreinte et des métadonnées, jamais des pixels ou du base64 par Tauri.

### Windows

- Utiliser Windows Graphics Capture et D3D11 dans un adaptateur C++/WinRT étroit.
- Commencer par le picker système pour le consentement et reporter `CreateForWindow`/`CreateForMonitor` après la
  décision d’identité/capabilities.
- Employer un frame pool free-threaded, libérer chaque frame rapidement, respecter `ContentSize`, recréer pool et
  textures lors des changements de taille ou de device.
- Pour HDR, conserver `R16G16B16A16_FLOAT` jusqu’à une conversion explicite ; le jalon 0.1 reste SDR.

## Organisation et règles à intégrer

1. Un dossier de feature documente carte des modules, invariants, state machine, budgets et procédures de preuve.
2. Les adaptateurs OS sont des feuilles : logique métier pure au centre, appels AppKit/ScreenCaptureKit ou Win32/WGC
   aux bords.
3. Les identifiants de bundle de développement, les préférences, le cache et TCC sont séparés de la production.
4. Les métriques internes (`signpost` macOS, ETW Windows) sont corrélées à un benchmark externe du groupe complet.
5. Une chaîne après capture est un plan typé et journalisé (`save`, `copy`, `open`, `ingest`), pas une suite de
   callbacks UI.
6. Une nouvelle skill ou un `AGENTS.md` spécialisé n’est créé qu’après le premier backend fonctionnel et prouvé ; il
   encode alors des invariants observés, pas des suppositions.

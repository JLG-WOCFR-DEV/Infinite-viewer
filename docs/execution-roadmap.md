# Infinite Viewer — roadmap d’exécution détaillée

> Baseline de planification : 11 août 2026, commit local `5cedf95`
>
> Priorité produit révisée le 30 août 2026 : Viewer-first. La promesse Canvas infini ↔ Grid rapide décrite dans la
> [roadmap produit](product-roadmap.md) passe avant Capture, IA et flux distant.
>
> Ce document conserve les identifiants techniques, les preuves par SHA et le backlog historique. La
> [roadmap produit](product-roadmap.md) reste la vue stratégique ; la
> [roadmap de livraison Viewer](viewer-delivery-roadmap.md) est désormais la source opérationnelle active, avec IA,
> niveau de raisonnement, charge, dépendances et preuve pour chaque lot.

## 1. Résultat visé

La première livraison interne non signée doit fonctionner sur macOS et Windows et réunir cinq résultats mesurables :

1. une baseline reproductible et verte au même SHA sur les deux plateformes ;
2. un parcours dossier → Grid/Canvas → Focus validé sur au moins 10 000 images réelles et synthétiques ;
3. un Canvas interrogé par bornes spatiales, capable de cadrer tout le board sans le charger intégralement ;
4. une bascule Grid ↔ Canvas qui conserve sélection, actif, recherche et filtres sans réindexation ni redécodage ;
5. un Viewer 0.1 interne relançable qui conserve catalogue, boards, classement et géométrie.

Le renommage existant reste maintenu et sécurisé, mais son enrichissement Magika/IA ne bloque plus le Viewer. Capture,
annotation avancée, livraison distante, signature et notarisation sortent également de cette première livraison. Ces
programmes reprennent seulement après la porte Viewer, ou en parallèle s’ils ne consomment pas son chemin critique.

## 2. Répartition par IA

| IA        | Zone de force utilisée            | Travaux typiques                                                                              | Revue obligatoire                                              |
| --------- | --------------------------------- | --------------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| **Luna**  | tâches bornées et parallélisables | documentation, scripts, contrats TypeScript, UI, fixtures, tests unitaires/E2E                | Terra pour IPC/catalogue ; Sol pour sécurité filesystem/native |
| **Terra** | intégration produit multi-couche  | Rust métier, SQLite, worker, IPC sémantique, orchestration frontend                           | Sol pour crash recovery et invariants OS                       |
| **Sol**   | risque élevé et chemin critique   | architecture, GPU/performance, filesystem, capture native, reprise, packaging et revue finale | preuve native sur les deux OS                                  |

L’affectation désigne le pilote, pas un silo. Un item `Luna + Terra`, par exemple, est découpé en contrat/UI/test pour
Luna puis implémentation Rust/IPC pour Terra. Aucun état caméra par frame, pixel ou base64 ne traverse cette frontière.

## 3. Échelle d’effort

| Niveau              | Fourchette indicative | Nature                                                | Exigence de preuve minimale                              |
| ------------------- | --------------------: | ----------------------------------------------------- | -------------------------------------------------------- |
| **E0 — inventaire** |               0,5–2 h | lecture, décision ou modification documentaire isolée | diff relu + validator ciblé                              |
| **E1 — petit**      |               0,5–1 j | changement local sans migration                       | test unitaire ou test contractuel                        |
| **E2 — moyen**      |                 2–4 j | plusieurs fichiers dans une même couche               | tests de régression + gate de la couche                  |
| **E3 — large**      |              1–2 sem. | vertical slice Rust/IPC/UI                            | unitaires + navigateur + E2E natif si Tauri              |
| **E4 — critique**   |              2–4 sem. | OS, filesystem, reprise ou performance                | fault injection + matrice macOS/Windows + rapport        |
| **E5 — programme**  |              4–8 sem. | jalon composé et stabilisation                        | toutes les portes du jalon, sans retry masquant un rouge |

Les durées sont des charges d’ingénierie, pas des dates promises. Elles excluent les délais liés au matériel, aux
certificats ou à une décision humaine. Une tâche n’est terminée que lorsque son critère et sa preuve locale sont
satisfaits.

L’exécution qualité est entièrement locale : aucun GitHub Actions, aucun Dependabot et aucun upload automatique. Les
profils `fast`, `quality`, `native`, `performance` et `full` produisent leurs manifestes sous `artifacts/`. Une preuve
multiplateforme réunit deux runs indépendants au même SHA, un sur macOS et un sur Windows ; aucun OS ne prouve l’autre.

La [revue des architectures de référence](architecture-reference-review.md) précise ce qui est retenu de ShareX,
Tinycast, Sol, Asyar et OBS. Le [comparatif GPUI vs React chrome](gpui-vs-react-chrome.md) (18 août 2026) écarte GPUI
comme remplacement de Tauri/React : ce n’est pas le fallback de shell. Les licences copyleft imposent de reprendre les
principes et les cas limites, jamais du code sans décision de licence explicite.

## 4. États et chemin critique

- `FAIT` : présent et prouvé sur la baseline citée ;
- `EN COURS` : lot sélectionné pour l’exécution courante ;
- `PRÊT` : sans dépendance externe et directement exécutable ;
- `PLANIFIÉ` : dépend d’un autre item ;
- `BLOQUÉ` : attend une décision, un secret, un certificat ou du matériel spécifique.

Chemin critique courant : `B15 → fermeture V02…V27 → continuité Grid/Canvas → catalogue spatial → V17 → V18`.
Les lots `R*`, `C*` et `G*` restent traçables, mais aucun ne doit retarder la porte Viewer. Le plan Viewer-first détaillé,
ses budgets et sa définition de « terminé » vivent dans la [roadmap produit](product-roadmap.md).

### Plan de fermeture IA/effort révisé au 30 août 2026

La fermeture est organisée en vagues séquentielles. Une vague ne reçoit le statut `FAIT` que si sa commande de sortie
est verte sur un arbre propre ; les validations physiques et les décisions produit ne sont jamais simulées par une IA.

| Vague | Résultat livrable                                         | Pilote IA               | Effort restant         | Dépendances                | Porte de sortie                                                                                                            |
| ----- | --------------------------------------------------------- | ----------------------- | ---------------------- | -------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| F0    | stabiliser le candidat Viewer et rejouer le même SHA      | Sol + Terra             | E3                     | aucune                     | device-loss/reprise fermé ; arbre propre ; profils macOS/Windows et navigateur verts sans retry masquant un rouge          |
| F1    | figer le contrat réversible Grid ↔ Canvas                 | Terra + Luna, revue Sol | E4                     | F0                         | 100 bascules 10k conservent root, requête, sélection, actif, ancre Grid et caméra Canvas sous budget                       |
| F2    | livrer le Canvas réellement spatial et sa vue whole-board | Sol + Terra             | E5                     | F1                         | requêtes par bornes, LOD overview, Fit board/selection, lasso et mouvement groupé ; 10k fonctionnel, 50k gate, 100k stress |
| F3    | fermer la Grid réellement rapide                          | Terra + Luna            | E3–E4                  | F1, parallélisable avec F2 | projection dense, navigation/sélection globale, reveal actif et densités ; Grid chaude et bascule sous budget              |
| F4    | durcir scale, LOD et matériel réel                        | Sol + humain            | E5 hors délai matériel | F2, F3                     | trois runs optimisés par OS ; disque lent, cache forcé, trackpad, mixed-DPI, veille, device-loss et accessibilité verts    |
| F5    | produire le bundle interne Viewer 0.1 puis fermer V17/V18 | Sol, revue Luna         | E4                     | F4, B12, B13               | parcours whole-board complet, migration et redémarrage verts dans les bundles macOS/Windows                                |

`F0` est le seul travail immédiat. `F2` et `F3` peuvent être parallélisés après la fermeture du contrat `F1`. `F4`
exige des gestes et du matériel réels. `F5` reste bloqué tant que Jérôme n’a pas choisi la licence, l’identifiant de
bundle et la politique de distribution. Les programmes Capture, IA et flux unifié ne font plus partie de ces vagues ;
leurs lots restent dans ce document comme backlog historique et reprennent après la porte Viewer.

Décisions humaines minimales :

1. licence du dépôt et des binaires (`B12`) ;
2. identifiant de bundle, canaux de distribution et politique de mise à jour (`B13`) ;
3. certificats de signature/notarisation, conservés hors dépôt (`G06`) ;
4. acceptation physique trackpad, multi-écran/mixed-DPI, veille, accessibilité et énergie (`F4`).

### Baseline d'exécution au 11 août 2026

Le commit local propre `5cedf95` est en avance de trois commits sur `origin/main` et n'a pas été poussé. Son profil
`full` macOS est une preuve de baseline valide (`gitDirty=false`, `evidenceEligible=true`) :

- les 48 étapes passent, sans échec ni étape sautée ;
- l'E2E navigateur passe 8 scénarios et l'E2E Tauri macOS en passe 5 ;
- les 150 tests Rust passent, ainsi que format, Clippy strict, documentation, couverture et politique de dépendances ;
- `corpus-catalog-apply-warm`, auparavant à 44,18 s, mesure 315 ms p95 sur le profil `full` ;
- deux répétitions `performance` indépendantes mesurent ensuite 281 ms et 331 ms p95, sans desserrer le plafond de 30 s ;
- chaque sortie de benchmark est supprimée avant production puis refusée si son SHA diffère du manifeste courant ;
- le binaire E2E natif est supprimé avant build, donc un exécutable résiduel ne peut plus être rejoué ;
- aucune preuve Windows locale au même SHA n'existe encore.

La baseline macOS est donc fermée. La prochaine porte est la reproduction Windows du même commit, puis le contrat de
chemins natifs réversible et `FILE_ID_INFO` Windows avant tout renommage utilisateur. Un Mac ne prouve ni WebView2, ni
les chemins Windows, ni WGC ; le jalon multiplateforme reste ouvert jusqu'au run Windows réel.

Le candidat local courant ajoute la sélection par `locationKey` jusque dans le viewport, le rafraîchissement catalogue
ciblé et l'interface de renommage. Les 35 validations de contrat, format/TOML, lint, TypeScript, 80 tests frontend et
la suite Rust stricte passent. L'E2E navigateur passe 9 scénarios ; l'E2E Tauri macOS en passe 9,
dont un renommage réel de deux PNG et le parcours natif 10 000 images. Ces résultats ferment la tranche macOS de R11,
mais ne deviennent une nouvelle baseline `evidenceEligible` qu'après commit propre et profil local SHA-bound. Windows
reste intégralement dû sur ce même commit.

## 5. Phase B — baseline et preuves

| ID  | État     | Pilote       | Effort | Dépend de    | Livraison                                                            | Critère de sortie et preuve                                                             |
| --- | -------- | ------------ | ------ | ------------ | -------------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| B01 | FAIT     | Sol          | E1     | —            | dépôt Git privé `Infinite-viewer`, `main`, garde `publish=false`     | remote privé accessible ; lockfiles suivis                                              |
| B02 | FAIT     | Sol + Luna   | E2     | B01          | Rust 1.96, Node 22, Python 3.12, npm/Cargo verrouillés               | fmt/check/tests/Clippy Rust verts ; gates frontend locaux verts                         |
| B03 | FAIT     | Luna         | E2     | B02          | générateur de corpus synthétique déterministe et manifeste JSON      | deux générations même seed = mêmes hashes et manifeste ; aucun octet utilisateur        |
| B04 | FAIT     | Sol + Luna   | E3     | B03          | profils `smoke`, `load-10k`, `decode-range`, erreurs contrôlées      | ≥10k JPEG/PNG ; EXIF 1/3/6/8, doublons, tronqué, extension trompeuse, 1–40 MP           |
| B05 | FAIT     | Sol + Terra  | E3     | B04, B19     | runner optimisé catalogue/worker/cache, froid et chaud               | trois runs 10k sous budgets ; JSON p50/p95/p99/max, RAM, durée, SHA et machine          |
| B06 | FAIT     | Luna         | E1     | B02          | matrice de vérité `fait / non prouvé / OS restant`                   | aucune revendication sans commande, run local ou rapport associé                        |
| B07 | FAIT     | Luna         | E1     | B06          | guide clone neuf et prérequis par OS                                 | procédure sans installation implicite ; `npm ci`, `--locked`, Python choisi             |
| B08 | FAIT     | Luna         | E2     | B03          | validation et assainissement des artefacts                           | zéro secret, token, chemin de bibliothèque, chemin personnel ou pixel utilisateur       |
| B09 | FAIT     | Luna         | E1     | B02          | validateur des manifests et noms publics                             | détecte workspace absent, publication accidentelle et identifiant invalide              |
| B10 | FAIT     | Terra + Luna | E2     | B06          | inventaire de rebranding ciblé                                       | identité produit, stockage/alias et vrais atlas GPU séparés + validateur local          |
| B11 | EN COURS | Terra        | E3     | B10          | migration des variables, chemins de stockage et identifiants runtime | packages canoniques + Windows restart/smoke `82b22e0` ; preuve macOS reste              |
| B12 | BLOQUÉ   | humain + Sol | E0     | —            | décision de licence                                                  | `UNLICENSED` reste en place jusqu’à décision explicite                                  |
| B13 | BLOQUÉ   | humain + Sol | E1     | B10          | identifiant bundle définitif et politique de distribution            | aucune activation du bundle avant validation                                            |
| B14 | FAIT     | Luna         | E1     | B02          | checklist packaging non activé                                       | icônes, CSP, permissions, migration, signature et rollback documentés                   |
| B15 | EN COURS | Sol + Luna   | E3     | B04–B09, B19 | reproduction dans un clone neuf macOS et Windows                     | Windows `full` 49/49 vert et éligible à `6022d8a` ; rejeu macOS au même SHA restant     |
| B16 | FAIT     | Luna + Sol   | E2     | B02          | réduction visuelle Quiet Gallery du chrome                           | shell aplati et invariant actif prouvés navigateur macOS + Chrome 151 Windows           |
| B17 | EN COURS | Sol + Luna   | E2     | B05          | benchmark bout-en-bout du processus complet                          | `3d57999` vert à 3,439 % ; worker idle 0,00 % ; bundle/macOS restants                   |
| B18 | PLANIFIÉ | Luna + Sol   | E1     | C05, C07     | routage d’instructions par feature                                   | invariants Capture observés consignés sans dupliquer les règles racine                  |
| B19 | FAIT     | Terra + Sol  | E2     | B02, B08     | runner qualité local multiplateforme                                 | aucun JSON/binaire périmé accepté ; dépendances strictes ; 5 profils ; zéro upload      |
| B20 | FAIT     | Sol          | E0     | B06          | comparatif GPUI vs React chrome                                      | GPUI écarté pour 0.1 ; fallback Tauri reste Slint/egui ; [doc](gpui-vs-react-chrome.md) |

Preuve B11 Windows courante : au SHA `82b22e086e3d71a6833a24f04a26b5778326127f`, les quatre workspaces npm et les
19 packages Rust du Viewer portent le nom canonique, tout en conservant les alias de crates et binaires runtime
inventoriés. Le runner exige `infinite-viewer.exe` (45 420 032 octets, SHA-256
`70861B2FCC3ED680EC9B209C81981B06EE7295C3D058ECB08700E4568DD1C36A`) et force l'override prioritaire vers
`infinite-viewer-media-worker.exe` (3 290 112 octets, SHA-256
`03089D0BD0C99AD867A8B698BBA54231EB1A1647D9210E12FD9549EF4D66CED5`) avec l'alias historique volontairement
introuvable. Deux processus Tauri/Edge 151 passent 1/1 chacun : le premier persiste classement et géométrie, le runner
renomme le catalogue E2E fermé en `atlas.sqlite3`, puis le second recrée `infinite-viewer.sqlite3`, conserve la source
N−1 et réhydrate l'état exact. Le smoke natif passe ensuite 19/19, dont le worker, l'IPC et le rendu des trois échantillons
sur l'overlay Vulkan. Un ancien catalogue N−1 du profil E2E est sauvegardé puis restauré. Seul le rejeu macOS reste dû,
donc B11 reste `EN COURS`.

Preuve B17 Windows courante : au SHA `d319fb611844f4f5b31093cbe2fed4817fa9aac0`, le rapport release éligible
`artifacts/benchmarks/native-process-windows-d319fb6.json` mesure la création Win32 du processus jusqu'au chrome
visible par WebDriver en 5,048 s. Cette borne haute inclut l'attachement du driver et conserve `profileCold: false`.
Après deux warmups, 20 bascules Grid/Canvas donnent p50/p95/p99/max 154 675/195 412/200 437/200 437 µs. Sur 30,446 s
d'idle après 10 s de stabilisation, l'arbre Tauri/WebView2/worker compte 9 processus, 634 716 160 octets de working set,
917 090 304 octets privés et 7,852 % d'un cœur. L'exécutable release non bundlé mesure 26 395 136 octets, SHA-256
`9299D0833AA81B0B65199A026568A3F150E8227954E45AFFFB6437EA3D37D06E`. Le run rouge `3705421` à 10,165 % reste
conservé localement ; la fenêtre CPU a été allongée sans relâcher le budget de 10 %. B13 interdisant encore le bundle
réel et macOS n'ayant pas rejoué le protocole, B17 reste `EN COURS`.

Diagnostic B17 conservé : au SHA `a78afe2`, le renderer Vulkan reste strictement à 17 frames avant et après les 30,444
secondes idle, mais le groupe instrumenté WebDriver consomme 19,054 % d'un cœur. La variabilité des anciens runs
production est désormais expliquée : sous Windows, Tauri résout `app_data_dir()` par Known Folder et ignore les seules
variables `APPDATA/LOCALAPPDATA`. Les rapports `df88981`, `3b80947`, `9ba049c` et `3060b8d` pouvaient donc réouvrir le
catalogue utilisateur ; ils sont conservés, mais leur affirmation `profileCold: true` n'est pas recevable.

Gate production B17 Windows : au SHA propre `3d57999ee43c217d80f436923d808b760d3de08e`, le runner borne un profil
temporaire dédié, force le catalogue/cache/leases et le profil WebView2 à l'intérieur, puis exige
`nativeProfileIsolated: true` et `webviewProfileIsolated: true`. Sans feature E2E, WebDriver ni port 4445, après 30 s de
stabilisation, les 30,437 s mesurées donnent 3,439 % d'un cœur pour 9 processus, 601 870 336 octets de working set et
888 373 248 octets privés ; la fenêtre apparaît en 221 ms. Le worker adaptatif attend désormais le prochain heartbeat
à 1 s lorsqu'il est vide et mesure 0,00 % d'un cœur, contre 0,10 % dans la preuve `00dd474`; les jobs actifs conservent
leur cadence de 20 ms. Le rapport vert est `artifacts/benchmarks/native-production-idle-windows-3d57999.json`. Le
diagnostic WebDriver rouge reste distinct ; bundle réel, énergie processus/système et rejeu macOS restent dus.

## 6. Phase V — Viewer 0.1

Le rejeu natif Windows courant au SHA `8baf8f6` produit un manifeste `native --with-windows-display-move` propre,
`evidenceEligible: true` et vert 5/5 : build Tauri, déplacement physique 1/1, restart 1/1 + 1/1, smoke WebView2 19/19,
assainissement et contrôle des artefacts. La fenêtre passe de `DISPLAY1` à `DISPLAY2` puis revient, avec trois textures
et trois items visibles ; les deux écrans étant à 96 DPI, cette preuve ne ferme pas mixed-DPI. Le manifeste V02 avec
ouverture NTFS bloquée/takeover 1/1 reste attribué à `3d57999`, et R13 8/8 à `f6ae31f`. Ces preuves ne remplacent ni les
rejeux macOS au même contenu ni les portes matérielles et humaines.

| ID  | État     | Pilote                  | Effort | Dépend de          | Livraison                                       | Critère de sortie et preuve                                                                                                                                           |
| --- | -------- | ----------------------- | ------ | ------------------ | ----------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| V01 | FAIT     | Terra                   | E3     | B04                | scan par lots observable                        | lots 256 + canal natif prouvés macOS/Windows ; 257 fichiers verts à `add3e8b`                                                                                         |
| V02 | EN COURS | Terra + Sol             | E3     | V01                | annulation coopérative et reprise du scan       | Windows éligible `3d57999` : cancel/retry + abandon/takeover 1/1 ; rejeu macOS courant reste                                                                          |
| V03 | EN COURS | Luna + Terra            | E2     | V01                | état de scan Quiet Gallery                      | Windows courant : Chrome 20/20 `e4c6421` + natif éligible `9bf4663` ; rejeu macOS reste                                                                               |
| V04 | EN COURS | Terra                   | E2     | V01                | détection des fichiers disparus/revenus         | Windows natif éligible `9bf4663` : même identité + métadonnées après retour ; macOS reste                                                                             |
| V05 | FAIT     | Terra + Luna            | E3     | V01                | recherche FTS root-scopée et paginée            | macOS/Windows natifs : deux racines non vides et pagination ; Windows `29dc567`                                                                                       |
| V06 | EN COURS | Terra                   | E2     | V05                | notes Unicode et indexation FTS atomique        | catalogue `260932e` + IPC `9875230` ; persistance native Windows éligible `9bf4663` ; macOS reste                                                                     |
| V07 | EN COURS | Luna                    | E2     | V06                | inspector métadonnées/notes                     | Chrome 20/20 `e4c6421` + persistance WebView2 Unicode éligible `9bf4663` ; macOS reste                                                                                |
| V08 | FAIT     | Terra + Luna            | E3     | B04                | erreurs worker structurées et action de reprise | macOS/Windows natifs : corrompu, restart explicite et original intact ; Windows `add3e8b`                                                                             |
| V09 | FAIT     | Sol + Terra             | E3     | V08                | source modifiée pendant decode + cache stale    | macOS/Windows : fencing worker/hôte/cache ; natif `29dc567`, cœur Windows `81a5433`                                                                                   |
| V10 | FAIT     | Sol                     | E3     | B05, V01           | parcours réel 10k froid/chaud                   | macOS/Windows natifs : 10k → page 512 → grille virtualisée → Focus ; Windows `ae069b4`                                                                                |
| V11 | EN COURS | Luna + Terra            | E2     | V10                | E2E classement/transformation/redémarrage       | Windows : état exact après deux processus Tauri à `a9e317c` ; rejeu macOS reste                                                                                       |
| V12 | EN COURS | Sol                     | E3     | V10                | mixed-DPI, trackpad, surface/device loss        | Windows : surface/device + écran physique 96→96 `8baf8f6` ; mixed-DPI/trackpad restent                                                                                |
| V13 | EN COURS | Sol                     | E2     | V12                | veille/reprise et changement d’écran            | Windows : écran physique 1/1 `8baf8f6` + reprise synthétique ; veille réelle reste                                                                                    |
| V14 | EN COURS | Luna                    | E2     | V03, V28, V33      | accessibilité du parcours Viewer                | Chrome Axe + clavier/arbre virtuel WebView2 `722e09a` ; parcours Grid/Canvas et Narrator/VoiceOver humains restent                                                    |
| V15 | EN COURS | Sol                     | E3     | V10–V14            | budgets optimisés et rapport prolongé           | Windows : OS + soak + WPR système verts `040e50d` ; process/macOS restent                                                                                             |
| V16 | EN COURS | Luna                    | E1     | V15                | mise à jour de la vérité documentaire           | vérité Windows + validateur local synchronisés ; natif courant `8baf8f6` ; manifeste macOS restant                                                                    |
| V17 | PLANIFIÉ | Sol                     | E3     | V01–V16, V19–V34   | bundle interne non signé macOS/Windows          | démarre, migre et conserve catalogue/board ; explicitement non distribuable                                                                                           |
| V18 | PLANIFIÉ | Sol + Luna              | E5     | V17                | porte Viewer 0.1                                | tous les gates verts sans flakiness convertie en succès                                                                                                               |
| V19 | EN COURS | Terra + Sol             | E3     | V02, V04           | watcher root-scopé et rescan borné              | Windows : changements + overflow→rescan Tauri verts à `a749d03` ; rejeu macOS reste                                                                                   |
| V20 | EN COURS | Terra + Sol             | E3     | V02                | heartbeat temporel indépendant des lots         | Windows natif éligible `9bf4663` : lease sans lot + cancel/BUSY 3/3 ; macOS reste                                                                                     |
| V21 | EN COURS | Sol + Terra             | E4     | V04, R01           | chemins OS réversibles + File ID Windows        | aucun alias lossy ; rename/case-only conserve identité sur macOS et Windows                                                                                           |
| V22 | EN COURS | Terra + Sol             | E3     | V01, V20           | énumération réellement bornée/streamée          | Windows 1M : spool/ordre/mémoire/backpressure verts à `66153a2` ; rejeu macOS reste                                                                                   |
| V23 | EN COURS | Sol                     | E2     | B02, V02           | ouverture/migrations catalogue sérialisées      | Windows natif éligible `48de411` : création + réouverture à 4 processus 2/2 ; macOS reste                                                                             |
| V24 | FAIT     | Terra + Sol             | E2     | V02, V04           | présence par identité de scan                   | même milliseconde, decode rouge et snapshot tronqué ne purgent aucun présent                                                                                          |
| V25 | EN COURS | Terra + Sol             | E2     | V02, V20           | ack d'abandon borné sur I/O fichier bloquée     | Windows natif éligible `212cb0b` : oplock + ack 1 s + takeover/fencing 1/1 ; macOS reste                                                                              |
| V26 | FAIT     | Terra + Sol             | E2     | B04                | initialisation viewport native récupérable      | premier sync + tâche persistante prouvés macOS/Windows ; natif vert à `add3e8b`                                                                                       |
| V27 | EN COURS | Luna + Terra            | E2     | V01                | glisser-déposer d’un dossier sur la fenêtre     | Chrome 13/13 + natif Windows 11/11 verts ; preuve native macOS au SHA final restant                                                                                   |
| V28 | PLANIFIÉ | Terra + Luna, revue Sol | E3     | V10, V11           | contrat réversible Grid ↔ Canvas                | root/query/sélection/actif communs ; ancre Grid et caméra root/board-scopée persistées ; 100 bascules 10k mesurées jusqu’à la première frame native correcte          |
| V29 | PLANIFIÉ | Sol + Terra             | E4     | V21, V23, V26, V28 | index spatial catalogue et extents board        | migration N−1, positions par défaut interrogeables, requête rectangle root/board-scopée, révisions et bornes globales sans chargement complet                         |
| V30 | PLANIFIÉ | Sol + Terra             | E4     | V29                | pagination Canvas par bornes et deltas          | détail visible + overscan bornés, stale fencing, overview complet, rendu rebasé précis, culling/draw et writes GPU incrémentaux, aucun board complet par IPC          |
| V31 | PLANIFIÉ | Terra + Luna            | E3     | V30                | Fit board, Fit selection et minimap optionnelle | cadrage exact 10k/50k sous budget ; minimap fondée sur les extents/overview, jamais sur les seules textures résidentes                                                |
| V32 | PLANIFIÉ | Terra + Sol             | E3     | V11, V30           | lasso, déplacement groupé et Undo/Redo          | 100 nœuds déplacés fluidement, 1 000 sélectionnés, commit coalescé et reprise après fermeture forcée                                                                  |
| V33 | PLANIFIÉ | Terra + Luna            | E3     | V10, V28           | Grid dense et navigation globale                | densités, tri/reveal actif, plages et Select all hors page ; aucune image DOM ni rupture de contexte                                                                  |
| V34 | PLANIFIÉ | Sol                     | E4     | V15, V31–V33       | hardening 50k/100k et matériel réel             | 2 000 textures visibles, entrée OS→frame présentée, grandes coordonnées, disque lent/cache forcé, mixed-DPI, trackpad, veille/device-loss et matrice native mêmes SHA |

Preuve V15 Windows courante : au SHA `2a68b3a11c532371aea07bd311e42b3b8eec2bf0`, le binaire Tauri release SHA-256
`11874D87F8F734A92DEF44982CFBC2833E29D5B0DAADDD60503E3302D810DC6F` passe l'entrée OS Win32 1/1, puis le soak
`native-pan-zoom-60s` 1/1 après 30 interactions de warmup. Le rapport éligible et vert
`artifacts/benchmarks/native-pan-zoom-60s-windows-2a68b3a.json` conserve 1 899 latences sur 60,094 s et les 27
snapshots ressource bruts : p50/p95/p99/max 16 185/35 597/47 829/55 634 µs ; working set maximal 848 846 848 octets,
croissance 55 959 552 sous le budget inchangé de 67 108 864 ; VRAM dédiée maximale 569 364 480 octets et croissance
nulle. La RTX 4080 expose une observation carte entière de 15,36 W idle et 16,10 W actif au p50 (+0,74 W). Elle reste
`observationOnly: true`, non attribuable au processus et `energyGateClosed: false`. Le run rouge `b74b8a5` à
70 164 480 octets de croissance est conservé. Au SHA `040e50d`, l'entrée Win32 1/1 et le soak 60 s 1/1 sont verts :
2 004 échantillons, p50/p95/p99/max 15 830/18 887/22 678/69 679 µs, working set maximal 874 860 544 octets et
croissance 58 032 128 sous le budget inchangé de 67 108 864 ; la VRAM culmine à 579 518 464 avec croissance
10 506 240. WPR puis `tracerpt` mesurent le package système à 33,77 W idle et 78,69 W actif (+44,92 W), à partir des
picowatt-heures `_PKG` sans double compter PP0/PP1/DRAM. Le run RAM rouge `2b6a69c` à 100 749 312 octets reste
conservé. E3 event 37 n'expose pas le PID cible exact et onze correspondances de nom restent ambiguës ; l'attribution
processus et le rejeu macOS restent donc dus et V15 reste `EN COURS` avec `energyGateClosed: false`.

### Contrats Viewer

- React ne possède que le chrome. Caméra, picking, culling, LOD et animation restent dans le viewport Rust.
- Les commandes Tauri sont sémantiques et bornées, par exemple recherche, scan ou mutation de métadonnée.
- Une nouvelle migration SQLite est séquentielle, transactionnelle et testée depuis une base vide et la version N−1.
- Tout `data-testid` de ce parcours est un contrat public E2E.
- Les requêtes chaudes ont des plafonds de candidats et d’opérations testables ; un temps mur release complète la
  preuve sans remplacer le test de complexité.
- Une palette, une barre ou un panneau forme une surface unique. Ses lignes n'ont ni bordure ni fond au repos ; seul
  l'élément survolé, focusé ou sélectionné peut recevoir un fond actif discret.
- Le fallback navigateur n'imite jamais une bibliothèque avec des rectangles synthétiques. Sans surface native, le
  canvas reste continu et n'affiche qu'un statut textuel discret ; l'inspecteur ne fabrique aucun aperçu vide.

### Décomposition V21 — identité filesystem réversible

Le lot V21 est volontairement classé `E4` : il traverse le stockage, le scanner, le worker et les deux plateformes.
Chaque tranche reste livrable et réversible séparément ; aucune tranche ne remplace la preuve native de l'OS opposé.

| ID   | État     | Pilote       | Effort | Dépend de | Livraison                                                                 | Preuve locale minimale                                                                     |
| ---- | -------- | ------------ | ------ | --------- | ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ |
| V21A | FAIT     | Sol          | E1     | —         | ADR BLOB, UUID persistants, File ID comme indice, frontière `locationKey` | ADR 0024 relu ; formats et invariants explicites                                           |
| V21B | FAIT     | Terra + Sol  | E2     | V21A      | crate pur `atlas-native-path-key`, BLOB `IVPK/v1`, aucune Serde           | codec, malformed input, collision lossy Unix, surrogate Windows, Clippy strict             |
| V21C | FAIT     | Sol          | E2     | V21B      | sonde `NativeFileId` Unix et Windows `FILE_ID_INFO`                       | chemins/handles, rename, replacement et hardlink natifs verts ; Windows `cee8b34`          |
| V21D | FAIT     | Terra        | E2     | V21B      | observations scanner additives avec path key et display séparés           | anciens champs encore lisibles ; deux noms lossy distincts restent deux observations       |
| V21E | FAIT     | Terra + Sol  | E3     | V21C–V21D | migration catalogue v6→v7 transactionnelle                                | macOS + Windows : migration/rollback/FK/quick et séparateurs ; Windows `0a36d91`           |
| V21F | FAIT     | Terra + Sol  | E4     | V21E      | staging/reconciliation par scan, location UUID, hardlinks et replacement  | F1–F6 verts macOS/Windows ; preuve Windows finale `0a03219`                                |
| V21G | FAIT     | Terra        | E2     | V21E      | protocole worker v4 avec wire path privé, borné et File ID attendu        | macOS/Windows : wire borné, identité/TOCTOU, erreurs codées et hôte privé ; `03f0c86`      |
| V21H | FAIT     | Terra        | E2     | V21F–V21G | commandes Tauri racine/location, grants opaques et résolveur chaud        | macOS/Windows : ownership, clé supprimée, grant mono-usage et connexion chaude ; `b674700` |
| V21I | FAIT     | Luna + Terra | E2     | V21H      | Browse/preview TypeScript migrés vers `locationKey`                       | `absolutePath` absent des contrats/UI ; unitaires et E2E navigateur 8/8                    |
| V21J | FAIT     | Terra        | E1     | V21I      | suppression des commandes IPC production acceptant des chemins bruts      | validator local, grants mono-usage et registre de lease privé prouvés                      |
| V21K | EN COURS | Sol + Luna   | E3     | V21C–V21J | matrice E2E native chemins et renommages macOS/Windows au même SHA        | Windows SMB nommé + manifeste natif 5/5 `a1f173e` ; même SHA macOS reste                   |
| V21L | EN COURS | Sol          | E2     | V21K      | preuve de non-régression 10k                                              | macOS/Windows 10k + scheduler 100k verts ; fermeture après matrice V21K                    |

Le code cœur V21B est terminé lorsque son commit est propre ; `V21` reste `EN COURS` tant que V21K et V21L ne sont pas
verts. L'ancien catalogue lossy est migré sans deviner : toute ligne non vérifiable reste explicitement à réconcilier.

### Décomposition V21F — staging et réconciliation de snapshot

ADR 0025 interdit toute réconciliation autoritaire pendant un lot : un snapshot complet est d'abord stagé, puis planifié
en O(n) et publié dans une transaction unique. Les étapes ci-dessous restent séparées pour que chaque invariant puisse
être revu et annulé indépendamment.

| ID    | État | Pilote      | Effort | Dépend de | Livraison                                                      | Preuve locale minimale                                                         |
| ----- | ---- | ----------- | ------ | --------- | -------------------------------------------------------------- | ------------------------------------------------------------------------------ |
| V21F1 | FAIT | Terra + Sol | E2     | V21C–V21E | présence + `file_id_key` avant decode, non-Serde               | macOS/Windows : scanner/staging/fail-closed verts ; Windows `c348619`          |
| V21F2 | FAIT | Terra + Sol | E3     | V21F1     | migrations v8/v9 : staging, FK de lease, indexes natifs        | macOS/Windows : vide/N−1, rollback/FK/quick/takeover ; Windows `32d1446`       |
| V21F3 | FAIT | Sol + Terra | E3     | V21F2     | planificateurs pur complet + conservateur, ambiguïté bloquante | 29 tests, swaps/displaced/hardlinks/unsafe/10k O(n), Clippy strict             |
| V21F4 | FAIT | Terra       | E3     | V21F2–F3  | batches idempotents vers staging uniquement                    | replay identique vert, conflit rouge, aucune mutation asset/FTS avant complete |
| V21F5 | FAIT | Terra + Sol | E4     | V21F4     | completion atomique, stale/missing/FTS, rollback intégral      | 44 tests catalogue : rename/swap/replacement/fault/decode/FTS/migration        |
| V21F6 | FAIT | Sol + Luna  | E3     | V21F5     | preuves natives et performance                                 | macOS/Windows 10k + case/slash verts ; benchmark Windows `0a03219`             |

Le scanner traite l'identité comme une observation additive. À la frontière sensible, le worker ouvre une seule fois le
fichier sans suivre le lien final, lit metadata et File ID depuis ce handle, puis décode ce même handle. Taille, horodatage,
identité native et limites de pixels sont revalidés avant toute publication de lease.

La preuve optimisée macOS du nouveau protocole sur 10 000 fichiers est verte depuis un commit propre : l'apply
catalogue froid reste sous 0,4 s, l'apply chaud p95 sous 0,3 s, et browse/recherche p95 sous 10 ms. Sur Windows au SHA
propre `0a03219`, le scan froid prend 1,406 s, l'apply froid 1,184 s, l'apply chaud p95 806,8 ms, browse p95 24,6 ms et
recherche p95 18,0 ms. Le rapport release est éligible, identifie `iv-windows-x64-rtx4080`, démarre depuis une base v8
et mesure sa mise à niveau v9. Les 6 tests de chemins Windows et les 29 tests de réconciliation, dont case-only et 10k
O(n), sont verts avec Clippy strict. V21F6 et son parent V21F sont fermés.

V21G est fermé sur macOS et Windows. Au SHA propre Windows `03f0c86`, les 6 tests protocole prouvent la version 4, les
frames bornées, le rejet des chemins natifs invalides, les codes d'échec stables et les champs d'événement camelCase ;
les 10 tests du processus worker couvrent notamment remplacement après capture d'identité, écriture ou remplacement
après decode et file bornée. Les 7 tests hôte conservent les chemins de lease dans le registre privé, sérialisent un
statut expurgé et réutilisent la connexion catalogue chaude. Clippy strict est vert sur les trois frontières. Le profil
natif éligible `ae069b4` construit et exerce le vrai worker avec WebView2 : échec `decodeFailed`, restart explicite,
preview saine et source originale intacte, dans une suite 11/11 verte.

V21H est également fermé sur Windows au SHA propre `b674700`. Les 67 tests catalogue rejettent désormais explicitement
une paire avec mauvais asset, une clé inconnue et une clé supprimée avec la même erreur redacted ; le test de commande
prouve le grant opaque mono-usage. Les 7 tests hôte conservent la connexion catalogue chaude hors du thread UI et les
chemins de lease privés. Les 21 tests de contrats et le validator structurel confirment que seuls `assetId + locationKey`
traversent Tauri. Clippy strict est vert ; le profil natif `ae069b4` apporte la preuve WebView2 du chemin valide.

V21I–J restent fermés par leurs preuves macOS et navigateurs existantes. Le scheduler borné ne conserve que les jobs
actifs et son benchmark release 100k reste sous 1 ms maximum après suppression de la compaction globale à 107,5 ms.

La tranche Windows de V21K est maintenant verte au SHA propre `a1f173ec37d3713d7c324bece2009c951c46d814`.
Les cinq crates chemins/identité/planification/mutation/runtime passent 100/100 avec Clippy strict ; le test externe
supplémentaire passe 1/1 sur le partage nommé non administratif `\\localhost\Users`. Il refuse toute racine locale ou
partage finissant par `$`, conserve la forme UNC, puis prouve staging, publication no-replace face à une cible tierce,
retry et empreinte finale dans un sous-dossier temporaire supprimé. Le profil
`native --with-windows-smb` est `evidenceEligible: true` et passe 5/5, dont restart 1/1 + 1/1, WebView2 19/19 et les
trois textures Vulkan. La racine UNC reste uniquement dans l'environnement du processus et n'est pas sérialisée dans
`artifacts/validation/local-gates-native.json`. V21K reste `EN COURS` uniquement parce que macOS doit rejouer la
matrice au même SHA avec ses noms non-UTF8.

La preuve de performance Windows de V21L est prête, sans desserrer de budget : corpus 10k release éligible à `0a03219`,
parcours natif 10k Grid/Focus à `ae069b4`, puis scheduler 100k au SHA propre `30db212`. Ce dernier mesure 1,8 million de
soumissions en 1,015 s, p95 0 µs, p99 1 µs et maximum 601,2 µs, avec 90 000 jobs supersédés pour 10 000 survivants par
passage. V21L reste `EN COURS`, car sa dépendance V21K exige encore le rejeu macOS au même SHA.

La reprise V08 est désormais explicite : un échec de preview reste bloqué jusqu'à l'action « Réessayer » et ne relance
plus le même job à chaque rafraîchissement du statut worker. Les codes d'échec sont traduits en messages courts sans
chemin local ; « Réessayer » et « Relancer » restent des actions texte transparentes dans le pied de fenêtre, sans carte
ni fond décoratif. Le profil natif construit maintenant le vrai worker avant le shell et refuse un faux vert si ce
processus n'est pas disponible. Sur macOS et Windows, un PNG reconnu mais tronqué produit `decodeFailed`, le redémarrage
augmente la génération, une preview valide termine ensuite et les octets de l'original corrompu restent identiques. Le
rejeu Windows est vert dans le profil natif éligible au SHA propre `add3e8b` ; V08 est fermé.

V09 lie maintenant chaque preview persistée à `locationKey`, File ID natif, taille et date de modification. Le worker
décode depuis un seul handle, garde un handle jumeau sur le même objet et revalide ce handle ainsi que le chemin courant
juste avant publication. L'hôte refait la validation native avant rendu et le catalogue rejette le cache dès que la
localisation ou son empreinte change ; les entrées historiques de la migration v9→v10 restent volontairement sans
empreinte et ne sont donc jamais prises pour des hits. Les tests macOS couvrent remplacement atomique et écriture en
place après décodage, migration idempotente, invalidation catalogue et remplacement après résolution. Le scénario Tauri
attend une vraie lease, remplace atomiquement la source via deux capacités opaques puis prouve son rejet avant rendu/cache.
Sur Windows, le profil natif éligible `29dc567` remplace physiquement la source sur NTFS après decode et rejette la lease
avant rendu/cache. Au SHA propre `81a5433`, les tests worker couvrent aussi remplacement atomique et écriture en place
avant publication, puis les tests hôte et catalogue prouvent le rejet du même chemin et l'invalidation avant `browse`.
V09 est fermé sans confondre la preuve WebView2 de la lease et la preuve Rust du cache.

V10 possède désormais une preuve native macOS distincte du benchmark de catalogue. Le scénario crée 10 000 PNG,
les indexe par lots dans le vrai catalogue, charge une fenêtre de 512 assets, vérifie que la grille demande au plus
deux pages de 512, puis passe le même scene graph en Focus. Focus ne conserve qu'une instance GPU ; l'arbre virtuel
reste plafonné à 256 nœuds tout en annonçant les 10 000 éléments. Le test borne également le scan à 30 s, chaque
transition Grid/Focus à 5 s, le p95 CPU des frames à 8,34 ms et leur maximum à 50 ms dans le binaire E2E natif. Cette
preuve est également verte sur Windows dans le profil natif éligible au SHA propre `ae069b4`, avec WebView2, NTFS et
le backend Vulkan réels. Le scénario hydrate le chrome avec la fenêtre bornée, actionne les vrais contrôles Grid puis
Focus et attend la transition Rust ; aucun second producteur E2E n'écrit directement le layout natif. Le test overlay
établit explicitement son propre prérequis Grid, donc l'ordre des fichiers ne transforme plus une préférence Focus
persistée en échec. V10 est fermé.

## 7. Phase R — renommage sûr et Magika

Le renommage est une saga durable entre filesystem et SQLite, jamais présenté comme une transaction ACID globale.
L’`asset_id` reste l’identité ; le chemin est une localisation mutable.

| ID  | État     | Pilote       | Effort | Dépend de | Livraison                                                   | Critère de sortie et preuve                                                             |
| --- | -------- | ------------ | ------ | --------- | ----------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| R01 | FAIT     | Sol          | E2     | B04       | ADR sémantique FS macOS/Windows                             | Unicode, casse, noms réservés, longueur, symlinks, volumes et réseaux décidés           |
| R02 | FAIT     | Terra        | E3     | R01       | crate pur `rename-core` et AST de modèle                    | aucun I/O ; parser total ; diagnostic positionné ; mêmes entrées = même AST             |
| R03 | FAIT     | Luna + Terra | E2     | R02       | variables date/séquence/dossier/dimensions/EXIF/métadonnées | golden tests, Unicode et valeurs manquantes explicites                                  |
| R04 | FAIT     | Terra        | E3     | R03       | planificateur stable sur snapshot catalogue/FS              | ordre stable ; hash de plan ; limite batch ; aucun écrasement                           |
| R05 | EN COURS | Sol          | E3     | R04       | collisions intra-lot, externes, casse et cycles             | NTFS casse/ADS/réservés verts ; classificateurs APFS au même SHA restent                |
| R06 | FAIT     | Terra        | E3     | R04       | migration journal `rename_operations/entries`               | transitions validées, indexes/FK, `quick_check`, migration N−1                          |
| R07 | EN COURS | Sol + Terra  | E4     | R05, R06  | staging même volume et checkpoints durables                 | fault injection avant/après chaque rename ; aucune perte/duplication                    |
| R08 | EN COURS | Sol          | E3     | R07       | recovery idempotent au démarrage                            | startup + hard-kill staging Windows verts ; preuve macOS du même binaire reste          |
| R09 | FAIT     | Terra + Sol  | E2     | R07       | commit catalogue/FTS/cache                                  | transaction atomique, identité/géométrie/rating/tags/cache conservés                    |
| R10 | EN COURS | Sol + Terra  | E3     | R08, R09  | Undo comme nouvelle opération                               | moteur + hard-kill Undo Windows verts ; reprise WebView2 13/13 ; macOS reste            |
| R11 | EN COURS | Luna + Terra | E3     | R04       | aperçu exhaustif Base UI                                    | Windows natif éligible `212cb0b` : aperçu/exécution/Undo réel ; même SHA macOS reste    |
| R12 | EN COURS | Luna + Terra | E3     | R07–R10   | historique, rapport et reprise UX persistants               | Windows natif éligible `fe85625` : rapport/Resume/startup + hard-kill 4/4 ; macOS reste |
| R13 | EN COURS | Sol          | E4     | R07–R12   | chaos test 1k+ fichiers macOS/Windows                       | Windows éligible `f6ae31f` : 1k 1/1 + kill 4/4 + tiers 3/3 + OS 112/5 1/1 ; macOS reste |
| R14 | FAIT     | Terra        | E2     | R01       | trait `FileTypeDetector` et fake déterministe               | timeout/cancel/score/version du modèle ; aucune dépendance renderer/React               |
| R15 | FAIT     | Sol + Terra  | E2     | R14       | spike Magika embarqué vs sidecar worker                     | sidecar dédié retenu ; mesures macOS faites, reproduction Windows due en R16            |
| R16 | EN COURS | Terra + Sol  | E3     | R15       | adapter Magika local borné                                  | sidecar/supervisor macOS + compile Windows verts ; bundle/preuves Windows dus           |
| R17 | EN COURS | Terra + Sol  | E2     | R16, V01  | intégration différée au scanner                             | scheduler/cache/coordinator livrés ; wiring hôte et preuves natives dus                 |
| R18 | PLANIFIÉ | Luna + Terra | E2     | R17       | UI mismatch extension/type                                  | signalement uniquement ; jamais de renommage ou acceptation automatique                 |
| R19 | PLANIFIÉ | Sol          | E3     | R13, R17  | benchmark renommage + Magika                                | débit, p95/p99, RAM, annulation et impact viewport mesurés séparément                   |
| R20 | PLANIFIÉ | Sol + Luna   | E5     | R01–R19   | porte Renommage 0.1                                         | crash/collision/undo/restart sans incohérence ni fichier perdu                          |

Séquence durable : validation snapshot → journal `prepared` → staging local au volume → publication sans écrasement →
transaction catalogue/FTS → `completed`. Un déplacement inter-volume est hors périmètre 0.1.

Magika ne génère pas de noms : il détecte un type réel. Une proposition sémantique future utilisera un pipeline distinct
et ne pourra jamais appliquer une mutation sans aperçu et confirmation.

R14 livre la frontière pure `atlas-file-type-core`, sans moteur Magika ni réseau. Le chemin natif reste une capacité
Rust privée ; tout résultat recopie l'empreinte source. Le runner borne délai total, concurrence et file d'attente,
transmet deadline et annulation coopérative à l'adapter, et normalise les erreurs sans chemin. Un adapter bloquant devra
utiliser un pool dédié borné ou un sidecar interrompable, jamais l'exécuteur async. Le score entier est informatif : seule la décision explicite
`Trusted` de l'adapter autorise une comparaison d'extension ; `GenericFallback` reste toujours inconclusif. Le faux
détecteur est scripté par UUID et utilise le temps Tokio déterministe. L'ADR 0027 fixe cette frontière avant le spike R15.

R16A/B livrent le protocole binaire privé borné et le sidecar Magika 1.1.0. Le worker ouvre une fois sans suivre le
symlink/reparse final, exige le File ID et revalide identité, taille et date sur le même handle après inférence. Les
extensions composées officielles (`tar.gz`, `tar.bz2`) restent valides, tandis que les formes ambiguës sont refusées.
ONNX Runtime est chargé dynamiquement depuis un chemin absolu adjacent ; le provisionnement réseau n'existe que sous
la commande locale explicite `npm run provision:file-type-runtime -- --target <triple> --download`, avec vérification
SHA-256 de l'archive et de chaque fichier. Le superviseur local borne la file et les délais, interrompt aussi une écriture
de commande bloquée, puis tue, récolte et redémarre le processus. Le staging release hors ligne et le lab optimisé lient
la preuve au SHA Git, au binaire et au manifeste exacts. Cette avancée ne ferme pas R16 : les rapports matériels complets,
le bundle signé et la preuve native Windows MSVC au même SHA restent obligatoires.

R17 commence sans connecter Magika au scan : `atlas-file-type-scheduler` admet immédiatement un nombre borné de tâches,
réutilise uniquement les succès liés à l'identité native, la taille, la date nanoseconde, l'extension réclamée et la
version complète du détecteur, puis rejette tout résultat tardif après invalidation. La connexion produit reste bloquée
jusqu'au wiring hôte et aux preuves natives : les migrations 0013/0014 persistent maintenant l'empreinte exacte, le
dernier `scan_id` autoritaire et un cache dérivé par `locationKey`. `atlas-file-type-coordinator` parcourt les misses par
curseur, ferme SQLite avant chaque inférence, publie sous fences et annule proprement un run abandonné. L'ADR 0029 fixe
les invariants et le benchmark 10 000 fichiers restant.

R11 dispose désormais de sa frontière native : React soumet uniquement `rootId`, `assetId`, `locationKey` et le modèle.
Rust résout les chemins exacts, exige le File ID indexé, revalide taille/date, photographie les dossiers, calcule le plan
et le préflight natif, puis conserve les capacités dans un registre mémoire borné à 16 aperçus pendant cinq minutes.
L’IPC ne retourne que les feuilles ancien/nouveau nom, un UUID opaque et les hashes du plan/analyse. L’exécution consomme
le token une seule fois et exige le hash affiché ; un retry après réponse perdue relit ou reprend le journal. L’interface
Base UI est intégrée sans modal ni carte, virtualise l'aperçu exhaustif, sélectionne chaque occurrence par `locationKey`
et relit le catalogue après succès afin de restaurer l'ordre et les `layoutIndex` autoritatifs. Le navigateur prouve un
seul fond actif, les deux thèmes, le clavier et l'accessibilité ; l'E2E Tauri macOS prouve aperçu sans mutation,
confirmation, publication de deux fichiers et rafraîchissement. Au SHA `e88712e`, l'E2E desktop Windows WebView2
(msedge 151) passe 11/11, dont le même parcours inspecteur : aperçu sans mutation, publication de deux PNG, Undo
confirmé, noms restaurés et `locationKey` identiques. Les diagnostics détaillés par ligne restent à livrer dans R12/R13
avant de fermer la porte R20. L'Undo immédiat est désormais une seconde opération confirmée : React demande un aperçu
root-scopé à partir de l'UUID terminé, Rust génère un nouvel UUID, inverse les feuilles redacted, puis réutilise
strictement le même registre borné, le même hash, `rename_execute`, le journal et le recovery. L'E2E Tauri macOS et
Windows prouvent que l'aperçu inverse ne touche pas au disque, que la confirmation restaure les deux noms et que les
`locationKey` restent identiques.
Le profil natif propre `212cb0b` rattache désormais ce même scénario Windows au manifeste `evidenceEligible: true` :
le smoke WebView2 17/17 crée deux PNG, vérifie les deux lignes d'aperçu sans mutation, publie, prépare l'Undo sans
mutation, restaure les noms puis compare les `locationKey` avant/après. R11 est fermé côté Windows ; son statut global
reste `EN COURS` jusqu'au rejeu macOS du même contenu.
R12 a maintenant sa fondation durable : la migration v12 classe sans ambiguïté les nouvelles opérations en Forward ou
Undo, lie chaque Undo à un unique parent Forward terminé de la même racine et fige cette provenance en SQLite. Les
anciennes lignes restent `Legacy` plutôt que d'être devinées. Les lecteurs de recovery, y compris le reçu terminal
idempotent, valident cette chaîne. La liste et le statut root-scopés sont redacted ; l'inspecteur expose la première
opération Undo, Resume ou `needs_attention` des cent plus récentes. Undo prépare son aperçu natif sans ancien aperçu
React ; Resume prépare un token opaque lié à racine/opération/révision, puis l'exécute après confirmation explicite. Le
navigateur couvre ces réhydratations synthétiques, le retry du même token et les races navigation/racine. L'E2E
desktop Windows interrompt maintenant une publication après `prepared`, refuse le retry automatique, puis reprend
via « Reprendre le renommage interrompu » sans muter avant confirmation. Le même chemin que `setup()`
(`recover_startup_renames`) complète ensuite une saga `prepared` : fichiers publiés, historique en Undo. Un
`reloadSession` WebDriver ne tue pas le process Rust. Les hard-kill après staging/publication, en Forward comme en Undo,
sont maintenant des tests d'intégration Windows. Le rapport détaillé root-scopé relit le même journal validé, expose
uniquement les feuilles neutralisées, identités opaques, états et timestamps de chaque ligne, et garde chemins parents,
staging, fingerprints, hashes et codes d'échec dans Rust. Le contrat, la commande et l'interface exhaustive passent en
navigateur Windows. Au SHA `fff1d60`, `npm run build:e2e:desktop` produit `infinite-viewer.exe` (SHA-256
`1FC91297EB1D63B0E2D994F6E0B43A873E9F58101BB907902867CC2B466B8AE1`) puis le scénario Tauri ciblé WebView2/Edge 151
passe 1/1 : interruption après `prepared`, rapport natif exhaustif de deux lignes, rendu redacted, et Resume terminé.
Cette preuve ne couvre pas la suite d'interaction OS roue/drag. Aucune progression ou annulation simulée n'est affichée.
Au SHA propre `fe85625`, le gate `native --with-rename-hard-kill` rattache les quatre arrêts brutaux Forward/Undo au
même manifeste `evidenceEligible: true` que le smoke WebView2 17/17. Ce dernier vérifie le rapport natif de deux lignes
sans chemin, fingerprint, code d'échec ou hash, affiche les deux lignes, confirme Resume, puis exerce séparément le
recovery startup et son historique Undo. R12 est fermé côté Windows ; le rejeu macOS du même contenu reste dû.

R13 commence par un cycle natif de 1 000 PNG : chaque source passe par le staging durable, chaque octet réapparaît sous
la cible attendue, les `asset_id`/`location_id` suivent le nouveau nom, aucun staging ne reste et `quick_check` demeure
vert. Au SHA propre `f6ae31f`, le gate
`native --with-rename-hard-kill --with-windows-rename-chaos` rattache au même manifeste `evidenceEligible: true` le
cycle 1 000 fichiers 1/1, les quatre hard-kill Forward/Undo, trois protections contre les remplacements tiers et
l'injection `ERROR_DISK_FULL` (112) avant staging / `ERROR_ACCESS_DENIED` (5) avant publication. Chaque erreur conserve
exactement un exemplaire, puis la reprise publie et ferme le journal. Le profil complet passe 8/8, dont restart
1/1 + 1/1 et WebView2 19/19. R13 est fermé côté Windows ; le rejeu macOS du même contenu reste dû.

R10/R12 ajoutent une interruption de processus réelle pendant Undo, d'abord après le syscall de staging puis après le
syscall de publication, avant leurs checkpoints respectifs. Sur Windows, les deux reprises restaurent le nom original,
conservent un seul exemplaire et terminent la nouvelle opération avec sa lignée `Undo`. Le rejeu du même fixture sur
macOS reste dû ; le rapport détaillé R12 est livré côté moteur, contrat, navigateur et Tauri Windows au même SHA.

R01 est fixé par l’ADR 0026 : aucun écrasement, staging sibling sur le même volume pour la casse et les cycles, identité
native exacte, recovery fail-closed et Undo conditionnel à l’empreinte post-opération. R02 livre le parseur pur borné :
`{{`/`}}` échappent les accolades, `{variable}` et `{variable:format}` produisent un AST positionné, sans résoudre une
variable ni toucher au filesystem. Les variables et leur sémantique commencent en R03.

R03 résout `{name}`, `{ext}`, `{folder}`, `{seq}`, `{width}`, `{height}`, `{date}`, `{exif:clé}` et `{meta:clé}` vers
un `OsString` natif borné. `{name}` préserve les octets Unix non-UTF-8 au lieu de les convertir en texte lossy ; la date
est une valeur murale déjà choisie en amont, avec les jetons stricts `%Y`, `%m`, `%d`, `%H`, `%M` et `%S`. Une valeur
absente suit une politique explicite `Error` ou `Empty` ; aucun fallback implicite ne rend deux plans différents selon
l’environnement.

R04 trie le snapshot par ordre catalogue, clé source native et `location_id`, puis attribue la séquence et calcule un
hash BLAKE3 canonique couvrant identités, chemins, empreintes et actions. Le plan est borné à 10 000 entrées, exige une
empreinte File ID/taille/mtime nanoseconde cohérente avec la plateforme et bloque toute cible exacte occupée hors du
lot. Une cible qui est elle-même une source du lot reste admissible afin que R05 analyse explicitement swaps et cycles.

La tranche pure de R05 consomme des classes de collision opaques, déterministes et scoped au dossier, fournies par le
backend natif : elle ne calcule jamais une équivalence avec `lowercase()` ou une normalisation Unicode générique. Elle
bloque les cibles équivalentes et les occupants tiers, distingue le case-only, extrait les cycles à stager et ordonne
les chaînes acycliques de la cible vers la source. Sur NTFS, le préflight refuse désormais CON/AUX/COM/LPT, ADS et
suffixes point/espace, et un dossier sensible à la casse distingue `Photo.png` de `photo.png`. R05 reste `EN COURS`
pour le rejeu APFS/macOS au même SHA.

R06 ajoute la migration additive v11 et deux machines d’état partagées avec le schéma. Le journal persiste les UUID,
hashs de plan/analyse, clés natives source/cible/staging, ordre de publication et empreintes avant/après, sans dépendre
des chemins d’affichage. Des triggers refusent tout saut de checkpoint, une FK cascade les entrées avec leur opération
et un index partiel interdit deux sagas non résolues sur la même racine. Les tests comparent exhaustivement le graphe
Rust au graphe SQLite, rejettent les empreintes partielles et les orphelins, puis prouvent l’upgrade v10→v11,
l’idempotence, `foreign_key_check` et `quick_check`.

R07 est découpé en checkpoints qui doivent rester indépendamment relisibles après arrêt brutal :

| ID   | État     | Pilote      | Effort | Dépend de | Livraison                                                   | Critère de sortie et preuve                                                         |
| ---- | -------- | ----------- | ------ | --------- | ----------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| R07A | FAIT     | Terra + Sol | E2     | R06       | API runtime du journal, relecture stricte et révisions CAS  | préparation atomique ; corruption rouge ; checkpoint entrée/opération indivisible   |
| R07B | EN COURS | Sol         | E3     | R05, R07A | classificateurs APFS/NTFS et noms de staging sibling privés | Windows SMB nommé éligible `a1f173e` ; preuve macOS au même SHA reste               |
| R07C | EN COURS | Sol + Terra | E4     | R07B      | staging et publication natives sans écrasement              | Windows SMB no-replace + retry `a1f173e` ; même binaire macOS reste                 |
| R07D | EN COURS | Sol         | E3     | R07C      | injection de faute à chaque frontière syscall/journal       | frontières simulées + hard-kill Forward/Undo Windows 4/4 ; même binaire macOS reste |

R07A conserve les clés IVPK/IVFI uniquement dans Rust, limite chaque saga à 10 000 entrées, vérifie en une lecture
set-based que root/asset/location/source correspondent encore au catalogue, puis persiste plan et entrées dans une
transaction `IMMEDIATE`. Les transitions exigent état et révision attendus ; une publication sans empreinte après
mutation est refusée. `staging → publishing` exige toutes les entrées `staged`, et
`publishing → catalog_pending` exige toutes les entrées `published` ; une tentative prématurée restaure aussi la
révision par rollback transactionnel. Les états terminaux d’opération et d’entrées sont finalisés ensemble afin qu’une
reprise ne masque jamais une entrée non résolue.

La tranche pure de R07B refuse déjà les composants vides, traversals, NUL et séparateurs ; Windows ajoute caractères
réservés, ADS, suffixe point/espace et familles de devices, extension comprise. La limite de composant reste fournie
par le futur backend après requête sur le dossier réel : aucune constante universelle n’est inventée. Les noms de
staging sont des composants ASCII opaques construits depuis 128 bits d’entropie OS et ne contiennent aucun UUID ou nom
source. `atlas-rename-fs` ouvre déjà les sources sans suivre le dernier symlink, exige File ID + taille + timestamp,
interroge la limite de composant du dossier, énumère les noms exacts et délègue les lookups case-only/Unicode au
filesystem réel. Il relie ensuite analyse, staging et hash du plan dans l'unique chemin de préparation du journal.
Cette prévalidation ne crée aucun fichier : la réservation exclusive et la publication no-replace appartiennent à
R07C. Les destinations encore absentes sont maintenant triées et regroupées par le comparateur natif du dossier :
`_PC_CASE_SENSITIVE` et CoreFoundation non littéral sur macOS, `FILE_CASE_SENSITIVE_INFO` et
`CompareStringOrdinal` sous Windows. Deux noms équivalents sont donc refusés avant journal ou mutation, sans
`lowercase` ni normalisation inventée par l'application. Les 17 tests natifs macOS passent. Au SHA `529c93e`, NTFS
Windows exerce un dossier insensible (temp) et un dossier sensible (`fsutil` / Developer Mode), plus une publication
`\\localhost\C$` après fallback volume si `FileCaseSensitiveInfo` n'est pas supporté. Au SHA `a1f173e`, le partage
nommé non administratif `\\localhost\Users` passe le même préflight et garde sa racine privée dans l'environnement du
runner. Le manifeste natif 5/5 est éligible ; R07B reste ouvert uniquement pour le rejeu macOS au même SHA.

R07C introduit deux frontières distinctes. `atlas-rename-fs` ouvre la source sans suivre le composant final, exige le
droit de renommage, revalide File ID/taille/mtime depuis le handle puis déplace source → staging ou staging → cible avec
une primitive atomique no-replace. macOS utilise `renameatx_np(RENAME_EXCL)` entre deux noms relatifs au même descripteur
de dossier et synchronise le dossier après chaque succès. Windows construit un `FILE_RENAME_INFO` borné et utilise
`SetFileInformationByHandle(ReplaceIfExists=false)` sur un handle ouvert avec `FILE_FLAG_WRITE_THROUGH`. La destination
est désormais un chemin étendu `\\?\` / `\\?\UNC\` : les tests NTFS locaux prouvent Unicode, chemin > `MAX_PATH`,
dossier sensible à la casse et publication `\\localhost\C$`. Au SHA `e700f24`, un contrat Windows verrouille ensemble
`FILE_FLAG_OPEN_REPARSE_POINT` et `FILE_FLAG_WRITE_THROUGH` sur l'unique handle de mutation ; la suite native passe
22/22 et les quatre hard-kill Forward/Undo passent sans perte ni doublon. Le test nommé SMB de `a1f173e` ajoute une
cible tierce après staging, vérifie `DestinationOccupied`, puis publie sans perte après retrait de cette cible. R07C
reste ouvert pour le même binaire macOS.
Après le syscall, la cible est rouverte sans suivre un lien et doit exposer exactement l'empreinte journalée.

`atlas-rename-runtime` orchestre ensuite la saga durable : insertion `prepared`, passage `staging`, checkpoint de chaque
entrée, passage `publishing`, publication dans l'ordre de dépendance et empreinte post-opération dans le même checkpoint,
passage `catalog_pending`, puis commit catalogue et fermeture `completed`. Il ne simule pas une transaction globale : si un syscall réussit avant un
échec SQLite, le journal reste volontairement derrière le filesystem pour que R08 tranche par empreintes exactes. Les
tests macOS prouvent une publication simple et un swap complet sans écrasement. Au SHA `e700f24`, `atlas-rename-fs`
passe 22/22 sur NTFS Windows : publication, swap par staging, Unicode, chemin long, casse et `\\localhost\C$`. R07D
injecte déjà un arrêt avant/après la préparation, chaque transition d'opération, chaque move, chaque checkpoint d'entrée
et le commit catalogue : aux 18 frontières, la base se rouvre et le contenu existe exactement une fois entre source,
staging et cible. Quatre processus Windows sont aussi tués après les syscalls de staging/publication en Forward et Undo ;
macOS doit rejouer le même binaire.

La première tranche R08 reprend ensuite chaque état `prepared`, `staging`, `publishing` ou `catalog_pending` depuis les
trois capacités exactes source/staging/cible. Un journal en retard n'avance que si une unique empreinte prouve le syscall
déjà réussi ; la reprise est idempotente, y compris au milieu d'un swap. Un occupant tiers ne peut jamais être remplacé :
l'opération passe en `needs_attention` avec staging et cible intacts. Le shell desktop exécute désormais ce passage de
façon synchrone avant le cache, le worker et l'exposition du Viewer. Les opérations non terminales sont chargées une
seule fois ; une racine conflictuelle est clôturée sans mutation si elle était encore `prepared`, ou reste en
`needs_attention`, puis les autres racines indépendantes continuent. Une panne catalogue/horloge/observation arrête en
revanche le démarrage afin de ne jamais exposer un catalogue en retard sur le filesystem. Le rapport borné
`recovered/cancelled/rolled_back/attention_required` est conservé dans l'état Tauri sans chemin natif. Un rollback
pré-achèvement replace d'abord toutes les entrées publiées dans leur staging privé, puis restaure les noms sources :
les chaînes, swaps et cycles ne peuvent donc pas se bloquer mutuellement. Chaque syscall et checkpoint est repris
idempotemment après réouverture ; un occupant tiers du nom source est préservé et clôture l'opération en
`needs_attention`. Le démarrage reprend aussi un journal resté en `rolling_back`. La reprise simulée est verte sur
Windows à `6b4ad80`. Un process enfant est désormais tué après le syscall de staging et avant le
checkpoint : la reprise rouvre le journal et publie le fichier unique. La preuve macOS du même
binaire reste due. R09 effectue maintenant la transaction catalogue/FTS/cache
avant de déclarer le renommage terminé. Elle revalide les liaisons du journal, libère ensemble les clés natives des swaps,
réécrit les localisations exactes, rafraîchit seulement les documents FTS touchés et ferme toutes les entrées dans la
même transaction `IMMEDIATE`. Les UUID d'asset/localisation, classements, transformations, tags, notes et cache restent
inchangés ; six frontières internes injectées prouvent le rollback intégral.

La première tranche R10 charge uniquement une opération `completed` dont chaque entrée possède une empreinte
post-publication complète, construit un plan inverse pur puis repasse par le préflight natif, le staging no-clobber et
le commit catalogue ordinaires. Undo est donc une nouvelle saga auditée et récupérable, jamais une réécriture de
l'historique. Un swap retrouve ses octets, chemins, `asset_id` et `location_id` d'origine ; le remplacement d'une
destination par un tiers est refusé avant insertion du nouveau journal même avec une taille et un timestamp identiques,
car le File ID diffère. Une interruption après le syscall de publication reprend idempotemment depuis le nouvel
identifiant d'opération après réouverture de la base. Le moteur Undo/recovery est vert sur NTFS Windows à `6b4ad80`.
Le câblage Tauri/UX macOS est livré : l'action plate
« Rétablir les noms » ouvre un aperçu inverse
exhaustif, exige une seconde confirmation, annonce « Rétablissement… », relit le catalogue après succès et conserve
l'aperçu exact pour une reprise idempotente si la réponse native est perdue. R10 reste ouvert uniquement parce que la
preuve native NTFS/WebView2 au même SHA n'a pas encore été exécutée.

## 8. Phase C — capture native 0.1

La capture vit dans un sibling/helper séparé pour isoler permissions, cycle de fenêtre et API native. Les deux backends
partagent des contrats étroits, pas une abstraction qui cacherait les coûts de ScreenCaptureKit ou D3D11/WGC.

| ID  | État     | Pilote       | Effort | Dépend de             | Livraison                                             | Critère de sortie et preuve                                                              |
| --- | -------- | ------------ | ------ | --------------------- | ----------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| C01 | FAIT     | Sol          | E2     | B04                   | ADR processus, permissions et frontières IPC          | ADR 0030 : sibling explicite, handles/pixels privés et aucune permission dans le viewer  |
| C02 | EN COURS | Terra        | E2     | C01                   | contrats `CaptureTarget/Request/Result/Error`         | IDs/générations/coordonnées/leases bornés livrés ; revue et preuve Windows restent       |
| C03 | PLANIFIÉ | Luna + Terra | E2     | C02                   | state machine permission/idle/select/capturing/export | transitions totales, annulation et erreurs normalisées testées                           |
| C04 | PLANIFIÉ | Sol          | E3     | C02                   | découverte écrans/fenêtres macOS                      | `SCShareableContent`/filter, exclusion overlay/app, changements dynamiques               |
| C05 | PLANIFIÉ | Sol          | E4     | C04                   | capture écran/fenêtre macOS                           | `SCScreenshotManager` still ; `SCStream` seulement si justifié et mesuré                 |
| C06 | PLANIFIÉ | Sol          | E3     | C02                   | découverte écrans/fenêtres Windows                    | picker WGC d’abord ; HWND/moniteur interop après décision identité/capability            |
| C07 | PLANIFIÉ | Sol          | E4     | C06                   | capture écran/fenêtre Windows                         | D3D11/WGC free-threaded, `ContentSize`, device loss, row pitch et leases testés          |
| C08 | PLANIFIÉ | Sol + Luna   | E3     | C04, C06              | overlay région multi-écran natif                      | coordonnées physiques/logiques correctes, clavier/Escape, focus fiable                   |
| C09 | PLANIFIÉ | Terra        | E2     | C05, C07, C08         | crop/composition région hors UI                       | résultat exact aux bords et sur échelles différentes                                     |
| C10 | PLANIFIÉ | Sol          | E2     | C05, C07              | sauvegarde atomique locale                            | temp même volume, flush, rename sans écrasement, nettoyage/recovery                      |
| C11 | PLANIFIÉ | Sol          | E2     | C05, C07              | presse-papiers natif par plateforme                   | PNG et format natif compatible ; durée de vie après fermeture testée                     |
| C12 | PLANIFIÉ | Sol          | E2     | C01                   | raccourci global et conflits                          | enregistrement/échec/rebinding explicites ; aucun vol silencieux de raccourci            |
| C13 | PLANIFIÉ | Luna + Terra | E2     | C03                   | chrome capture minimal Quiet Gallery                  | écran/fenêtre/région, copier/enregistrer, état permission et erreur accessibles          |
| C14 | PLANIFIÉ | Sol          | E3     | C05–C13               | veille/reprise, hot-plug et changement DPI            | state machine repart ou explique l’erreur ; aucune capture décalée                       |
| C15 | PLANIFIÉ | Sol          | E4     | C05–C14               | E2E natifs macOS/Windows sur matériel                 | écran, fenêtre, région, save, clipboard, cancel et permission refusée                    |
| C16 | PLANIFIÉ | Terra        | E2     | C10                   | projet d’annotation non destructif versionné          | document séparé de l’original, sérialisation/migration testées                           |
| C17 | PLANIFIÉ | Luna + Terra | E3     | C16                   | rectangle, flèche, texte et surlignage                | hit testing, clavier, undo/redo et export aplati déterministes                           |
| C18 | PLANIFIÉ | Sol + Terra  | E3     | C16                   | redaction réellement aplatie                          | pixels couverts dans l’export ; métadonnées/preview ne révèlent pas la zone              |
| C19 | PLANIFIÉ | Terra        | E2     | C16                   | crop et historique récent                             | projet rouvrable ; origine et export distingués                                          |
| C20 | PLANIFIÉ | Sol          | E3     | C05, C07              | pipeline SDR explicite                                | profil couleur/alpha/format documentés et testés bout en bout                            |
| C21 | PLANIFIÉ | Sol          | E4     | C20                   | spike HDR matériel                                    | aucune conversion 8 bits cachée ; rapport écran/OS/GPU joint                             |
| C22 | PLANIFIÉ | Luna         | E2     | C13, C17              | accessibilité capture/annotation                      | focus, labels, contraste et reduced motion, tests clavier                                |
| C23 | PLANIFIÉ | Sol          | E3     | C15                   | benchmark latence/mémoire/énergie                     | mesure locale + signpost/ETW : raccourci→overlay et validation→clipboard p50/p95/p99/max |
| C24 | PLANIFIÉ | Terra + Sol  | E2     | C10, V01              | ouverture immédiate dans le Viewer                    | passage d’un chemin/asset, jamais des pixels via IPC                                     |
| C25 | PLANIFIÉ | Sol + Luna   | E5     | C01–C15, C20, C22–C24 | porte Capture 0.1                                     | slice écran/fenêtre/région fiable sur les deux OS ; annotation avancée peut suivre       |

Les items C16–C19 forment le lot Annotation 0.2. Ils ne bloquent pas la première porte Capture si le produit confirme
que sauvegarde et presse-papiers constituent la slice 0.1.

### Décisions techniques avant les backends Capture

- `capture-core` doit représenter BGRA8 et des espaces de coordonnées explicites ; le contrat actuel région-en-pixels
  ne suffit pas pour les points ScreenCaptureKit, les DIP Windows, les origines négatives et les régions multi-écrans.
- Une frame native devient un lease RAII interne, non sérialisable et non clonable. IOSurface, texture/handle D3D11,
  génération, synchronisation et fermeture restent dans un registre borné du runtime Capture.
- Les bindings Objective-C, COM et D3D11 demanderont probablement de l’`unsafe`. L’exception sera limitée aux crates
  plateforme, avec invariant documenté par bloc et API publique sûre ; le lint workspace ne sera pas relâché.
- Le backend macOS doit décider preflight/demande TCC, exclusion de l’app et cycle d’une capture still. Le backend
  utilise `SCScreenshotManager` sur macOS 14+ ; `SCStream` est réservé au flux continu ou à une compatibilité mesurée.
- Le backend Windows commence avec le picker sécurisé pour les fenêtres. Le frame pool est free-threaded et borné ;
  les capacités borderless/programmatique attendent une identité package stable.
- En 0.1, une région chevauchant plusieurs écrans est soit interdite clairement, soit composée depuis plusieurs
  frames. Le comportement doit être décidé avant de figer le contrat public.
- Les budgets Capture commencent en observation. Ils ne deviennent bloquants qu’après deux baselines reproductibles
  par plateforme ; HDR reste un jalon séparé après la porte SDR.

## 9. Phase G — flux unifié et livraison interne

| ID  | État     | Pilote       | Effort | Dépend de     | Livraison                              | Critère de sortie et preuve                                        |
| --- | -------- | ------------ | ------ | ------------- | -------------------------------------- | ------------------------------------------------------------------ |
| G01 | PLANIFIÉ | Terra        | E2     | V18, C24      | inbox locale de captures               | ingestion idempotente ; fichiers sources conservés                 |
| G02 | PLANIFIÉ | Luna + Terra | E2     | G01, R20      | capture → sélection → aperçu renommage | chemin utilisateur complet couvert en E2E natif                    |
| G03 | PLANIFIÉ | Terra        | E2     | G01           | séparation bases/permissions évaluée   | ADR fondé sur risque et latence, pas sur symétrie esthétique       |
| G04 | PLANIFIÉ | Sol          | E2     | V18, R20, C25 | migrations et rollback de données      | upgrade/downgrade supporté ou refus explicite sans corruption      |
| G05 | BLOQUÉ   | humain + Sol | E2     | B12, B13      | bundle et identité définitifs          | identifiant, licence, icônes et texte légal validés                |
| G06 | BLOQUÉ   | humain + Sol | E4     | G05           | signature/notarisation/installeurs     | credentials fournis hors dépôt ; tests install/uninstall           |
| G07 | PLANIFIÉ | Sol + Luna   | E3     | G04, G05      | RC interne non signée                  | corpus, E2E, budgets, accessibilité et audit dépendances verts     |
| G08 | PLANIFIÉ | Sol          | E5     | G01–G07       | porte de livraison                     | plan de reprise, risques résiduels et preuves liés au commit exact |

## 10. Ordonnancement d’exécution

| Vague               | Travaux                          | IA en tête               | Sortie observable                                                |
| ------------------- | -------------------------------- | ------------------------ | ---------------------------------------------------------------- |
| **W0 — maintenant** | B03, B06–B09, B14, B16, B17, B19 | Luna/Terra, revue Sol    | corpus, réduction visuelle et preuves locales de baseline        |
| **W1**              | B04, B05, V01–V05                | Terra/Sol                | scan observable et recherche sur corpus 10k                      |
| **W2**              | V06–V15                          | Terra/Sol + Luna UI      | parcours Viewer réel, reprise et performances                    |
| **W3A**             | R01–R13                          | Sol/Terra                | renommage déterministe, journalisé et récupérable                |
| **W3B**             | C01–C15, C20                     | Sol, en parallèle de W3A | capture native minimale sur les deux OS                          |
| **W4**              | R14–R20, C22–C25                 | Terra/Sol + Luna         | Magika optionnelle et portes produit                             |
| **W5**              | G01–G08                          | Sol/Terra                | flux unifié et RC interne ; items externes explicitement bloqués |

## 11. Règles d’exécution et d’arrêt

1. Chaque bug reçoit un test au niveau utile le plus bas avant d’être déclaré corrigé.
2. Toute modification viewport/cache/scheduler/rendu produit un rapport optimisé conforme au contrat de benchmark.
3. Un budget ne peut être desserré sans ancien et nouveau rapports bruts et explication de la régression.
4. Les E2E navigateur tournent avant chaque handoff ; une modification Tauri/IPC/fenêtre/permission exige aussi le
   profil natif local sur chaque OS affecté.
5. Une flakiness reste rouge. Un retry peut collecter un artefact, jamais transformer le verdict.
6. Les artefacts restent sous `artifacts/`, ne sont jamais uploadés automatiquement et excluent secrets, chemins
   locaux, pixels source et contenu utilisateur.
7. L’exécution s’arrête pour demander une décision si elle atteint licence, identité bundle, certificat, consentement IA
   distante, déplacement inter-volume ou politique de données.
8. Les différences de code macOS/Windows sont acceptées dès qu’elles préservent le contrat utilisateur et améliorent
   performance, fiabilité ou intégration native.
9. Réactiver un runner hébergé ou un bot de dépendances exige une décision explicite du propriétaire couvrant coût,
   déclencheurs, permissions et rétention ; un push seul n’autorise aucune automation.

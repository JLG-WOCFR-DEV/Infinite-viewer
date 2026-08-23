# Plan d'exécution — reprise Windows (agent Cursor / Grok 4.6)

> Rédigé le 13 août 2026 sur la machine macOS, à partir d'une revue complète du dépôt (architecture,
> code, roadmap, UX). Public visé : un agent IA exécutant dans Cursor sur la machine Windows x64.
>
> Source de vérité des statuts : [execution-roadmap.md](execution-roadmap.md). Ce plan ne remplace
> pas la roadmap ; il ordonne la reprise Windows et liste les pièges connus.

## 0. Contexte en quatre phrases

Le viewer (catalogue SQLite v14, viewport wgpu, worker média JPEG/PNG, renommage journalisé avec
Undo) est prouvé localement sur Windows au SHA `6022d8a` ; le rejeu macOS au même SHA reste dû
(item B15).
La composition WebView2/Vulkan est corrigée par un HWND enfant dédié, au-dessus du WebView et
dimensionné par le viewport ; le test natif des trois previews la couvre sur Windows. Le risque
outillage restant est que ~21 scripts npm directs invoquent encore `python3`, introuvable sur un
Windows standard, même si les runners de gates résolvent correctement `python`. Les îlots non
câblés (delivery/cloud, Magika, capture/HDR) sont hors périmètre de cette reprise.

## 1. Règles impératives (résumé exécutable d'AGENTS.md)

- Ne pas renommer aveuglément les alias `atlas-*` et `ATLAS_*` restants : ils couvrent des contrats de compatibilité,
  des sélecteurs E2E stables ou de vrais concepts d'atlas GPU.
- Jamais de caméra par frame, de pixels ou de base64 à travers l'IPC Tauri.
- Aucune GitHub Action, Dependabot ou runner hébergé. Toute la qualité est locale.
- Un test flaky reste rouge ; un retry documente, il ne convertit jamais en vert.
- Chaque bug corrigé reçoit un test de régression au niveau le plus bas utile.
- Changement viewport/cache/scheduler/rendu ⇒ rapport de benchmark optimisé (p50/p95/p99/max,
  échantillons, durée, SHA, machine) via les profils locaux.
- Une preuve macOS ne prouve jamais Windows, et réciproquement. Ne marquer `FAIT` dans
  `docs/execution-roadmap.md` qu'avec un manifeste local `evidenceEligible` au SHA propre.
- Artefacts sous `artifacts/` uniquement, sans secret, chemin personnel ni pixel utilisateur.
- S'arrêter et demander à Jérôme pour : licence (B12), identifiant de bundle/distribution (B13),
  activation du bundle/signature, secrets, ou toute décision produit non listée ici.

## 2. Phase W0 — Environnement (E1, ~0,5 j)

Installer, dans cet ordre, sans rien laisser d'implicite :

1. **Visual Studio Build Tools 2022** : workload « Développement Desktop en C++ » + Windows 11 SDK.
2. **Rust via rustup** (hôte `x86_64-pc-windows-msvc`). `rust-toolchain.toml` épinglera 1.96.0
   avec clippy/rustfmt automatiquement.
3. **Node 22.18+ LTS 22** (`.nvmrc` = 22, `engines` = ^22.18.0 ; Node 26 non supporté par l'E2E)
   et npm 10 (`packageManager` npm@10.9.2).
4. **Python 3.12** (le lanceur `py -3.12` suffit ; sert uniquement aux validateurs).
5. **WebView2 Evergreen Runtime** (préinstallé sur Windows 11 ; vérifier sinon).
6. Git : `git config core.longpaths true` (corpus et target génèrent des chemins longs).

Puis, à la racine du dépôt (PowerShell) :

```powershell
npm ci
cargo fetch --locked
py -3.12 -m venv .venv
.venv\Scripts\Activate.ps1
python -m pip install -r requirements-dev.txt
npm run doctor
npm run quality:tools   # liste les versions exigées de taplo, nextest, deny, llvm-cov, machete
```

`quality:tools` n'installe rien : installer manuellement les versions exactes qu'il affiche
(`cargo install --locked <outil> --version <x>`), plus `rustup component add llvm-tools-preview`.

Note performance : si les benchmarks sont anormalement lents, une exclusion Windows Defender pour
`target/` et `generated-corpora/` est une décision de Jérôme, pas de l'agent — la proposer,
ne pas l'appliquer.

## 3. Phase W1 — Premier lancement natif (E2, le vrai test)

```powershell
cargo build -p infinite-viewer-media-worker   # produit le worker canonique et le binaire de compatibilité
npm run tauri:dev --workspace @infinite-viewer/desktop
```

Résolution du worker : `apps/desktop/src-tauri/src/media_worker_host.rs` (voisin du binaire, puis
`target/{debug,release}`, sinon variable `INFINITE_VIEWER_MEDIA_WORKER_PATH`, avec fallback de compatibilité).

Preuve B11 au SHA `82b22e0` : les workspaces npm et packages Rust Viewer sont canoniques ; le restart E2E refuse un
binaire desktop non canonique et force
`INFINITE_VIEWER_MEDIA_WORKER_PATH` vers le sidecar `infinite-viewer-media-worker.exe` et rend l'alias historique
introuvable. Le premier processus Tauri persiste classement et géométrie ; entre les processus, le runner remet le
catalogue fermé sous `atlas.sqlite3`. Le second processus migre vers `infinite-viewer.sqlite3`, conserve la source N−1
et réhydrate l'état exact. Les deux phases passent 1/1 sous Edge 151 ; tout ancien catalogue N−1 du profil E2E est
sauvegardé puis restauré. Le smoke natif passe 19/19, dont le worker, l'IPC et les trois cartes Vulkan. Seul le rejeu
macOS reste ouvert pour B11.

**Scénario de diagnostic si la fenêtre est noire, blanche ou sans viewport :**

1. Isoler la cause : chrome React visible mais canvas vide ⇒ surface wgpu ; rien du tout ⇒
   composition WebView2/transparence.
2. La création de surface est dans `apps/desktop/src-tauri/src/viewport_host.rs` (le chemin
   main-thread est macOS-only ; Windows crée en direct — vérifier backend DX12 retenu et
   `preferred_alpha_mode`, qui préfère déjà `Opaque`).
3. Si la transparence est le problème : créer une **config par plateforme**
   `apps/desktop/src-tauri/tauri.windows.conf.json` (fusionnée par Tauri 2) qui surcharge
   `"transparent": false` — ne pas toucher au comportement macOS, ne pas retirer
   `macOSPrivateApi` du fichier principal. Documenter la décision dans
   `docs/execution-roadmap.md` (B15/V26) avec le symptôme observé.
4. Valider ensuite : redimensionnement continu, DPI ≠ 100 %, thème clair/sombre, folder picker,
   scan d'un dossier JPEG/PNG réel, previews affichées, pan/zoom/inertie, Focus, crop.

Sortie de phase : l'app démarre, affiche de vraies previews et le parcours
dossier → grille → Focus fonctionne à la main. Sinon, corriger ici avant tout le reste.

**Constat Windows du 14 août 2026 (clone neuf, Node 22.18 portable, `tauri:dev`) :**

- Vite 403 `I:/I:/...` : `new URL(...).pathname` sur Windows. Corrigé dans
  `apps/desktop/vite.config.ts` via `fileURLToPath` + `path.resolve` (à commiter depuis macOS
  si le clone Windows l’a appliqué à la main).
- Fenêtre Tauri/WebView2 : chrome React visible (pas une fenêtre noire).
- Scan : 3 images dénombrées, pas d’écran d’erreur.
- **Previews absentes** : le catalogue et l’IPC métier tiennent ; le chemin worker → lease →
  ingest wgpu ou la composition DX12/WebView2 ne présente pas les pixels. Distinguer ensuite :
  barre d’état (backend renderer, file worker) ; rectangles colorés (GPU OK, decode/ingest KO)
  vs zone vide (surface/scissor/alpha). Ne pas avancer W3 tant que ce trou n’est pas tranché.
- **Journal de diagnostic** (chrome, ouvert par défaut) : `Ctrl+Alt+J` ou l’icône terminal dans
  la barre d’état (`Ctrl+Shift+J` est déjà la console Chromium/WebView2). Il capte `console.error` /
  `warn` / `info`, les erreurs fenêtre/promesse, et les échecs worker. Bouton **Copier** : coller
  le rapport dans le chat. Aucun pixel n’y figure.

## 4. Phase W2 — Outillage cross-platform (E1–E2)

1. **Scripts `python3`** : remplacer, dans `package.json`, les invocations directes
   `python3 scripts/xxx.py` par un lanceur Node unique (par ex. `scripts/run-python.mjs`) qui
   résout dans l'ordre : `INFINITE_VIEWER_PYTHON` → `.venv` (`Scripts/python.exe` ou
   `bin/python`) → `python3` → `python` → `py -3.12`. Les runners (`run-local-gates.mjs`,
   `validate-local.mjs`, `doctor.mjs`) résolvent déjà correctement : s'aligner sur leur logique,
   ne pas la dupliquer si elle est importable. Test de régression au niveau utile (exécution d'un
   `npm run validate:sqlite` sur Windows et macOS ensuite).
2. **E2E desktop** : suivre `tests/e2e/README.md` ; `npm run build:e2e:desktop` puis
   `npm run test:e2e:desktop` (WebdriverIO + tauri-driver ; nécessite le msedgedriver correspondant
   à la version WebView2 installée). Ne pas affaiblir les asserts pour « passer ».
3. Ne PAS toucher aux scripts Magika (`provision-file-type-runtime.mjs`,
   `stage-file-type-sidecar.mjs`) : hors périmètre, l'hôte file-type est volontairement `Disabled`.

## 5. Phase W3 — Baseline B15 (E3, porte de sortie de la reprise)

Dans l'ordre, en corrigeant chaque gate rouge avant de passer au suivant :

```powershell
npm run verify:local -- --profile fast
npm run verify:local -- --profile quality
$env:INFINITE_VIEWER_BENCH_MACHINE = "iv-windows-x64-<cpu>-<ram>-<gpu>"   # alias stable, non personnel
npm run verify:local -- --profile native
npm run verify:local -- --profile performance
npm run verify:local -- --profile full
```

- Le manifeste (`artifacts/validation/local-gates-<profil>.json`) doit finir `passed` et
  `evidenceEligible` (arbre propre, SHA identique à la baseline macOS ou nouvelle baseline
  commitée puis rejouée sur les deux OS).
- Benchmarks : si des budgets de `benchmarks/budgets.json` échouent sur ce matériel, **ne pas les
  desserrer** sans joindre ancien + nouveau rapports bruts et explication (règle AGENTS.md).
  Les rapports Windows restent locaux ; s'il faut committer une évidence, suivre la convention
  d'allowlist de `.gitignore` (`artifacts/benchmarks/*-macos.json` → ajouter l'équivalent
  `*-windows.json`).
- Mettre à jour B15 (et B16 « preuve Windows à rejouer ») dans `docs/execution-roadmap.md`.

Preuve Windows du 15 août 2026 : profil `full` 49/49 vert au SHA propre `6022d8a`, manifeste
`evidenceEligible`, Chrome 151 12/12, WebView2 natif 10/10, Rust core 397/397, desktop 43/43 et
benchmarks/soak sous budget sur `iv-windows-x64-rtx4080`. B15 reste `EN COURS` jusqu'au rejeu
macOS du même SHA ; B16 est fermé par le rejeu visuel Windows.

V26 est fermé au SHA `add3e8b` : le profil natif éligible prouve le premier rendu récupérable et
le test unitaire conserve la même tâche d'initialisation après timeout.

V01 est fermé par le même profil : 257 PNG traversent le canal natif en plusieurs lots monotones,
avec un snapshot intermédiaire non terminal et un total final/catalogue exact de 257.

V08 est fermé par le même profil : un PNG tronqué produit `decodeFailed`, le worker redémarre
explicitement avec une nouvelle génération, une preview saine termine et la source reste inchangée.

V10 est confirmé au SHA propre `ae069b4` : 10 000 PNG sont indexés, la fenêtre reste bornée à
512, puis les vrais contrôles du chrome établissent Grid et Focus avec respectivement 512 et une
instance native. Le profil WebView2 passe 11/11 deux fois de suite après suppression de la course
entre le producteur React et les commandes E2E directes ; l'overlay établit désormais Grid sans
dépendre de la préférence laissée par le scénario précédent.

V05 est fermé au SHA propre `29dc567` : le profil natif éligible 4/4 indexe deux dossiers NTFS
non vides, pagine les deux résultats de la racine primaire et exclut le résultat homonyme de la
seconde racine. La suite native compte 11/11 scénarios WebView2 verts.

V09 est fermé par le natif `29dc567` et les tests Rust au SHA propre `81a5433` : remplacement
atomique et écriture en place après decode sont rejetés par le worker, le remplacement au même
chemin est rejeté par l'hôte, puis le catalogue masque le cache périmé avant `browse`.

V21C est fermé au SHA propre `cee8b34` sur le volume NTFS du clone : `FILE_ID_INFO` renvoie le
même identifiant Windows par chemin et handle, un rename le conserve, un remplacement le change
et deux hardlinks le partagent. Les 9 tests du crate sont verts.

V21E est fermé au SHA propre `0a36d91` : les 66 tests catalogue Windows valident la migration
v6→v7, le conflit de séparateurs `a/b` contre `a\b` laissé explicitement non vérifié, le rollback
injecté, le retry idempotent, les clés étrangères et `quick_check`.

V21F1 est fermé au SHA propre `c348619` : le scanner Windows passe 12/12 avec identité native,
les tests catalogue couvrent staging et clé native malformée fail-closed, et le crate IVFI reste
sans dépendance Serde. Clippy strict est vert sur scanner et catalogue.

V21F2 est fermé au SHA propre `32d1446` par une exécution catalogue distincte 66/66 : schéma
vide, migrations v7→v8 puis v8→v9, rollback injecté, réouverture idempotente, FK, `quick_check`,
indexes natifs et takeover de lease sont verts sur Windows.

V21F6 et le parent V21F sont fermés au SHA propre `0a03219` : benchmark release 10 000 éligible
sur `iv-windows-x64-rtx4080`, scan froid 1,406 s, apply froid 1,184 s, apply chaud p95 806,8 ms,
browse p95 24,6 ms et recherche p95 18,0 ms. Les cas slash Windows, case-only et les deux
planificateurs 10k O(n) passent 6/6 + 29/29 avec Clippy strict.

V21G est fermé au SHA propre `03f0c86` : protocole v4 6/6, processus worker 10/10 et hôte privé
7/7 passent sur Windows avec Clippy strict. Le profil natif éligible `ae069b4` construit le vrai
worker et passe 11/11 avec WebView2 ; les erreurs restent codées et les chemins de lease sont
retirés avant sérialisation Tauri.

V21H est fermé au SHA propre `b674700` : catalogue 67/67, contrats 21/21, grants opaques
mono-usage, résolveur catalogue chaud 7/7 et validator de frontière passent avec Clippy strict.
Mauvais asset, clé inconnue ou supprimée renvoient la même erreur expurgée ; le chemin valide est
exercé dans le profil natif WebView2 `ae069b4`.

La partie performance Windows de V21L est verte : corpus 10k release `0a03219`, parcours natif
10k `ae069b4`, puis scheduler 100k éligible `30db212` (p95 0 µs, p99 1 µs, max 601,2 µs,
1,8 million d'échantillons). Ne fermer V21L qu'après la matrice V21K dont il dépend.

V21K est vert côté Windows au SHA propre `a1f173ec37d3713d7c324bece2009c951c46d814` : la matrice
chemins/identité/planification/mutation/runtime passe 100/100 avec Clippy strict, puis le partage nommé non
administratif `\\localhost\Users` passe 1/1. Le test conserve la forme UNC, stage, refuse une cible tierce sans
l'écraser, reprend la publication et relit l'empreinte finale ; son sous-dossier temporaire est supprimé. Le profil
`native --with-windows-smb` produit ensuite un manifeste `evidenceEligible: true` vert 5/5, sans sérialiser la racine
UNC. Seul le rejeu macOS au même SHA reste obligatoire pour fermer V21K.

## 6. Phase W4 — Preuves natives Windows dues (E3–E4)

La plupart sont couvertes par le profil `native`/`full` ; le reste demande des scénarios ciblés.
Items marqués « Windows dû » dans `docs/execution-roadmap.md` à fermer et re-statuer :

- **Viewer** : V02 est fermé côté Windows au SHA propre `c08cb6f` : l'oplock NTFS/takeover passe 1/1 dans le même
  manifeste natif éligible 5/5 que le parcours WebView2 cancel/retry. Le contrat abandonne l'owner et son heartbeat au
  lieu de prétendre interrompre `CreateFile`; le rejeu macOS courant reste dû. V04 est fermé côté Windows au SHA propre
  `9bf4663` : tombstone, retour d'identité et métadonnées passent dans le profil natif `evidenceEligible`. V20,
  introduit à `0c83b96`, est lui aussi fermé côté
  Windows par ce manifeste courant : le test observe directement en SQLite que le démarrage du heartbeat porte le
  lease à la durée de production avant de rendre la main, sans aucun lot ; le cancel réveille l'attente 10 s et un
  `BEGIN IMMEDIATE` concurrent provoque un retry BUSY sans cancel. Les trois contrats passent 3/3.
  V23 est fermé côté Windows au SHA propre `48de411` : création/migration et réouverture passent 2/2 avec quatre
  processus concurrents, version identique et `quick_check`, dans un profil natif `evidenceEligible`.
  V25 est fermé côté Windows au SHA propre `212cb0b` : oplock batch NTFS, idle ack borné à 1 s, takeover après TTL et
  ancien owner fencé passent 1/1 dans un profil natif `evidenceEligible`. Seul le rejeu macOS reste dû.
- **Identité filesystem** : V21K/L sont fermés côté Windows à `a1f173e` ; même SHA macOS restant.
- **Renommage** : au SHA `e700f24`, R07B/C passe 22/22 sur NTFS local, casse sensible et
  `\\localhost\C$`. Le contrat de mutation verrouille `FILE_FLAG_OPEN_REPARSE_POINT` et
  `FILE_FLAG_WRITE_THROUGH` ; le préflight refuse CON/ADS/suffixes. Les quatre hard-kill Forward/Undo après staging
  ou publication reprennent sans perte ni doublon. Le partage nommé SMB et le manifeste éligible passent à
  `a1f173e` ; seul le rejeu hard-kill/macOS au même SHA reste. R11 est fermé côté Windows au SHA propre `212cb0b` :
  l'aperçu/exécution/Undo de deux PNG passe dans le smoke natif éligible, avec absence de mutation avant confirmation,
  noms restaurés et `locationKey` identiques. R12 est fermé côté Windows au SHA propre `fe85625` : rapport natif
  expurgé de deux lignes, Resume, recovery startup et quatre hard-kill Forward/Undo passent dans le même manifeste
  éligible. R13 est fermé côté Windows au SHA propre `f6ae31f` : cycle 1 000 fichiers 1/1, conflits tiers 3/3,
  injections OS 112/5 1/1 et hard-kill 4/4 passent dans un profil natif éligible 8/8. Le rejeu macOS du même contenu
  reste dû.

Méthode : un item = une exécution prouvée + statut mis à jour + éventuels correctifs avec test de
régression. Ne pas regrouper dix items dans un commit ; suivre le style de commit existant
(`feat(rename): …`, `fix(viewport): …`).

## 7. Phase W5 — Chantiers produit (APRÈS previews Windows + B15)

Le **glisser-déposer d’un dossier** n’est plus optionnel : c’est l’item **V27** de
`docs/execution-roadmap.md` et une exigence Phase 1. Il peut se coder sur macOS (chrome +
capability Tauri + même commande de scan que le picker) dès que le contrat IPC est stable ;
la preuve native Windows reste due.

Les autres lots restent après B15, sauf indication contraire de Jérôme :

1. **V27 — Drag-and-drop d’un dossier** (prioritaire). Capability `dialog`/`fs` déjà là ; ajouter
   le drop Tauri sur la fenêtre, refuser les fichiers isolés en 0.1 (dossier seulement), lancer
   le scan existant. Critère : déposer un dossier = même résultat que le picker ; E2E navigateur
   et E2E natif. Aucun chemin brut côté React (`locationKey` / grant opaque).
   Windows fermé le 15 août 2026 : le test natif couvre hover, fichier et sélection multiple
   refusés, puis scan réel d'un dossier via le grant opaque ; le rejeu natif macOS reste dû.
2. **Réouverture de la dernière bibliothèque** au démarrage. Critère : cold start → images
   visibles sans clic.
   Fermé côté Windows le 20 août 2026 au SHA `fc7ff0e` : le catalogue choisit la racine au dernier
   scan terminé uniquement depuis sa clé native vérifiée ; React reçoit un `rootId`, un nom
   d'affichage et une page bornée, jamais le chemin natif. Une sélection utilisateur concurrente
   fence la réponse de démarrage tardive. Les 172 tests unitaires JS/TS et 120 tests Rust ciblés,
   Chrome 19/19 et Tauri/WebView2 17/17 en 78 s passent. Le test natif scanne une image, recharge le
   WebView à froid puis retrouve total, inspecteur et instance Vulkan sans clic. React Doctor reste
   à 100/100 ; le rejeu natif macOS reste dû.
3. **Notation au clavier** : 1–5 étoiles, 0 efface, favoris/labels, viewport focusé.
   Fermé côté Windows le 20 août 2026 au SHA `7898f7a` : `1`–`5` notent, `0` efface,
   `F` bascule le favori et `6`–`9` appliquent rouge/jaune/vert/bleu sans voler `R` à la rotation.
   Chrome 17/17 et Tauri/WebView2 15/15 sont verts ; le profil natif propre est
   `evidenceEligible: true` et relit `rating: 5`, `favorite: true`, `label: red` depuis Rust.
   Le redémarrage complet est fermé côté Windows au SHA `a9e317c` : deux lancements WDIO terminent puis démarrent
   deux processus Tauri de PID distincts. Le second retrouve automatiquement la même racine et l'état exact
   `rating: 5`, favori, label rouge, rotation 90° et crop, avec une instance viewport native. Le profil agrégé passe
   seed/verify 2/2 puis Tauri/WebView2 17/17 ; Chrome passe 19/19. Le rejeu macOS reste suivi par V11.
4. **Filtres sidebar** : note, favoris, label.
   Fermé côté Windows le 20 août 2026 au SHA `aa7eb45` : note minimale, favoris et libellé se
   combinent en `AND` dans SQLite sur le catalogue complet, avant pagination, avec indices de
   disposition denses et total catalogue conservé séparément. Chrome 18/18 et Tauri/WebView2
   16/16 sont verts ; le test natif traverse le contrôle sidebar, l’IPC dédié et le catalogue.
   Le rejeu macOS reste dû dans V11.
5. **Découpage de `apps/desktop/src/app.tsx`** avant d’ajouter de la UI chrome.
   Première tranche Windows au SHA `4d238b4` : filtres, sidebar et contrôles de classement sont
   séparés sans déplacer l’état, l’IPC ou le viewport hors de leurs propriétaires. Les trois
   réabonnements clavier signalés utilisent désormais les Effect Events React 19 ; React Doctor
   passe de 80 à 96/100. Chrome 18/18 et Tauri/WebView2 16/16 restent verts. Le dernier avertissement
   est la taille globale de `App`, donc le découpage reste en cours avant toute nouvelle UI.
   Seconde tranche au SHA `2cda45b` : les contrôles géométrie/crop et leurs calculs purs sont
   extraits. Le nouveau E2E a révélé puis verrouillé une boucle où `cropPreview`, recréé à chaque
   rendu, resynchronisait indéfiniment le viewport ; son identité est désormais mémoïsée. Chrome
   passe à 19/19 et le natif 16/16 persiste aussi la rotation `90°` dans le catalogue, sans déplacer
   caméra, picking, culling, LOD ni renderer vers React. Troisième tranche au SHA `1c14237` :
   l’en-tête de sélection et les métadonnées de l’inspecteur sont des composants présentatifs ;
   les références de focus, l’historique de renommage et les mutations restent dans `App`. React
   Doctor reste à 96/100, Chrome à 19/19 et Tauri/WebView2 à 16/16, dont l’overlay Vulkan avec les
   trois échantillons. Quatrième tranche au SHA `807c5ec` : la barre d’outils applicative est
   extraite, mais navigation Focus, caméra, thème et commandes restent pilotés par `App` et leurs
   propriétaires existants. Le contrat visuel E2E a détecté la bordure native `2px` du nouveau
   `fieldset` de disposition ; elle est explicitement neutralisée. React Doctor reste à 96/100,
   Chrome à 19/19 et Tauri/WebView2 à 16/16. Cinquième tranche au SHA `67aa0ee` : la palette de
   commandes et ses styles sont extraits ; `App` conserve la requête, le hook debouncé, la
   construction des commandes et l’ouverture des résultats. Chrome reste à 19/19. Le premier
   passage natif a été interrompu par un saut d’horloge hôte de 47 minutes visible dans les logs ;
   le rejeu complet continu passe 16/16 en 66 s, overlay Vulkan compris. React Doctor reste à
   96/100. Sixième tranche au SHA `5bd38ea` : la barre d’état reçoit des snapshots et callbacks
   typés, tandis que les stores, l’annulation de scan, le redémarrage worker et le renderer restent
   dans leurs propriétaires. Les annonces dynamiques utilisent désormais l’élément sémantique
   `output` sans changer les contrats E2E. Chrome passe 19/19 et Tauri/WebView2 16/16 en 59 s,
   overlay Vulkan compris ; React Doctor reste à 96/100. Septième tranche au SHA `49ce85f` : la
   construction et le filtrage des commandes sont isolés dans un hook de view-model qui ne connaît
   ni Tauri ni Zustand ; toutes les actions lui sont injectées par `App`, désormais réduit à 1 388
   lignes. Chrome passe 19/19 et Tauri/WebView2 16/16 en 59 s, overlay Vulkan compris ; React Doctor
   reste à 96/100. Huitième tranche au SHA `c2f4fc5` : les cinq familles de raccourcis clavier sont
   consolidées dans un hook auquel `App` injecte toutes les actions ; le hook ne lit aucun store et
   n'appelle aucun service. `App` est réduit à 1 192 lignes. Chrome passe 19/19 et Tauri/WebView2
   16/16 en 58 s, dont les raccourcis natifs de classement/rotation et l'overlay Vulkan ; React
   Doctor reste à 96/100. Neuvième tranche au SHA `dde18cc` : le snapshot diagnostic est construit
   par un hook de view-model qui ne lit aucun store et n'appelle aucun service ; un constructeur pur
   testé verrouille la projection bibliothèque, worker, renderer et visibilité. `App` est réduit à
   1 159 lignes. Les 136 tests unitaires, Chrome 19/19 et Tauri/WebView2 16/16 en 60 s passent,
   overlay Vulkan compris ; React Doctor reste à 96/100. Dixième tranche au SHA `9ac2720` : un
   contrôleur de scan pur possède génération et annulation, tandis que le hook adapte ses résultats
   au store ; les fonctions IPC restent injectées et les pickers/événements Tauri restent dans
   `App`, réduit à 1 128 lignes. Deux tests verrouillent l'annulation et l'impossibilité pour un scan
   supplanté de lire ou publier une page obsolète. Les 138 tests unitaires, Chrome 19/19 et
   Tauri/WebView2 16/16 en 61 s passent, dont annulation/retry sans lease périmée et overlay Vulkan ;
   React Doctor reste à 96/100. Onzième tranche au SHA `00bfd0d` : l'intake dossier réunit picker,
   bibliothèque d'exemple, hover et événements Tauri dans un hook qui reçoit les services et ne
   transmet que des grants opaques au contrôleur de scan. Cinq tests verrouillent succès,
   annulation, erreur, verrou de renommage et messages de rejet. `App` est réduit à 1 071 lignes.
   Les 143 tests unitaires, Chrome 19/19 et Tauri/WebView2 16/16 en 62 s passent, dont hover,
   refus fichier/multi-dossiers, scan du dossier accepté et overlay Vulkan ; React Doctor reste à
   96/100. Douzième tranche au SHA `868faaf` : l'état du filtre et le chargement de sa première page
   sont isolés dans un hook ; un contrôleur de génération empêche toute requête supplantée de
   publier sa page ou de clore le loading d'une requête plus récente. Trois tests verrouillent
   requête supplantée, racine inactive et erreur courante. `App` est réduit à 1 045 lignes. Les 146
   tests unitaires, Chrome 19/19 et Tauri/WebView2 16/16 en 64 s passent, dont filtre combiné sur le
   catalogue natif et overlay Vulkan ; React Doctor reste à 96/100. Le découpage global reste en
   cours. Treizième tranche au SHA `8d09fc8` : rotation, crop, redressement, état de sauvegarde et
   projections de preview appartiennent à un hook d'édition géométrique, sans dépendance au
   viewport. Cinq tests verrouillent presets, crop libre, bornage du redressement, conservation des
   `null` intentionnels et absence de dimensions. `App` est réduit à 885 lignes. Les 151 tests
   unitaires, Chrome 19/19 et Tauri/WebView2 16/16 en 65 s passent ; le natif relit rotation, crop et
   `geometryRevision: 2` depuis le catalogue avant de valider l'overlay Vulkan. React Doctor reste à
   96/100. Quatorzième tranche au SHA `59ee083` : la fusion des modifications de classement, leur
   persistance et les états de sauvegarde/erreur appartiennent à un hook dédié. Deux tests
   verrouillent la conservation, asset par asset, des valeurs non modifiées et distinguent un label
   omis de son effacement explicite par `null`. `App` est réduit à 864 lignes. Les 153 tests
   unitaires et Chrome 19/19 passent ; Tauri/WebView2 passe 16/16 en 66 s, relit note, favori et label
   depuis le catalogue natif, puis valide l'overlay Vulkan avec les trois échantillons. React Doctor
   reste à 96/100. Quinzième tranche au SHA `9f9e643` : session, historique, reprise, retour de focus
   et rafraîchissement post-renommage appartiennent à un hook ; `App` conserve uniquement la ref
   synchrone qui interdit un scan concurrent. Trois tests verrouillent la projection des sélections,
   le rattachement de l'historique à la racine active et l'invalidation limitée à l'exacte révision
   de reprise. Le scan React Doctor complet a détecté un effacement d'état piloté par `rootId` ; la
   session et l'historique exposés sont désormais dérivés de la racine et ne peuvent pas ressusciter
   après un aller-retour. `App` est réduit à 651 lignes. Les 156 tests unitaires et Chrome 19/19
   passent ; Tauri/WebView2 passe 16/16 en 67 s, dont rename réel, Resume, recovery de démarrage,
   charge 10k et overlay Vulkan. React Doctor reste à 96/100. Seizième tranche au SHA `732befd` :
   la navigation Focus paginée appartient à un contrôleur/hook qui conserve la fenêtre bornée à
   cinq assets, les générations de requêtes et la clôture par révision catalogue. Quatre tests
   verrouillent calcul de fenêtre, cible résidente sans lecture, réponses hors ordre et page périmée
   après mutation du catalogue. `App` est réduit à 598 lignes. Les 160 tests unitaires et Chrome
   19/19 passent ; Tauri/WebView2 passe 16/16 en 69 s et le corpus natif 10k traverse réellement la
   frontière 511→512 (`image-00512.png`) avant de revalider les budgets et l'overlay Vulkan. Caméra,
   culling, picking, LOD et renderer restent hors de React. React Doctor reste à 96/100. Le découpage
   global reste en cours. Dix-septième tranche au SHA `261b319` : recherche, requête, lifecycle
   d'ouverture, exécution de commande, ouverture d'un résultat et recovery worker appartiennent à
   une session de palette ; le générateur de commandes reste pur et injecté. Trois tests verrouillent
   la page Focus bornée issue d'un résultat, la fermeture après une commande active et le maintien
   ouvert pour une commande désactivée. L'action de restart worker est unique et partagée avec la
   barre de statut. `App` est réduit à 549 lignes. Les 163 tests unitaires et Chrome 19/19 passent ;
   Tauri/WebView2 passe 16/16 en 70 s, dont recherche catalogue, restart explicite, rejet des previews
   périmées, Focus 10k et overlay Vulkan. React Doctor progresse à 97/100. Le découpage global reste
   en cours. Dix-huitième tranche au SHA `356ed76` : l'inspecteur est un composant présentatif qui
   bascule entre session de renommage et métadonnées/géométrie/classement sans lire de store ni
   appeler de service. Deux tests verrouillent sa clé de remount pour sélection ordonnée et opération
   d'historique. `App` est réduit à 494 lignes. Les 165 tests unitaires et Chrome 19/19 passent ;
   Tauri/WebView2 passe 16/16 en 76 s, dont classification/géométrie persistées, rename, Resume,
   Focus 10k et overlay Vulkan. React Doctor reste à 97/100 avec l'unique avertissement sur la taille
   d'`App` ; le découpage global reste donc en cours. Dix-neuvième tranche au SHA `3dcc0ed` : les
   bindings de stores et le snapshot diagnostic sont isolés dans deux hooks qui conservent les
   sélecteurs Zustand unitaires, les contrôleurs restent des objets et la projection de sélection
   devient un calcul pur mémoïsé. Deux tests verrouillent l'ordre des emplacements, les sélections
   hors fenêtre et la déduplication des contenus partageant le même asset. `app.tsx` est réduit à
   363 lignes et le composant `App` à 293 lignes. Les 167 tests unitaires et Chrome 19/19 passent ;
   Tauri/WebView2 passe 16/16 en 74 s, dont catalogue 10k, rename/Resume/recovery et overlay Vulkan
   avec les trois échantillons. React Doctor passe à 100/100 sans avertissement. Caméra, culling,
   picking, LOD et renderer restent hors de React. Le découpage W5 est fermé côté Windows ; son rejeu
   macOS reste dû avec les autres preuves multiplateformes.

Interdits maintenus pendant W5 : pas de nouveau travail sur delivery/cloud, Magika, capture/HDR ;
pas de nouvelle crate sans nécessité démontrée ; UI conforme Quiet Gallery (pas de cartes/bordures
au repos, jaune pastel réservé actif/focus/sélection).

## 8. Pièges Windows connus (à garder ouverts pendant toute la reprise)

- Chemins longs (> 260) : corpus `load-10k` + `target/` ; `core.longpaths` + API larges déjà
  utilisées dans `rename-fs`, mais vérifier les scripts Node/Python.
- Casse NTFS : ne jamais « inventer » d'équivalence en lowercase — les comparateurs natifs du
  dépôt (`CompareStringOrdinal`, `FILE_CASE_SENSITIVE_INFO`) sont la seule référence.
- Antivirus/Defender : peut fausser les benchmarks I/O ; consigner l'état dans le rapport machine.
- `bundle.active` reste `false` : aucune activation de packaging sans décision explicite (B13).
- Écrans : la tranche `44b4596` prouve dans le vrai profil Tauri/WebView2 les transitions synthétiques
  1,25× → 1,75× → DPI réel. La config wgpu, le rectangle demandé et la taille cliente du HWND enfant coïncident,
  les frames avancent et les trois assets restent visibles. Au SHA `8baf8f6`, le gate optionnel
  `native --with-windows-display-move` déplace ensuite la vraie fenêtre Tauri de `DISPLAY1` à `DISPLAY2`, puis restaure
  ses bornes. Le HWND Vulkan suit la swapchain avec trois textures et trois items visibles. Les deux écrans mesurent
  96 DPI : la migration physique est prouvée, mais le déplacement mixed-DPI reste dû. La tranche `925a0dd` injecte
  ensuite `Surface::Lost` et `Outdated` une fois
  chacune dans le binaire E2E : les deux reconfigurent, réacquièrent et rendent une nouvelle frame avec les trois assets
  toujours visibles. La tranche `1758a2e` force ensuite `Device::destroy()`, observe le callback wgpu, recrée le host
  avec une génération incrémentée et rejoue scène et caches : 3 textures résidentes et 3 items visibles avant/après.
  Le profil Tauri E2E porte désormais un identifiant distinct et ne partage plus le catalogue de l'application normale.
  Le gate final passe Chrome 19/19, restart 2/2 et Tauri/WebView2 17/17. `bench:ci` release est vert au SHA
  `1758a2e6452394f0b945f57a6bb5e05de30d0869` sur `windows-x86_64` (durée ≥ 1 s/scénario) : input replay
  p95/p99/max 0/0/150,1 µs, requête spatiale 50k 1/1/547,9 µs, scheduler 100k 0/0/721,1 µs. Ce benchmark reste
  une preuve CPU optimisée ; le vrai déplacement mixed-DPI et Precision Touchpad restent dus. Ne pas marquer V12 fait.
- Reprise : la tranche `7f5d013` inscrit Windows auprès de `PowerRegisterSuspendResumeNotification` et transmet les
  variantes `PBT_APMRESUME*` par un événement Tauri basse fréquence qui réutilise le sync viewport existant. L'E2E
  détruit le device wgpu puis injecte le même émetteur : génération +1, 3 textures et 3 items visibles après reprise.
  Le premier gate ordonné a exposé un faux succès lorsqu'une preview arrivait après avoir quitté la scène résidente ;
  le renderer renvoie désormais explicitement « non acceptée », ce qui permet au pipeline de la retenter. La séquence
  exacte auparavant rouge — préchauffage overlay, restart 2/2, smoke 15/15, bridge 1/1, overlay 1/1 — est verte sans
  assouplir l'assertion des trois textures. Le benchmark release lié au SHA
  `7f5d013142bfdf9d11d1c5c6f5baeb4fa4f7ddea` est éligible : input replay p95/p99/max 0/0/298,4 µs,
  requête spatiale 50k 1/1/435,8 µs, scheduler 100k 0/0/954,8 µs. Le déplacement physique même-DPI est désormais vert
  à `8baf8f6` ; la veille réelle et le déplacement mixed-DPI restent dus, donc V13 reste `EN COURS`.
- Accessibilité Viewer : au SHA `722e09a`, le smoke WebView2 15/15 garde le focus sur le `listbox`, navigue au clavier
  de l'image 512 à 513 dans le catalogue 10k et vérifie que `aria-activedescendant` pointe vers l'option sélectionnée
  514/10 000 appartenant à l'arbre virtuel borné. Chrome reste vert 19/19 avec Axe WCAG A/AA. Narrator, NVDA et
  VoiceOver restent des validations humaines dues ; V14 reste `EN COURS`.
- Fichier disparu/revenu : introduit à `c4d8c3a`, le smoke WebView2 déplace un PNG hors de sa racine, rescane un
  catalogue vide, puis remet le même fichier et rescane. L'E2E vérifie les mêmes `assetId` et `locationKey`, ainsi que
  la conservation du classement 5/favori/label rouge, de la note Unicode et de la rotation. Ce scénario fait partie
  du smoke 19/19 du profil natif propre `9bf4663`, dont le manifeste est `evidenceEligible: true` et passe 5/5 avec
  bridge, overlay Vulkan, assainissement et contrôle des artefacts. V04 est donc fermé côté Windows ; seul le rejeu
  macOS reste dû.
- Watcher Viewer : au SHA `a749d03`, seule la racine active conserve un watcher OS `notify` 8.2.0
  (`ReadDirectoryChangesW` sous Windows). Les chemins restent relatifs et réversibles ; cachés et extensions non prises
  en charge sont filtrés sans `stat`. Deux files bornées à 4 096 événements, un debounce de 250 ms et des snapshots
  `(watchId, revision)` déterministes coalescent les rafales ; saturation, erreur backend, événement dossier ou
  `need_rescan` abandonnent les chemins individuels au profit d'un scan complet unique. Le scan automatique réutilise
  les leases, heartbeat, lots et transactions du scan utilisateur, puis émet seulement `library://watch-rescanned` ;
  React relit sa page par révision catalogue et ne reçoit aucun événement fichier brut. Le test NTFS bas niveau est
  vert. Le smoke WebView2 crée puis supprime un PNG sans commande React, injecte ensuite un snapshot d'overflow
  feature-gaté et vérifie que le coordinateur termine un scan complet sans erreur, avec un asset découvert et aucun
  chemin transporté. Il passe 17/17, avec bridge 1/1 et overlay Vulkan 1/1. Le rejeu FSEvents macOS reste dû ; V19
  reste `EN COURS`.
- Énumération Viewer : au SHA `66153a2`, la liste globale de `PathBuf` est remplacée par des runs temporaires anonymes
  de 16 384 clés natives, fusionnés avec un fan-in inférieur à 64. Les lots publics sont plafonnés à 4 096 et les clés
  consommées mais non validées sont remises en tête après annulation. Le benchmark release Windows trie et relit dans
  l'ordre exact 1 000 000 de clés : 16 383 clés au pic de buffer, 61 runs au pic, 62 lecteurs de fusion, working set
  maximal 7 487 488 octets sous un budget de 134 217 728, durée 1 134 ms. Par blocs de 10k, push p50/p95/p99/max
  5 319/5 629/6 013/13 429 µs et pop 3 239/3 607/6 027/6 660 µs, 100 échantillons chacun. Scanner 21/21,
  catalogue 73/73 et Tauri WebView2 17/17 sont verts ; le rejeu macOS reste dû, donc V22 reste `EN COURS`.
- Performance Viewer : les deux rapports corpus release au SHA
  `0419f4ae17f14ecedae1fcdb0f32e416128c77fe` sont éligibles et verts sur `windows-x86_64`. Pour 10 000 assets,
  scan froid 870,2 ms, application catalogue chaude p95/p99/max 401,8/401,8/401,8 ms, navigation
  p95/p99/max 25,4/26,5/26,5 ms et recherche 14,8/15,0/15,0 ms ; le plus grand working set courant rapporté
  est 51 953 664 octets. Sur 23 previews décodées, decode p95/p99/max 276,4/289,8/289,8 ms, écriture cache
  6,3/14,0/14,0 ms et lecture cache 0,875/0,924/0,924 ms pour 31 949 444 octets de cache. Ces instantanés
  ne prouvent ni un plateau RAM, ni la VRAM, ni l'énergie. Le profil `workstation` release au SHA
  `a9726e8e7666dd12e2a325fb839b58e58d9698cc` est également éligible et vert sur la machine stable
  `iv-windows-x64-i9-12900k-rtx4080`, avec 60 s par scénario : input replay p95/p99/max 0/0/550,2 µs,
  requête spatiale 50k 2/3/1 042,1 µs et scheduler 100k 0/1/3 005,8 µs. Ce soak est CPU/scheduler ; le pan/zoom
  natif réel, le plateau RAM/VRAM et l'énergie restent dus, donc V15 reste `EN COURS`.
- Soak viewport Windows : le profil Tauri release `native-pan-zoom-60s` est vert au SHA
  `1e5e917061fbc234b472961d23c6bab0372cd1fb` sur `iv-windows-x64-i9-12900k-rtx4080`. Il applique 1 938 lots
  pan/scroll-pan/zoom par la frontière sémantique `viewport_apply_input` pendant 60,085 s, avec frame 23 → 3 708,
  latence p50/p95/p99/max 15 972/20 057/25 069/29 733 µs et CPU renderer p50/p95/p99/max
  0,20/0,35/0,50/0,85 ms. Le process tree Tauri + WebView2 culmine à 839 036 928 octets de working set, avec une
  croissance de plateau de 57 634 816 sous le budget de 67 108 864 ; la VRAM dédiée culmine à 575 217 664 octets,
  avec une croissance nulle. Le plafond VRAM absolu initial de 536 870 912 était inférieur au plateau combiné
  reproductible : les rapports rouges `native-pan-zoom-60s-windows.json` et
  `native-pan-zoom-60s-windows-repeat.json` mesurent 572 936 192 et 571 097 088 octets avec croissance nulle. Le
  plafond est donc calibré à 671 088 640 octets, tandis que le budget de croissance reste inchangé à 33 554 432.
  Le rapport vert est `artifacts/benchmarks/native-pan-zoom-60s-windows-1e5e917.json`. Le runner WebDriver Tauri
  synthétisant `MouseEvent` plutôt que `PointerEvent` et omettant `ctrlKey` sur les roues, ce rapport porte
  explicitement `osInputCoverage: false` : entrée souris/trackpad OS réelle et énergie restent dues, donc V15 reste
  `EN COURS`.
- Entrée OS du viewport : `50cc8ed` ajoute au HWND Vulkan la traduction locale de `WM_MOUSEWHEEL`,
  `WM_MOUSEHWHEEL`, bouton/capture et mouvement vers le contrôleur Rust, via une file bornée de 1 024 événements. La
  régression workstation utilise Win32 `SendInput` pour roue, Ctrl-roue et drag. Le test reproduisait exactement le
  rouge `Windows wheel pan did not advance the native frame`; les tests Rust, Clippy strict, TypeScript/oxlint et Chrome
  19/19 passent après le correctif.
- Preuve release Windows antérieure : au SHA `5baafc099bbef207311f9f47a98f5a11be70ae40`, le binaire
  `target/release/infinite-viewer.exe` SHA-256
  `9ED6F0B4215164F3EF1C2A2DB00C2E0AE65006C088850C2E517FE0162915B19A` passe le scénario OS Win32 1/1 : roue,
  Ctrl-roue et drag sont injectés par `SendInput` sur l'overlay viewport. Le même run workstation passe le soak release
  1/1 avec 2 040 échantillons sur 60,083 s, p50/p95/p99/max 15 622/18 250/21 754/29 412 µs et CPU renderer
  0,15/0,30/0,40/1,45 ms. Le working set culmine à 908 427 264 octets ; sa croissance de 65 884 160 reste sous le
  budget inchangé de 67 108 864, avec une marge étroite de 1 224 704 octets. La VRAM dédiée culmine à 572 952 576
  octets avec croissance nulle. Le rapport release, éligible et vert est
  `artifacts/benchmarks/native-pan-zoom-60s-windows-5baafc0.json`. Son `osInputCoverage: false` qualifie le seul soak
  sémantique ; le scénario OS séparé du même run ferme la preuve Windows réelle. L'énergie et le rejeu macOS restent
  dus, donc V15 reste `EN COURS`.
- Preuve V15 Windows courante : au SHA propre `2a68b3a11c532371aea07bd311e42b3b8eec2bf0`, l'entrée Win32 1/1 et le
  soak release 1/1 sont verts. Après 30 warmups, 1 899 latences sur 60,094 s donnent p50/p95/p99/max
  16 185/35 597/47 829/55 634 µs. Les 27 snapshots bruts donnent 848 846 848 octets de working set maximal et
  55 959 552 de croissance sous le budget inchangé de 67 108 864 ; la VRAM culmine à 569 364 480 avec croissance
  nulle. L'observation RTX 4080 donne 15,36 W idle et 16,10 W actif au p50, mais reste carte entière, non attribuable,
  `observationOnly: true` et `energyGateClosed: false`. Le rapport vert est
  `artifacts/benchmarks/native-pan-zoom-60s-windows-2a68b3a.json`; le rouge `b74b8a5` à 70 164 480 octets de
  croissance est conservé. V15 reste `EN COURS` pour l'énergie processus/système et macOS.
- Gate WPR V15 : `5b137de` ajoute le parseur fail-closed, les fixtures attribuée/opaque et le runner local
  `test:e2e:wpr-power`; `a976fab`, `9d87f0e` et `2a14389` verrouillent respectivement les sorties par défaut, les flux
  stderr natifs et le nettoyage après échec de démarrage. Sur ce poste Windows 10.0.26220, les sondes élevées au SHA
  `9d87f0e` refusent aussi bien `Power.Verbose.File` que `CPU.Verbose.File` avec `0x80070005`. Le jeton est High,
  `SeSystemProfilePrivilege` est présent, aucun logger ETW n'est actif, WPR reste arrêté et aucun ETL n'est retenu.
  Le recorder Toolkit explicite a ensuite produit une trace réelle au SHA `591df33` : l'entrée Win32 et le soak 60 s
  passent, mais l'export WPA Generic Events reste bloqué après l'enregistrement des tables. Le même ETL de 31 653
  octets est exporté par `tracerpt.exe` en environ une seconde, ce qui localise la panne dans `wpaexporter.exe` et non
  dans la trace. Le rejeu compte 214 événements E3 et 78 Power Meter ; les canaux RAPL package donnent des intervalles
  idle/actif complets. La correction remplace WPA par `tracerpt`, interprète `AbsoluteEnergy` en picowatt-heures et
  n'additionne que `_PKG`. E3 event 37 ne contient cependant qu'un nom d'application, sans PID cible exact : la mesure
  système est disponible, l'attribution processus reste ouverte, aucun rapport vert n'est revendiqué et V15 demeure
  `EN COURS` avec le rejeu macOS restant.
  Au SHA `f629299`, l'entrée Win32 1/1 et le soak release 1/1 passent encore, puis `wpr -stop` échoue avec
  `0x80070005` et « collector filename altered outside WPR » avant de produire l'ETL ; aucun rapport énergie n'existe
  pour ce run. Le runner partageait le répertoire du staging file-mode et de l'ETL final. Le correctif suivant les
  sépare (`recording/staging` contre `recording/power.etl`) ; son rejeu élevé propre reste requis.
  Au SHA `9fff6f7`, le démarrage suivant échoue immédiatement avec `0xc5583014` : l'arrêt précédent a laissé le
  collecteur ETW projet `Infinite Viewer Energy Collector` actif alors que le statut de l'instance WPR ne voit plus de
  profil. Le suivi interroge et arrête uniquement ce nom exact avant le démarrage et après tout futur échec d'arrêt ;
  aucune session Windows tierce n'est annulée. Le rejeu élevé propre reste dû.
  Au SHA `2b6a69c`, WPR démarre et sauvegarde correctement la trace ; l'entrée Win32 passe 1/1 mais le soak release
  reste rouge avec 100 749 312 octets de croissance working set contre le budget inchangé de 67 108 864. Latences,
  pic RAM absolu et VRAM restent verts. Le runner supprimait ensuite la trace avant export à cause du workload rouge ;
  le suivi produit désormais d'abord un rapport énergie fail-closed inéligible, puis propage l'échec RAM sans le
  convertir en succès.
  Au SHA propre `040e50d`, l'entrée Win32 et le soak release passent 1/1. Les 2 004 latences sur 60,047 s donnent
  p50/p95/p99/max 15 830/18 887/22 678/69 679 µs ; le working set culmine à 874 860 544 octets et croît de 58 032 128
  sous le budget inchangé de 67 108 864, tandis que la VRAM culmine à 579 518 464 et croît de 10 506 240. WPR s'arrête,
  `tracerpt` exporte 195 événements E3 et 78 Power Meter, puis le package RAPL donne 33,768 W idle et 78,687 W actif
  (+44,919 W). La mesure système Windows est donc fermée. E3 ne livre aucun PID cible : les 11 noms candidats sont
  ambigus (`sameNameIsolation: false`), l'attribution processus et macOS restent dus et la porte stricte demeure rouge.
- Benchmark processus B17 : au SHA `d319fb611844f4f5b31093cbe2fed4817fa9aac0`, le rapport release éligible
  `artifacts/benchmarks/native-process-windows-d319fb6.json` mesure froid→chrome visible à 5,048 s et 20 actions
  Grid/Canvas à p50/p95/p99/max 154,7/195,4/200,4/200,4 ms. Après 10 s de stabilisation, 30,446 s d'idle donnent
  7,852 % d'un cœur, 634 716 160 octets de working set et 917 090 304 octets privés sur 9 processus. L'exécutable
  release non bundlé pèse 26 395 136 octets ; `bundleActive: false` reste explicite. Le run rouge `3705421` à 10,165 %
  est conservé et le budget CPU de 10 % n'a pas été relâché. Bundle réel et rejeu macOS restent dus, donc B17 reste
  `EN COURS`.
- Diagnostic B17 courant : `15f40b5` puis `a78afe2` restent rouges à 14,781 % et 19,054 % d'un cœur contre 10 %.
  Dans les deux runs, `idleRendererFrameDelta: 0` prouve que Vulkan ne redessine pas. Le rapport détaillé
  `native-process-windows-a78afe2.json` attribue environ 12,6 points à WebView2, 3,9 à l'hôte Tauri et 0,6 au worker,
  sans chemin ni ligne de commande. Le vert `d319fb6` reste historique ; aucun retry n'efface les rouges courants et
  le budget n'est pas relâché.
- Gate production B17 Windows : au SHA propre `3d57999ee43c217d80f436923d808b760d3de08e`, le rapport
  `native-production-idle-windows-3d57999.json` est vert à 3,439 % d'un cœur après 30 s de stabilisation et 30,437 s
  de mesure. Le runner force et vérifie le catalogue/cache/leases et le profil WebView2 sous son répertoire temporaire
  (`nativeProfileIsolated` et `webviewProfileIsolated` vrais), sans feature E2E, WebDriver ni port 4445. La fenêtre
  apparaît en 221 ms ; 9 processus occupent 601 870 336 octets de working set et 888 373 248 octets privés. Le worker
  vide attend le heartbeat à 1 s et mesure 0,00 % d'un cœur, contre 0,10 % à `00dd474`, sans modifier la cadence active.
  Les anciens rapports `df88981`, `3b80947`, `9ba049c` et `3060b8d` restent conservés, mais `APPDATA/LOCALAPPDATA` ne redirigeaient
  pas le Known Folder Tauri : leur `profileCold: true` est invalidé. Le bundle réel et macOS restent ouverts ; B17 reste
  `EN COURS`.
- Rejeu natif courant après V16 : au SHA propre `8baf8f6b8dbccfc137a7e1abc2a7668b9722699a`, le profil
  `native --with-windows-display-move` est `evidenceEligible: true` et passe 5/5. Il reconstruit Tauri, déplace et
  restaure la fenêtre entre deux moniteurs 96 DPI 1/1, passe restart 1/1 + 1/1, puis le smoke WebView2 19/19, dont le
  cancel/retry natif, scan, worker, watcher, notes Unicode, 10k Grid→Focus, rapport/Resume/recovery Rename et trois
  textures Vulkan. L'assainissement et le contrôle des artefacts sont verts. La preuve V02 oplock/takeover reste à
  `3d57999`, et R13 8/8 au SHA propre `f6ae31f`. Le manifeste local est
  `artifacts/validation/local-gates-native.json` ; le rejeu macOS au même contenu reste dû. Un premier lancement sous
  le compte isolé `codexsandboxoffline` a échoué avant WebDriver car le dossier connu E2E appartient à l'utilisateur
  Windows interactif ; la boucle identique puis le profil complet sont verts sous ce propriétaire. Aucun correctif
  application ni retry n'a été utilisé pour convertir ce contexte invalide en succès.

## 9. Definition of done de la reprise

1. `npm run verify:local -- --profile full` vert et `evidenceEligible` sur Windows, au même SHA
   qu'un run macOS équivalent.
2. Parcours manuel réel : dossier de photos → grille 10k fluide → Focus → notation → crop →
   renommage de 2+ fichiers → Undo → redémarrage → état intact.
3. `docs/execution-roadmap.md` re-statué honnêtement (aucun `FAIT` sans preuve locale).
4. Ce fichier mis à jour : ce qui a été fait, ce qui reste, décisions prises (ex. transparence
   Windows) et leur justification.

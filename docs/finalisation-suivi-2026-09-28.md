# Suivi de finalisation — 28 septembre 2026

Journal de la reprise Grok. Les preuves volumineuses sont sous
`artifacts/finalisation/2026-09-28/`. Aucun commit, push ou publication.

Checkout conservé : branche `codex/macos-theme-u1`, HEAD
`0091fa58ab0a508e0ac30a0a1aee6aed6bbe2c8f` (16 septembre 2026, « Keep Photo
histogram bins in the inspector »). Au début de la reprise : 65 fichiers suivis
modifiés, 30 non suivis, 95 chemins. Rien n'a été nettoyé, réinitialisé ni
stashé. Les fichiers non suivis du Viewer (menus natifs, couleur, vignettes,
serveur E2E, registre de raccourcis) sont intacts.

## Lot 0 — Établir une référence de reprise

Statut : validé

Défaut ou objectif : figer l'état local avant correction, avec une commande de
reproduction pour chaque échec connu.

Reproduction : inventaire Git, `portly status`, sonde d'outils Portly
`tmp_116a8cd0`, puis les contrôles ci-dessous. Aucun fichier applicatif modifié
pendant ces contrôles.

Cause confirmée : le checkout de travail n'est pas HEAD seul. Le PATH hérité par
Portly résout Node v26.5.1 ; `.nvmrc` demande 22 et les preuves du 26 septembre
ont utilisé v22.23.2. Les rejeux de ce lot forcent donc
`/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin` en tête de PATH. Rust
résolu : rustc/cargo 1.96.0 (`ac68faa20` / `30a34c682`, 2026-05-25), rustfmt
1.9.0. Portly 0.1.12. Les autres projets Portly n'ont pas été arrêtés.

Correction : aucune. Ce lot documente la référence.

Régression : les quatre fichiers de régression ciblés passent, 28 tests
(`tmp_de0d639a`, code 0, Node v22.23.2, npm 10.9.2).

Validation :

| Contrôle                                               | Job Portly     | Résultat                                                            |
| ------------------------------------------------------ | -------------- | ------------------------------------------------------------------- |
| Régressions desktop ciblées                            | `tmp_de0d639a` | 4 fichiers, 28 tests, code 0                                        |
| `typecheck`, `lint`, `format:check`, `npm test`        | `tmp_0faa385d` | code 0 ; 434 desktop + 47 contrats + 7 UI + 39 infrastructure = 527 |
| React Doctor 0.9.13, périmètre complet                 | `tmp_be387ce4` | 81/100, 23 avertissements, 0 erreur, code 0                         |
| React Doctor 0.9.13, `--scope changed`                 | `tmp_5b9b3e70` | 81/100, 18 avertissements                                           |
| React Doctor 0.9.14 (`npx @latest`), `--scope changed` | `tmp_5b9b3e70` | 84/100, 15 avertissements, identique au 26 septembre                |
| E2E navigateur                                         | `tmp_16a427be` | 8 + 42 + 5 = 55, code 0, Chrome 153.0.8010.54, 1 min 06 s           |

Machine : Mac mini M4, Apple M4, 10 cœurs, 24 Gio, macOS 27.0 (26A428), Darwin
27.0.0 arm64, nom `Mac mini M4`. Identité de benchmark historique : Apple M4,
24 Gio, Darwin 27.0.0. SHA Git `0091fa58`, arbre non commité. Journaux :
`artifacts/finalisation/2026-09-28/lot-0/`.

Performance : non mesurée dans ce lot. Budgets inchangés.

Risques et cas non vérifiés :

- Rust workspace, Clippy, rustfmt et la suite native n'ont pas été rejoués. Leurs
  derniers résultats restent ceux du 26 septembre, sur ce même arbre non commité.
- Au moment du lot 0, le binaire debug datait du 26 septembre 03:03 et aucun
  source Rust n'était plus récent. Le lot 1 l'a reconstruit avant le test isolé.
- Windows, installation, signature et endurance ne sont pas couverts.

Prochaine action au moment du lot 0 : le geste système du double-clic. Le
transport WebDriver et le focus de la recherche ont depuis été qualifiés sur
le binaire du 29 septembre. Le geste réel macOS reste non vérifié, donc le
lot 1 reste ouvert. Il a été explicitement laissé ainsi le 29 septembre, et
le lot 2 a commencé.

## Lot 1 — Réparer et qualifier le double-clic du pilote natif

Statut : en cours

Défaut ou objectif : `element.doubleClick()` doit produire le `dblclick` que
Photo utilise pour Ajuster / 100 %, sans doubler les raccourcis.

Reproduction : binaire E2E reconstruit le 28 septembre à 21:29
(`npm run build:e2e:desktop`, Portly `tmp_eba86ded`, code 0). Test isolé
`tmp_9ecb3446`, code 1. Sept assertions passent. L'échec est
`keyboard-ownership-support.ts:211` : `data-focus-inspect` reste `fit` au lieu
de `actual`. Même symptôme que `artifacts/audit-2026-09-26/native-e2e.log`.
Le même scénario passe dans Chrome (lot 0, 8 tests clavier navigateur).

Cause confirmée : `tauri-plugin-wdio-webdriver` 1.4.0, checksum
`52c5e97428174a52b7f4357bbc4535fcce52c6a06c8ee7a379502f7cda1b6045`, est la
dernière publication. Son `PointerUp` synthétise `click` parce qu'un
`mousedown`/`mouseup` injecté ne fait pas synthétiser le clic par la WebView.
Il n'émet pas `dblclick`. WebdriverIO envoie pourtant deux clics séparés par
une pause de 10 ms. `main` du dépôt upstream a le même trou. Le geste système
réel avait été observé le 26 septembre ; le handler produit `onDoubleClick`
n'a pas été modifié.

Correction : copie locale de la 1.4.0 sous
`third_party/tauri-plugin-wdio-webdriver`, branchée par `[patch.crates-io]`.
Le workspace l'exclut pour ne pas lui appliquer les lints du Viewer. Deux
clics primaires au même point, à au plus 500 ms sur l'horloge des actions
WebDriver, émettent `click` avec `detail: 2` puis `dblclick`. Un déplacement
du pointeur annule le premier clic. Le cache Cargo n'a pas été édité.
`Cargo.lock` ne change que la source de ce crate (chemin local) et conserve
la ligne `image` déjà présente. Un `cargo update` avait aussi abaissé des
arêtes `windows-sys` de 0.61.2 vers 0.60.2 ; ces arêtes ont été rétablies, puis
`cargo metadata --locked --offline` a résolu le chemin local
(`tmp_a190f113`).

Régression : `primary_release_is_double_click` dans le crate patché. Les 27
tests de bibliothèque du pilote passent (`tmp_a8a04f1f`), dont les deux nouveaux
et les tests d'actions déjà présents. Le test natif qui échouait avant passe
après : Ajuster → 100 % → Ajuster, et la rotation Control ne s'exécute qu'une
fois.

Validation :

| Essai                                           | Binaire                      | Résultat                                                |
| ----------------------------------------------- | ---------------------------- | ------------------------------------------------------- |
| Avant correctif, `tmp_9ecb3446`                 | 21:29:40                     | 7 réussites, double-clic rouge                          |
| Après correctif, `tmp_b9c5ea5f`                 | 21:34:30, 113 806 672 octets | 8/8, dont le double-clic                                |
| Menus, `tmp_028dffa1`                           | ce binaire intermédiaire     | 2/2                                                     |
| Rebuild E2E sur le lock rétabli, `tmp_9d44050b` | 21:42:04, même taille        | double-clic vert ; focus de la recherche rouge          |
| Diagnostic, `tmp_7021ca19`                      | même binaire                 | le focus rouge se reproduit ; le double-clic reste vert |

L'échec restant du 28 septembre au soir était le premier cas : Cmd+F ouvrait
la recherche (`aria-label` « Rechercher des images ») mais
`command-palette-input` n'était pas focalisé
(`keyboard-ownership-support.ts:70`). Ce n'était pas requalifié en succès.
Les menus n'ont pas été rejoués sur le binaire de 21:42.

Cause du focus, confirmée le 29 septembre. Base UI place le focus initial
dans `requestAnimationFrame`. Quand le document de la WebView est caché,
cette frame n'est jamais produite : la palette est ouverte, le champ existe,
`HTMLElement.focus` n'est pas appelé, et `document.activeElement` reste la
liste de la bibliothèque. Fenêtre AppKit visible au sens `isVisible`, sur
l'espace actif, 1440×900, mais occlusion `8192` sans le bit visible, écran
éteint : `document.hidden`, `visibilityState` `hidden`, délai de frame nul
après 700 ms, session `6e776d8a`. Après réveil de l'écran, occlusion `8194`,
frame en 2 ms, le champ reçoit `focus` une fois et le garde, session
`74e0ef11`. La préparation de la spec clavier affiche maintenant la fenêtre
et échoue explicitement si le document reste caché. L'assertion
`toBeFocused` de la ligne 70 n'a pas été affaiblie.

Défaut distinct du pilote, aussi confirmé. `browser.keys('NULL')` envoie
`\u{E000}`. Le pilote le traitait comme un caractère : sur le binaire de
21:42, sept ouvertures déjà chaudes sur huit ont mis le point de code 57344
dans le champ, le focus restant en place. La première ouverture froide
n'avait pas encore de champ au moment de la touche, donc la valeur restait
vide. Le correctif ne distribue plus cette touche : l'appui relâche les touches
encore tenues, le relâchement est ignoré. Test
`the_webdriver_null_key_releases_pressed_keys_instead_of_typing`. Les 28
tests de bibliothèque du pilote passent, et `cargo clippy --locked --lib -- -D warnings`
aussi. Ces essais et le rebuild ont tourné dans le shell de l'agent : les
enfants Portly de cette session se bloquaient dans `getcwd` une fois le
répertoire sur `/Volumes/Dev`.

Binaire E2E reconstruit le 29 septembre à 01:31:56, 113 812 704 octets,
`npm run build:e2e:desktop`. Suite clavier sur ce binaire, session
`700d5bed` : 8/8 en 3,2 s, dont la recherche focalisée et le double-clic
Ajuster / 100 %. Une suite déjà verte sur le binaire de 21:42, session
`d55c0cac`, 8/8 en 3,3 s, avait été obtenue pendant que l'écran était
allumé ; elle n'efface pas les deux rouges de 15 s du 28 septembre, qui
correspondent au document caché.

Performance : non concernée. Budgets inchangés.

Risques et cas non vérifiés :

- Le geste système réel n'a pas été rejoué. La dernière observation reste
  celle du 26 septembre, sur une fenêtre Metal, sans erreur de journal. Le
  handler produit `onDoubleClick` est inchangé. Le 29 septembre, aucune
  méthode sans Accessibilité n'a pu le reproduire ici. Il est explicitement
  laissé non vérifié. Le lot 1 reste ouvert.
- Les menus natifs ont ensuite été rejoués sur le binaire de 01:31, dans la
  suite du lot 2 (session `c96c7ca3`, 2/2). Ils ne l'avaient pas été sur le
  binaire de 21:42.
- Windows n'est pas qualifié. Le patch couvre le dispatch JS partagé ; les
  cibles tactiles Android et iOS ignorent l'événement supplémentaire.

Prochaine action : le lot 1 ne reprend pas le geste sans une méthode
d'observation. Le lot 2 est ouvert et n'est pas validé.

### Liste unique

Priorité haute, défaut reproductible :

1. Double-clic du pilote WebDriver natif. Dans Photo, `element.doubleClick()`
   laisse `data-focus-inspect` à `fit` alors que Z et les raccourcis 100 % ont
   déjà basculé l'état. Le même scénario passe dans Chrome. Preuve antérieure :
   `artifacts/audit-2026-09-26/native-e2e.log` (7 réussites, 1 échec,
   `keyboard-ownership-support.ts:211`, attendu `actual`, reçu `fit`).
   Commande :
   `npm run build:e2e:desktop` puis
   `INFINITE_VIEWER_E2E_BINARY=target/debug/infinite-viewer npm run test:desktop --workspace @infinite-viewer/e2e -- --spec specs/desktop/keyboard-ownership.e2e.ts`.
   Cause déjà lue dans `tauri-plugin-wdio-webdriver` 1.4.0
   (checksum `52c5e97428174a52b7f4357bbc4535fcce52c6a06c8ee7a379502f7cda1b6045`,
   dernière version publiée au 28 septembre) : `PointerUp` synthétise `click`
   sans `dblclick`. Le geste système réel a été observé le 26 septembre et reste
   distinct de ce transport. Le rejeu isolé de ce soir est le début du lot 1.

Limites connues, pas des corrections de ce passage :

2. Détail plafonné à 4096 pixels et RAW par aperçu embarqué. Décision produit
   réservée.
3. Le convertisseur JPEG Display P3 n'est pas un moteur ICC général.
4. Windows n'est pas qualifié sur cet arbre. Les benchmarks de groupe de
   processus et de repos production exigent Windows.
5. Une capture WebDriver ne montre pas les pixels de la surface Metal.
6. Le bord inférieur du rail Photo a un aspect rogné dans d'anciennes captures ;
   les limites DOM passent. Composition native non tranchée.
7. Quatre tests Rust ignorés le 26 septembre, pour une raison explicite :
   sidecar Magika, ONNX Runtime, et un benchmark d'un million d'entrées réservé
   au profil release. Le test desktop ignoré est
   `file_type_host::tests::staged_sidecar_publishes_png_after_scan`.
8. Distribution non décidée : `bundle.active` faux, version `0.0.1`, CSP nulle,
   `macOSPrivateApi` actif.

Avertissements, sans échec de test :

9. React Doctor 0.9.14, périmètre changed : 15 avertissements (complexité,
   état après `await`, recherches en boucle). Le score 84/100 n'est pas un
   critère de sortie. La version installée 0.9.13 compte davantage
   d'avertissements sur le même périmètre ; les deux ne se comparent pas.
10. L'E2E navigateur journalise des éléments périmés pendant des specs qui
    passent. Ce n'est pas un échec produit de ce rejeu.
11. Le PATH par défaut et celui hérité par Portly pointent Node v26.5.1, pas
    le Node 22 du fichier `.nvmrc`.

## Lot 2 — Fermer les parcours fonctionnels natifs essentiels

Statut : validé

Défaut ou objectif : la suite native macOS et le navigateur, sur le même état
source. Le redémarrage est un lanceur à deux phases, hors de la configuration
native principale. Catalogue et géométrie persistent dans un nouveau processus,
l'accueil reste vide, et le dossier récent se rouvre explicitement. Les
préférences d'interface persistent dans le `localStorage` du même frontend.

Le geste système du lot 1 est explicitement laissé non vérifié. Ce lot ne le
reprend pas, et il n'est pas validé.

Binaire de la première suite : `target/debug/infinite-viewer`, 29 septembre
01:31:56, 113 812 704 octets. Photo isolé avant la suite : session
`6b9c9a8e`, 1/1 en 1,8 s, journal
`artifacts/finalisation/2026-09-28/lot-2/photo-quality-isolated.log`.
Suite lancée à 2026-09-28T23:52:44Z, écran tenu par `caffeinate -u`, code 1,
5 min 02 s. Journal :
`artifacts/finalisation/2026-09-28/lot-2/desktop-suite-0131.log`.
`restart-persistence` reste exclu par la configuration et n'a pas été lancé.

| Spec                     | Session    | Résultat                            |
| ------------------------ | ---------- | ----------------------------------- |
| keyboard-ownership       | `f9ffd845` | 8/8, 3,2 s                          |
| native-menu              | `c96c7ca3` | 2/2, 607 ms                         |
| photo-quality            | `f8a562d6` | 1/1, 1,5 s                          |
| preview-presentation     | `38310086` | 1/1, 796 ms                         |
| tauri-bridge             | `d9fdcd80` | 1/1                                 |
| theme                    | `6d851219` | 1/1                                 |
| viewport-device-recovery | `0a6717a7` | 1/1, 1,2 s                          |
| viewport-overlay         | `6afbf186` | 1/1, 2,1 s                          |
| smoke                    | `aaee6e8c` | 18 réussites, 16 échecs, 4 min 39 s |

Huit fichiers sont verts. Le smoke ne l'est pas. Ces rouges ne sont pas
requalifiés.

Deux tests de bibliothèque attendaient la restauration automatique au
démarrage. Le contrat commité (`69d1570`) laisse l'accueil inactif : les
récents restent cliquables, `aria-current` n'est posé qu'après ouverture.
Les tests ont été alignés sur ce contrat, sans réactiver la restauration.
Rejeu sur le binaire de 01:31, session `9feafc46`, 2 réussites, 30,5 s,
journal `smoke-reopen-rerun-2.log`.

Le menu d'options après le passage en Canvas restait monté : `data-open`
faux, `data-ending-style` vrai, `getAnimations()` vide. WebKit ne règle pas
`Animation.finished` après une sortie annulée, et Base UI attend cette
promesse pour démonter le popup. `transition: none` et `animation: none`
sont bien émis (règle StyleX `.xq2gx43`) et ne suffisent pas : binaire
02:19:38, session `888f6451`, `not.toExist` encore rouge après environ 16 s.

Correction : avant le premier rendu, la WebView WebKit (jeton AppleWebKit,
sans Chrome ni Chromium) pose `globalThis.BASE_UI_ANIMATIONS_DISABLED`.
Base UI saute alors l'attente et démonte le popup. Chromium, qui contient
aussi AppleWebKit dans son agent, n'est pas concerné. Fichiers
`apps/desktop/src/base-ui-animations.ts` et `main.tsx`. Le handler produit
`onDoubleClick` et l'assertion `toBeFocused` sont inchangés. L'assertion
`not.toExist` du menu n'a pas été affaiblie.

Régression : `base-ui-animations.test.ts`, 2 tests, code 0, 29 septembre
02:22. Binaire E2E reconstruit à 02:25:03, même taille, journal
`e2e-rebuild-menu-2.log`, code 0. Le correctif de démontage et celui des
touches NULL sont dans ce binaire. Session `cb8ea6cb` sur ce binaire :
« opens the display menu… » et « keeps high-frequency UI actions responsive »
passent ensemble, 710 ms, journal `smoke-menu-palette-2.log`. L'assertion
de la palette au repos attend les quatre suggestions d'accueil
(`open-image`, `open-folder`, `open-samples`, `theme`), pas des boutons.
La ligne surlignée porte la surface de sélection. Le rouge de 16 s du
binaire 02:19 n'est pas effacé ; il concerne un autre binaire, et le popup
coincé ne s'est pas reproduit une fois le drapeau présent.

Les seize rouges du smoke de 01:31 ne sont pas tous rejoués. Deux sont
devenus verts (accueil). Le menu haute fréquence est vert sur le binaire
de 02:25. Restent, sur la session `aaee6e8c` : identité d'un fichier
restauré, bail d'aperçu, trois absences de `command-rename-selection`,
délai de script sur 10 000 images, trois délais Canvas, rectangles Canvas
perdus, flèche droite maintenue, PageDown, densité de grille reçue à 4.
La commande Renommer n'est pas dans les quatre suggestions, bibliothèque
ouverte ou non. Le catalogue idle n'a pas été élargi. Le helper
`openNativeRenameFromSelection` saisit « Renommer », puis refuse
`aria-disabled="true"`. `toBeEnabled` ne convient pas : la ligne est un
`div`, pas un bouton. Régression unitaire :
`command-palette-model.test.ts`, 8 tests, code 0, 29 septembre 02:35.
Le produit n'ajoute pas Renommer aux suggestions.

Le premier rejeu isolé, session `5fbf976e`, trouve la commande activée
puis échoue : `rename-panel` n'est pas affiché, 15,3 s, journal
`smoke-rename-batch.log`. Ce rouge n'est pas effacé. Les sondes suivantes,
retirées du test, montrent que le clic exécute la commande : la palette se
ferme et l'inspecteur passe de masqué à « Chargement du renommage… »
(session `e38fc3ad`), puis, deux secondes plus tard, le panneau est présent,
opacité 1, largeur 280 px, texte « Renommer 2 images ». La cause des 15 s
du premier essai n'est pas établie.

Rejeux ensuite, même assertion, binaire 02:25. Session `c30ad4a0` :
renommage par lot, 1 réussite, 754 ms, journal `smoke-rename-batch-2.log`.
Session `459a633e` : reprise après interruption et reprise au démarrage,
2 réussites, 881 ms, journal `smoke-rename-resume.log`.

L'identité du fichier restauré est corrigée. Un scan direct (celui du
bureau, `recursive: false`) ignorait une localisation dont le chemin avait
été relâché (`relative_path_key` NULL) au départ du fichier. Le retour sur
le même inode devenait une création, donc un nouvel identifiant. Le scan
récursif incluait déjà ces lignes, ce qui laissait passer
`disappeared_file_keeps_classification_and_returns_with_the_same_identity`.
`location_in_scan_depth` reprend maintenant une ligne sans chemin seulement
si elle a encore un `file_id_key`. Un fichier imbriqué encore présent garde
son chemin et reste hors du lot direct.

Régression : `direct_rescan_restores_a_returned_file_with_the_same_identity`.
Rouge avant le filtre (nouvel UUID), verte après, avec
`direct_rescan_preserves_recursive_descendants_and_notes`,
`direct_rescan_reconciles_only_missing_direct_siblings` et le test récursif
déjà nommé. `cargo fmt` et `cargo clippy --locked -p infinite-viewer-catalog-store --lib -- -D warnings`
sont propres. L'assertion du smoke n'a pas été affaiblie.

Binaire E2E reconstruit le 29 septembre 2026 à 02:51:19, 113 813 344 octets,
journal `e2e-rebuild-identity.log`, code 0. Il contient ce filtre et le
drapeau WebKit déjà présent à 02:25. Smoke isolé « restores a returned file
with its native identity and metadata », session
`0d8c17c1-1e00-4966-b5db-a737f107843e`, 1 réussite, 80 ms, code 0, journaux
`smoke-returned-file.log` et `smoke-returned-file.decoded.log`. Le rouge
`aaee6e8c` sur cette assertion est expliqué. Le fichier smoke entier n'est
pas relancé.

Le bail d'aperçu périmé expirait dans la commande E2E, pas dans le décodeur.
La boucle d'affichage vide la file d'événements du worker toutes les 8 ms.
La commande `media_worker_e2e_reject_stale_preview` attendait cet événement
dans la même file, après l'avoir soumise. Le résultat partait vers le
viewport et la commande atteignait les 10 s. Le miroir `e2e_job_outcomes`,
déjà utilisé par le reste du test, n'est pas vidé par cette boucle.

Correction : l'aperçu de cette vérification est enregistré avant l'envoi,
marqué pour rester dans le registre, et ignoré par l'ingestion viewport.
Si la boucle a déjà pris l'événement, la commande retrouve le bail, sa
hauteur et son stride. Le contrôle de source périmée est inchangé.
L'assertion du smoke n'a pas été affaiblie.

Régression : `held_e2e_preview_survives_the_viewport_dispatch_drain`, verte,
avec `lease_paths_are_registered_privately_and_redacted_before_serialization`.
`cargo clippy --locked -p infinite-viewer-desktop --lib --features e2e -- -D warnings`
est propre. Un premier binaire, 03:12:38, construit par `cargo build` sans
`tests/e2e/tauri.e2e.conf.json`, n'exposait pas `core.invoke` (session
`d6cefa38`, 11,9 s). Ce rouge est un binaire invalide, pas le bail.

Binaire E2E reconstruit par `npm run build:e2e:desktop`, 29 septembre 2026
à 03:16:20, 113 834 896 octets, journal `e2e-rebuild-preview-lease.log`,
code 0. Smoke isolé « rejects corrupt and stale previews… », session
`71a0ff3b-babf-47bd-93fc-64b336eb8866`, 1 réussite, 229 ms, code 0, journaux
`smoke-preview-lease-2.log` et `smoke-preview-lease-2.decoded.log`. Le
délai de 10 s de la session `aaee6e8c` est expliqué pour ce cas. Le fichier
smoke entier n'est pas relancé.

Le délai des dix mille images n'était pas `viewport_page_window`. Cette
commande était déjà revenue. Le script Canvas, zoom puis révélation, pick,
glisser et persistance, ne revenait pas. Un passage a rendu la main en
8,9 s et a cassé le budget de 5 s (`canvasElapsedMs` 8946, session
`fc33bba1`). Le suivant est resté dans le glisser jusqu'au délai de script
de 40 s (session `82f21541`).

wgpu force `allowsNextDrawableTimeout` à faux à chaque `surface.configure`.
`nextDrawable` peut alors ne jamais revenir pendant qu'un script WebDriver
synchrone tient le fil principal de la WebView. Le binaire E2E, et seulement
lui, rétablit le délai après chaque configuration. Un acquire épuisé retombe
déjà sur le rendu hors écran.

Une fois le script revenu, le temps restant était `apply_canvas_layout` :
7,22 s, dont 4,7 ms pour le placement et 72 ms pour la résolution du drop.
Chaque rectangle résident rappelait `update_asset_canvas_rect`, qui
reconstruisait le buffer d'instances et l'index spatial. La fenêtre en
contient environ 1 024. Le drop les enregistre maintenant, puis publie une
seule fois.

Régression : `staging_a_canvas_window_publishes_one_instance_upload`, verte
en 11,7 s sur Metal. `cargo clippy --locked -p infinite-viewer-renderer-wgpu --lib -- -D warnings`
et `cargo clippy --locked -p infinite-viewer-desktop --lib --features e2e -- -D warnings`
sont propres. Le test moteur `ten_thousand_item_drop_stays_local_and_finishes_quickly`
reste vert ; il écarte le solveur, pas le coût d'affichage. Le budget de 5 s
n'a pas été relevé. Les marques de diagnostic ont été retirées du smoke.

Binaire E2E reconstruit par `npm run build:e2e:desktop`, 29 septembre 2026
à 20:39:31, 113 843 904 octets. Smoke isolé « indexes ten thousand images… »,
script unique d'origine, session `dc13b322-7bbb-4ac6-863a-96eba6ce5131`,
1 réussite, 5,3 s, code 0. Le passage fractionné juste avant, session
`3e5ad08e-8513-43e7-82b5-cf70dde1cf0d`, 1 réussite, 4,5 s, montrait la fenêtre
profonde prête à +1 216 ms. Le rouge `aaee6e8c` est expliqué pour ce cas.

Sur le même binaire de 20:39, les quatre smokes Canvas restants passent ensemble,
session `40736fc6-f8b5-4eef-bf3a-ab0c937aedeb`, 4 réussites, 4,3 s. Les trois
smokes Grille restants passent ensemble, session `3a5a798a-5292-43e8-8489-5ab65707d390`,
3 réussites, 4,9 s. Le fichier entier, session `1f4f4cc4-e394-47f1-9dfb-7304d16fa929`,
donne 31 réussites et 3 échecs en 1 min 58 s. Les rouges historiques de
`aaee6e8c` qui sont dans ce fichier passent. `aaee6e8c` n'est pas requalifiée.
Les trois échecs sont autres.

La palette au repos attend les quatre commandes d'accueil. Le test précédent
laisse une bibliothèque ouverte : la palette reçue est comparer, photo, grille
et ouvrir un dossier. Le test revient maintenant à l'accueil par un rechargement,
comme le fait déjà le test de réouverture. Les quatre suggestions d'accueil ne
changent pas.

La densité ×1.0 est une préférence WebKit. Le profil temporaire isole le
catalogue, pas ce `localStorage`. Au début de la session `4845a91c`, avant tout
test, `gridTargetHeight` vaut déjà 231,93, soit ×1.4, deux pas de zoom. Le
préréglage équilibré ne le remet pas. Le test de densité appelle le
réinitialiser caméra du produit, qui en Grille réécrit la taille par défaut,
puis affirme toujours ×1.0.

Maj+Flèche droite après le test des flèches de ligne, session `5192d11b`,
laisse une clé active et une sélection vide. Le catalogue natif précédent avait
le même total de 80. L'effet qui publie l'ordre des identités acceptait ce
cliché. Une étendue sur cet ordre étranger découpait une liste vide. Le cliché
n'est accepté que s'il contient une identité résidente de la bibliothèque
ouverte. Une étendue vers une identité absente de l'ordre ne vide plus la
sélection. Régressions : `gridSnapshotMatchesOpenLibrary` et le cas d'ordre
étranger dans `library-selection`. 14 tests, code 0.

Binaire E2E reconstruit par `npm run build:e2e:desktop`, 29 septembre 2026
à 21:07, 113 843 904 octets. Fichier smoke entier, session
`069843df-9eca-4c48-9cd0-427f06f8e524`, 34 réussites, 28,9 s, code 0.

Les huit autres specs de la configuration native, toujours hors
`restart-persistence`, passent sur ce binaire. Job Portly `tmp_c7c70eb3`,
Node v22.23.2, `caffeinate -dims`, 21 s, code 0.

| Spec                     | Session    | Résultat    |
| ------------------------ | ---------- | ----------- |
| keyboard-ownership       | `da338441` | 8/8, 3,4 s  |
| native-menu              | `d7d686e2` | 2/2, 685 ms |
| photo-quality            | `062490c4` | 1/1, 1,5 s  |
| preview-presentation     | `9f9d4a7e` | 1/1, 824 ms |
| tauri-bridge             | `7e71ce5e` | 1/1, 113 ms |
| theme                    | `6b33f415` | 1/1, 1,9 s  |
| viewport-device-recovery | `6881fab4` | 1/1, 1,1 s  |
| viewport-overlay         | `7849595d` | 1/1, 2,1 s  |

Navigateur sur le même source, job `tmp_6efe28c1`, Chrome 154.0.8037.58,
8 + 42 + 5 = 55, 1 min 05 s, code 0. Sessions `2a1f7b77`, `14cf36de`,
`ea4251d5`. Des éléments périmés sont journalisés pendant des specs qui
passent, comme au lot 0. Aucun fichier source `.ts`, `.tsx`, `.rs` ou `.json`
n'est plus récent que le binaire de 21:07.

Persistance native, lanceur `run-desktop-restart-e2e.mjs`, job Portly
`tmp_1ca6a26b`, même binaire de 21:07, Node v22.23.2, `caffeinate -dims`,
11 s, code 0. Phase seed, session `4e8a829c`, 1/1 en 1,2 s. Phase verify,
session `69a6b019`, 1/1 en 811 ms. Le nouveau processus affiche l'accueil vide,
sans restauration automatique. L'ouverture explicite du dossier récent retrouve
le même identifiant, la note, le classement, le favori, l'étiquette, la
rotation, le redressement et le recadrage (`toEqual` sur le cliché). Le journal
WebDriver ne contient comme `error` que l'absence attendue du nom d'inspecteur
sur l'accueil, puis un essai trop tôt sur `preferences-reset` avant que le
panneau soit là. Le worker média à côté du binaire date du 26 septembre ; Cargo
l'a laissé tel quel au build de 21:07.

La phase verify réinitialise le chrome avant d'ouvrir le récent. Elle ne relit
donc pas le préréglage d'interface. Cette persistance est celle du
`localStorage`, couverte par la suite navigateur du même source et par
`use-ui-store`. Le navigateur échoue sur une erreur console `SEVERE` ; cette
suite n'en a pas levée.

`aaee6e8c` n'est pas requalifiée. Le geste système du lot 1 reste non vérifié.
`restart-persistence` reste exclu de `wdio.desktop.conf.ts` et se lance à part.
Le lot 2 est validé dans ces limites. Rien n'est commité. Les lots 3 à 8 et le
packaging ne sont pas commencés.

## Lot 3 — Qualifier les images et la composition à l'écran

Statut : en cours

Défaut ou objectif : décrire le corpus, comparer les pixels décodés à une
référence, et séparer cette comparaison de la couleur réellement composée.
Le convertisseur JPEG n'est pas un moteur ICC. Le plafond 4096 et le RAW
embarqué restent une décision réservée.

Corpus synthétique, dans `crates/media-worker/src/color_convert.rs`, sans
image archivée. Un JPEG dont le profil ICC nomme Display P3 est converti par
la matrice CSS Color 4. L'orange 200, 80, 20, 255 devient 216, 69, 0, 255.
L'alpha 200 est conservé. Les primaires pleines 255 reviennent aux mêmes
octets : le hors gamut est écrêté, pas conservé. Un JPEG sans profil, un
profil sRGB et un profil Adobe RGB laissent les échantillons décodés intacts.
Deux segments APP2 sont réassemblés dans l'ordre de séquence. Les gris 0…255
restent neutres. Job Portly `tmp_632c3a6a` : 6 tests `color_convert`, code 0,
puis Clippy du crate worker sans avertissement.

JPEG 2000 passe par hayro : un profil ICC embarqué est envoyé vers sRGB, le
CMJN énuméré utilise le profil CGATS livré avec le décodeur, et un échec de
ce profil retombe sur gris, RVB ou ce CMJN. Cette reprise n'ajoute pas de
fichier JP2 CMJN. Le RAW reste un aperçu JPEG embarqué, pas un développement
capteur. Le détail Photo reste borné à 4096.

La capture WebDriver `g7-photo-dark.png`, 29 septembre 21:11, session
`062490c4`, montre la surface Photo noire. Elle ne qualifie pas les pixels
Metal. Les trois vignettes du rail sont dans le WebView. La même spec affirme
que les cellules restent dans les ancêtres qui clipent, et elle passe. Le
rail n'est pas déplacé.

Aplat JPEG réel, 16×16, qualité 100, sans fichier archivé. Décodé à l'arête
16, chaque pixel vaut 200, 80, 20, 255. Le descripteur reste sRGB. Un profil
nommé sRGB ou Adobe RGB ne change rien. Le même fichier avec un profil nommé
Display P3 vaut partout 216, 69, 0, 255, soit la matrice appliquée aux octets
décodés. Une demande d'arête 160 agrandit ce 16×16 : la comparaison reste à
l'arête 16 pour ne pas mélanger le décodage et le rééchantillonnage.

Le même orange, envoyé au renderer hors fenêtre, relu sur la cible
`Rgba8UnormSrgb` à taille réelle, reste à un octet près au centre de l'image.
Le pixel hors image reste le noir demandé au clear. Ce n'est pas une capture
de fenêtre et aucun pixel ne sort par une commande Tauri. Job Portly
`tmp_09b9a801`, les deux tests, code 0.

Les fonds Photo sombre 17, 17, 16, clair 237, 237, 232 et noir 0, 0, 0
reviennent à un octet près, alpha 255, sur la même cible `Rgba8UnormSrgb`
hors fenêtre. Le clear reprend le décodage linéaire de `viewport_host` pour
une attache sRGB. Un aplat vert 0, 160, 40, monde 32×32, viewport 16 CSS,
dpi 2, marge 2, au zoom ajusté, est vert à un octet près au centre physique.
Le coin 0, 0 reste exactement 0, 0, 0, 255. Job Portly `tmp_b938163e` : ce
test, 4,42 s, puis Clippy `--lib --tests -D warnings` du renderer, code 0.
Le `fold` du test toile garde son allowance locale : le remplacer par `any()`
sauterait des rectangles. Ce n'est pas une capture de fenêtre. Le lot 3
n'est pas validé. RAW embarqué et plafond 4096 restent réservés.

L'écart entre la texture affichée et le détail source est
`preview_is_limited`. Le drapeau n'est vrai que si l'écran dépasse la
texture d'un facteur supérieur à 1,25 et que cette texture reste plus
courte que la source affichée, après orientation et recadrage. Agrandir
une texture qui contient déjà chaque pixel source n'est pas un aperçu
limité. Un vectoriel compare les pixels CSS. À 100 %, une source
6000×4000 dont la texture s'arrête à 4096 est limitée. La vue ajustée
couverte par cette texture ne l'est pas. Un ajustement Retina encore servi
en 1280 l'est, jusqu'à une texture plus fine. Le pourcentage 100 reste un
pixel source affiché par pixel physique.

Le chip Photo écrit alors « aperçu » à côté du pourcentage
(`focus-zoom-quality`). Son titre dit que la texture est plus petite que
les pixels source et que le pourcentage reste l'échelle. Sans le drapeau,
le mot n'apparaît pas. Le diagnostic disait « sous-échantillonné » même
pour un agrandissement. Il suit maintenant le drapeau : « nette » quand la
texture tient la source, « sous-échantillonné ×1.5 » pour le 4096 à taille
réelle. Job Portly `tmp_691c7509`, Node v22.23.2, code 0 : 15 tests Vitest
et les 6 tests desktop de ce contrat. Aucun pixel ne sort par une commande
Tauri. Le mot « aperçu » ne vaut pas acceptation du plafond 4096.

Inventaire des tests du worker, sans image privée. L'alpha est déjà
épinglé : AVIF mélangé et dimensions catalogue tournées, rectangle PSD
opaque sur fond transparent, JPEG 2000 sans perte avec alpha et J2K
opaque, matrice Display P3 qui conserve l'alpha. Un PNG 640×320 et un
SVG ne prouvent que la borne d'arête, pas un détail fin. L'arête au-dessus
du maximum est refusée ; aucun synthétique de plusieurs mégapixels. Le
DNG, le HEIC et l'AVIF malformés sont rejetés. La vignette EXIF gardait
la taille de la source ; les pixels du JPEG principal n'étaient pas
tournés par un test.

JPEG synthétique 16×8, qualité 100, moitié gauche rouge et moitié droite
bleue. Sans balise, source et affichage restent 16×8, orientation 1,
aperçu 16×8. Avec l'orientation EXIF 6, la source reste 16×8, l'affichage
et l'aperçu deviennent 8×16, l'orientation vaut 6. Les octets égalent une
rotation de 90° horaire du décodage sans balise. L'alpha reste 255. Le
JPEG n'est pas exact au joint des blocs : la preuve est cette rotation,
pas un aller-retour sans perte. Job Portly `tmp_e76cddf5`, ce test puis
Clippy du worker, code 0.

L'aplat orange 16×16, coupé au marqueur SOS, n'a plus de fin d'image. Le
décodage renvoie `CodecError::Image` et ne panique pas. Le fichier
intact, relu juste après dans le même processus, reste 16×16 et vaut
partout 200, 80, 20, 255. Job Portly `tmp_28ba7e8b`, ce test puis Clippy
du worker, code 0.

PNG synthétique 256×1. Chaque pixel vaut 200, 80, 20, et l'alpha suit
l'abscisse de 0 à 255. Décodé à l'arête 256, l'aperçu reste 256×1, espace
sRGB, et chaque octet est exact. Le pixel d'alpha 0 garde 200, 80, 20 :
l'alpha est droit, pas prémultiplié. Job Portly `tmp_00691e3e`, ce test
puis Clippy du worker, code 0.

PNG synthétique 32×32, damier d'un pixel, blanc et noir. Décodé à
l'arête 32, chaque pixel est exact. Décodé à l'arête 16, l'aperçu fait
16×16 et chaque pixel vaut 128, 128, 128, 255 : chaque bloc 2×2 du
damier est moyenné, le détail d'un pixel a disparu. Job Portly
`tmp_f3a97c02`, ce test puis Clippy du worker, code 0. Le lot 3 n'est
pas validé.

Recette visuelle native, une fenêtre de ce Mac, sans reconstruire le
binaire du 29 septembre 21:07. Le thème sombre donne les composantes
17, 17, 16 et le thème clair 237, 237, 232, dans la marge haute du fond
Photo, lues sur la capture de la fenêtre (`screencapture -l`). La
conversion vers sRGB du profil d'écran (BenQ LCD) décale ces octets à
21, 21, 20 et 241, 240, 237 : ce n'est pas le fond produit. Un rectangle
d'écran peut lire le bureau à travers la vue transparente ; il ne sert
pas de preuve. Job Portly `tmp_56f2437f`, session `5542db49`, écran
2560×1440 à l'échelle 1, fenêtre 1440×900. Ce n'est pas une qualification
d'affichage générale. Le spec `theme-surface` reste hors de la suite
desktop par défaut. Le lot 3 n'est pas validé.

Le même prélèvement, après le fond clair, passe le fond Photo sur noir.
La marge vaut 0, 0, 0. Le pixel de barre de titre, dans la même capture,
vaut 211, 211, 211 : le noir lu n'est pas l'extérieur de l'image. Job
Portly `tmp_df524b8f`, session `4973b579`. Les fonds thème restent
17, 17, 16 et 237, 237, 232 dans cette passe. Le damier n'est pas un
aplat ; il n'est pas mesuré ici. Le lot 3 n'est pas validé.

Prochaine action : le zoom ajusté et le 100 % dans la fenêtre. RAW
embarqué et plafond 4096 restent réservés. Ne pas lancer le lot 4. Ne
pas archiver d'images privées.

## Décisions réservées

À trancher par Jérôme, sans bloquer les lots 0 à 4 :

1. Première livraison : macOS seul, ou macOS et Windows ?
2. Canal : essai interne, téléchargement direct signé, ou autre ?
3. OS minimaux, architectures, et accès au matériel Windows et multi-écran.
4. Licence, notices, identité d'éditeur, icônes définitives, certificats.
5. Acceptation, pour cette première version, du RAW embarqué et du détail à
   4096 pixels.

L'absence de réponse ne vaut pas accord. Aucun canal, aucune licence et aucune
migration de données ne sont choisis ici.

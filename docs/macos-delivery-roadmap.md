# Infinite Viewer — roadmap macOS, IA et effort

> Mise à jour : 6 septembre 2026.
>
> Reprise après Linux : `main` synchronisé par avance rapide de `7afa1a4` vers `1ce04b7`.
> Cette roadmap fixe l'ordre de reprise macOS. La [roadmap Viewer](viewer-delivery-roadmap.md) conserve le détail
> des fonctions communes V1–V6 ; ses consignes de synchronisation du 30 août sont historiques.

## Point de départ vérifié

- Les deux commits GitHub récupérés sont `21d2c0e` (overlay/fenêtre Linux, renommage et runtime Magika) et
  `1ce04b7` (activation de l'hôte Magika et HEIC Linux via libheif). L'arbre était propre avant et après synchronisation.
- Linux est considéré terminé selon le retour de Jérôme. Aucun nouveau résultat de test Linux n'est revendiqué ici.
- macOS possède déjà le viewport Metal/wgpu, Grid/Canvas/Compare/Focus, ImageIO HEIC, les gestes WebKit, le catalogue,
  les transformations, le renommage récupérable et un lanceur E2E Tauri macOS. Ce travail doit être conservé.
- La roadmap Viewer du 30 août décrit la reprise GPU et les maxima des benchmarks comme corrigés, avec un profil
  `full` 49/49 sur un arbre alors modifié. D'autres documents conservent encore des limites antérieures : seule une
  nouvelle exécution au SHA courant peut déterminer les régressions restantes. Ne pas recréer ces correctifs d'avance.
- Les commits Linux touchent aussi le code partagé : démarrage de `FileTypeHostState::start`, récupération de surface,
  scanner, worker et tests filesystem. Ils justifient une nouvelle validation macOS.
- Le Mac courant est arm64, sous macOS 26.6.2. Portly répond hors sandbox ; Node 22.23.2 est installé, mais le shell
  sélectionne Node 26.5.1. Les commandes du projet doivent sélectionner Node 22 explicitement.
- M1 est validé sur `6bdf9f5`, après correction des échecs reproductibles : profil complet **51/51 vert**, arbre
  propre, preuve éligible, navigateur, natif et quatre rapports optimisés du même SHA. Le
  [bilan M1](macos-baseline-m1.md) précise les correctifs, preuves et limites. Les mesures physiques et d'énergie
  restent à produire dans M2/M5/M6.

### Écarts concrets dans les sources

| Écart observé                                                                                                                            | Conséquence pour la roadmap                                                                     | Source                                                                                            |
| ---------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| Magika démarre désormais depuis le setup Tauri commun ; la découverte utilise le répertoire de l'exécutable ou le cache de développement | Vérifier le lancement arm64, l'absence du runtime et plus tard la résolution dans le bundle     | `apps/desktop/src-tauri/src/file_type_host.rs`                                                    |
| Le staging ONNX/Magika prévoit `aarch64-apple-darwin`, sans cible Intel macOS                                                            | Apple Silicon d'abord ; Intel exige un lot distinct si retenu                                   | `scripts/stage-file-type-sidecar.mjs`, `scripts/provision-file-type-runtime.mjs`                  |
| Le benchmark processus et celui du repos production refusent les plateformes autres que Windows                                          | Créer une mesure macOS ; les résultats WPR/Win32 ne ferment aucune porte Mac                    | `tests/e2e/wdio.process-benchmark.conf.ts`, `tests/e2e/scripts/run-production-idle-benchmark.mjs` |
| Canvas reste paginé par ordre radial ; sélection globale, lasso et LOD au-delà de 640 px restent à livrer                                | Distinguer stabilisation Mac et achèvement du produit commun                                    | `docs/implementation-status.md`, sections 5 et 6 ; lots V1–V4                                     |
| `bundle.active=false`, `csp=null`, `macOSPrivateApi=true`                                                                                | Préparer une configuration de distribution, les ressources/sidecars et une politique CSP testée | `apps/desktop/src-tauri/tauri.conf.json`                                                          |

## Affectation IA

**Effort IA** désigne le réglage de raisonnement dans Codex. **Charge** désigne le travail d'ingénierie estimé,
tests et revue compris. Les durées ne sont ni des temps d'exécution garantis de l'IA ni des délais calendaires.

| Modèle        | Affectation recommandée                                                   | Effort                                                         |
| ------------- | ------------------------------------------------------------------------- | -------------------------------------------------------------- |
| GPT-5.6 Luna  | Documentation, fixtures, UI et tests bornés                               | `medium` ou `high`                                             |
| GPT-5.6 Terra | Catalogue, contrats, orchestration Rust/IPC/TypeScript et intégration E2E | `high`, puis `xhigh` pour concurrence/migrations               |
| GPT-5.6 Sol   | Stabilisation native, instrumentation, builds et packaging                | `high` ou `xhigh`                                              |
| GPT-6 Astra   | Architecture spatiale, GPU, corruption/reprise et diagnostic difficile    | `xhigh` ; `max` sur un problème critique précisément reproduit |

Ce routage est une recommandation pour ce dépôt, fondée sur son risque technique. OpenAI décrit
[Astra pour le travail complexe de bout en bout](https://developers.openai.com/api/docs/guides/latest-model) et
[Sol/Terra/Luna selon capacité, coût et volume](https://developers.openai.com/api/docs/guides/latest-model?model=gpt-5.6).
Un niveau supérieur doit résoudre une difficulté identifiée. Les relectures peuvent se faire successivement dans la
même tâche ; ce plan ne lance ni nouveaux agents ni nouvelles tâches.

Échelle conservée du projet : E0 = 0,5–2 h ; E1 = 0,5–1 j ; E2 = 2–4 j ; E3 = 1–2 semaines ;
E4 = 2–4 semaines ; E5 = 4–8 semaines. Les charges ci-dessous portent sur le reste estimé après réutilisation du code.

## A — rendre la version actuelle fiable sur Mac

| Lot | Résultat à livrer                                    | IA pilote / revue        | Effort IA | Charge | Dépendances | Preuve de sortie                                                                                                                                            |
| --- | ---------------------------------------------------- | ------------------------ | --------- | ------ | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| M0  | Récupérer la version GitHub Linux                    | Réalisé dans cette tâche | —         | E0     | —           | `HEAD=origin/main=1ce04b7`, avance rapide, aucun conflit                                                                                                    |
| M1  | Baseline macOS reproductible — validée               | Sol / Terra              | `high`    | E1–E2  | M0          | `6bdf9f5` propre : 51/51, navigateur, Tauri, soak et benchmarks optimisés verts ; rouges précédents conservés                                               |
| U1  | Thème par défaut simplifié, référence Atlas — validé | Luna / Terra             | `high`    | E2     | M1          | Captures macOS composées clair/sombre, chrome réduit, préférences conservées ; qualité locale, 30 tests navigateur et 28 tests Tauri Mac verts              |
| M2  | Fermer viewport Metal, input et cycle de fenêtre     | Astra / Sol              | `xhigh`   | E2–E3  | M1          | Pan/pinch/zoom/drag, crop, overlays, resize, occultation, reprise device/surface ; E2E sans retry masquant un rouge                                         |
| M3  | Valider médias et Magika arm64 après Linux           | Terra / Sol              | `xhigh`   | E2     | M1          | Dossier réel → scanner → SQLite → worker → rendu ; HEIC ImageIO ; Magika disponible/absent/corrompu, annulation et arrêt du processus                       |
| M4  | Fermer catalogue, watcher et renommage APFS          | Terra / Astra            | `xhigh`   | E2–E3  | M1, M3      | Annulation/reprise scan, racine remplacée, missing/returned, Unicode/casse/hardlinks, collisions, Undo et hard-kill Forward/Undo ; originaux intacts        |
| M5  | Valider ergonomie macOS et VoiceOver                 | Luna / Terra             | `high`    | E2     | M2, M4      | Cmd, focus, édition de texte, picker/drop dossier, presets/thèmes, retour d'Image seule et navigation sans souris ; gestes réels et VoiceOver consignés     |
| M6  | Instrumenter performance, repos et énergie macOS     | Sol / Astra              | `xhigh`   | E3     | M2–M4       | Mesures release de démarrage, entrée → frame présentée, arbre de processus, mémoire/VRAM, repos et activité ; trois runs comparables avec budgets inchangés |

**Ordre :** M1 et U1 sont fermés ; poursuivre avec M2/M3/M4 par tranches cohérentes,
puis M5 et M6. Les frontières partagées de viewport et de
catalogue restent séquencées. M2 commence par rejouer les tests existants ; un correctif n'est ajouté qu'après échec
reproduit. M6 ajoute les adaptateurs de mesure manquants, sans réécrire les benchmarks de cœur déjà portables.

### U1 — direction du thème par défaut

Jérôme demande une simplicité proche d'[Atlas for Mac, d'Alexey Sekachov](https://asekachov.com/atlasformac),
avec le caractère familier d'une application Apple. Cette référence concerne la hiérarchie et la discrétion de
l'interface. Le périmètre est une évolution du thème par défaut et du chrome Quiet Gallery existant.

Le cadre retenu est une bibliothèque visuelle sur Mac pour parcourir, organiser et comparer des images : calme,
compacte, lisible et familière. Trois structures ont été considérées : conserver tous les outils au premier plan,
ouvrir directement en image seule, ou garder une barre latérale simple et une barre d'outils courte avec les
actions secondaires accessibles à la demande. La troisième répond le mieux à la simplicité souhaitée tout en
gardant la navigation découvrable.

- Images prioritaires, grille lisible et panneaux peu contrastés ; séparations par alignement et espacement.
- Barre latérale simplifiée, titres sobres, commandes secondaires regroupées dans les menus ou l'inspecteur.
- Typographie système macOS par défaut, choix explicites enregistrés conservés ; icônes et dimensions cohérentes.
- Variantes claire et sombre dès ce lot ; jaune pastel réservé à l'actif, à la sélection et au focus.
- États vide, chargement, erreur, sélection et focus clavier explicites ; préférences enregistrées conservées.

L'implémentation commence par comparer les captures de l'application actuelle et la référence, puis fixe les
tokens et les changements de hiérarchie avant de modifier les composants. Les points d'entrée existants sont
`packages/ui/src/tokens.stylex.ts`, `application-frame.tsx`, `application-toolbar.tsx`, `library-sidebar.tsx` et
`use-ui-store.ts`. StyleX et Base UI restent les fondations ; le travail de thème reste dans le chrome.

**IA / effort : Luna `high`, revue Terra `high` ; charge indicative E2 (2–4 jours d'ingénierie).**
Le [bilan U1](macos-theme-u1.md) consigne le thème validé et les preuves : 30 tests navigateur, 28 tests Tauri,
271 tests unitaires frontend et 71 tests Rust desktop passent. Les captures macOS confirment la composition
Metal en clair et sombre après correction du fond opaque et de l'encodage sRGB ; les essais rouges restent archivés.
M5 conserve les preuves de gestes physiques et de VoiceOver.

**Porte A :** le Viewer existant fonctionne et retrouve son état après deux processus Tauri sur Apple Silicon.
Les résultats physiques (trackpad, Retina/non-Retina, déplacement entre écrans, veille réelle et VoiceOver) sont
distincts des injections synthétiques. L'énergie reste non prouvée si seule la consommation système est disponible
sans attribution fiable à l'application.

**Charge indicative A : 4–8 semaines d'ingénierie**, hors attente matériel ; à réestimer après M1. Cette enveloppe
inclut la création de l'instrumentation Mac et les corrections éventuelles. Un simple rejeu vert coûtera moins.

## B — terminer les fonctions Viewer communes depuis le Mac

Ces écarts ne sont pas un portage Linux → macOS. Ils sont déjà identifiés dans la roadmap produit et empêchent encore
de promettre le Viewer complet « Canvas infini ↔ Grid rapide ». La porte A ne les déclare pas terminés.

| Lot     | Résultat à livrer                        | IA pilote / revue                 | Effort IA                      | Charge | Dépendances | Preuve de sortie                                                                                                                                                           |
| ------- | ---------------------------------------- | --------------------------------- | ------------------------------ | ------ | ----------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| P1 — V1 | Grid ↔ Canvas conserve tout le contexte  | Terra / Astra                     | `xhigh`                        | E4     | Porte A     | Caméra/ancre par board, sélection/actif/requête/filtres restaurés ; 100 bascules sur 10k ; p95 ≤ 150 ms, p99 ≤ 200 ms, max ≤ 250 ms jusqu'à la frame correcte              |
| P2 — V2 | Canvas spatial et vue du board entier    | Astra / Sol                       | `max`                          | E5     | P1          | Index spatial persistant, requêtes par bornes, scène incrémentale, précision grandes coordonnées, overview, Fit board/selection, lasso et Undo/Redo ; 10k/50k, stress 100k |
| P3 — V3 | Grid globale et rapide                   | Terra / Sol ; Luna pour le chrome | `xhigh` ; UI `high`            | E3–E4  | P1          | Sélection/plages/navigation au-delà des pages, densités, tri/filtres, ancre stable et benchmark 10k/50k                                                                    |
| P4 — V4 | Netteté, mémoire et fluidité à l'échelle | Astra / Sol                       | `xhigh`, `max` pour le tuilage | E5     | P2, P3, M6  | LOD 1280/2560, pleine résolution tuilée, hystérésis, cache/scheduler bornés, soak texturé, profils GPU/disque contraints et preuves physiques Mac                          |

Le détail et les budgets existants restent dans [V1–V4](viewer-delivery-roadmap.md). P2 et P3 deviennent indépendants
après P1, sous réserve de ne pas modifier simultanément les mêmes contrats. Les corrections communes exigent une
non-régression Linux ciblée avant intégration ; la validation complète des plateformes annoncées se fait sur le
candidat final. Les résultats historiques Windows restent associés à leurs anciens SHA.

Ne pas additionner les charges de phase à celles de leurs sous-lots : ce sont les mêmes travaux. Réestimer P2–P4
après P1 plutôt que fixer maintenant une date de sortie à partir d'une revue de sources.

## C — livrer l'application macOS

| Lot             | Résultat à livrer                           | IA pilote / revue                     | Effort IA | Charge | Dépendances                      | Preuve de sortie                                                                                                                                                       |
| --------------- | ------------------------------------------- | ------------------------------------- | --------- | ------ | -------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D1 — V5         | Bundle interne `.app` Apple Silicon         | Sol / Terra                           | `xhigh`   | E3     | P4, décisions de distribution    | Build release hors feature E2E, ressources et workers autonomes, runtime ONNX si inclus, CSP/capabilities vérifiées ; lancement hors dépôt et migration N−1 sans perte |
| D2 — V6 macOS   | DMG signé et notarisé                       | Sol / Astra                           | `xhigh`   | E3–E4  | D1, identité finale, certificats | Signature des composants, hardened runtime/entitlements, notarisation, Gatekeeper et installation propre ; notices/licences présentes                                  |
| D3 — V6 clôture | Mise à jour, rollback et acceptation finale | Sol / Astra ; Luna pour les documents | `xhigh`   | E3–E4  | D2                               | Update interrompu et rollback maîtrisés ; catalogue/préférences conservés ; matrice release, checksums et limites alignés sur le SHA                                   |

Un bundle technique exploratoire peut être préparé après A pour découvrir tôt les problèmes de sidecars et de chemins.
Il ne ferme pas D1/V5 tant que le parcours produit P1–P4 reste incomplet. Le paquet `.app` créé par le harnais E2E
n'est pas, à lui seul, un bundle de distribution validé.

Les décisions à fixer avant le packaging final sont : licence, identité éditeur/bundle, version minimale de macOS,
Apple Silicon seul ou ajout Intel, canal de distribution et politique d'update/conservation des données. La valeur
actuelle `fr.jlgwocfr.infinite-viewer` est une configuration existante, pas une nouvelle décision de distribution.
Les certificats Apple sont nécessaires à D2 ; leur absence n'empêche pas les lots A/B ni la préparation technique.
L'ajout Intel doit inclure ses propres runtimes, builds et preuves natives ; il n'est pas inclus dans les charges.

Capture ScreenCaptureKit, cloud/Keychain, OCR et nouvelles fonctions IA produit restent dans le backlog après V5.
Magika déjà présent reste couvert par M3 et par le packaging : « IA / effort » décrit ici les outils de développement.

## Exécution et preuves locales

Le [protocole M1](macos-baseline-m1.md) décrit les corrections de préparation, la version locale de l'outil de
couverture et les critères à vérifier dans le manifeste final.

**M1 est fermé sur `6bdf9f5`**. Son bilan consigne les gates, les échecs rencontrés et les correctifs vérifiés.
**U1 est également fermé**, selon la direction Atlas demandée. Le prochain lot natif est **M2 — Astra, effort
`xhigh`, revue Sol**, en commençant par les tests existants et les limites de caméra/fenêtre consignées dans le bilan U1.

Portly supervise les builds, tests et générateurs. Commencer par `portly status`, sélectionner Node 22 et vérifier que
le port du navigateur est disponible. Au moment de l'audit, 1420 appartient à un autre projet ; ne pas l'arrêter.

```sh
portly status
# Chemin Node constaté sur le Mac courant ; adapter sur une autre machine.
job_id="$(portly temp 'export PATH=/Volumes/Dev/Code/Image-viewer/.cache/quality-tools/bin:/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin:$PATH; npm ci && INFINITE_VIEWER_E2E_PORT=15420 npm run verify:local -- --profile full --with-catalog-contention --with-rename-hard-kill' --path /Volumes/Dev/Code/Image-viewer --timeout 30m)"
portly wait "$job_id"
```

Ce profil complet est à exécuter pendant M1, après contrôle du plan du runner et de l'environnement du job. Les flags
Windows (WPR, SMB nommé, blocked scan, display move) ne sont pas des preuves macOS et ne doivent pas être copiés tels
quels. Les tests APFS et les mesures matérielles complémentaires appartiennent à M2/M4/M6.

Pour chaque correction : régression au plus bas niveau utile, rustfmt/rustc/Clippy stricts, oxlint/oxfmt, types,
React Doctor et navigateur ; E2E Tauri sur les OS affectés pour fenêtre/WebView/IPC. Pour viewport/cache/scheduler/rendu :
rapport optimisé avec p50, p95, p99, maximum, nombre d'échantillons, durée, SHA et identité machine.
Conserver les rapports rouges et les budgets. Un résultat provenant d'un arbre modifié reste diagnostique ; une
preuve finale exige un SHA propre et `evidenceEligible=true`.

Les artefacts restent sous `artifacts/` ou `tests/e2e/artifacts/`, expurgés, sans données source ni chemins de
bibliothèque. Aucun runner hébergé n'est ajouté. La preuve M1 reste attachée à `6bdf9f5` ; les modifications
documentaires ultérieures ne requalifient pas les mesures sous un nouveau SHA.

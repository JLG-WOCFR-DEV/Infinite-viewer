# GPUI vs React chrome

> Revue du 18 août 2026. Inventaire E0 : aucune migration, aucun spike code.
>
> Sources : [gpui.rs](https://gpui.rs/), [GPUI Component](https://longbridge.github.io/gpui-component/),
> [longbridge/gpui-component](https://github.com/longbridge/gpui-component), ADR 0001–0002, ADR 0005,
> [revue des références](architecture-reference-review.md), [stratégie E2E](e2e-strategy.md).
> Le site GPUI Component n’a pas été exécuté comme application ; les capacités ci-dessous sont celles
> qu’il documente, pas une preuve locale Infinite Viewer.

## 1. Verdict

**Ne pas remplacer React/Tauri par GPUI pour la première livraison interne.**

GPUI et GPUI Component sont un chrome _et_ un renderer GPU. Infinite Viewer a déjà séparé les deux :
React ne dessine pas la grille ; wgpu possède la scène. Adopter GPUI pour « être plus natif » mélangerait
ces rôles, casserait la porte Tauri déjà tenue sur Windows, et jetterait Base UI, StyleX, Effect, le
fallback navigateur et les deux suites E2E.

La porte de repli existante reste **Slint ou egui, shell uniquement**, si la composition WebView/wgpu
devient intenable. GPUI n’est pas ce repli : il apporterait un second pipeline GPU, pas un chrome
substituable.

Réouvrir uniquement si les trois conditions suivantes sont vraies en même temps :

1. la composition WebView2/WKWebView + HWND/surface wgpu est un blocage produit mesuré, pas un
   inconfort esthétique ;
2. AccessKit + Narrator/VoiceOver sur un chrome GPUI réel sont au moins au niveau du DOM actuel
   (rôles, focus, `data-testid`) ;
3. un spike borné prouve qu’on peut _garder_ `renderer-wgpu` sans deuxième boucle de frame, ou qu’on
   accepte explicitement de réécrire ADR 0001.

Aucune de ces conditions n’est remplie au 18 août 2026.

## 2. Ce qui a été comparé

Trois assemblages, pas « Rust vs JavaScript ».

| Assemblage                    | Fenêtre      | Chrome                     | Viewport 10k                        | IPC                                            |
| ----------------------------- | ------------ | -------------------------- | ----------------------------------- | ---------------------------------------------- |
| **A — actuel**                | Tauri 2      | React 19, Base UI, StyleX  | `viewport-engine` + `renderer-wgpu` | commandes sémantiques, pas de caméra par frame |
| **B — GPUI chrome seulement** | fenêtre GPUI | GPUI Component / gpui-base | wgpu conservé, composé dans GPUI    | appels Rust directs ou canal interne           |
| **C — tout GPUI**             | fenêtre GPUI | GPUI Component             | grille/Focus redessinés dans GPUI   | plus de frontière chrome/viewport              |

B est le seul scénario compatible avec ADR 0001 _en intention_. C le viole. A est ce qui est
prouvé sur Windows au SHA `6022d8a` (profil `full`) et dont le viewport a un HWND enfant dédié.

## 3. Ce qu’est GPUI, précisément

[GPUI](https://gpui.rs/) est le framework UI de Zed : hybride immédiat/retenu, accéléré GPU, Apache-2.0.
Il n’est pas un toolkit de widgets stable. La crate officielle `gpui` sur crates.io reste pré-1.0 et
historiquement macOS/Linux d’abord ; Windows existe désormais parce que Zed y tourne, via Win32 et
DirectWrite, mais l’API casse souvent et reste couplée au dépôt Zed.

[GPUI Component](https://longbridge.github.io/gpui-component/) (Longbridge, Apache-2.0, dépendance
`git`) est une bibliothèque de 60+ contrôles _par-dessus_ GPUI : boutons, dialogs, sidebar, table
virtualisée, dock, thèmes clair/sombre, et une couche `gpui-base` non stylée qui revendique focus,
overlay et accessibilité. Ce n’est pas le chrome de Zed. Ce n’est pas non plus un équivalent de
Base UI + StyleX + React Doctor : c’est un autre design system, avec sa propre densité et ses propres
conventions.

Licences : Apache-2.0 des deux côtés. Ce n’est **pas** un obstacle copyleft. B12 (licence produit)
reste une décision humaine séparée ; GPUI ne la débloque ni ne l’aggrave.

## 4. Correspondance avec nos invariants

| Invariant Infinite Viewer                           | Assemblage A (actuel)          | Assemblage B (GPUI + wgpu)                                               | Assemblage C (tout GPUI)                              |
| --------------------------------------------------- | ------------------------------ | ------------------------------------------------------------------------ | ----------------------------------------------------- |
| ADR 0001 — viewport wgpu, pas de migration renderer | tenu                           | tenu seulement si la composition GPUI/wgpu est prouvée                   | **rompu** : la grille deviendrait un contrôle GPUI    |
| ADR 0002 — React chrome, pas de boucle de frame     | tenu                           | React disparaît ; le chrome GPUI ne doit toujours pas posséder la caméra | **rompu** : chrome et scène partagent le renderer     |
| Aucun pixel / caméra par frame via IPC              | tenu (Tauri sémantique)        | IPC Tauri disparaît ; le risque devient un partage de `Context` GPUI     | plus d’IPC, mais plus de frontière non plus           |
| Quiet Gallery, jaune pastel réservé à l’actif       | StyleX + Base UI               | tout le thème à reconstruire                                             | idem, plus le rendu des tuiles                        |
| Fallback navigateur pour le chrome                  | Vite + Chrome, 9 scénarios     | **supprimé**                                                             | **supprimé**                                          |
| E2E natif WebView2 / WKWebView                      | WebdriverIO + tauri-driver     | à inventer (pas de DOM)                                                  | à inventer                                            |
| Accessibilité chrome                                | DOM, rôles, Axe, `data-testid` | AccessKit / gpui-base, **non prouvé ici**                                | idem                                                  |
| Worker média séparé                                 | inchangé                       | inchangé                                                                 | tentation de décoder dans le process UI — à interdire |
| Qualité locale (oxlint, oxfmt, React Doctor)        | gates existants                | à remplacer par rustfmt/clippy + harness GPUI                            | idem                                                  |

Le point dur n’est pas « est-ce que GPUI peut faire une sidebar ». Oui. Le point dur est la **scène**.

## 5. Composition GPU : on change de problème, on n’en sort pas

Le risque Tauri documenté dans `roadmap.md` est le z-order WebView / surface native. Windows l’a
tranché par un HWND enfant au-dessus du WebView, dimensionné par le viewport.

B recrée le même genre de problème :

- GPUI possède déjà une surface GPU et une boucle de frame ;
- `renderer-wgpu` en possède une autre, avec atlas, budget d’upload et overlay crop ;
- les composer exige soit un child HWND/NSView dans la fenêtre GPUI, soit un partage de device/queue,
  soit une texture importée chaque frame.

Un child surface dans GPUI n’est pas plus simple qu’un child surface sous Tauri. Un partage de device
couple deux stacks qui n’ont pas les mêmes contraintes de present, de DPI et de device loss. Une
texture par frame viole l’esprit d’ADR 0002 autant qu’un IPC caméra.

C évite la composition en faisant dessiner la grille par GPUI. C’est exactement la réécriture
renderer qu’ADR 0001 refuse : picking, LOD, atlas 160/640, crop overlay et budgets devraient
être réimplémentés au-dessus d’un framework qui n’existe pas pour ça.

Slint et egui, déjà nommés comme repli, sont de meilleurs _shells_ de secours : ils n’essayent pas
d’être le renderer de la bibliothèque.

## 6. Ce que GPUI gagnerait vraiment — et le prix

Gains plausibles, s’ils étaient mesurés :

- un process de moins côté WebView (pas de WebView2/WKWebView) ;
- popovers et menus dans le même arbre que le chrome, sans z-order DOM/GPU ;
- démarrage potentiellement plus court (Zed vise ça ; ce n’est pas notre mesure) ;
- UI 100 % Rust, un seul langage sur le chrome.

Coûts certains, avant toute ligne de produit :

- réécrire sidebar, toolbar, inspecteur, palette, rename UI, thèmes, focus et empty states ;
- perdre le fallback navigateur qui isole aujourd’hui le chrome du viewport ;
- remplacer Playwright/Chrome et WebdriverIO/WebView par un driver d’accessibilité GPUI inexistant
  dans ce dépôt ;
- accepter une dépendance `git` pré-1.0 liée à Zed (ADR 0005 : le packaging est un risque de phase
  zéro) ;
- reconstruire Quiet Gallery sans StyleX ; le jaune pastel et l’absence de cartes au repos ne sont
  pas des tokens GPUI Component ;
- revalider Narrator et VoiceOver : Zed Windows a longtemps eu une accessibilité pratique nulle hors
  dialogs système ; AccessKit dans GPUI est un chantier, pas une porte déjà franchie ici ;
- V14, V22 accessibilité capture, et tous les `data-testid` deviennent des contrats morts.

Effort : **E5**, pas E2. Ce n’est pas un changement de crate UI. C’est un second produit chrome.

## 7. Décisions

1. **Conserver l’assemblage A** jusqu’à la porte Viewer 0.1 / Renommage 0.1. La composition Windows
   est corrigée ; le chemin critique est V21K, R07–R12 et B15, pas le toolkit chrome.
2. **Ne pas ajouter GPUI, gpui-component ni gpui-unofficial** au workspace. Une crate git pré-1.0
   n’entre pas « pour voir ».
3. **Ne pas promouvoir GPUI au rang de fallback Tauri.** Le fallback écrit reste Slint ou egui,
   shell seulement, crates Rust inchangées.
4. **Interdire l’assemblage C** tant qu’ADR 0001 n’est pas explicitement révisé. Dessiner 10 000
   images dans un `VirtualList` GPUI n’est pas le viewport.
5. **Réouvrir B seulement** derrière les trois conditions de la section 1, avec un spike isolé hors
   `apps/desktop`, sans toucher au catalogue ni au worker.
6. **Conversion comparative après la 0.1, pas pendant.** Une fois Viewer/Renommage/Capture internes
   tenus sur WebView, une conversion GPUI _jetable_ (laboratoire ou branche, même contrats
   sémantiques) peut servir à comparer démarrage, RAM, z-order et densité — ce n’est pas une
   bascule produit et ça ne justifie aucun travail GPUI avant ces portes.

## 8. Questions ouvertes — volontairement non tranchées ici

- Licence produit (B12) et identifiant de bundle (B13) : hors sujet GPUI.
- Après Viewer 0.1 / Renommage 0.1, une conversion comparative (lab ou branche jetable) est
  probable : même catalogue, même worker, chrome GPUI en parallèle de WebView. Elle mesure, elle
  ne remplace pas A tant que les trois conditions de la section 1 ne sont pas vraies.
- Linux n’est pas une cible de la première livraison ; l’argument « GPUI est déjà 3 OS » ne pèse pas.

## 9. Suite d’exécution

Aucun PR d’implémentation. Ce document ferme l’inventaire. Le chemin critique ne change pas.

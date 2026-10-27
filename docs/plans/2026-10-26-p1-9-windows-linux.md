# P1.9 : sessions Windows 11 et Linux Wayland

Date : 26 octobre 2026. Branche `claude/phase1-plan`. Ce document complète le
[plan de phase 1](2026-10-24-phase-1-fondations.md) (lot P1.9, critère de sortie 5) et la
[liste des vérifications manuelles](2026-10-24-phase-0-verifications-manuelles.md) (W1 à W6, L1 à L7).

**Reporté le 26 octobre 2026** : la phase 1 se concentre d'abord sur macOS (voir le plan de phase 1, « Recentrage sur macOS »). Cette procédure reste valable pour la reprise.

Le lot se fait en deux temps. La préparation, faite depuis le Mac, est décrite dans la section 1. Ensuite, une
session par machine (sections 3 et 4) : chacune lance une commande automatique, puis fait les vérifications à
l'écran.

## 1. Ce qui est fait depuis le Mac

- **Contrôle croisé de l'app complète** : `scripts/v2-cross-clippy.sh linux` et `scripts/v2-cross-clippy.sh windows`
  passent Clippy strict sur les quatre membres v2, pour `x86_64-unknown-linux-gnu` et `x86_64-pc-windows-gnu`.
  - Le compilateur C, pkg-config et windres y sont des stubs : la vérification porte sur les types, rien n'est lié.
    Le build et les tests sur la vraie machine restent indispensables.
  - Ce contrôle a trouvé un import inutilisé hors macOS, venu de P1.8. Il aurait fait échouer Clippy sur les deux
    autres OS. Il est corrigé.
- **Profil `v2` sur les trois OS** : `npm run quality:v2` pilote maintenant l'app sous Windows et Linux aussi : autotest
  de la couche, build produit, benchmark. Seul l'instantané `NSAccessibility` reste propre à macOS.
- **Seuils par plateforme** (`scripts/v2-gates.py`). Ce qu'une plateforme ne peut pas mesurer est publié dans le
  rapport, ou laissé aux vérifications manuelles. Ce n'est jamais compté comme réussi par défaut.

  | Contrôle bloquant                         | macOS  | Windows | Wayland | X11 |
  | ----------------------------------------- | ------ | ------- | ------- | --- |
  | Fenêtre visible                           | et clé | oui     | oui     | oui |
  | Couche native créée                       | oui    | oui     | oui     | —   |
  | Couche refusée pour cause de session X11  | —      | —       | —       | oui |
  | Redimensionnement : ≥ 200 frames, 0 écart | oui    | oui     | —       | —   |
  | Redimensionnement : ≥ 99 % en transaction | oui    | publié  | —       | —   |
  | 0 événement reçu par la couche            | oui    | oui     | oui     | —   |
  | Hit-test 20 × 20 : GPUI 400               | oui    | oui     | —       | —   |
  | Relecture plus fine que 8 bits            | oui    | si f16  | si f16  | —   |
  | ≥ 120 présentations asynchrones en 3 s    | oui    | oui     | oui     | —   |
  - Windows : `DirectComposition` ne partage aucune transaction avec le device de GPUI. L'atomicité du
    redimensionnement y est donc publiée, et W2 la vérifie à l'œil.
  - Windows : les messages sont postés à la fenêtre de GPUI. Elle doit être visible, pas forcément au premier plan.
  - Wayland : aucune API client ne redimensionne la fenêtre, ne fait de hit-test ni n'injecte d'entrée. Le pilote
    automatique est donc vide, et L2 et L3 restent manuels.
  - Relecture : sur une surface SDR (W6, L6), la vérification de profondeur est publiée, pas bloquante. Ces écarts
    HDR peuvent rester ouverts en phase 1.
  - Les budgets de démarrage, de mémoire et de taille viennent du spike macOS. Ils restent bloquants sur macOS
    seulement. Sous Windows et Linux, ils sont calculés et publiés, et deux contrôles bloquent partout :
    - chaque lancement atteint sa première frame ;
    - chaque échantillon de mémoire est lu.
  - Mesure de mémoire comparée au budget :
    - macOS : empreinte physique ;
    - Windows : mémoire privée engagée (`PrivateUsage`) ;
    - Linux : mémoire résidente privée (USS, `smaps_rollup`).

- **L'autotest donne l'état de la fenêtre partout.** Sous macOS et Windows, le système de fenêtres le fournit ; sous
  Wayland et X11, c'est GPUI. Le rapport décrit la machine sans nom d'hôte : OS, noyau, processeur, serveur
  d'affichage, bureau.
- **Repli sans couche** : sous X11, ou si la couche est refusée, la zone du viewport peint le fond de la fenêtre.
  Avant, elle restait transparente et pouvait laisser voir le bureau.
  - Le viewport s'annonce alors « Viewport : couche HDR indisponible ». La raison est dans la barre d'état.
  - Le test sans fenêtre `a_refused_layer_leaves_an_opaque_viewport_that_says_so` couvre ce cas.
- **Non vérifiable d'ici** : le build réel, le lancement, les tests et toute mesure sous Windows et Linux.

## 2. Récupérer la branche sur chaque machine

La branche n'est pas poussée. Deux possibilités, à choisir :

- **Paquet git, sans pousser.** Sur le Mac, à la racine du worktree :

  ```bash
  git bundle create ~/phase1-plan.bundle origin/main..claude/phase1-plan
  ```

  Copier `~/phase1-plan.bundle` sur la machine, par clé USB ou partage local. Puis, sur cette machine :

  ```bash
  git clone https://github.com/JLG-WOCFR-DEV/Infinite-viewer.git infinite-viewer
  ```

  ```bash
  cd infinite-viewer && git fetch ../phase1-plan.bundle claude/phase1-plan:claude/phase1-plan && git switch claude/phase1-plan
  ```

  Adapter `../phase1-plan.bundle` à l'endroit où le paquet a été copié.

- **Pousser la branche** sur GitHub, puis `git switch claude/phase1-plan` après le clonage. C'est ta décision : rien
  n'est poussé sans ton accord.

## 3. Windows 11

**Matériel :** un PC Windows 11 23H2 ou plus récent, avec un GPU DirectX 12. Idéalement, un écran HDR pour W6 ; sinon,
W6 reste ouvert. Une VM convient pour W1 et W3, si son GPU virtuel expose DirectX 12.

**Installation, une fois :**

1. Visual Studio 2022 Build Tools, charge de travail « Développement Desktop en C++ » : MSVC v143 et le SDK Windows 11.
   Ils fournissent `link.exe` et `rc.exe`, que GPUI demande pour embarquer son manifeste.
2. Rust par rustup, hôte `x86_64-pc-windows-msvc`. La version 1.96.0 s'installe seule depuis `rust-toolchain.toml`.
3. Git, Node.js 22 et Python 3.11 ou plus récent, dans le `PATH` (`python --version` doit répondre).
4. Nextest, depuis le dossier du dépôt :

   ```bash
   cargo install cargo-nextest --locked
   ```

**Session automatique.** Dans PowerShell, depuis la racine du dépôt, session ouverte et écran allumé. Le premier build
prend de 15 à 30 minutes ; ensuite, l'app s'ouvre plusieurs fois pendant quelques minutes. Ne pas toucher la souris
pendant ce temps.

```bash
npm run quality:v2
```

Le profil enchaîne :

- l'auto-test des scripts ;
- rustfmt, Clippy et Nextest ;
- le build `autotest` puis l'autotest de la couche ;
- le build produit, puis le benchmark.

En cas d'échec, noter l'étape et la sortie. Avec `-- --keep-going`, les étapes indépendantes continuent malgré tout.

**Vérifications à l'écran.** Lancer l'app de l'autotest, sans catalogue :

```bash
$env:INFINITE_VIEWER_PREVIEW_CATALOG = "$env:TEMP\no-catalogue.sqlite3"; .\target\release\infinite-viewer-gpui.exe --theme dark
```

- Cliquer d'abord dans la mire : les touches `s`, `a`, `p`, `r` et `d` n'agissent que si le viewport a le focus.
- Les raccourcis utilisent Ctrl : Ctrl+K ouvre la palette, `?` l'aide, Ctrl+Q quitte.
- `d` écrit `manual.json` dans `target\viewport-surface-autotest`.
- Le journal est dans `%APPDATA%\fr.jlgwocfr.infinite-viewer.preview\logs`, sans chemin personnel.

| #   | Requis | À faire                                                                                                                                       |
| --- | ------ | --------------------------------------------------------------------------------------------------------------------------------------------- |
| W1  | oui    | La mire est visible sous le chrome. Si le viewport est noir ou laisse voir le bureau, copier la ligne d'état et le journal                    |
| W3  | oui    | Souris, molette, pincement du pavé tactile, stylet et clavier arrivent à GPUI (compteur « entrée GPUI » de la barre d'état), jamais à la mire |
| W2  | non    | Redimensionner par le bord, puis Win+flèche. Si possible, enregistrer à 60 i/s (Xbox Game Bar) et noter toute couture d'une frame             |
| W4  | non    | `p` : le popover s'affiche au-dessus de la mire, sans rectangle noir                                                                          |
| W5  | non    | Écran à 100 % puis 150 % : la mire reste nette                                                                                                |
| W6  | non    | HDR activé : la rampe au-dessus de 1,0 est plus lumineuse que le blanc de l'interface                                                         |

## 4. Linux Wayland, puis X11

**Matériel :** GNOME 48 ou plus récent, ou KDE Plasma 6, sur Wayland, avec un pilote Vulkan : Mesa récent, ou NVIDIA
550 ou plus récent. Par exemple Fedora 42 ou plus récent (Workstation ou KDE), Ubuntu 25.04 ou plus récent, ou Arch.

**Paquets de build, une fois** (une commande selon la distribution) :

```bash
sudo dnf install gcc gcc-c++ pkgconf-pkg-config fontconfig-devel freetype-devel libxkbcommon-devel libxkbcommon-x11-devel wayland-devel vulkan-loader mesa-vulkan-drivers vulkan-tools python3 git nodejs
```

```bash
sudo apt install build-essential pkg-config libfontconfig-dev libfreetype-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan1 mesa-vulkan-drivers vulkan-tools python3 git nodejs npm
```

```bash
sudo pacman -S --needed base-devel pkgconf fontconfig freetype2 libxkbcommon libxkbcommon-x11 wayland vulkan-icd-loader vulkan-tools python git nodejs npm
```

- Sous Arch, ajouter le pilote Vulkan du GPU : `vulkan-radeon`, `vulkan-intel` ou `nvidia-utils`.
- Si la distribution fournit un Node antérieur à 22, installer Node 22 par `fnm` ou `nvm`.
- `vulkaninfo --summary` doit lister le GPU.

Ensuite, installer Rust par rustup ; la version 1.96.0 s'installe seule. Puis :

```bash
cargo install cargo-nextest --locked
```

**Session automatique sous Wayland**, depuis la racine du dépôt, session ouverte. Mêmes durées et même consigne que
sous Windows.

```bash
npm run quality:v2
```

**Passe X11.** L'app choisit X11 quand `WAYLAND_DISPLAY` est absent. Dans la même session Wayland, XWayland suffit :

```bash
env -u WAYLAND_DISPLAY python3 scripts/v2-gates.py autotest
```

Ce gate vérifie trois choses : la fenêtre s'ouvre, la couche est refusée, et le rapport donne la raison « X11
session ». Si une vraie session X11 existe (Plasma 6 en propose une), refaire L7 dedans et noter laquelle a servi.

**Vérifications à l'écran.** Lancer l'app de l'autotest :

```bash
INFINITE_VIEWER_PREVIEW_CATALOG=/tmp/no-catalogue.sqlite3 target/release/infinite-viewer-gpui --theme dark
```

- Pour L7 : `env -u WAYLAND_DISPLAY INFINITE_VIEWER_PREVIEW_CATALOG=/tmp/no-catalogue.sqlite3 target/release/infinite-viewer-gpui --theme dark`.
- Mêmes touches que sous Windows.
- Le journal est dans `~/.local/share/fr.jlgwocfr.infinite-viewer.preview/logs`.

| #   | Requis | À faire                                                                                                                                        |
| --- | ------ | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| L1  | oui    | La mire est sous le chrome. Si elle passe **par-dessus**, le compositeur ignore `place_below` : noter le compositeur et sa version             |
| L3  | oui    | Pointeur, défilement, pincement et clavier vont à GPUI (barre d'état). Un clic dans la mire n'active rien d'autre                              |
| L7  | oui    | Sous X11, l'app démarre et montre le chrome. Le viewport est opaque, avec « Couche HDR indisponible ». La barre d'état indique « X11 session » |
| L2  | non    | Redimensionnement interactif : aucune couture n'est attendue (mode sync)                                                                       |
| L4  | non    | `p` : le popover s'affiche au-dessus de la mire                                                                                                |
| L5  | non    | Échelle fractionnaire de 125 % et 150 %, puis changement d'écran : la mire reste nette                                                         |
| L6  | non    | Format et espace couleur négociés (barre d'état) : noter le résultat, et les versions du compositeur et du pilote s'il reste en sRGB           |

## 5. Ce qu'il faut me rapporter

Pour chaque machine :

- la sortie de `npm run quality:v2`, ou au moins la liste des étapes et la première erreur ;
- le dossier `artifacts/v2/local-gates/` entier. Il contient :
  - les rapports des gates par plateforme : `autotest-gate-windows.json`, `autotest-gate-wayland.json`,
    `autotest-gate-x11.json` ;
  - les rapports bruts (`autotest-<plateforme>/`) ;
  - le benchmark (`startup-memory-size-<plateforme>.json`).

  Ces fichiers ne contiennent ni chemin local, ni nom d'utilisateur, ni nom d'hôte ;

- le résultat de chaque vérification requise (W1, W3 ; L1, L3, L7) : OK, KO ou note, avec la date ;
- une fois par machine : le modèle de machine et d'écran, l'OS, le compositeur ou le pilote, et le SHA (`git rev-parse HEAD`).

Je range les preuves sous `artifacts/v2/phase1-p1.9/<os>/`. Je reporte les résultats dans le plan de phase 1, puis
je corrige ce qui casse, au niveau de la crate concernée (point 3 du lot).

## 6. Décision attendue

**D9, budgets par OS.** Les budgets actuels ne valent que pour macOS. Proposition : après les premiers rapports bruts
de Windows et de Linux, fixer pour chacun un budget de première frame, de mémoire et de taille, avec une marge
d'environ 25 % sur la mesure. Jusque-là, ils sont publiés sans bloquer.

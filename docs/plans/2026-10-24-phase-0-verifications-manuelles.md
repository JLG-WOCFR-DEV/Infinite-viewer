# Phase 0 : vérifications manuelles restantes

Date : 24 octobre 2026. Ce document complète le [plan de phase 1](2026-10-24-phase-1-fondations.md).

Les trois spikes ont mesuré tout ce qu'un agent peut mesurer sur un Mac M4 avec un écran SDR et sans permission
d'enregistrement d'écran. Les vérifications ci-dessous demandent un humain, du matériel ou une autorisation. Elles
reprennent, dans l'ordre de priorité, les protocoles détaillés des spikes :

- `spikes/hdr-surface/REPORT.md`, section « Manual test protocol » (branche
  `refs/heads/claude/spike-hdr-surface-80b845`) ;
- `spikes/gpui-chrome/MANUAL-TEST-PROTOCOL.md` (branche `refs/heads/claude/spike-gpui-chrome-2c2096`) ;
- `spikes/hdr-fidelity/REPORT.md`, section « Proven vs untested » (branche
  `refs/heads/claude/spike-hdr-fidelity-4f74ad`).

## Comment consigner

Pour chaque étape, noter dans la colonne « Résultat » : **OK**, **KO** ou **note**, avec la date. Indiquer une
fois par session :

- le modèle de machine et d'écran ;
- la version de l'OS ;
- la version du lecteur d'écran ou de la méthode de saisie ;
- le SHA du spike.

Les enregistrements d'écran et les JSON vont sous `artifacts/phase0/manual-<date>/`. Ce dossier n'est pas
versionné et ne doit contenir aucune photo personnelle ni aucun chemin de bibliothèque.

## Construire les spikes

Depuis la racine du dépôt, une fois par machine :

```bash
job_id="$(portly temp 'cargo build --release' --path .claude/worktrees/spike-hdr-surface-80b845/spikes/hdr-surface --timeout 30m)"; portly wait "$job_id"
```

```bash
job_id="$(portly temp 'cargo build --release' --path .claude/worktrees/spike-gpui-chrome-2c2096/spikes/gpui-chrome --timeout 30m)"; portly wait "$job_id"
```

Lancer ensuite le binaire à la main :

- surface : `target/release/hdr-surface-spike` ;
- chrome : `target/release/gpui-chrome-spike`.

Touches du spike surface :

| Touche | Action                                          |
| ------ | ----------------------------------------------- |
| `s`    | barre latérale                                  |
| `a`    | animation                                       |
| `p`    | popup                                           |
| `r`    | relecture                                       |
| `d`    | export JSON dans `target/spike-out/manual.json` |
| `Esc`  | quitter                                         |

Sous Windows et Linux, il faut d'abord copier les deux dossiers de spike sur la machine, ou y récupérer les
branches. Elles ne sont pas poussées : passer par `git bundle`, ou décider de les pousser.

### Depuis le lot P1.4 : l'app v2 de préférence

Les priorités 1, 2, 4 et 5 portent sur la couche viewport. Depuis `c218b34` (branche `claude/phase1-plan`), elle
est portée dans l'app v2, avec la même mire et les mêmes touches (`d` écrit le JSON).

Mieux vaut faire ces vérifications sur l'app v2 : c'est la couche du produit qu'on valide, `Root` de gpui-kit
compris. Depuis le worktree `.claude/worktrees/phase1-plan` :

```bash
job_id="$(portly temp 'cargo build --release -p infinite-viewer-gpui --features autotest' --path .claude/worktrees/phase1-plan --timeout 30m)"; portly wait "$job_id"
```

Lancer ensuite `target/release/infinite-viewer-gpui`. Pour enregistrer le JSON à un autre endroit, définir
`VIEWPORT_SURFACE_OUT=<dossier>`.

Depuis le lot P1.6, l'app a son vrai chrome `ui-kit`. Ce qui change pour ces vérifications :

- les touches `s`, `a`, `p`, `r` et `d` agissent quand le viewport a le focus : cliquer d'abord dans la mire. Dans
  le champ « Filtrer les sources », elles s'écrivent comme du texte ;
- les mêmes commandes sont dans la barre d'outils (Animation, Popover, Relecture), dans le menu Présentation et
  dans la palette (⌘K) ;
- `Esc` ferme le popover et ne quitte plus : on quitte avec ⌘Q ;
- l'app lit le catalogue de la V1 **en lecture seule** et affiche le nombre de photos, de sources et le nom des
  dossiers récents. Pour ne pas lire le vrai catalogue, définir `INFINITE_VIEWER_PREVIEW_CATALOG=<fichier>`. Son
  journal est sous `~/Library/Application Support/fr.jlgwocfr.infinite-viewer.preview/logs`.

La priorité 3 (accessibilité) peut se faire sur l'app v2 pour le chrome, la palette, l'aide (`?`) et la table des
sources. Les dialogues de renommage et de corbeille (A7, A9) n'existent encore que dans le spike chrome.

## Priorité 1 : ce qui peut changer l'architecture

Matériel : MacBook Pro XDR, ou Mac avec un écran externe HDR. Spike surface.

| #      | Vérification                | Attendu                                                                                                                                                                                                                                                                                                                                                                                | Résultat |
| ------ | --------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- |
| **M7** | HDR à l'écran               | À droite du repère noir 1.0, la rampe est nettement plus lumineuse que le « UI white » de la barre d'outils. Les pastilles 2 à 16 montent jusqu'au repère rouge (la marge), puis saturent. Les moitiés P3 diffèrent sur une dalle P3, et les moitiés Rec.2020 encore plus. La moitié f16 de la rampe de banding est plus lisse que la moitié 8 bits (vérifier au zoom d'accessibilité) |          |
| M1     | Superposition               | La mire est visible sous un chrome opaque, et les libellés GPUI restent lisibles par-dessus. Le liseré magenta de 2 px touche les bords de la barre latérale et de la barre d'outils. Enregistrer 10 s avec QuickTime à 60 i/s en appuyant sur `a` : la barre qui balaie ne disparaît jamais et le chrome ne clignote jamais                                                           |          |
| M2     | Redimensionnement en direct | Tirer vivement le coin pendant 5 s, puis appuyer sur `d`. Dans la phase `interactive` du JSON : `live_resize_frames > 0`, `geometry_change_with_host_transaction == geometry_change_frames`, `size_mismatch_frames == 0`. Sur l'enregistrement, image par image : aucun jour ni chevauchement entre le liseré et le chrome                                                             |          |
| M3     | Mise en page seule          | Appuyer sur `s` plusieurs fois en enregistrant, et regarder le liseré près de la barre latérale. Une couture d'une frame visible décide le patch GPUI (D5)                                                                                                                                                                                                                             |          |

Si M7 échoue, s'arrêter là et le signaler : la suite de P1.4 change.

## Priorité 2 : macOS, compléter le tableau du spike 1

| #     | Vérification   | Attendu                                                                                                                                                                                                                                             | Résultat |
| ----- | -------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- |
| M4    | Entrée         | Pincement, défilement à deux doigts, rotation, clic, clic droit sur le viewport et saisie au clavier : les compteurs GPUI de la barre d'état montent. « HDR layer received » reste à **0**                                                          |          |
| M5    | Popup          | `p` : coins arrondis, sans rectangle noir derrière. Son « UI white » est identique à celui de la barre d'outils. La rampe garde sa luminosité autour du popup                                                                                       |          |
| M6    | DPI et écrans  | Déplacer la fenêtre entre un écran Retina et un écran 1×, puis entre SDR et HDR : la mire reste nette, et la marge affichée se met à jour en moins de 0,5 s environ. Avec Night Shift et la luminosité auto, la marge suit et le repère rouge bouge |          |
| M-SDR | Écran SDR seul | Relancer M1, M5 et M6 sur un écran SDR : la marge affiche 1.0 et rien ne dépasse le blanc de l'interface                                                                                                                                            |          |

## Priorité 3 : accessibilité et saisie (spike chrome)

Échecs déjà connus, à confirmer : A3 (Tab bloqué dans la table), A5 (lignes sans nom, ni conteneur ni état de
sélection), A8 (liste déroulante sans libellé), et les textes simples non lus. Le lot P1.5 les corrige.

| #   | Vérification                                                          | Attendu                                                                                                                  | macOS VoiceOver | Windows Narrator | Linux Orca |
| --- | --------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ | --------------- | ---------------- | ---------- |
| A1  | Lancement, puis lecteur d'écran                                       | Le titre de la fenêtre est annoncé                                                                                       |                 |                  |            |
| A2  | Rotor des repères                                                     | « Sources » (navigation), « Inspecteur » (complémentaire), barre d'outils, barre d'état                                  |                 |                  |            |
| A3  | Tab ×8 depuis le lancement                                            | Atteint le champ « Nom » de l'inspecteur                                                                                 |                 |                  |            |
| A4  | Arbre des sources, flèches                                            | « Bibliothèque, ligne 1 sur 12, développé, niveau 1 » ; Gauche replie, et c'est annoncé                                  |                 |                  |            |
| A5  | Table, Bas ×3                                                         | Contenu de la ligne et « sélectionné » annoncés ; nombre de lignes annoncé une fois                                      |                 |                  |            |
| A6  | Palette ⌘K / Ctrl+K, taper « bascthm »                                | Dialogue annoncé, premier résultat lu, Entrée l'exécute, le focus revient à son point de départ                          |                 |                  |            |
| A7  | Menu contextuel sur une ligne                                         | Menu de 4 éléments annoncé ; Échap rend le focus à la ligne                                                              |                 |                  |            |
| A8  | Inspecteur : interrupteurs, curseurs, liste « Profil colorimétrique » | État, valeur et libellé annoncés                                                                                         |                 |                  |            |
| A9  | Dialogue de renommage ⌘R                                              | Modal annoncé avec sa valeur ; Échap annule et rend le focus à la table                                                  |                 |                  |            |
| A10 | Bascule de thème ⇧⌘L                                                  | Aucune annonce parasite ; le focus ne bouge pas                                                                          |                 |                  |            |
| A11 | Activer un bouton par le lecteur                                      | L'action est déclenchée                                                                                                  |                 |                  |            |
| B1  | Clavier US, Option+E puis E                                           | `é`, avec `´` marqué d'abord                                                                                             |                 |                  |            |
| B2  | Clavier AZERTY, `^` puis `e`                                          | `ê`                                                                                                                      |                 |                  |            |
| B3  | Japonais romaji : `nihon`, Espace, Entrée                             | Kana soulignés en place, fenêtre de candidats au caret, `日本` validé                                                    |                 |                  |            |
| B4  | B3 dans la palette et le dialogue de renommage                        | Entrée pendant la composition n'exécute rien et ne valide pas le dialogue                                                |                 |                  |            |
| B5  | IME Microsoft (Windows), IBus/Fcitx5 + Mozc (Wayland et X11)          | Comme B3, et fenêtre de candidats bien placée à 100 % et 200 %                                                           | —               |                  |            |
| B6  | Sélecteur d'emoji (⌃⌘Espace / Win+.)                                  | L'emoji est inséré                                                                                                       |                 |                  |            |
| C1  | Barre de menus macOS                                                  | Infinite Viewer, Fichier, Présentation, Aller, Aide : les éléments exécutent leur action et les raccourcis sont affichés |                 | —                | —          |
| C2  | Barre de menus Windows et Linux                                       | Pas de barre native avec `cx.set_menus`. Noter si `AppMenuBar` est joignable par F10/Alt                                 | —               |                  |            |
| C3  | Thème de l'app opposé à celui du système                              | Le contenu suit l'app ; la barre de titre macOS suit le système (connu, cosmétique)                                      |                 |                  |            |
| C4  | Wayland et X11 ; Windows avec iGPU Intel ou en VM                     | La fenêtre s'ouvre, le texte est net, le redimensionnement est fluide                                                    | —               |                  |            |

Sur macOS, sans humain, `target/release/gpui-chrome-spike --dump-ax ax.json` produit l'arbre lu par VoiceOver.
Joindre le fichier avant et après chaque passe.

## Priorité 4 : Windows 11 (spike surface)

Matériel : PC Windows 11 avec un écran HDR. Faire un passage avec « Utiliser le HDR » activé et un autre désactivé.
Build sur un hôte MSVC, ou MinGW avec `windres` dans le `PATH`.

| #   | Vérification                                                | Attendu                                                                                                                                                          | HDR activé | HDR désactivé |
| --- | ----------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------- | ------------- |
| W1  | Mire sous le chrome                                         | Visible. Si le viewport est noir ou laisse voir le bureau, lire stderr (`CreateTargetForHwnd` non-topmost). Noter si le fond « accent » de GPUI recouvre la mire |            |               |
| W2  | Redimensionnement par le bord, puis ancrage Win+flèche      | Capture à 60 i/s (la Xbox Game Bar enregistre le HDR), image par image. Une couture d'une frame justifie le patch du device DComp partagé (1 à 2 j)              |            |               |
| W3  | Souris, molette, pincement au pavé tactile, stylet, clavier | Tout arrive à GPUI (barre d'état). La mire ne prend jamais le focus ni le curseur                                                                                |            |               |
| W4  | Popup (`p`)                                                 | Au-dessus de la mire, sans rectangle noir                                                                                                                        |            |               |
| W5  | Écrans à 100 % et 150 %                                     | La mire reste nette et la marge se met à jour (`max_nits / sdr_white_nits`)                                                                                      |            |               |
| W6  | HDR activé                                                  | La rampe au-dessus de 1.0 est plus lumineuse que le blanc de l'interface. Le curseur « Luminosité du contenu SDR » déplace le repère 1.0, pas le pic             |            | —             |

## Priorité 5 : Linux (spike surface)

Matériel : GNOME 48+ ou KDE Plasma 6 avec HDR activé, Mesa ou NVIDIA récents, paquets de développement Wayland.
Faire aussi une session X11.

| #   | Vérification                                             | Attendu                                                                                                                                                                        | Résultat |
| --- | -------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------- |
| L1  | Mire sous le chrome                                      | Si elle s'affiche **par-dessus** le chrome, le compositeur ignore `place_below(parent)` : noter le compositeur et sa version                                                   |          |
| L2  | Redimensionnement interactif                             | Pas de couture attendue (mode sync). Enregistrer avec l'outil du compositeur                                                                                                   |          |
| L3  | Pointeur, défilement, pincement, clavier                 | Tout va à GPUI. Un clic sur le viewport n'active rien d'autre                                                                                                                  |          |
| L4  | Popup                                                    | Au-dessus de la mire                                                                                                                                                           |          |
| L5  | Échelle fractionnaire 125 % et 150 %, changement d'écran | La mire reste nette (viewporter)                                                                                                                                               |          |
| L6  | Espace couleur négocié (stderr ou relecture)             | Avec un espace HDR, la rampe dépasse le blanc de l'interface. Avec `Srgb`, noter les versions du compositeur et du pilote                                                      |          |
| L7  | Session X11                                              | L'app démarre, montre le chrome et indique « HDR layer failed: X11 session … SDR fallback ». App v2 : viewport opaque « Couche HDR indisponible », raison dans la barre d'état |          |

## Section R : fichiers réels (spike fidélité, puis phase 2)

**Rien n'est lu ni téléchargé sans ton accord explicite, fichier par fichier ou source par source.** Le spike n'a
testé que des fichiers synthétiques. Il faut un petit corpus de conformance, conservé hors du dépôt. Seules les
mesures, sans pixels ni chemins, vont dans `artifacts/`.

| #   | Fichier                                                                       | Source possible                                                             | Ce qu'on vérifie                                                              | Accord |
| --- | ----------------------------------------------------------------------------- | --------------------------------------------------------------------------- | ----------------------------------------------------------------------------- | ------ |
| R1  | HEIC d'iPhone avec gain map (iPhone 12 ou plus récent, photo en plein soleil) | Tes photos : 2 ou 3 fichiers que tu choisis et copies dans un dossier dédié | Gain map ISO ou Apple ancienne, écart avec ImageIO                            |        |
| R2  | JPEG Ultra HDR                                                                | Un téléphone Android récent, ou le jeu de test de libultrahdr               | Lecture de l'image secondaire par MPF, gain map multicanal                    |        |
| R3  | AVIF HDR (PQ et HLG, 10 et 12 bits, 4:2:0), dont un fichier de 24 MP ou plus  | Données de test de libavif, ou un export depuis Lightroom ou Photoshop      | Robustesse `avif-rust`, suréchantillonnage de la chrominance, gain map `tmap` |        |
| R4  | JPEG XL HDR et grand format                                                   | Dépôt de conformance libjxl                                                 | Robustesse `jxl-oxide` à 24 MP, PQ/HLG, intensity target                      |        |
| R5  | JPEG 2000 16 bits                                                             | Données de test d'OpenJPEG                                                  | Chemin `components()` de hayro                                                |        |
| R6  | TIFF 16 bits et EXR avec `chromaticities`                                     | Exports de ton logiciel de développement                                    | Limites mémoire à 100 MP, primaires EXR                                       |        |

Pour R1, le plus simple est de copier toi-même deux ou trois photos dans un dossier hors de ta bibliothèque, puis
de m'en donner le chemin. Je n'ouvre que ce dossier.

## Si une session de vérification est possible avec moi

Les agents ne peuvent ni appuyer sur des touches ni enregistrer l'écran à ta place sans permission. Deux options
réduisent la part manuelle :

- donner la permission d'enregistrement d'écran au terminal : M1, M2 et M3 peuvent alors être capturés et
  analysés image par image automatiquement ;
- faire les passes VoiceOver toi-même, puis me transmettre les JSON `--dump-ax` d'avant et d'après : je fais la
  comparaison.

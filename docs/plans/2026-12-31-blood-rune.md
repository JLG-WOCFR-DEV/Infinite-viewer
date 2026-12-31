# Blood et Rune : première tranche et suite possible

État au 31 décembre 2026, branche `claude/blood-rune`, partie de `claude/phase1-plan` (`1711fb7`). L'app GPUI n'est pas
modifiée.

## Ce que sont les deux outils

- **Rune** est une bibliothèque d'interface pour **Rust**, avec son propre rendu Metal. Elle n'est pas écrite pour
  Blood. Elle est en pré-version : on fige une révision de sa branche `dev`.
- **Blood** est un langage natif, en version 0.0.28. Son dépôt annonce une pré-alpha, sans compatibilité avant la 1.0, et
  un vérificateur de possession qui accepte encore certains programmes dangereux. Windows y est expérimental.
- Le seul pont Blood → Rune trouvé (BloodRune) ne vise que Linux.

L'app se découpe donc ainsi : l'interface en Rune (Rust), la logique en Blood, compilée en bibliothèque statique et
appelée par une interface C.

## Ce qui existe

| Partie        | Où                       | Rôle                                                                            |
| ------------- | ------------------------ | ------------------------------------------------------------------------------- |
| Logique Blood | `blood/session/`         | ordre naturel des noms, déplacements dans le dossier, photos à décoder d'avance |
| App Rune      | `apps/viewer-rune/`      | fenêtre, barre, clavier, ouverture, état, zone photo HDR                        |
| Installation  | `scripts/setup-blood.sh` | Blood 0.0.28, somme SHA-256 vérifiée, dans `.cache/blood`                       |

La zone photo reste la surface wgpu existante (`Rgba16Float`, linéaire étendu), posée dans une vue native que Rune
déplace avec son interface. Le décodage reste dans le processus séparé.

Les tests comparent la version Blood et la version Rust d'origine : 200 000 paires de noms, 400 parcours de dossier et
toutes les fenêtres d'avance de 1 à 9 photos. Deux erreurs volontaires dans le source Blood les font échouer.

Pas encore porté : la grille, le catalogue, les réglages, la comparaison, le recadrage, le mode clair vérifié à l'image, le
parcours en boucle et la session sur une liste.

## Poids de l'app

Profil de production `release-v2-fat`, binaire sans symboles :

| App                                           |     Octets |
| --------------------------------------------- | ---------: |
| GPUI, complète                                | 24 238 880 |
| Rune, cette tranche, options par défaut       | 36 696 360 |
| Rune, cette tranche, options utiles seulement | 27 303 160 |

La première mesure Rune n'avait pas non plus l'option `-Zuse-sync-unwind` du profil v2. La tranche dépasse donc déjà
l'app GPUI complète d'environ 3 Mo, alors qu'il manque l'essentiel de l'interface. Elle
dépasse aussi le budget de 25 Mo.

## Taille de la conversion

Lignes de Rust propres à l'app v2, hors GPUI copié dans le dépôt : environ 94 000.

| Bloc                                                                      | Lignes | Destination proposée   |
| ------------------------------------------------------------------------- | -----: | ---------------------- |
| `viewer-gpui`, `ui-kit`                                                   |  7 000 | Rune                   |
| `viewport-engine`, `viewer-controller`, `viewer-session`, `geometry-core` | 12 700 | Blood, crate par crate |
| Décodage, couleur, GPU, catalogue, fichiers, transport                    | 74 000 | Rust                   |

Le dernier bloc reste en Rust pour trois raisons :

1. Il lit des fichiers non sûrs. Le confier à un langage dont le vérificateur a des trous connus serait un recul.
2. Le module image de Blood ne couvre ni les profils ICC, ni AVIF, JPEG XL, JPEG 2000, RAW ou EXR.
3. Le catalogue contient les données de l'utilisateur ; ses migrations sont déjà testées.

## Lots proposés

1. **Fenêtre réelle** : ouvrir l'app écran déverrouillé, vérifier le redimensionnement, le HDR à l'écran et VoiceOver,
   puis mesurer démarrage, mémoire et fluidité face à GPUI. **Point d'arrêt : si Rune fait moins bien, on garde GPUI.**
2. **Interface complète en Rune** : grille, réglages, comparaison, recadrage, thèmes, menus, fichiers récents.
3. **Logique en Blood** : `geometry-core`, puis la suite de `viewer-session`, `viewer-controller` et `viewport-engine`,
   chacun gardé à côté de l'original Rust tant que la comparaison n'est pas verte.
4. **Remplacement** : suite qualité v2 complète, budgets, puis retrait de GPUI.

## Risques

- Une nouvelle version de Blood ou de Rune peut casser le code : les deux sont figées, et chaque montée est un lot à part.
- Un code Blood fautif peut corrompre la mémoire du processus de l'app. Il ne reçoit donc que des nombres et des noms,
  et une erreur détectée laisse la session inchangée.
- Windows : rien n'est vérifié pour Blood.

# N1 · Grille de 100 000 vignettes

Pour les vignettes de hauteur fixe de la phase 5, étendre le tableau uniforme de `ui-kit`. Les deux listes atteignent la dernière cellule au clavier, avec au plus 411 nœuds AX pour le tableau existant et 428 pour la liste variable. Le clavier prend environ 6,5 ms en médiane dans les deux cas. L’avantage à la molette du tableau uniforme dans la première série disparaît dans la seconde. La liste variable démarre plus vite en médiane dans les deux séries, mais le tableau existant garde une empreinte médiane légèrement inférieure et évite un vecteur de tailles pour 12 500 lignes égales. Ces résultats justifient la réutilisation du tableau pour les lignes de hauteur fixe. Le décodage et le chargement des textures restent à mesurer avec de vraies vignettes.

| Mesure | Liste | p50 | p95 | p99 | Maximum | Échantillons |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Première image (ms) | Uniforme | 315,026 | 397,156 | 397,156 | 397,156 | 8 |
| Première image (ms) | Variable | 291,934 | 465,314 | 465,314 | 465,314 | 8 |
| Molette (ms) | Uniforme | 2,571 | 3,301 | 5,873 | 6,449 | 256 |
| Molette (ms) | Variable | 2,553 | 3,414 | 5,878 | 5,930 | 256 |
| Page suivante (ms) | Uniforme | 6,523 | 11,205 | 14,494 | 17,711 | 256 |
| Page suivante (ms) | Variable | 6,538 | 10,407 | 13,534 | 19,760 | 256 |
| Fin (ms) | Uniforme | 6,983 | 7,277 | 7,277 | 7,277 | 8 |
| Fin (ms) | Variable | 6,932 | 13,348 | 13,348 | 13,348 | 8 |
| Empreinte physique (Mio) | Uniforme | 95,470 | 98,282 | 98,438 | 98,454 | 322 |
| Empreinte physique (Mio) | Variable | 95,985 | 98,735 | 98,751 | 98,751 | 321 |
| Nœuds AX | Uniforme | 394 | 411 | 411 | 411 | 322 |
| Nœuds AX | Variable | 428 | 428 | 428 | 428 | 321 |
| Cellules AX | Uniforme | 184 | 192 | 192 | 192 | 322 |
| Cellules AX | Variable | 200 | 200 | 200 | 200 | 321 |

## Conditions et portée

- Mesures du 2026-11-19, sur Mac16,10, Apple M4 arm64, 24 Gio, macOS 27.0.1. Durée de la série, 60.96 s. Charge moyenne à une minute aux bornes des processus, de 11.66 à 17.15. Les charges d’environ 112 observées la veille concernent les premiers contrôles.
- Base Git `5f60c52c8b69d288eb4eae98cefc19c32a76c44b`. Le JSON donne les empreintes SHA-256 des sources locales et du manifeste, les mesures individuelles, les relevés AX et les charges par processus. Les percentiles suivent la méthode du rang supérieur. Avec huit lancements par liste, p95 et p99 de démarrage valent le maximum.
- Profil Cargo `release`, dépendances en cache, 16 processus frais en huit paires avec inversion de l’ordre. Fenêtre AppKit de 800 × 600 points, 12 500 lignes de 26 points, huit colonnes. Chaque processus reçoit 32 événements de molette de quatre lignes, 32 touches Page suivante, puis Fin. Le banc vérifie la progression des lignes rendues, la sélection et la présence des libellés des deux extrémités dans AX. Les 16 parcours ont satisfait ces assertions.
- Le démarrage est chronométré depuis l’entrée dans `main` jusqu’au deuxième rappel natif de trame, qui suit le dessin intermédiaire. Pour les entrées, le chronomètre couvre la distribution de l’événement GPUI et la construction synchrone de la scène mise à jour. Le délai du compositeur et celui de l’écran échappent à cette mesure.
- Toutes les 85 ms, un observateur parcourt les enfants `NSAccessibility` de la vue de contenu, déduplique les objets par identité et relève `phys_footprint` du processus. Le nombre publié est celui des nœuds exposés simultanément. Les échantillons incluent lignes, en-têtes et textes de cellules. La mesure mémoire inclut l’observateur et le rendu.
- Le code en cache de `gpui-base` 0.9.1 calcule la plage visible par recherche dichotomique et conserve des tailles et des origines par ligne. Son tableau sémantique accepte les enfants que lui donne l’appelant. Le banc substitue le fournisseur de lignes à l’intérieur de `ui-kit`, en gardant la même sélection, les mêmes cellules et les mêmes rôles.
- Lors des essais de mise au point, la chaîne de rappels de trame s’est interrompue pendant le clavier et une observation AX trop précoce a manqué la dernière cellule. Le protocole publié dissocie le temps de construction de la scène de la cadence d’affichage et laisse 800 ms au défilement différé après Fin.

## Répétition et charge

La première série de 16 processus a duré 60,05 s sous une charge de 5,58 à 7,05. À la molette, ses médianes étaient de 2,642 ms pour le tableau uniforme et de 6,022 ms pour la liste variable. Le tableau ci-dessus donne la seconde série de 16 processus, sous une charge de 11,66 à 17,15. L’ordre des candidats est alterné dans chaque série. Les 32 parcours ont vérifié la première et la dernière cellule, avec les mêmes maxima de nœuds AX. Le lanceur conserve les échantillons et retourne un échec si une assertion manque. [Première série complète](serie-initiale.json)

## Contrôles locaux

Le contrôle `quality:v2` du 19 novembre s’est arrêté à Nextest, quatrième étape sur douze. Sur 335 tests exécutés, 334 ont réussi et un a été classé en échec. Le test de transport `faults::a_worker_that_also_runs_a_wanted_decode_is_left_alone` a nécessité une deuxième tentative. Le 18 novembre, `faults::an_expired_lease_leaks_nothing_and_its_late_answer_is_ignored` avait déjà échoué sur `slot 0 leaked`. Ces résultats restent rouges. Le contrôle global a laissé huit étapes en attente. Les données de la grille proviennent du banc local indépendant.

`cargo fmt`, `cargo --offline v2-clippy` et `npm run format:check` ont réussi. Le dernier `cargo --offline v2-test` a de nouveau échoué sur `a_worker_that_also_runs_a_wanted_decode_is_left_alone` avec `Killed`, après 19 réussites dans ce binaire.

Reproduction sur macOS, depuis la racine du worktree, via Portly avec Cargo hors ligne et le cache optimisé configuré pour le projet. La commande du banc est `python3 crates/ui-kit/benches/n1/run.py`. [Mesures brutes](report.json) · [Bilan V2](../../validation/local-gates-v2.json)

# N2 · Native Shell 0.4.0 sur macOS

Conserver GPUI et le patch D5 pour la phase 5. Un chrome Rust sans moteur JavaScript a hébergé la vraie surface Metal du projet. Les trois contrôles ont conservé leur ordre de focus dans les cinq lancements. En revanche, un lancement a manqué 20 présentations, deux relectures finales ont échoué et l’écran utilisé plafonnait au blanc SDR. L’atomicité visuelle et le HDR physique restent donc ouverts. Le prototype occupe également plus de mémoire et son binaire distribué est plus gros que les références V2.

| Lancement | Première présentation depuis le processus parent (ms) | Empreinte au repos (Mio) | Présentations / tentatives | Trames en redimensionnement interactif | Nœuds AX | Relecture finale |
| ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 1 | 688.91 | 120.7 | 88 / 88 | 55 | 10 | réussie |
| 2 | 161.39 | 120.8 | 88 / 88 | 55 | 10 | réussie |
| 3 | 163.54 | 121.0 | 13 / 33 | 0 | 9 | indisponible |
| 4 | 137.16 | 121.1 | 88 / 88 | 55 | 10 | réussie |
| 5 | 118.38 | 120.3 | 88 / 88 | 55 | 9 | indisponible |

| Mesure | p50 | p95 | p99 | Maximum | n |
| --- | ---: | ---: | ---: | ---: | ---: |
| Lancement externe → première présentation (ms) | 161.39 | 688.91 | 688.91 | 688.91 | 5 |
| Entrée dans main → première présentation (ms) | 133.60 | 148.22 | 148.22 | 148.22 | 5 |
| Empreinte physique (Mio) | 120.80 | 121.10 | 121.10 | 121.10 | 5 |
| Travail synchrone de présentation (µs) | 776.00 | 2461.00 | 6148.00 | 8864.00 | 385 |

## Les sept questions de la piste E

1. **Surface du projet avec EDR — oui pour la surface et le signal.** La fabrique enregistrée dans `nsh-platform-macos` fournit une `NSView`. La vraie `ViewportSurface` ajoute sa vue Metal dans ce conteneur. Les cinq lancements ont négocié `Rgba16Float`, `ExtendedSrgbLinear` et `layer_wants_edr=true`. Trois relectures finales ont confirmé des valeurs linéaires jusqu’à 16. La question 9 précise la limite de l’écran.
2. **Redimensionnement atomique sans D5 — insuffisamment fiable pour retirer D5.** Les dimensions de la vue enfant correspondaient à celles de la fenêtre après chacun des 160 changements programmés. Les 385 tentatives avaient la taille de drawable attendue, 365 ont présenté. Quatre des cinq glissements de coin ont produit 55 trames chacun en mode AppKit `inLiveResize`, toutes présentées. Le troisième lancement a manqué 20 présentations et le glissement n’y a produit aucune trame interactive. La sonde ne mesure ni les coutures optiques ni la simultanéité de tous les calques du compositeur.
3. **VoiceOver sans `forward_accessibility_focus` — focus natif confirmé, parole à vérifier à l’écoute.** Les trois contrôles renvoient `AXButton` et leurs noms. Dans les cinq fenêtres, Tab parcourt Bibliothèque, Recherche, Réglages, puis revient à Bibliothèque. Maj-Tab inverse l’ordre. Le backend gère le premier répondant et les notifications AppKit. Le prototype n’appelle pas le relais de focus du projet.
4. **Démarrage, mémoire et taille — résultats mixtes.** La médiane externe atteint 161,39 ms et le p95 688,91 ms. La médiane interne, plus proche de la référence historique de 163 ms, figure dans le tableau ci-dessus. L’empreinte médiane est de 120,8 Mio contre 56,3 Mio. Le binaire `release` pèse 49 793 792 octets, ou 37 199 960 après `strip`. Avec le même profil `release-v2-thin` et le même `strip` que le produit, il pèse 33 061 152 octets contre 21 537 880. Le prototype contient trois contrôles et la mire. Ses temps et sa mémoire en profil `release` caractérisent cette fenêtre de 640 × 480 points. Le protocole du produit utilise une fenêtre de 1 200 × 780 et relève sa mémoire après six secondes. Ici, `vmmap` intervient 500 ms après la première présentation, avant le pilotage.
5. **Chrome Rust sans JavaScript — oui.** Le composant racine est écrit en Rust et le backend macOS utilise `default-features = false`. Le graphe Cargo résolu du binaire exclut les crates de moteur JS et GPUI. `otool -L` et le contrôle de symboles `nm` n’ont trouvé aucune des signatures listées dans le JSON de vérification. Le test de développement amont possède ses propres dépendances.
6. **Couverture sans fenêtre — partielle.** Le test Rust amont `headless::tests::tab_stops_at_a_focusable_view_that_takes_no_presses` a réussi. Le moteur sans fenêtre peut vérifier la sélection et le déplacement du focus logique. L’instantané natif, la chaîne des premiers répondants et la parole passent par AppKit ou VoiceOver. Les vérifications de plateforme restent nécessaires.
7. **GTK 4 et Win32 depuis le Mac — contrôle de types réussi sous Rust 1.99.** Les crates `nsh-platform-linux` et `nsh-platform-windows` passent `cargo check` pour `x86_64-unknown-linux-gnu` et `x86_64-pc-windows-gnu`, avec les substituts C et pkg-config du projet. Aucun exécutable cible n’a été lié ni lancé. Avec Rust 1.96 du projet, les deux cibles et le build macOS échouent dans `nsh-core/src/fenwick.rs` sur `usize::isolate_lowest_one` (E0658). La chaîne 1.99 est réservée au spike.

## Les trois questions complémentaires

8. **CAMetalLayer enfant, sans couture et sans patch GPUI.** Le montage AppKit fonctionne sans dépendance à GPUI. La vue passive est installée sous la vue d’ancrage dans le composant enregistré. Les mesures de géométrie et du glissement figurent à la question 2. La branche `nsh-platform-gpui` fournit une autre interface pour des éléments GPUI. L’essai natif ne qualifie pas une fenêtre hybride.
9. **HDR/EDR conservé.** La rampe relue monte à 3,9805, et les plages discrètes couvrent 0,5 à 16,0 sur les trois relectures réussies. La réserve actuelle et potentielle indiquée par `NSScreen` valait 1,0 aux cinq lancements. Les champs de réserve retournés par wgpu étaient indisponibles. La chaîne conserve les hautes valeurs jusqu’au drawable. Leur émission lumineuse sur une dalle HDR reste à vérifier.
10. **Dump et parcours de focus.** Le même lecteur `NSAccessibility` et le même pilote de touches que dans le projet retrouvent les trois boutons et les huit observations de focus dans chacun des cinq lancements. Le dump complet compte neuf ou dix nœuds selon le lancement. Les rôles et noms des contrôles fournissent ainsi une assertion plus stable que l’égalité de tout l’arbre. Le chrome du produit et ses 18 étapes de focus restent plus étendus.

## Protocole

Mesures du 19 novembre 2026, base Git `5f60c52c8b69d288eb4eae98cefc19c32a76c44b`, amont `longbridge/nsh` v0.4.0 à `e626a8dd8f8d8b277b9507cfd5ac74d0e67020f3`. Apple M4, Mac16,10, arm64, macOS 27.0.1. Cinq processus frais en 43,77 s. Charge moyenne à une minute de 8,04 à 9,69. Les p95 et p99 de lancement correspondent au maximum pour cet effectif. Les relevés de mire stockés sont des statistiques numériques.

Depuis la racine du worktree via Portly, compiler avec `cargo +1.99.0 build --locked --offline --release --manifest-path spikes/native-shell/Cargo.toml`, puis lancer `python3 spikes/native-shell/measure.py` avec le même `CARGO_TARGET_DIR`. Les profils de taille utilisent `strip -o` sur une copie et, pour la comparaison produit, `lto = "thin"` et `codegen-units = 1`. [Mesures et séquences brutes](report.json) · [Compilation, binaire et vérifications](verification.json)

## Contrôles locaux

Le formatage Rust du workspace et du spike, Clippy V2 hors ligne et le contrôle de format npm ont réussi. Le dernier passage de `cargo --offline v2-test` dans ce worktree a échoué sur `faults::a_worker_that_also_runs_a_wanted_decode_is_left_alone` (19 réussites et un échec dans le binaire de transport du decode-worker). Le profil global V2 lancé dans le worktree N1 a lui aussi arrêté le contrôle à Nextest.

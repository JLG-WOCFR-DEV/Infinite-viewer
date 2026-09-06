# U1 — thème macOS, direction Atlas

## Cadre

Le chrome Quiet Gallery évolue vers la sobriété d'[Atlas for Mac](https://asekachov.com/atlasformac).
La référence officielle a été examinée sur sa page produit : barre latérale claire, navigation compacte et
grande surface dédiée aux images. Ce lot conserve les modes et les raccourcis d'Infinite Viewer.

L'interface doit paraître calme, lisible et familière sur Mac. Les outils fréquents restent visibles ; les réglages
secondaires se trouvent dans un menu nommé et navigable au clavier. Le soin porte sur la lisibilité des noms,
les états de sélection et le retour au travail après fermeture d'un panneau.

La personne parcourt et classe une bibliothèque sur un écran de bureau, sans avoir à déchiffrer une console.
Le ton est factuel, en français, avec des titres en casse de phrase et des actions courtes. Le designer protège
l'espace des images, les préférences déjà choisies et la découvrabilité des commandes.

## Décisions

| Élément           | Règle                                                                                         | Source                                               |
| ----------------- | --------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| Police par défaut | Police système ; choix Geist, humaniste et mono enregistrés conservés                         | `use-ui-store.ts`                                    |
| Corps / légende   | 13 / 11 px, échelle personnalisable conservée                                                 | `tokens.stylex.ts`                                   |
| Fenêtre           | Fond neutre porté par les panneaux ; WebView transparente au-dessus du viewport Metal macOS   | `application-frame.tsx`, composants de chrome        |
| Navigation        | Rail 216 px, lignes 32 px, sections espacées de 24 px, compteurs proportionnels               | `library-sidebar.tsx`                                |
| Barre d'outils    | Navigation, recherche, inspecteur et préférences visibles ; affichage secondaire dans le menu | `application-toolbar.tsx`, `viewer-options-menu.tsx` |
| Filtres           | Groupe repliable ; résultat et état actif lisibles même replié                                | `browse-filters.tsx`                                 |
| Couleurs          | Neutres clairs et sombres ; jaune pastel réservé aux états actifs et au focus                 | `tokens.stylex.ts`                                   |
| Formes            | Contrôles 32 px, rayons 6 / 10 / 14 px, menu 240 px avec ombre courte                         | `tokens.stylex.ts`                                   |
| Interactions      | Base UI Menu et Collapsible ; Échap ferme le menu et rend le focus au déclencheur             | Composants de chrome                                 |

La structure retenue garde la barre latérale et une barre d'outils courte. Le mode image seule reste accessible,
mais n'est pas imposé au premier lancement. Les panneaux restent plats, sans cartes imbriquées ni flou décoratif.
Les identifiants E2E existants restent attachés à leurs commandes, y compris celles déplacées dans le menu.

## Validation

Comparer le premier lancement, une bibliothèque chargée, les variantes claire et sombre, la fenêtre minimale
1024 × 700 et le texte agrandi. Vérifier le menu au clavier, la fermeture par Échap, les filtres actifs repliés,
la restauration des préférences, Grid/Canvas/Compare/Focus et les presets de chrome. Les preuves sont locales
sous `artifacts/` ; les tests navigateur et Tauri macOS complètent l'inspection visuelle.

### État du 6 septembre 2026

U1 est validé sur `codex/macos-theme-u1`. Les 30 scénarios navigateur passent, dont le menu au
clavier, Échap en mode Comparer, les filtres actifs repliés et les deux thèmes à 1024 × 700 avec texte à 130 %.
Les contrôles Axe A/AA ne signalent aucune violation sur ces états. Les 271 tests unitaires passent.
React Doctor : 77/100, 21 avertissements préexistants, aucune erreur.

Les **28 tests Tauri macOS** passent dans la session déverrouillée : deux étapes de redémarrage, 22 scénarios
smoke et les quatre spécifications bridge, thème, reprise GPU et surface native. Le paquet Rust desktop passe
71 tests ; son test d'intégration Magika déjà ignoré reste ignoré. rustfmt, Clippy strict, oxlint, oxfmt et les
types passent. Le profil complet M1 51/51 reste une preuve historique de `6bdf9f5`, distincte de cette validation U1.

L'inspection de la fenêtre composée par macOS a révélé deux défauts que les captures de la WebView seule ne
montraient pas. Le fond HTML masquait le viewport Metal placé dessous ; il appartient maintenant aux panneaux,
avec une chaîne de conteneurs transparente sur Mac, en galerie et en interface spatiale. La couleur de fond
Metal était ensuite encodée deux fois en sRGB ; sa conversion utilise désormais le format de surface macOS.
Le chemin de composition Windows/Linux conserve son comportement. Un test natif vérifie les ancêtres du viewport,
et deux tests Rust couvrent les couleurs sRGB et unorm. Les régressions ont été observées rouges avant correction.

Les captures de la fenêtre macOS complète montrent les trois exemples intégrés, les deux thèmes et le menu
d'affichage. Elles sont archivées avec les résultats synthétiques sous `artifacts/validation/u1-macos-final/`.
Les quatre rapports optimisés sont conservés dans son sous-dossier `benchmarks/` avec leur SHA, identité machine,
quantiles, maximum, échantillons et durée. Le manifeste associe chaque vérification à son exécution Portly ;
les budgets M1 sont conservés. Les rapports précédents restent sous `artifacts/validation/u1-afb82e7/` et
`artifacts/validation/m1-clean-6bdf9f5-green/`.

Les premiers essais interrompus par le verrouillage macOS restent rouges : WebKit suspendait la frame alors que
`document.visibilityState` était `hidden`. Leur historique n'est pas requalifié par les passages ultérieurs.
M2 conserve le travail sur la caméra et le cycle de fenêtre ; M5 conserve la validation physique au trackpad,
VoiceOver et la finition native de la barre de titre. U1 ne ferme pas ces lots.

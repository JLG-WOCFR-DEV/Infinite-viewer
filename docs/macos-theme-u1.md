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
| Fenêtre           | Fond chrome neutre ; surface des images conservée                                             | `application-frame.tsx`                              |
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

### État du 5 septembre 2026

Le thème est implémenté sur `codex/macos-theme-u1`. Les 30 scénarios navigateur passent, dont le menu au
clavier, Échap en mode Comparer, les filtres actifs repliés et les deux thèmes à 1024 × 700 avec texte à 130 %.
Les contrôles Axe A/AA ne signalent aucune violation sur ces états. Les 271 tests unitaires passent.
React Doctor : 77/100, 21 avertissements préexistants, aucune erreur.

La validation Tauri du lot reste ouverte : la session macOS s'est verrouillée pendant les essais. La sonde
constate `document.visibilityState = hidden`, aucune frame après le clic et une fenêtre non visible pour
AppKit. Le bouton reçoit le clic et le menu passe à `data-closed`, mais WebKit suspend la frame nécessaire
à son démontage. Les essais rouges restent rouges ; ils ne sont pas requalifiés en réussite.

Reprendre les tests natifs dans une session déverrouillée, puis inspecter la composition Metal réelle en clair
et sombre avec les trois exemples intégrés. Les captures de la WebView seule ne prouvent pas cette composition.
M5 conserve la validation physique au trackpad et VoiceOver.

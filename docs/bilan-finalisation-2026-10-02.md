# Bilan de finalisation du Viewer au 2 octobre 2026

Le Viewer possède les fonctions nécessaires à un usage local sur macOS : ouverture de dossiers et de photos,
Grille, Canvas, Photo, comparaison, recherche, classement, recadrage non destructif et renommage réversible.
Cette reprise corrige deux défauts de transition et stabilise les contrôles de qualité. La recette principale macOS
a réussi avant les mises à jour de dépendances ; le dernier passage dépasse le budget Canvas sous charge de compilation.
Rustdoc compile et les audits npm et Rust s’exécutent. Le contrôle physique des couleurs fournit les valeurs
attendues lors du diagnostic, mais conserve son échec intermittent antérieur. La distribution publique reste à préparer.

Le bilan porte sur les sources locales, avec les modifications déjà présentes conservées. Le commit de référence
est `0091fa58ab0a508e0ac30a0a1aee6aed6bbe2c8f` ; il ne représente pas à lui seul le code testé. Les journaux de cette
reprise se trouvent dans `artifacts/finalisation/2026-10-02/`. Aucun commit ni publication n'a été effectué.

## Corrections réalisées

### Retour à la vue filtrée après Photo

La recherche dans toute la bibliothèque ouvre une session Photo temporaire et conserve la vue filtrée précédente.
Lorsque le catalogue a changé, quitter Photo relit cette vue. Passer immédiatement de Grille à Canvas annulait la
lecture sans la reprendre : la session temporaire restait active et empêchait les mises à jour de la vue filtrée.

La restauration dépend désormais de l'ouverture ou de la fermeture de Photo. La bascule Grille et Canvas conserve
la lecture en cours. Rouvrir Photo ou changer de bibliothèque continue à protéger contre les anciennes réponses.
Le test du hook reproduit l'échec avant correction. Les quatre cas de cycle de vie et les deux tests du modèle
de restauration passent après correction.

### Petite bibliothèque après une bibliothèque virtualisée

La suite native reproduit un Canvas vide en ouvrant trois images après une bibliothèque de 10 000 images. Le poll
de pagination peut encore recevoir la fenêtre native précédente, à l'offset 4096. Il l'appliquait au nouveau dossier,
qui ne contient que trois images, et remplaçait les images chargées par une page vide.

La décision de chargement exige maintenant que le total natif corresponde au résultat actuellement chargé.
Elle attend la synchronisation du nouveau catalogue avant de demander une autre page. Deux régressions couvrent
la réduction et l'agrandissement du résultat ; la pagination d'un résultat synchronisé reste autorisée.
Le test natif du lasso conserve son délai de cinq secondes et ses assertions sur les deux images proches et l'image distante.

### Contrôle des fichiers TOML

Taplo incluait les permissions Tauri générées sous le dossier `target` du pilote natif local. Ces fichiers produits
par Cargo rendaient le contrôle rouge et rallongeaient son exécution. L'exclusion couvre désormais les dossiers
`target` imbriqués. Le test de périmètre contient un fichier généré mal formaté et vérifie toujours qu'un manifeste
source mal formaté est refusé.

### Tests Rust et formatage

Les tests de catalogue contenaient une fonction trop longue, un `expect` interdit et un clone inutile. Les scénarios
de recherche filtrée et d'ordre de navigation sont répartis en deux tests partageant la même préparation ; l'erreur
de chemin se propage et le dernier clone est supprimé. Aucun lint du workspace n'est désactivé. Deux fichiers de tests
préexistants ont également reçu le formatage attendu par oxfmt.

### Fermeture des tests natifs et conservation des preuves

La suite Photo terminait ses assertions puis pouvait perdre le pilote embarqué avant la suppression de sa session
WebDriver. La fermeture macOS intervient désormais dans `afterSession`, après cette suppression, en ciblant seulement
le processus du bundle E2E. Deux tests unitaires vérifient le ciblage macOS et l'absence d'intervention sur les autres OS.

Le nettoyage E2E réécrivait aussi les journaux d'autres contrôles encore ouverts. Ce mélange de producteurs créait
des trous dans leurs fichiers. Il se limite désormais à `tests/e2e/artifacts/` ; le nettoyage global explicite conserve
les deux dossiers d'artefacts. Trois tests sur de vrais fichiers vérifient ces périmètres et le refus d'une option inconnue.
Certains premiers journaux portent encore les effets de cet incident ; les journaux finaux sont conservés séparément.

### Validateur de pagination et dépendances de développement

Le validateur autonome de pagination utilisait encore une fenêtre chargée sans `total`. Sa fixture respecte désormais
le contrat courant et un contrôle supplémentaire refuse la fenêtre d’un ancien catalogue. Les 36 validateurs passent
après cette mise à jour.

L’audit npm relevait six alertes dans les outils de développement. Les dépendances concernées sont mises à jour :
`brace-expansion` 1.1.21, 2.1.7 et 5.0.12, `fast-uri` 3.1.8 et `serialize-javascript` 7.1.2. Mocha conserve sa version
11.8.0 et utilise `diff` 8.0.4 via un override limité à cette dépendance. L’audit final ne relève aucune alerte ; les
tests et parcours E2E sont rejoués avec ce lockfile. Les correctifs suivent les avis de
[brace-expansion](https://github.com/advisories/GHSA-q2hr-2g5m-vwhr),
[fast-uri](https://github.com/advisories/GHSA-hrr3-gc8f-f4qj) et
[serialize-javascript](https://github.com/advisories/GHSA-gfhx-hw2g-v5hg).

`cargo-audit` échouait en lisant deux avis `RUSTSEC-2026-0244`. Le second fichier, sous `gettext-sys`, n’était pas suivi
par le dépôt Git de son cache. Une copie des seuls fichiers suivis passe l’audit. Ce fichier parasite est ensuite
mis à l’écart de façon réversible ; la commande standard `cargo audit` passe sans ignorer d’avis ni modifier RustSec.
La base officielle contrôlée est au commit `117edb3bed98e9be112f277b7615eea3252e7c43` du 2 octobre 2026.

## Validation locale

Les résultats portent sur les sources locales et un binaire Tauri de test reconstruit après les deux corrections.
Une compilation réussie ne remplace pas les tests natifs et une preuve navigateur ne qualifie pas les pixels Metal de la fenêtre.

| Vérification                  | Résultat de cette reprise                                                                        |
| ----------------------------- | ------------------------------------------------------------------------------------------------ |
| Validateurs du dépôt          | 36 réussites après correction du validateur                                                      |
| Régression Photo              | Échec reproduit puis 6 tests réussis                                                             |
| Régression Taplo              | Échec reproduit puis format, analyse et test de périmètre réussis                                |
| Régression pagination         | Deux échecs reproduits puis 17 tests de scheduling réussis                                       |
| Frontend et tests unitaires   | Format, lint, types ; 564 tests réussis (466 desktop, 47 contrats, 7 UI, 44 E2E unitaires)       |
| Rust et Clippy strict         | 795 tests unitaires réussis, 4 ignorés ; Clippy strict réussi ; compilation Rustdoc réussie      |
| E2E navigateur                | 55 réussites après les deux corrections                                                          |
| E2E macOS et redémarrage      | 52 réussites initiales ; dernier passage : 51 réussites, 1 dépassement Canvas à 6,14 s / 5 s     |
| Couleurs de la fenêtre réelle | Échec intermittent conservé ; diagnostic ultérieur réussi avec les trois fonds                   |
| Benchmark optimisé            | 6 scénarios réussis, 103 882 échantillons ; budgets inchangés                                    |
| React Doctor                  | 0.9.13 rejouée : 81/100, 25 avertissements ; autre version consultée : 83/100, 16 avertissements |

Les avertissements React Doctor concernent surtout la complexité des composants, des recherches dans de petites
sélections et des effets asynchrones. Le score courant et celui de 0.9.13 utilisent des versions différentes ; ils
ne prouvent pas à eux seuls une amélioration. Ces diagnostics restent une dette à trier, sans désactivation globale.

Le [rapport de benchmark](../artifacts/finalisation/2026-10-02/benchmark-smoke.json) comprend p50, p95, p99,
maximum, nombre d'échantillons, durée, SHA et identité de machine. Il utilise un build optimisé sur un Mac M4,
24 Go, macOS 27. Le profil `smoke` mesure six opérations du cœur ; il ne qualifie pas l'endurance, les pixels
présentés ou les latences de bout en bout de l'application de production. Les quatre tests Rust ignorés exigent
un sidecar Magika/ONNX provisionné ou une mesure du spool d'un million de candidats en release.

Le dernier E2E après mise à jour des dépendances réussit les 55 tests navigateur et 51 tests natifs, mais dépasse
le budget du parcours Canvas sur 10 000 images : 6 144,36 ms pour une limite inchangée de 5 000 ms. Une compilation
release lourde tournait en parallèle. Le test fonctionnel termine son déplacement de groupe, sa pagination et son
entrée en Photo ; le budget Canvas reste rouge. Le diagnostic après compilation réussit avec Canvas à 3 216,87 ms, Photo à 2 224,68 ms et un p95 CPU de frames
à 1,05 ms. Son [rapport brut](../artifacts/finalisation/2026-10-02/canvas-10k-serial-diagnostic.json) précise qu’il
s’agit d’un passage dans un binaire debug. Cela appuie l’hypothèse de charge concurrente ; le dépassement initial reste
conservé, sans modification de seuil ni déclaration de qualification complète.

Le contrôle physique des couleurs a d’abord atteint son délai de 180 secondes, puis son runner a été arrêté via
Portly. Le diagnostic suivant chronomètre les limites activation, IPC native, capture et analyse Swift : il passe en
28 secondes et mesure les fonds sombre `[17,17,16]`, clair `[237,237,232]` et noir `[0,0,0]`. L’instrumentation est retirée.
Ce passage fournit une preuve de rendu ; il ne transforme pas l’échec intermittent initial en qualification verte.
La cause du blocage précédent reste à établir. Les deux journaux sont conservés.

Rustdoc a d’abord échoué avec `E0463` pendant un build debug concurrent, puis un rejeu s’est bloqué dans
`RealFileLoader::read_file` / `open`. Après retour des accès fichiers, l’exécution séquentielle de
`cargo test --locked --workspace --all-features --doc` réussit. Aucun doctest ni lint n’est désactivé. Le blocage
système précédent et les erreurs Node `EINTR uv_cwd` restent documentés ; leur cause globale n’est pas établie.
Le formatage, lint, types, tests et les 36 validateurs s’exécutent à nouveau correctement.

Les [audits npm](../artifacts/finalisation/2026-10-02/npm-audit-final.json) et
[Rust](../artifacts/finalisation/2026-10-02/cargo-audit-final.json) réussissent ; `cargo-deny` passe aussi ses contrôles
d’avis, dépendances, licences et sources. RustSec conserve sept avertissements de maintenance pour `paste`,
`proc-macro-error` et cinq crates `unic-*`, plus un avertissement `unsound` pour `glib` 0.18.5. Ce dernier appartient
à la branche Linux de Tauri, hors des cibles macOS et Windows du graphe de distribution contrôlé par `cargo-deny`.
Ces avertissements sont conservés, sans règle d’ignorance supplémentaire.

## Build de production local

`npm run build:production:desktop` réussit sur Apple Silicon : le shell natif et le worker sont compilés en release,
avec leurs codecs. Le frontend utilise le mode production et le binaire n’active pas la feature Cargo `e2e`.
L’inspection des chaînes ne retrouve pas les commandes natives de fixtures ou le pilote WebDriver. Le
[manifeste de build](../artifacts/finalisation/2026-10-02/production-build.json) conserve les empreintes des deux exécutables.

Le shell est `target/release/infinite-viewer`, avec `infinite-viewer-media-worker` dans le même dossier. Pour le
reconstruire, utiliser Portly depuis le dépôt :

```sh
job_id="$(portly temp 'npm run build:production:desktop' --path "$PWD" --timeout 30m)"
portly wait "$job_id"
```

Cette compilation produit les exécutables locaux. Elle ne produit pas de `.app`, DMG, installateur ou mise à jour
signée ; la configuration de distribution et la CSP ne sont pas activées. Les noms, la licence courante et les
identités existantes sont conservés jusqu’aux décisions de packaging. Le processus de production démarre, mais la
vérification visuelle de sa fenêtre reste bloquée par le verrouillage du Mac.

## Limites avant distribution

- Le détail Photo reste plafonné à 4096 pixels. Le libellé « aperçu » signale une texture plus petite que les pixels
  source nécessaires à l'échelle affichée.
- Les RAW utilisent leur aperçu JPEG embarqué ; le développement des pixels capteur reste hors périmètre.
- La conversion JPEG Display P3 est spécifique à ce profil. Les autres profils ICC ne sont pas tous convertis.
- Les preuves Windows antérieures ne qualifient pas les sources locales actuelles. Une exécution native Windows
  au même état source est nécessaire avant d'annoncer une livraison sur les deux plateformes.
- L'accessibilité avec lecteurs d'écran, la veille et reprise, les écrans de densités différentes et l'endurance
  restent à qualifier sur le matériel visé.
- Le bundle est désactivé et la CSP reste nulle. Licence, canal, versions minimales, certificats, installation,
  migration et mises à jour doivent être arrêtés avant une distribution signée.

## Prochaines étapes pour une version distribuable

1. Vérifier visuellement le binaire de production après déverrouillage du Mac, puis qualifier les couleurs et le
   parcours Canvas de façon déterministe sur une machine sans charge de compilation concurrente.
2. Fixer la première plateforme, le canal interne ou public et l'acceptation des limites RAW et 4096 pixels, puis fermer
   les mesures de navigation et de repos ainsi que la matrice matérielle.
3. Choisir licence, identité d'éditeur, icônes et certificats, puis préparer la configuration de release et sa CSP.
4. Tester installation, premier lancement, migration, mise à jour et désinstallation sur une machine propre.

La [checklist de packaging](packaging-checklist.md) détaille ces conditions. Capture et assistance IA ne sont pas
nécessaires pour fermer ce premier Viewer.

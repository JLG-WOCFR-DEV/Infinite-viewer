# Sources complémentaires des notices de distribution

Ce dossier conserve les textes absents de certaines archives de dépendances. Les fichiers de `texts/`
sont des copies exactes, identifiées par SHA-256 ; ils ne doivent pas être reformattés. Le
[manifeste](manifest.json) les rattache à la version du paquet, au commit amont et à l'identifiant Git
du fichier. Les références canoniques SPDX sont distinguées des textes publiés par les auteurs.

Les suppléments couvrent les 32 paquets signalés par la première collecte. Pour StyleX 0.19.0, le commit
provient des métadonnées npm de cette version, dont l'intégrité correspond au lockfile. Pour les crates,
la révision vient de leur fichier `.cargo_vcs_info.json` ; les empreintes des manifestes locaux sont
également conservées. Les copies ont été vérifiées contre l'identifiant Git de chaque fichier reçu.

`completeForDistribution` reste `false`. Quatorze paquets demandent encore une revue : la famille
Objective-C fournit une déclaration de licence accompagnée d'une note sur les SDK Apple ; `simd_helpers`
déclare MIT sans texte complet dans la révision publiée. La référence MIT de SPDX conserve ses paramètres
génériques et ne constitue pas une attribution terminée. Ne pas remplacer ces paramètres par des noms
ou des années supposés. Les textes amont et leurs réserves doivent être conservés.

L'inventaire complet doit aussi couvrir les textes présents dans les archives, les dépendances déjà
regroupées dans des fichiers JavaScript et les composants tiers imbriqués. Ce dossier seul n'est pas
la notice finale du paquet. Les preuves de collecte sont dans
[le bilan des notices](../../artifacts/v1-finalisation/distribution-notices-2026-10-17/checkpoint.json).

Les [références de sources MPL](source-availability.json) conservent les versions, URL et empreintes
des cinq archives. Elles ne sont pas encore intégrées au paquet. Les sources ont été comparées aux archives publiées et aux empreintes du
lockfile : 65 fichiers identiques, sans modification locale. La notice de disponibilité devra accompagner
les textes de licence dans les ressources distribuées ; voir la
[FAQ MPL de Mozilla, question 8](https://www.mozilla.org/en-US/MPL/2.0/FAQ/#q8-i-want-to-distribute-outside-my-organization-executable-programs-or-libraries-that-i-have-compiled-from-someone-elses-unchanged-mpl-licensed-source-code-either-standalone-or-part-of-a-larger-work-what-do-i-have-to-do).

Une mise à jour de dépendance exige de vérifier à nouveau la version, la provenance, les textes et leurs
empreintes. Une modification des lockfiles invalide l'association globale enregistrée dans le manifeste.

Le [manifeste des composants embarqués](embedded-components.json) complète cette collecte avec dix
documents : les notices de la bibliothèque standard Rust 1.96.0 et cinq textes de licence associés,
la fiche du modèle Magika `standard_v3_3`, la page de licence du projet et son texte Apache, ainsi que
la déclaration de copyright extraite du SQLite 3.53.2 embarqué. Le HTML Rust est une copie exacte du
document du toolchain installé ; il contient aussi des cibles et bibliothèques de test inutilisées.
Sa présence ne prouve donc pas que chaque composant qu'il cite est lié à l'application.

Les trois exécutables release portent la référence source Rust du toolchain verrouillé. Les octets du
modèle correspondent au fichier de l'arbre Git amont et apparaissent une fois dans le worker Magika.
Les sources natives examinées sont comparées aux archives Cargo dont les empreintes sont verrouillées.
La [preuve de collecte](../../artifacts/v1-finalisation/embedded-notices-2026-10-17/checkpoint.json)
conserve ces vérifications et distingue les fichiers candidats du code effectivement embarqué.
Le paquet et les 14 attributions ouvertes restent inchangés ; ces documents ne sont pas encore intégrés
aux ressources distribuées.

## Collecte reproductible

Le [collecteur macOS](../../scripts/collect-macos-notices.mjs) utilise les dépendances installées,
les métadonnées Cargo hors ligne, les modules du build Vite de production et leurs dépendances npm
normales ou optionnelles. Il inclut les textes imbriqués, les suppléments vérifiés et les notices du
détecteur déjà préparé dans `.cache/file-type-sidecar/aarch64-apple-darwin/`.
Il demande les outils du dépôt, les caches Cargo/npm et ce staging local ; il ne télécharge rien.

Depuis la racine du dépôt, avec les versions Node et Rust du projet :

```sh
job_id="$(portly temp 'node scripts/collect-macos-notices.mjs --draft' --path "$PWD" --timeout 5m)"
portly wait "$job_id"
```

Le dossier annoncé sous `artifacts/distribution-notices/` contient un `NOTICE-DRAFT.md`, un inventaire
JSON et les textes dédupliqués par leur contenu. Les fichiers amont gardent leurs octets exacts.
Un brouillon reste marqué `completeForDistribution: false`, même si aucune revue n'est ouverte.
Sans `--draft`, le collecteur exige un arbre Git propre et des revues terminées ; les 14 attributions
actuellement ouvertes font échouer cette commande. Une empreinte, un lockfile ou une référence de source
incohérente fait aussi échouer la collecte en mode brouillon.

Le périmètre conservateur peut inclure du code éliminé au link ou au bundling. La vérification de la
fermeture finale des dépendances et l'intégration au paquet signé restent nécessaires. La commande
n'ouvre pas l'application, ne modifie pas le `.app` et n'efface pas les collections précédentes.

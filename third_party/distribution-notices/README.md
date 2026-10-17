# Sources complémentaires des notices de distribution

Ce dossier conserve les textes absents de certaines archives de dépendances. Les fichiers de `texts/`
sont des copies exactes, identifiées par SHA-256 ; ils ne doivent pas être reformattés. Le
[manifeste](manifest.json) les rattache à la version du paquet, au commit amont et à l'identifiant Git
du fichier. Les références canoniques SPDX sont distinguées des textes publiés par les auteurs.

Les suppléments couvrent les 32 paquets signalés par la première collecte, ainsi que HarfRust 0.5.2
ajouté par le rendu de texte des notes. Pour StyleX 0.19.0, le commit
provient des métadonnées npm de cette version, dont l'intégrité correspond au lockfile. Pour les crates,
la révision vient de leur fichier `.cargo_vcs_info.json` ; les empreintes des manifestes locaux sont
également conservées. Les copies ont été vérifiées contre l'identifiant Git de chaque fichier reçu.

Le moteur de texte ajoute 18 paquets au lockfile. Leurs archives ont été vérifiées contre les empreintes
Cargo et leurs fichiers comparés aux sources installées ; les empreintes verrouillées des dépendances
antérieures sont inchangées. HarfRust 0.5.2 omet les fichiers de licence dans son archive. Sa notice MIT
est copiée depuis la racine du dépôt au commit `efdae3142ab76a2f1524d72cff9e3dfdc5afd7ca`, indiqué dans
`.cargo_vcs_info.json` de cette archive vérifiée. Les SHA-256 et identifiant Git du texte sont conservés.
Les cinq archives MPL et leurs 65 fichiers publiés ont été vérifiés à nouveau avant de rattacher les trois
manifestes au lockfile actuel. Cette actualisation ne termine aucune des revues ouvertes ci-dessous.
[Preuves des entrées actualisées](../../artifacts/v1-finalisation/text-notices-2026-10-17/integration.json).

`completeForDistribution` reste `false`. Pour les treize paquets de la famille Objective-C, le manifeste
conserve désormais la notice MIT historique complète, avec l'attribution à Steven Sheldon telle que
publiée, sans année ajoutée. Le commit `cfb199226661ec6e4939fcd7cd7531b3c5453076`, présent dans
l'historique des quatre révisions utilisées, a remplacé ce texte par la déclaration actuelle.
Les deux documents sont conservés ; la notice historique ne présente pas Steven Sheldon comme
l'unique auteur des crates actuelles.

Le choix enregistré est MIT pour `block2`, `objc2`, `objc2-encode` et `objc2-foundation`, Zlib pour les
neuf autres crates qui proposent cette alternative. Les termes Zlib canoniques sont conservés
séparément ; ils n'attribuent pas ces crates aux auteurs de la bibliothèque zlib.
La réserve amont sur les œuvres dérivées des SDK Apple reste une revue globale bloquante.
Ces choix de licence ne la résolvent pas.

Une attribution par paquet reste ouverte : `simd_helpers` déclare MIT sans notice complète dans sa
révision publiée ni dans son unique parent. Cargo le déclare comme macro procédurale exécutée à la
compilation ; son code ajoute des attributs `cfg_attr(target_arch, cold)` à l'élément appelant.
Le collecteur vérifie ce rôle contre les cibles Cargo et conserve le paquet dans l'inventaire.
La portée de la notice pour la distribution binaire finale reste à examiner. La référence MIT de SPDX
garde ses paramètres génériques ; ne pas y substituer des noms ou des années supposés.
Voir la [preuve de revue](../../artifacts/v1-finalisation/attribution-review-2026-10-17/checkpoint.json)
et la [référence Rust sur les macros procédurales](https://doc.rust-lang.org/reference/procedural-macros.html).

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
Le paquet reste inchangé ; ces documents ne sont pas encore intégrés aux ressources distribuées.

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
Sans `--draft`, le collecteur exige un arbre Git propre et des revues terminées ; l'attribution restante
et les revues globales font encore échouer cette commande. Une empreinte, un lockfile ou une référence de source
incohérente fait aussi échouer la collecte en mode brouillon.

Le brouillon affiche les licences choisies, le rôle de compilation lorsqu'il est vérifié, la provenance
des textes et les réserves de revue. Un choix doit être une alternative simple explicitement déclarée :
les expressions `AND` et `WITH` ne sont pas simplifiées par le collecteur.

Le périmètre conservateur peut inclure du code éliminé au link ou au bundling. La vérification de la
fermeture finale des dépendances et l'intégration au paquet signé restent nécessaires. La commande
n'ouvre pas l'application, ne modifie pas le `.app` et n'efface pas les collections précédentes.

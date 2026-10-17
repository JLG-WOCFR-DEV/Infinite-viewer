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

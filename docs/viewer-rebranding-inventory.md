# Inventaire de rebranding du Viewer

Cet inventaire ferme B10 sans effectuer de renommage. Il couvre uniquement le Viewer et ses outils locaux ; Capture,
Delivery et la détection optionnelle de fichiers restent hors périmètre. Le mot `atlas` n'est pas une catégorie unique :
chaque occurrence doit être classée avant B11.

## Identité produit déjà canonique

| Surface                         | Valeur canonique                         | Décision B11 |
| ------------------------------- | ---------------------------------------- | ------------ |
| package racine                  | `infinite-viewer`                        | conserver    |
| produit et titre Tauri          | `Infinite Viewer`                        | conserver    |
| titre HTML                      | `Infinite Viewer`                        | conserver    |
| identifiant Tauri production    | `fr.jlgwocfr.infinite-viewer`            | conserver    |
| identifiant Tauri E2E           | `fr.jlgwocfr.infinite-viewer.e2e`        | conserver    |
| binaire configuré par les tests | `INFINITE_VIEWER_E2E_BINARY` en priorité | conserver    |

Le chrome ne contient aucune copie utilisateur « Atlas ». Les labels wgpu, erreurs Rust, descriptions de capability et
métadonnées de benchmark du Viewer publient désormais le nom canonique. Le validateur interdit leur régression sans
toucher aux identifiants de compatibilité ci-dessous.

## Identités migrées et compatibilités conservées

| Famille                          | Propriétaire actuel                                                                                     | Risque si renommage global                               | Décision                                                        |
| -------------------------------- | ------------------------------------------------------------------------------------------------------- | -------------------------------------------------------- | --------------------------------------------------------------- |
| workspaces npm                   | `@infinite-viewer/desktop`, `@infinite-viewer/contracts`, `@infinite-viewer/ui`, `@infinite-viewer/e2e` | imports, lockfile, scripts et Vite cassés                | migration atomique effectuée                                    |
| packages et binaires Rust Viewer | packages `infinite-viewer-*`, binaires canoniques                                                       | sidecar introuvable, Cargo.lock et noms de crates cassés | alias de crates et anciens binaires conservés                   |
| variables d'automatisation       | `ATLAS_MEDIA_WORKER_PATH`, `ATLAS_BENCH_MACHINE`, `ATLAS_*_BENCH_OUTPUT`                                | scripts Mac/Windows et rapports locaux incompatibles     | noms `INFINITE_VIEWER_*` canoniques + fallback historique testé |
| mode E2E Vite                    | `VITE_ATLAS_E2E`                                                                                        | profils locaux historiques non reproductibles            | `VITE_INFINITE_VIEWER_E2E` canonique + fallback testé           |
| symboles UI/CSS                  | `ViewerTooltipProvider`, `viewerTokens`, `--viewer-*`                                                   | grand diff sans effet produit, risque StyleX/thèmes      | migration mécanique atomique effectuée                          |
| contrats E2E                     | `data-testid="atlas-*"`                                                                                 | sélecteurs publics stables cassés                        | conserver jusqu'à une migration E2E dédiée et atomique          |

Les alias historiques sont des entrées seulement. Une nouvelle documentation ou un nouveau script doit publier le nom
`INFINITE_VIEWER_*` en premier ; `ATLAS_*` reste un fallback de lecture, jamais la seule nouvelle interface.

L'ancien exécutable desktop reste disponible avec
`cargo build -p infinite-viewer-desktop --bin atlas-desktop --features legacy-desktop-binary`.
Cette option explicite évite que Tauri embarque une deuxième application dans le paquet par défaut,
même lorsqu'une ancienne copie du binaire existe dans `target/release`. Le worker média conserve ses deux noms.

## Identité persistée : migration obligatoire

Le catalogue canonique est désormais `catalog/infinite-viewer.sqlite3`. Au démarrage, un verrou de migration borné
protège la copie cohérente de l'ancien `catalog/atlas.sqlite3` ; l'API backup SQLite absorbe aussi son WAL dans un fichier
temporaire. Le code applique les migrations de schéma hors WAL, exécute `quick_check`, synchronise le fichier, puis le
publie par un unique renommage. La source N−1 reste intacte pour rollback. La fixture Rust prouve catalogue, note,
classement, historique, WAL, redémarrage idempotent et refus d'une source corrompue. La preuve Tauri Windows/macOS d'un
vrai profil reste requise. Aucun changement de l'identifiant Tauri n'est requis.

Les répertoires temporaires worker publient désormais le préfixe `infinite-viewer` et ne nécessitent aucune migration.
Le nom `atlas-media-worker(.exe)` et son override d'environnement restent une unité de compatibilité : l'hôte recherche
le nouveau sidecar avant l'ancien, sans lancer deux workers et sans exposer leurs chemins par IPC.

## Noms à ne pas rebrander

`crates/renderer-wgpu/src/atlas.rs`, `DynamicAtlasAllocator`, `AtlasAllocation`, `ATLAS_PAGE_SIZE`,
`ATLAS_PADDING` et `ATLAS_MAX_PAGES` décrivent un atlas de textures réel. Ils restent tels quels. La section « Atlas
residency » de la documentation renderer appartient au même vocabulaire technique.

Les références historiques à l'ancien codename et la comparaison du README avec un autre viewer nommé Atlas ne sont
pas des chaînes produit exécutables. Elles se corrigent seulement lors d'une révision documentaire ciblée, jamais par
remplacement global.

## Ordre B11

1. Remplacer les chaînes diagnostiques sans persistance et tester les erreurs concernées. Cette tranche est terminée
   pour le Viewer.
2. Ajouter les nouveaux noms d'environnement en priorité, avec tests de précédence et fallback des alias. Cette tranche
   est terminée pour le worker, le mode Vite et les entrées/sorties de benchmark du Viewer.
3. Renommer le sidecar avec double recherche bornée et preuve hôte/worker sur macOS et Windows. Le code et les tests
   locaux sont terminés ; Windows démarre le sidecar canonique seul dans deux processus Tauri au SHA `82b22e0`. Le rejeu
   macOS reste requis.
4. Migrer le catalogue persistant avec fixture N−1, rollback, redémarrage et `quick_check`. Le code et la fixture locale
   sont terminés ; Windows migre un vrai profil E2E entre deux processus Tauri au SHA `82b22e0`, conserve la source N−1
   et réhydrate l'état exact. Le rejeu macOS reste requis.
5. Migrer ensemble packages npm, crates Rust, symboles UI et lockfiles. Cette tranche est implémentée atomiquement ;
   les alias de crates Rust, anciens binaires runtime, variables historiques et sélecteurs E2E restent des contrats de
   compatibilité explicites. Windows passe le restart 1/1 + 1/1 et le smoke 19/19 au SHA `82b22e0`.
6. Migrer séparément les `data-testid` si leur bénéfice justifie de casser le contrat E2E.

Le validateur `npm run validate:rebranding-inventory` garde ces frontières exécutables. Il doit être mis à jour dans le
même commit que toute tranche B11 intentionnelle.

# M1 — baseline macOS après la reprise Linux

Ce protocole accompagne la [roadmap macOS](macos-delivery-roadmap.md). Il vérifie les sources issues de `1ce04b7`
sur Apple Silicon avant les lots de stabilisation M2–M6. Le manifeste de chaque exécution reste la preuve de son
résultat ; un build ou un ancien résultat macOS ne suffit pas à fermer M1.

## M1 validé le 5 septembre 2026

Le profil complet a terminé sur `6bdf9f56bf03df9d621dc5198892be552f4e0b5b`, branche `codex/macos-baseline`,
avec **51 étapes vertes, zéro échec et zéro étape sautée**. Le manifeste constate `gitDirty=false`,
`evidenceEligible=true`, `platform=darwin`, `architecture=arm64`, avec concurrence catalogue et arrêt forcé du
renommage activés. Le run s'étend de 15:54:24 à 16:07:57 UTC.

Les preuves de ce commit sont conservées sous
[`artifacts/validation/m1-clean-6bdf9f5-green/`](../artifacts/validation/m1-clean-6bdf9f5-green/local-gates-full.json).
Les tests navigateur et natifs, la couverture, Clippy, le soak strict et les quatre rapports optimisés sont verts.
Les rapports de performance portent tous le même SHA et la même identité machine ; leurs budgets sont conservés.
Les échecs des candidats précédents restent archivés avec leurs propres SHA.

La gate React Doctor passe avec des avertissements structurels préexistants. Le score relevé pendant la reprise
est 76/100, avec 21 avertissements et zéro erreur ; aucun composant React n'a été modifié dans M1.

Cette clôture concerne la baseline automatisée. Les limites matérielles et de distribution décrites plus bas
restent ouvertes. La mise à jour documentaire qui consigne ce résultat ne change pas le code validé.

## Corrections de préparation

### Ports E2E indépendants de l'environnement des tests

Le test `browser-e2e-support.test.ts` attendait 1420 en appelant `browserE2EPort(undefined)`, alors que ce helper
lit volontairement `INFINITE_VIEWER_E2E_PORT` lorsqu'aucun argument n'est fourni. Un profil complet lancé avec un
port libre, par exemple 15420, faisait donc échouer les tests unitaires et le soak malgré une configuration valide.
Le test du port ChromeDriver présentait la même dépendance à son environnement.

La suite définit et restaure désormais ses deux variables avec les hooks Vitest. Deux cas couvrent les valeurs
héritées, leur validation, les valeurs vides et la priorité d'un argument explicite. Le comportement du lanceur est
conservé : choisir un port disponible reste nécessaire si un autre projet occupe 1420.

Reproduction avant correction : un échec sur sept tests, `expected 15420 to be 1420`. Après correction : neuf tests
verts avec les deux ports configurés, puis lint strict et types verts. Les rapports historiques du 3 septembre
restent sous `artifacts/validation/` ; ils ne sont pas requalifiés en succès.

### Version de l'outil de couverture

Le contrôle `quality:tools -- --strict-quality` exige `cargo-llvm-cov 0.8.7`. Le Mac possédait 0.9.0 dans son
environnement global. La version requise est installée sous `.cache/quality-tools`, puis sélectionnée dans le `PATH`
du job. Le contrôle de version et l'outil global restent inchangés.

### Périmètre TOML des sources

Le premier profil complet après ces corrections a terminé à 50 étapes vertes sur 51. Le contrôle TOML refusait
le fichier `.cache/quality-tools/.crates.toml`, dont le format appartient à Cargo. `.cache/**` rejoint les exclusions
des autres produits générés dans `.taplo.toml`. `test-toml-scope.mjs`, exécuté par `toml:check`, utilise le vrai CLI
Taplo dans un dossier temporaire pour vérifier que le cache est exclu et qu'un manifeste workspace mal formaté
reste refusé. Ce test reproduit l'échec avant la modification de configuration.

### Délais et accusé d'arrêt du superviseur natif

Le rejeu propre de `048a623` a échoué dans Nextest : 25 étapes vertes, une rouge, 25 sautées. Deux tests du
superviseur dépassaient leurs délais ; un succès au retry est bien resté rouge. Le manifeste et le JUnit sont
préservés sous `artifacts/validation/m1-clean-048a623-red/`.

Un stress ciblé de la suite a reproduit quatre répétitions rouges sur douze. Limiter Tokio à deux workers n'a pas
résolu le défaut. Les mesures temporaires ont montré une vérification SHA-256 prenant 420 à 527 ms sous contention,
sans consulter le délai de la requête de 60 ou 500 ms. Le processus était alors lancé après expiration. Le
superviseur vérifie désormais délai, annulation et arrêt entre les blocs lus et avant le lancement. Les appels
filesystem bloquants et l'ordonnancement du système restent des limites de toute borne en temps réel.

Un second défaut concernait l'accusé d'arrêt : le polling vérifiait l'heure avant de lire un message déjà en file.
Deux attentes de canal partagent maintenant la même échéance de grâce ; un message déjà disponible reste lu à
l'expiration, sans ajouter de temps d'attente. Les quatre tests unitaires couvrent l'expiration avant les I/O,
l'interruption entre blocs, l'accusé déjà disponible et l'absence d'accusé à l'échéance. Les cas de régression ont
été observés rouges avant correction.

Le test de démarrage froid conserve sa borne de 250 ms et vérifie que tout enfant lancé est réabsorbé. Il accepte
désormais l'absence de lancement si l'intégrité consomme le délai. Le test d'arrêt forcé d'un enfant déjà lancé
conserve ses assertions `kills=1`, `reaps=1` et sa borne de 250 ms. Aucun délai, budget ou réglage Nextest n'est
augmenté. Après ces corrections : quatre tests unitaires verts, Clippy strict vert et douze répétitions vertes
des vingt tests d'intégration, sans retry. Le test nécessitant un runtime Magika préparé reste explicitement ignoré
dans cette suite. Ces mesures ciblées ne remplacent pas le profil complet sur le nouveau commit propre.

### Découverte Magika hors du thread principal

Le profil propre de `980dfd8` a franchi Rust, la couverture, les 66 tests Tauri, les deux tests catalogue et les
quatre tests d'arrêt forcé du renommage. Il a ensuite échoué au démarrage du premier E2E natif : 41 étapes vertes,
une rouge et neuf sautées. La fenêtre existait, mais aucune commande JavaScript ne terminait. Un rejeu limité
au redémarrage natif a reproduit le blocage avec le même binaire.

Un échantillonnage de trois secondes du processus a retrouvé le thread AppKit principal dans
`FileTypeHostState::start → discover_sidecar_spec → hash_regular_file → File::open`. Les rapports sont conservés
sous `artifacts/validation/m1-clean-980dfd8-red/`. Cette découverte synchrone pendant le setup rendait le lancement
de la WebView dépendant d'un accès fichier optionnel ; la pile ne suffit pas à attribuer le blocage système à
une permission ou à un périphérique particulier.

Le setup programme désormais découverte, vérification d'intégrité et ouverture du catalogue dans le pool bloquant.
L'état partagé est immédiatement disponible et ne retient que la dernière génération terminée pendant cette
initialisation. La génération est transmise au coordinateur lorsque l'hôte est prêt ; un échec laisse la détection
désactivée. Le mutex protège uniquement cet état et l'admission, jamais les I/O d'initialisation. Trois tests
couvrent une découverte volontairement bloquée, le report borné des scans et la résolution vers prêt ou désactivé.
Le test de retour immédiat a été observé rouge avant déplacement de l'initialisation.

## Reproduire sur le Mac courant

Le dépôt fixe Rust 1.96 et Node 22.18+. Node 22.23.2/npm 10.9.2 sont disponibles sur ce Mac. Les commandes ci-dessous
sélectionnent explicitement cette installation, car les jobs Portly ne doivent pas dépendre du Node choisi par un
autre terminal. Adapter le chemin Node sur une autre machine.

Vérifier Portly, puis installer les dépendances verrouillées et l'outil local s'il manque :

```sh
portly status
job_id="$(portly temp 'export PATH=/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin:$PATH; npm ci --no-audit --no-fund && cargo fetch --locked && cargo install cargo-llvm-cov --version 0.8.7 --locked --root .cache/quality-tools' --path /Volumes/Dev/Code/Image-viewer --timeout 30m)"
portly wait "$job_id"
```

Le provisionnement peut accéder aux registres. Les gates du profil suivant sont ensuite exécutées hors ligne par
le runner. Préserver les anciens manifestes et les fichiers de benchmark avant de rejouer le même profil.

```sh
job_id="$(portly temp 'export PATH=/Volumes/Dev/Code/Image-viewer/.cache/quality-tools/bin:/Users/legoussejerome/.nvm/versions/node/v22.23.2/bin:$PATH; npm run quality:tools -- --strict-quality && INFINITE_VIEWER_E2E_PORT=15420 npm run verify:local -- --profile full --with-catalog-contention --with-rename-hard-kill' --path /Volumes/Dev/Code/Image-viewer --timeout 30m)"
portly wait "$job_id"
```

Vérifier que 15420 est libre avant ce run. `--plan` affiche les étapes sans les exécuter ; `--keep-going` est réservé
au diagnostic pour collecter plusieurs échecs dans un même rapport. Il ne transforme aucun échec en succès.

## Contrat de fermeture M1

Le profil comprend **51 étapes** : contrats, format, lint, types, tests frontend, couverture, React Doctor,
navigateur, Rust check/Clippy/tests/documentation, politiques de dépendances, build WebView/Tauri, concurrence
SQLite, reprise du renommage après arrêt forcé, E2E natifs et benchmarks optimisés.

Le résultat de référence est [le manifeste complet local](../artifacts/validation/local-gates-full.json). Vérifier :

- `platform=darwin`, `architecture=arm64` et une identité machine expurgée ;
- `gitSha` correspondant au candidat vérifié, `gitDirty=false`, `evidenceEligible=true` ;
- `withCatalogContention=true`, `withRenameHardKill=true` ;
- `passed=true`, 51 étapes vertes, zéro échec et zéro étape sautée ;
- le résultat détaillé navigateur et les trois phases natives (seed, verify, smoke) ;
- les rapports `smoke.json`, `ci.json`, `corpus-load.json` et `corpus-decode.json` du même SHA sous
  `artifacts/benchmarks/`, avec leurs budgets et leur validité vérifiés.

React Doctor peut conserver des avertissements de structure existants : consigner son score lorsqu'il est fourni, ses erreurs et ses
avertissements dans le bilan, sans présenter un code de sortie nul comme une absence de diagnostics.

Un run sur un arbre modifié reste diagnostique. Le profil doit être rejoué sur le commit propre pour produire la
preuve finale. Les rapports restent locaux et ignorés par Git ; la branche et les sources peuvent être inspectées
indépendamment de ces artefacts.

## Limites de cette baseline

M1 prouve les gates automatisées disponibles sur ce Mac. Il ne ferme pas les gestes physiques, VoiceOver, les écrans
à DPI différents, la veille réelle, la consommation attribuée au processus ou la distribution signée. Ces preuves
restent dans M2/M5/M6/D1–D3. La présence des fondations Capture/Delivery dans les tests de cœur ne prouve pas leur
intégration produit. Aucun résultat Linux ou Windows n'est déduit du run Mac.

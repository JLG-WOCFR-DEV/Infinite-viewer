# Contrat de vérification du runtime ONNX signé

Proposition technique pour P6 du [plan V1](2026-10-16-v1-execution-sol-6-1.md), à relire avant
de modifier les contrôles de production. Référence applicative : `d873cde`, documentation : `33cdce4`.
Le détecteur Magika doit charger la copie ONNX signée avec l’application, tout en refusant un composant
substitué. Le contrôle actuel exige l’empreinte amont ; la signature modifie cette empreinte.

La proposition conserve deux preuves distinctes : l’origine amont avant signature, puis l’identité
de l’éditeur et les empreintes exactes des fichiers distribués. L’application principale authentique
reste le point de départ ; sa propre vérification ne remplace pas Gatekeeper ni la notarisation.

## Comportement actuel

- Le [stager](../../scripts/stage-file-type-sidecar.mjs) vérifie les fichiers ONNX amont et leurs notices,
  construit le worker release et produit un inventaire version 1.
- Le [parseur d’inventaire](../../crates/file-type-runtime-inventory/src/lib.rs) exige une empreinte
  externe des octets du manifeste, puis un schéma strict. Il conserve une empreinte ONNX amont fixe.
  Le desktop ne consomme pas encore ce manifeste : il calcule lui-même l’empreinte observée du worker.
- Le [desktop](../../apps/desktop/src-tauri/src/file_type_host.rs) résout le worker dans `Contents/MacOS`
  et ONNX dans `Contents/Frameworks`. Les variables de remplacement restent actuellement acceptées
  en release ; le dossier de cache du dépôt est réservé au debug.
- Le [superviseur](../../crates/file-type-supervisor/src/lib.rs) vérifie les empreintes avant chaque
  lancement, puis lance le worker par chemin. Le [worker](../../crates/file-type-worker/src/main.rs)
  résout ONNX et le charge avec `ort::init_from`. Le processus hérite actuellement de l’environnement.

Ces constats décrivent le code présent. Les sections suivantes définissent les changements proposés.

Le [parseur pur version 2](../signed-runtime-inventory-v2.md) est préparé séparément dans la crate
d'inventaire. Il ne modifie pas le lancement du worker ni les contrôles version 1. La revue Astra,
l'adaptateur natif, l'ancre compilée et la recette signée restent à terminer avant activation.

## Diagnostic natif disponible

Le [rapport](../../artifacts/v1-finalisation/signed-runtime-contract-2026-10-17/first-run/summary.json)
provient de sept scénarios exécutés sans interface sur ce Mac arm64, en 5,504 secondes. Le programme
principal et le worker sont synthétiques ; ONNX est une copie du vrai runtime amont. Les signatures
sont ad hoc. Le test ne lance aucun des exécutables du paquet.

La sonde Rust appelle `SecStaticCodeCheckValidity` via `security-framework 3.7.0`, sans nouveau bloc
`unsafe`, avec `CHECK_ALL_ARCHITECTURES`, `STRICT_VALIDATE` et `CHECK_NESTED_CODE`. Chaque contrôle
utilise un objet natif neuf dans un processus neuf. Aucun accès réseau n’est demandé par les flags.

| Scénario                                                   | Intégrité native du paquet | Empreinte externe de l’inventaire |
| ---------------------------------------------------------- | -------------------------- | --------------------------------- |
| Copie de référence signée ad hoc                           | Acceptée                   | Identique                         |
| Un octet ONNX modifié                                      | Refusée, `-67061`          | Identique                         |
| Un octet du worker modifié                                 | Refusée, `-67061`          | Identique                         |
| Inventaire JSON modifié                                    | Refusée, `-67054`          | Différente                        |
| Inventaire supprimé                                        | Refusée, `-67054`          | Absent                            |
| ONNX supprimé                                              | Refusée, `-67054`          | Identique                         |
| ONNX altéré, inventaire recalculé et paquet resigné ad hoc | Acceptée                   | Différente                        |

L’exigence Developer ID avec un Team ID synthétique refuse les sept paquets. Ce résultat valide la
syntaxe et le refus ad hoc ; il ne démontre pas l’acceptation du vrai certificat, le rejet d’un autre
Team ID réel, le chargement dynamique avec Library Validation ou la résistance à une mutation concurrente.
Le runtime amont est inchangé. Les sources, commandes assainies et codes natifs sont conservés avec le rapport.

## Ordre de construction proposé

1. Partir d’un commit propre, avec le garde de compilation production actif. Vérifier les empreintes
   amont du runtime, du modèle et des notices avant toute copie ou modification. Conserver le manifeste
   de provenance version 1 comme preuve de staging ; il ne devient pas l’inventaire signé par conversion implicite.
2. Construire les workers release, placer les copies dans une zone d’assemblage contrôlée et terminer
   toute modification Mach-O nécessaire : chemins de chargement, rpaths et disposition finale.
3. Signer explicitement chaque composant avec le Developer ID Application prévu. Activer le hardened
   runtime pour les exécutables et conserver Library Validation. Aucun `--deep` pour signer.
4. Calculer les tailles et SHA-256 des composants signés. Produire un inventaire de distribution
   version 2, déterministe et borné, puis calculer le SHA-256 de ses octets exacts.
5. Compiler l’application principale en incorporant ce SHA-256, le Team ID attendu, l’identité du
   paquet et les identifiants des composants. Ces valeurs viennent de la recette contrôlée ; aucune
   découverte à partir de fichiers non authentifiés au lancement. Le worker n’incorpore pas ce manifeste,
   ce qui évite une dépendance circulaire entre son empreinte et celle de l’inventaire.
6. Assembler le paquet avec les composants et l’inventaire exacts, puis signer l’enveloppe applicative.
   Vérifier à nouveau toutes les empreintes finales. Si le bundler modifie ou resigne un composant après
   l’étape 4, arrêter : refaire l’inventaire et le build principal dans le bon ordre. Ne pas corriger
   seulement les empreintes du manifeste après compilation.
7. Vérifier l’ensemble, puis qualifier le chargement réel, l’installation, Gatekeeper et la notarisation
   dans les lots de distribution. Un ticket agrafé ne doit pas modifier les fichiers inventoriés ; le
   rapport final le vérifie au lieu de le supposer.

Apple décrit la [signature de l’intérieur vers l’extérieur](https://developer.apple.com/library/archive/documentation/Security/Conceptual/CodeSigningGuide/Procedures/Procedures.html).
Le [bundler Tauri 2.11.4](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.4/crates/tauri-bundler/src/bundle/macos/app.rs)
copie les composants puis les signe ; son [signer](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.4/crates/tauri-macos-sign/src/keychain.rs)
utilise `codesign --force`. Cette étape doit donc être contrôlée explicitement pour préserver l’inventaire.
L’[aide du CLI installé](../../artifacts/v1-finalisation/signed-runtime-contract-2026-10-17/tauri-assembly/summary.json)
confirme `bundle --no-sign`. À l’étape 6, proposer `tauri bundle --bundles app --no-sign`, vérifier
les copies, puis signer seulement l’enveloppe par la recette. Ce paquet intermédiaire reste interne ;
les contrôles de signature finale et de notarisation sont toujours requis. L’[assemblage non signé sur `54b8bd9`](../../artifacts/v1-finalisation/unsigned-app-2026-10-17/assembly-current/summary.json)
conserve les octets du programme principal, des deux workers et du runtime ONNX amont dans un vrai paquet
Tauri arm64. Il confirme cette étape de copie ; les composants Developer ID, l'enveloppe signée et le
chargement dynamique après signature restent à qualifier.

## Inventaire de distribution version 2

Conserver la version 1 et ses pins amont pour le développement. Ajouter un contrat explicitement nommé
pour la distribution signée macOS, sans booléen qui désactive les pins de la version 1 et sans extension
implicite à Windows ou Linux.

Le parseur reste pur et indépendant de Tauri, de Security.framework et des chemins locaux. Il exige
une `ExpectedManifestIdentity` fournie depuis le build principal ; cette empreinte n’est jamais calculée
depuis le manifeste reçu pour servir ensuite de valeur attendue.

Le schéma version 2 doit fixer la cible arm64, le profil production, le commit source, Magika 1.1.0,
ONNX 1.24.2, le modèle `standard_v3_3` et son empreinte connue. Pour chaque rôle autorisé, il contient
le nom stable, la taille et l’empreinte finale après signature. La provenance amont d’ONNX reste une
valeur distincte, comparée au pin connu ; elle ne prétend pas prouver à elle seule la transformation.
La preuve de cette transformation est le rapport d’assemblage et la confiance accordée à l’éditeur.

Préserver les limites actuelles : manifeste de 256 Kio, artefact de 512 Mio maximum, liste exacte et
ordonnée, noms autorisés, aucun champ inconnu, doublon, chemin ou URL. Les identifiants de signature
attendus viennent du code principal, et ne sont pas des critères choisis librement par le manifeste.
Inclure l’ensemble des empreintes finales dans une identité de build avec domaine de hachage versionné.
Faire dépendre l’identité de cache du détecteur de cette identité complète et du modèle : un changement
de runtime ou une nouvelle signature peut invalider le cache, ce qui est conservateur.
L’identité protocolaire du worker garde sa sémantique actuelle ; ne pas lui imposer le hash circulaire
de son propre binaire.

L’inventaire du détecteur couvre le worker Magika et ONNX. Le worker média et les notices doivent aussi
figurer dans l’inventaire global de livraison, avec des contrôles équivalents adaptés à leur rôle.

## Vérification au lancement

Un mode de distribution compilé explicitement sélectionne le vérificateur macOS. La seule absence de
`debug_assertions` ne doit pas transformer un build de développement en distribution authentifiée.
L’absence d’ancre, de Team ID ou d’identité valide refuse la construction de distribution ; le chemin
de développement conserve ses pins et ses fixtures sans devenir un secours automatique en production.

Depuis le chemin de l’exécutable principal, résoudre l’unique enveloppe `.app`, puis les emplacements
fixes des rôles. Refuser les fichiers absents, les redirections par liens symboliques dans les composants
contrôlés, les remontées de chemin et les chemins externes au paquet. Toute erreur rend le détecteur
optionnel indisponible sans bloquer le scan de bibliothèque.

Dans une tâche native hors du thread d’interface :

1. Vérifier l’enveloppe via Security.framework, toutes les architectures et le code imbriqué, sans
   ignorer les exécutables ni les ressources. Vérifier également chaque composant avec son identité
   propre ; la récursion du paquet ne prouve pas à elle seule que tous partagent l’éditeur attendu.
2. Imposer une exigence explicite contenant l’ancre Apple, le type Developer ID Application, le Team ID
   et l’identifiant attendu. Ne pas accepter simplement la designated requirement déclarée par le candidat.
3. Lire l’inventaire borné, vérifier son empreinte contre la constante compilée, puis analyser le schéma
   version 2. Vérifier tailles et empreintes de chaque composant avant de construire le `SidecarSpec`.
4. Refaire les vérifications nécessaires avant tout nouveau lancement, y compris après un crash.
   Une instance persistante déjà validée ne dispense pas d’authentifier le prochain processus.
5. Lancer par le chemin authentifié avec un environnement réduit aux besoins documentés. Éliminer
   les remplacements de sidecars et les variables d’injection ou de résolution de bibliothèques ;
   qualifier l’allowlist avec le vrai worker plutôt que d’hériter arbitrairement de l’environnement.

Gabarit d’exigence à instancier avec des valeurs compilées validées, jamais avec une chaîne fournie par
le manifeste ou l’environnement d’exécution :

```text
anchor apple generic
and identifier "EXPECTED_COMPONENT_IDENTIFIER"
and certificate 1[field.1.2.840.113635.100.6.2.6] exists
and certificate leaf[field.1.2.840.113635.100.6.1.13] exists
and certificate leaf[subject.OU] = "EXPECTED_TEAM_ID"
```

Les OID et le rôle du Team ID suivent [TN3127](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements).
Les valeurs sont citées et validées avant construction de l’expression. La version V1 prévue pour DMG
n’ajoute pas de branche d’acceptation Mac App Store ou Apple Development.

Conserver les erreurs sous forme de catégories finies telles que `SignatureUnavailable`,
`PublisherMismatch`, `InventoryMismatch`, `ArtifactMismatch` et `UnsupportedLocation`.
Les journaux n’exposent ni dictionnaires d’erreur système bruts, ni chemins, ni informations de trousseau.
L’API native peut bloquer ; sa durée, son annulation et son isolation doivent être mesurées sur le vrai
paquet sans prétendre interrompre une fonction synchrone par une simple deadline applicative.

## Limite des contrôles par chemin

Une vérification statique n’est valable que tant que les fichiers restent inchangés. Apple précise
la [condition d’absence de modification concurrente](<https://developer.apple.com/documentation/security/secstaticcodecheckvaliditywitherrors(_:_:_:_:)>).
Un hash, un `canonicalize` ou une seconde vérification ne rendent pas atomique la séquence
vérification, lancement puis `dlopen`. Le diagnostic ci-dessus ne mesure pas cette course.

Le hardened runtime conserve [Library Validation](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.cs.disable-library-validation),
qui exige des bibliothèques Apple ou du même Team ID. Cette propriété n’impose pas l’empreinte exacte
d’une version et ne résout donc pas seule une substitution concurrente par un ancien composant signé.

Pour la première livraison, la proposition suppose une application authentique sur un volume local,
hors mise à jour pendant son fonctionnement, sans processus hostile disposant du droit de modifier son
paquet. Les mises à jour attendent la fermeture des processus et remplacent le paquet complet.
Refuser les emplacements distants ou les dispositions non prises en charge ; des contrôles de droits
et de liens réduisent les erreurs mais ne prouvent pas l’absence d’un écrivain du même utilisateur.

La revue doit confirmer ce périmètre ou demander une stratégie d’exécution protégée avant implémentation.
Une garantie contre un écrivain hostile concurrent exige un mécanisme supplémentaire prouvé ; elle ne
peut pas être obtenue en ajoutant seulement un contrôle avant `Command::spawn`.

## Qualification requise

| Couche                    | Cas à prouver                                                                                                                                                                           |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Parseur pur               | Ancre absente ou différente, champ inconnu, mauvais schéma/cible/profil/modèle, doublon, taille et liste invalides, provenance amont fausse, identité de cache sensible au runtime      |
| Recette                   | Pins avant signature, modification Mach-O avant inventaire, refus d’une resignature tardive, ancre compilée exacte, composants stables après assemblage et agrafage                     |
| Vérificateur natif        | Vrai Developer ID accepté ; ad hoc, Apple Development, autre éditeur/identifiant, signature absente et composants altérés refusés                                                       |
| Résolution et supervision | Paquet déplacé, liens et chemins externes refusés, aucun fallback production, environnement hostile filtré, mutation avant relance refusée avec zéro lancement                          |
| Intégration réelle        | Worker release et ONNX resignés, PNG reconnu et publié au catalogue, crash/reprise, erreur d’authentification sans blocage du scan, exécution hors dépôt avec Library Validation active |
| Distribution              | CSP, notices, entitlements, installation, premier lancement, Gatekeeper, notarisation, migration et rollback selon P6–P8                                                                |

Les sept scénarios du diagnostic satisfont seulement la partie ad hoc et altération statique de cette
matrice. Les preuves de disposition précédentes restent valables pour leur périmètre ; elles ne deviennent
pas des preuves de chargement d’ONNX resigné. Aucun budget de performance ni gate V1 n’est assoupli.

## Décisions attendues de la revue Astra

La revue en lecture seule doit rechercher un contournement concret et trancher quatre points :
l’ordre de construction avec ancre compilée, la séparation version 1/version 2, la vérification de
l’origine de chaque composant et la portée assumée face aux mutations concurrentes. Elle doit aussi
indiquer où placer la vérification macOS pour la rejouer à chaque lancement sans coupler le cœur à Tauri.

Après cette revue, Sol 6.1 implémente par lots avec régressions : contrat pur, adaptateur natif,
intégration superviseur/worker, puis assemblage et qualification réelle. La signature Developer ID
et les demandes d’accès au trousseau attendent une recette concrète validée ; ce diagnostic n’en utilise aucun.

# Inventaire du détecteur signé macOS, version 2

Le type [`SignedMacOsInventory`](../crates/file-type-runtime-inventory/src/signed_macos.rs) prépare
le contrat de données du [runtime signé](plans/2026-10-17-signed-runtime-contract-review.md).
Il analyse des octets sans accès au disque, sans Tauri et sans appel à Security.framework.
Un résultat valide ne prouve ni la signature ni la présence d'un fichier. Ce parseur n'est pas encore
branché au lancement de production.

`parse(bytes, ExpectedManifestIdentity)` vérifie d'abord l'empreinte des octets contre une ancre
fournie par le programme principal authentique. En production, cette ancre doit être incorporée lors
du build ; la calculer à partir du manifeste reçu annulerait cette protection.
Le type version 1, ses pins amont et ses cibles existantes restent distincts. Aucun mode permissif,
conversion automatique ou booléen de contournement n'est ajouté.

## Champs acceptés

Le schéma est `infinite-viewer/file-type-runtime-inventory`, avec `schemaVersion: 2`.
Tous les champs sont obligatoires ; les champs inconnus et les clés JSON dupliquées sont refusés,
y compris dans les objets imbriqués.

| Champ                       | Valeur ou contrainte                                       |
| --------------------------- | ---------------------------------------------------------- |
| `component`                 | `infinite-viewer-file-type-sidecar`                        |
| `target`                    | `aarch64-apple-darwin` uniquement                          |
| `buildProfile`              | `release`                                                  |
| `sourceGitSha`              | 40 chiffres hexadécimaux minuscules, non tous nuls         |
| `magikaVersion`             | `1.1.0`                                                    |
| `onnxRuntimeVersion`        | `1.24.2`                                                   |
| `upstreamOnnxRuntimeSha256` | Pin amont macOS déjà utilisé par la version 1              |
| `buildIdentity`             | SHA-256 dérivé selon l'algorithme ci-dessous               |
| `descriptor`                | Identité protocolaire stable et identité de cache complète |
| `artifacts`                 | Deux objets exactement, worker puis runtime                |

Le manifeste est borné à 256 Kio. Chaque artefact contient uniquement `name`, `role`, `bytes` et
`sha256`. Les tailles sont des entiers de 1 à 512 Mio, inclus ; les empreintes sont 64 chiffres
hexadécimaux minuscules, non tous nuls.

| Position | `name`                   | `role`    |
| -------- | ------------------------ | --------- |
| 0        | `atlas-file-type-worker` | `sidecar` |
| 1        | `libonnxruntime.dylib`   | `runtime` |

Les empreintes des artefacts décrivent les fichiers après signature. Elles sont distinctes de la
provenance amont ONNX. La recette d'assemblage devra prouver le passage du fichier amont vérifié au
fichier signé inventorié. Le parseur seul ne peut pas établir cette transformation.
Les Team ID, identifiants de signature et chemins ne sont jamais des critères choisis par ce manifeste.

`descriptor` conserve les champs de la version 1 :

- `detectorId`: `magika` ; `protocolAdapterVersion`: version de la crate (`0.0.1` actuellement) ;
  `protocolModelVersion`: `standard_v3_3` ; `mode`: `high-confidence`.
- `binarySha256`: empreinte du worker de la position 0 ; `modelSha256`: pin du modèle Magika embarqué.
- `cacheAdapterVersion`: `<version>+signed-build.sha256.<buildIdentity>`.
- `cacheModelVersion`: `standard_v3_3+sha256.<modelSha256>`.

Une nouvelle signature ou un changement d'ONNX modifie donc l'identité de cache même si le worker et
le modèle restent identiques. L'identité du protocole worker reste stable et ne dépend pas de
l'empreinte du propre exécutable, ce qui évite une dépendance circulaire.

## Dérivation de l'identité de build

SHA-256 est alimenté dans cet ordre, sans sérialisation JSON intermédiaire :

1. Domaine ASCII `infinite-viewer/file-type-runtime-signed-macos-build-v2` suivi d'un octet nul.
2. Les onze chaînes suivantes, chacune UTF-8 puis un octet nul : schéma, composant, cible, profil,
   commit source, version Magika, version ONNX, identifiant détecteur, version adaptateur,
   nom du modèle, mode.
3. Les 32 octets du pin ONNX amont, puis les 32 octets du pin du modèle.
4. Pour chaque artefact dans l'ordre imposé : nom UTF-8 puis octet nul, rôle ASCII puis octet nul,
   taille sur huit octets en ordre big-endian, puis 32 octets d'empreinte finale.

Le vecteur synthétique des tests utilise le commit `0123456789abcdef0123456789abcdef01234567`,
un worker de 1 000 000 octets avec une empreinte composée de 64 `a`, et un runtime de
35 000 000 octets avec une empreinte composée de 64 `b`. Avec les constantes actuelles, le flux fait
464 octets et produit `2e601065e1bba8b0334b3339ad8d5c2c23ee8b1662cca84dc7523f92a4592c4a`.
Ce résultat vient d'un [calcul Python indépendant](../artifacts/v1-finalisation/signed-inventory-v2-2026-10-17/golden-vector.json) ;
ce vecteur ne représente aucun fichier réellement signé.

L'identité du manifeste est un autre SHA-256, calculé sur ses octets exacts, sérialisation comprise.
Une modification d'espacement garde l'identité sémantique de build, mais exige une nouvelle ancre
du manifeste. Un remplacement cohérent, dont toutes les empreintes internes ont été recalculées,
reste refusé avec l'ancre du manifeste précédent.

## Intégration encore nécessaire

La revue du contrat de signature, l'adaptateur Security.framework, l'ancre compilée dans le programme
principal, la vérification des fichiers à chaque lancement, l'environnement réduit du worker et la
recette d'assemblage restent à intégrer et qualifier. Ce contrat n'authentifie pas encore le worker
en production et ne résout pas la course entre vérification d'un chemin et exécution.

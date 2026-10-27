# Corpus de référence de la v2 (phase 2)

Ce dossier versionne seulement le manifeste du corpus réel (décision D7) : provenance, licence et SHA-256 de chaque
fichier. Les fichiers eux-mêmes restent hors du dépôt, sous la racine désignée par `INFINITE_VIEWER_V2_CORPUS`. Les
chemins du manifeste sont relatifs à cette racine.

- **R1 :** HEIC personnels, copiés par l'utilisateur dans un dossier dédié. Ils n'ont pas d'entrée de provenance
  publique, et aucun pixel ni chemin personnel n'entre dans le dépôt.
- **R2 à R6 :** jeux de conformance publics, proposés un par un et téléchargés seulement après accord.
- **Attribution :** les fichiers sous CC BY 4.0 portent leur attribution dans le champ `attribution`. Un rapport ou
  un document qui en montre un extrait la reprend.
- **Vérification :** `shasum -a 256` sur chaque fichier doit donner l'empreinte du manifeste.

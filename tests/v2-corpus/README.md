# Corpus de référence de la v2 (phase 2)

Ce dossier versionne seulement le manifeste du corpus réel (décision D7) : provenance, licence et SHA-256 de chaque
fichier. Les fichiers eux-mêmes restent hors du dépôt, sous la racine désignée par `INFINITE_VIEWER_V2_CORPUS`. Les
chemins du manifeste sont relatifs à cette racine.

- **R1 :** HEIC personnels, copiés par l'utilisateur dans un dossier dédié. Ils n'ont pas d'entrée de provenance
  publique, et aucun pixel ni chemin personnel n'entre dans le dépôt.
- **R2 à R6 :** jeux de conformance publics, proposés un par un et téléchargés seulement après accord.
- **Attribution :** les fichiers sous licence Creative Commons portent leur attribution dans le champ `attribution`.
  Un rapport ou un document qui en montre un extrait la reprend.
- **CC BY-SA 4.0 (fichiers fox de R3) :** le dépôt ne les redistribue pas. Une œuvre dérivée diffusée (une
  capture, un extrait) garde l'attribution et la même licence.
- **Lacunes de R3 :** aucun jeu public trouvé ne contient d'AVIF HLG ni d'AVIF HDR de 24 MP ou plus. L'utilisateur
  en exportera un.
- **Références de R4 :** les cas de la suite de conformance JPEG XL portent leur image décodée (`-reference`) et
  leur `test.json` (`-test`), avec la tolérance officielle (erreur RMS et erreur maximale) reprise dans le
  champ `tolerance`. La référence de `sunset_logo` est en 8 bits, plus grossière que sa tolérance en 10 bits.
- **Lacunes de R4 :** les fixtures PQ et HLG de jxl-rs sont synthétiques. Aucune photo HDR en JPEG XL ni
  fichier de 24 MP n'est public à notre connaissance ; l'utilisateur en exportera un.
- **Licence de R5 :** les fichiers de conformance ITU-T T.803 ne servent qu'à implémenter ou tester la conformance
  à JPEG 2000. Leur notice (`R5-copyright`) reste à côté des fichiers et accompagne toute copie.
- **Références de R5 :** les TIFF des fichiers JP2 sont en 8 bits, y compris pour `file6` (12 bits) et `file7`
  (16 bits). Les PGX des codestreams sont en 12 bits. La tolérance vient d'ISO/IEC 15444-4, telle qu'OpenJPEG
  l'applique.
- **Contrôles de R6 :** R6 n'a pas d'image de référence décodée. Les quatre EXR `Chromaticities` servent de
  référence mutuelle : bien interprétés, ils doivent s'afficher identiques. Le manifeste donne donc
  `R6-exr-rec709` comme `reference` aux trois autres. `Rec709` et `Rec709_YC` n'ont pas
  d'attribut `chromaticities` et valent donc BT.709 par défaut. `WideFloatRange` est compressé en PXR24, avec
  pertes sur les flottants 32 bits.
- **Licence de R6 :** les TIFF `flower` sont placés dans le domaine public par leur auteur (`README.txt` du
  dossier `depth`) ; `THIRD-PARTY.md` d'OpenImageIO-images range `libtiffpic` sous la licence libtiff.
- **Lacunes de R6 :** aucun TIFF n'a de profil ICC, aucun n'est en flottants et tous font 73 × 43 px. Le
  générateur synthétique couvre les flottants ; un export TIFF 16 bits ProPhoto de l'utilisateur couvrirait le
  reste.
- **Vérification :** `shasum -a 256` sur chaque fichier doit donner l'empreinte du manifeste.
- **Harnais :** `python3 scripts/v2-decode-conformance.py` vérifie chaque empreinte avant de décoder, compare
  chaque fichier à sa `reference` et écrit son rapport sous `artifacts/v2/conformance/`, sans chemin local.
- **Gate :** `python3 scripts/v2-gates.py corpus`, que lance le profil `v2`, passe ce harnais puis compare le
  chemin du worker au décodage en une étape sur chaque fichier. Il échoue si une image manque le critère 3 ou
  diffère. Sans `INFINITE_VIEWER_V2_CORPUS`, il sort avec le code 77 : le profil le marque « sauté » et son
  rapport dit que les photos n'ont pas été vérifiées.

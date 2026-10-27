# Phase 2 : décodage et couleur HDR

Date : 27 octobre 2026. Brouillon à relire : rien n'est commencé. Il suit la [roadmap v2](2026-10-27-v2-roadmap.md)
et l'[ADR 0035](../adr/0035-gpui-chrome-native-hdr-viewport.md). L'ordre est « macOS d'abord ».

## 1. Objectif et sortie

**Objectif.** Chaque format que le V1 sait ouvrir produit, pour la v2, une `DecodedImage` :

- RGBA f16 linéaire Rec.2020, sans écrêtage, avec 1,0 = 203 cd/m² ;
- son `SourceEncoding` (codec, profondeur, CICP ou ICC, pic de contenu) ;
- sa `GainMap` quand le fichier en a une.

Les pixels passent du media worker à l'app par une mémoire partagée, sans copie dans l'état du chrome. Un cache
garde les aperçus décodés, indépendants de l'écran.

**Critères de sortie** (tous requis) :

1. Aucun chemin de la v2 ne passe par `to_rgba8()`. Chaque wrapper a un test avec une fixture de plus de 8 bits.
2. Le V1 obtient exactement les mêmes octets qu'avant pour chaque fixture existante (gel, `AGENTS.md`).
3. Corpus de référence (D7) : ΔE2000 inférieur à 1 en SDR, et erreur relative en nits inférieure à 1 % en PQ et en
   HLG. Le spike de fidélité mesurait ΔE ≤ 0,69 et PQ ≤ 0,82 %.
4. Les gain maps ISO 21496-1 (JPEG Ultra HDR, AVIF `tmap`) et Apple (HEIC) sont lues et appliquées par la référence
   CPU de `decoded-image`.
5. Transport en mémoire partagée testé contre le plantage du worker, la troncature et le recyclage d'une génération.
6. Benchmark JSON de décodage (p50, p95, p99, max, échantillons, durée, SHA, machine) par format, sur 24 MP et
   100 MP. Il couvre aussi la mémoire de pointe du worker et le poids des codecs dans le binaire.
7. Gates : `npm run quality:v2` vert, et la suite `fast` du V1 inchangée.

## 2. Point de départ

| Élément           | État au 27 octobre 2026                                                                                                                                                 |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `decoded-image`   | Contrat figé (P1.3) : `DecodedImage`, `SourceEncoding`, `ColorSignal`, `GainMap`, formule de gain de référence                                                          |
| `color-core`      | Primaires, EOTF et OETF (sRGB, PQ, HLG), EETF BT.2390, Lab, ΔE2000 (P1.2)                                                                                               |
| Media worker      | Process séparé. Il décode le crate `image`, AVIF, JPEG XL, JPEG 2000, PSD, aperçus RAW, SVG, et HEIF par ImageIO                                                        |
| Sortie des codecs | 8 bits : `to_rgba8()` ou `into_rgba8()`, 17 appels dans 6 crates                                                                                                        |
| Couleur           | `moxcms` 0.8.1, qui écrête au gamut de destination                                                                                                                      |
| Robustesse        | `avif-rust` 0.0.6 et `jxl-oxide` 0.12 refusent des fichiers valides de 24 MP                                                                                            |
| Transport         | JSON et fichiers. Le lot L2 de Codex (canal binaire privé, « lease broker ») reste sur sa branche, arrêté à `37d3f48` ; sa variante en mémoire partagée n'est pas faite |
| Cache             | `cache-store` : fichiers adressés par BLAKE3, aperçus 8 bits du V1                                                                                                      |

**Contrainte du gel.** Les codecs et le worker servent aussi au V1. La sortie f16 s'ajoute donc à côté du chemin
8 bits, par de nouvelles fonctions et de nouveaux messages. Le V1 ne doit voir aucun changement de comportement, et
le critère 2 le vérifie.

## 3. Lots

### P2.0 Corpus et harnais de conformance — 2 j, puis D7

1. **Fixtures synthétiques versionnées**, produites par un générateur du dépôt à partir de valeurs f32 connues :
   - PNG 16 bits (sRGB, Display P3 par ICC, Rec.2020 PQ par cICP) ;
   - TIFF 16 bits et 32 bits flottants ;
   - EXR avec `chromaticities` ;
   - rampes, paliers, patchs hors gamut.
     Elles servent de tests aux wrappers et ne contiennent aucune photo.
2. **Corpus réel, hors dépôt** (D7) : les fichiers R1 à R6 de la liste manuelle. Ils viennent de toi ou de jeux de
   conformance publics, et rien n'est téléchargé sans ton accord, fichier par fichier. Le manifeste versionné
   (`tests/v2-corpus/manifest.json`) ne garde que l'empreinte, le format, la taille, la licence et les valeurs de
   référence, jamais un chemin local ni des pixels. R2 à R6 y sont depuis le 27 octobre 2026. Il leur manque une
   photo HLG en AVIF, une photo HDR en JPEG XL et un fichier de 24 MP : tu les exporteras toi-même. Il manque aussi
   un TIFF 16 bits avec un profil ICC à large gamut ; un export ProPhoto de ta part le couvrirait. Le JPEG 2000
   16 bits de taille photo sera généré par OpenJPEG, et le TIFF en flottants par le générateur, à partir des
   fixtures synthétiques.
3. **Harnais** `scripts/v2-decode-conformance` : décode chaque entrée et mesure ΔE2000 (SDR) et l'erreur en nits
   (PQ, HLG) contre la référence, puis écrit un rapport JSON sous `artifacts/v2/`. Les références viennent des
   valeurs de génération, d'ImageIO (macOS) ou des données des suites de conformance.

**Fin :** fixtures et harnais versionnés, corpus réel décrit par son manifeste, rapport de base sur le décodage
actuel (8 bits).

### P2.1 Gestion de la couleur vers l'espace de travail — 3 j

1. **CICP :** les primaires et transferts connus passent directement par `color-core`, sans `moxcms`.
2. **ICC matrix-shaper** (Display P3, Adobe RGB, ProPhoto, Rec.2020) : chemin TRC plus matrice dans `color-core`.
   Il remplace l'écrêtage de `moxcms` et garde les valeurs hors gamut.
3. **ICC à LUT :** `moxcms` vers une destination large (Rec.2020 linéaire, en flottant), avec un test de
   non-écrêtage.
4. **Sans profil :** sRGB supposé, noté `AssumedColor` dans `SourceEncoding`.
5. Tests ΔE2000 sur les fixtures de P2.0, et parité avec le spike de fidélité.

**Fin :** `color-core` sait passer de chaque signal déclaré vers l'espace de travail, et ses tests passent.

### P2.2 Étage de sortie f16 des codecs — 6 j

Pour chaque wrapper, une fonction `decode_working` renvoie une `DecodedImage`, à côté de la sortie 8 bits du V1.

| Famille                                                    | Travail                                                                                                     |
| ---------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| Crate `image` (PNG, TIFF, EXR, HDR, JPEG, WebP, GIF, BMP…) | Lecture en 16 bits ou en flottant quand le format le permet, puis P2.1. `chromaticities` EXR lues           |
| AVIF                                                       | PQ, HLG, 10 et 12 bits, sous-échantillonnage 4:2:0. Choix du décodeur : D10                                 |
| JPEG XL                                                    | Sortie flottante de `jxl-oxide`, PQ, HLG, `intensity_target`. Montée de version et robustesse à 24 MP : D11 |
| JPEG 2000                                                  | Chemin `components()` de hayro, 16 bits                                                                     |
| HEIC, HEIF (macOS)                                         | ImageIO en flottant à plage étendue, profil conservé                                                        |
| PSD, aperçus RAW, SVG                                      | Sortie f16 depuis leur source (8 ou 16 bits), sans gain de précision inventé                                |

- Chaque wrapper gagne un test avec une fixture de plus de 8 bits (`AGENTS.md`), et un test de non-régression V1 :
  mêmes octets 8 bits qu'avant.
- Les correctifs de robustesse (fichiers valides refusés) sont des correctifs de crates, avec leur test de régression.

**Fin :** critère de sortie 1, et les mesures du harnais en hausse sur chaque format.

### P2.3 Gain maps — 3 j

1. **JPEG Ultra HDR :** image secondaire par MPF, métadonnées XMP `hdrgm` et ISO 21496-1, gain multicanal.
2. **AVIF :** boîte `tmap`.
3. **HEIC :** gain map Apple et ISO 21496-1, par ImageIO, comparée à ImageIO.
4. Chaque lecteur produit une `GainMap` et ses `GainMapMetadata`, appliquées par la référence CPU de `decoded-image`.
   Le moteur de rendu les appliquera dans la passe de sortie (phase 3).

**Fin :** critère de sortie 4 sur R1 et R2 du corpus.

### P2.4 Transport en mémoire partagée — 4 j

1. **Point de départ :** relire la partie crate du lot L2 (`lease_broker.rs` et `lease_transport.rs` sur
   `codex/l2-lease-transport`). On en reprend la conception (baux, générations, acquittements), sans fusionner la
   branche ni le shell Tauri (D12).
2. **Variante en mémoire partagée** dans `media-protocol` et `media-worker` : régions nommées, en-tête versionné
   (taille, génération, somme de contrôle), pixels f16 et gain map. Nouveaux messages v2, à côté de ceux du V1.
3. **Tests :** plantage du worker en cours d'écriture, troncature, génération recyclée, bail expiré, fuite de
   région.
4. **Côté app :** la v2 lance son worker et reçoit des `DecodedImage` sans copie supplémentaire. Elle reste un
   process séparé (`AGENTS.md`).

**Fin :** critère de sortie 5.

### P2.5 Cache des aperçus décodés — 3 j

1. **Clé :** BLAKE3 du fichier, paramètres de décodage, version du pipeline couleur. Jamais l'écran : la gain map
   est stockée à part.
2. **Contenu :** aperçus f16 jusqu'à une arête à décider (D13), compressés sans perte, avec leur `SourceEncoding`
   et leur gain map. La pleine résolution n'est pas mise en cache sur disque. La compression GPU (BC6H) attend la
   phase 3.
3. **Budget disque et éviction**, en reprenant ce que `cache-store` fait déjà pour le V1, dans un espace séparé.

**Fin :** cache testé (corruption, version de pipeline changée, éviction), sans toucher au cache du V1.

### P2.6 Mesures et sortie — 2 j

1. **Harnais de P2.0** sur tout le corpus : critère de sortie 3.
2. **Benchmark de décodage** par format, sur 24 MP et 100 MP (critère de sortie 6). Les fixtures de grande taille
   sont générées, jamais des photos.
3. **Poids des codecs** dans le binaire `release-v2-thin`, comparé au budget de 25 Mo. Une révision du budget, si
   elle est nécessaire, demande les rapports bruts et ta décision.
4. **Mémoire de pointe du worker** sur une image de 100 MP.

**Fin :** critères de sortie 3, 6 et 7. Rapport publié sous `artifacts/v2/phase2-<date>/`.

## 4. Ordre et parallélisme

```text
P2.0 ──▶ P2.1 ──▶ P2.2 ──▶ P2.3 ──┐
   └───────────▶ P2.4 ──▶ P2.5 ───┴─▶ P2.6
```

- P2.4 et P2.5 (worker, protocole, cache) n'ont pas de fichiers en commun avec P2.1 à P2.3 (couleur, codecs). Ils
  peuvent avancer en parallèle.
- Total : environ 23 jours d'agent, sans compter l'attente des décisions D7 et D10 à D13.

## 5. Hors périmètre

- L'affichage des images décodées dans le viewport : c'est le renderer v2 de la phase 3. Si une vérification à l'œil
  est utile avant, l'app pourra montrer une image décodée à la place de la mire, en lecture seule.
- Les codecs propres à Windows et à Linux (WIC, libheif) : ils viennent avec les sessions Windows et Linux de la
  roadmap.
- Les nouveaux formats que le V1 n'ouvre pas.

## 6. Décisions

| #   | Décision                                     | Bloque                                                                                                                                                                      | Proposition                                                                                                                       |
| --- | -------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| D7  | Corpus de fichiers réels                     | **Décidée le 27 octobre 2026** : R1 = 2 ou 3 HEIC que tu copies dans un dossier dédié ; R2 à R6 = jeux de conformance publics, proposés un par un avant tout téléchargement | R1 : 2 ou 3 HEIC que tu copies dans un dossier dédié ; R2 à R6 : jeux de conformance publics, après ton accord, source par source |
| D10 | Décodeur AVIF                                | P2.2                                                                                                                                                                        | Mesurer d'abord la dernière version d'`avif-rust` et un décodeur basé sur dav1d. Choisir sur la robustesse à 24 MP et le poids    |
| D11 | Montée de `jxl-oxide`                        | P2.2                                                                                                                                                                        | La version la plus récente, si elle décode le corpus R4 ; montée isolée, avec sa mesure                                           |
| D12 | Reprise du lot L2                            | P2.4                                                                                                                                                                        | Reprendre la conception de la partie crate, sans fusionner la branche Codex ; la branche reste parquée (D3)                       |
| D13 | Arête maximale et budget disque du cache f16 | P2.5                                                                                                                                                                        | 2048 px et 2 Gio par défaut, à mesurer sur le corpus                                                                              |
| D14 | Budget de taille du binaire avec les codecs  | P2.6                                                                                                                                                                        | Décision sur les rapports bruts de P2.6                                                                                           |

## 7. Risques

| Risque                                                            | Parade                                                                                        |
| ----------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| Un changement de codec modifie la sortie du V1                    | Critère 2 : test d'octets identiques par fixture, dans la suite `fast` du V1                  |
| Les décodeurs Rust purs restent fragiles sur les gros AVIF et JXL | D10 et D11 mesurés avant tout câblage ; repli par ImageIO sur macOS pour les fichiers refusés |
| Le f16 double la mémoire du worker                                | Décodage par bandes pour le 100 MP, mesuré en P2.6                                            |
| Les références du corpus sont fausses                             | Deux sources indépendantes quand c'est possible (valeurs de génération et ImageIO)            |
| Le corpus réel contient des données personnelles                  | Manifeste sans chemins ni pixels ; fichiers hors dépôt, dans un dossier que tu désignes       |

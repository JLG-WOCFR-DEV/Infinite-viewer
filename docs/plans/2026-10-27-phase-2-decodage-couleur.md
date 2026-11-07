# Phase 2 : décodage et couleur HDR

Date : 27 octobre 2026, à jour au 7 novembre 2026. P2.0 à P2.6 sont faits ; les critères 3 et 4 attendent R1, et D12 et D13 ta décision. Le critère 7 est tenu. Il suit la [roadmap v2](2026-10-27-v2-roadmap.md)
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
3. **Harnais** `scripts/v2-decode-conformance.py` : décode chaque entrée et mesure ΔE2000 (SDR) et l'erreur en nits
   (PQ, HLG) contre la référence, puis écrit un rapport JSON sous `artifacts/v2/`. Les références viennent des
   valeurs de génération, d'ImageIO (macOS) ou des données des suites de conformance.

**Fin :** fixtures et harnais versionnés, corpus réel décrit par son manifeste, rapport de base sur le décodage
actuel (8 bits).

**Fait le 27 octobre 2026** (`7203cb0`). Le crate v2 `crates/v2-conformance` génère 8 fixtures en mémoire,
identiques octet pour octet à chaque exécution. Le dépôt versionne le générateur, pas les fichiers :
`v2-decode-conformance fixtures <dossier>` les écrit pour un outil externe (ImageIO, OpenJPEG). Les valeurs
attendues sont calculées à partir des échantillons réellement stockés : la quantification n'est jamais comptée
comme une erreur du décodeur. Le harnais lit aussi chaque fichier à pleine précision, et cette lecture mesure une
erreur nulle sur les 8 fixtures. Il vérifie l'empreinte de chaque fichier du corpus avant de le décoder.

Rapport de base sur `7203cb0` (`python3 scripts/v2-decode-conformance.py`, rapport local
`artifacts/v2/conformance/baseline-v1-8bit.json`), mesuré sur l'aperçu que le viewer V1 affiche (8 bits sRGB,
arête 4096) :

| Fixture                   | ΔE2000 max | Erreur de luminance HDR | Niveaux du dégradé |
| ------------------------- | ---------- | ----------------------- | ------------------ |
| `png8-srgb` (témoin)      | 0,00       | —                       | 14 / 14            |
| `png16-srgb`              | 0,18       | —                       | 14 / 256           |
| `png16-display-p3-icc`    | 6,83       | —                       | 14 / 256           |
| `png16-rec2020-pq-cicp`   | 36,56      | 98 %                    | 14 / 256           |
| `png16-rec2020-hlg-cicp`  | 26,09      | 80 %                    | 14 / 256           |
| `tiff16-prophoto-icc`     | 19,80      | —                       | 14 / 256           |
| `tiff32f-linear-srgb-icc` | 8,03       | 99 %                    | 6 / 256            |
| `exr16f-display-p3`       | 39,93      | 99 %                    | 6 / 164            |

Seul le témoin 8 bits remplit le critère 3 : le V1 écrête le gamut au sRGB, ignore cICP et écrête les hautes
lumières. Sur le corpus réel, 54 images sur 68 sont décodées. Le V1 refuse :

- les EXR à chrominance sous-échantillonnée (`*_YC`) et à canal unique (`WideFloatRange`) ;
- les TIFF RGB en 10, 12, 14 et 24 bits ;
- `p0_06.j2k` (4 composantes sous-échantillonnées) ;
- les références PFM et PGX, que le crate `image` ne lit pas.

Les 9 JP2 de R5 restent dans la tolérance ISO/IEC 15444-4 (au plus 2 codes d'écart, pour 4 permis). `XYZ.exr`
s'écarte de `Rec709.exr` de 6,5 ΔE2000 en moyenne : le V1 ignore l'attribut `chromaticities`.

**Bug du V1 trouvé en passant, corrigé le 28 octobre 2026 :** le décodage pleine résolution
(`decode_image_with_cancel`) refusait tout JPEG 2000. Il passait une arête de `u16::MAX` au codec JPEG 2000, qui en
refuse plus de 4096. Le codec a désormais une entrée pleine résolution (`decode_jpeg2000_image`), sans limite
d'arête, avec les mêmes limites d'octets et de pixels ; le media-worker l'appelle quand aucune arête n'est
demandée. Les octets de l'aperçu ne changent pas. Les tests de régression sont dans les deux crates.

### P2.1 Gestion de la couleur vers l'espace de travail — 3 j

1. **CICP :** les primaires et transferts connus passent directement par `color-core`, sans `moxcms`.
2. **ICC matrix-shaper** (Display P3, Adobe RGB, ProPhoto, Rec.2020) : chemin TRC plus matrice dans `color-core`.
   Il remplace l'écrêtage de `moxcms` et garde les valeurs hors gamut.
3. **ICC à LUT :** `moxcms` vers une destination large (Rec.2020 linéaire, en flottant), avec un test de
   non-écrêtage.
4. **Sans profil :** sRGB supposé, noté `AssumedColor` dans `SourceEncoding`.
5. Tests ΔE2000 sur les fixtures de P2.0, et parité avec le spike de fidélité.

**Fin :** `color-core` sait passer de chaque signal déclaré vers l'espace de travail, et ses tests passent.

#### Fait le 28 octobre 2026

Le calcul est dans `color-core`, sans dépendance nouvelle. La lecture des profils est dans un nouveau crate v2,
`color-management`, qui seul dépend de `moxcms`.

- **`color-core` :**
  - `adaptation` : Bradford et RGB vers XYZ pour des chromaticités quelconques ;
  - `tone_curve` : courbes ICC `curv` et `para`, types 0 à 4, prolongées hors de [0, 1] ;
  - `working` : `SignalColor` (CICP, sRGB nommé, chromaticités) et `MatrixShaper` (profils RGB et gris).

  Tout est en f64 et sans écrêtage. Les fonctions du V1 ne changent pas.

- **`color-management` :** `resolve(Declaration)` renvoie la conversion et le `ColorSignal`. Il ne refuse rien :
  une déclaration inutilisable donne sRGB, noté `AssumedColor`. L'ordre de priorité d'un profil ICC suit ICC.1 :
  - son tag `cicp` d'abord, ce qui couvre les profils PQ et HLG ;
  - ses tables `A2B`, converties par `moxcms` en f32 vers Rec.2020 linéaire ;
  - ses tags matrix-shaper ou gris.

  « Non spécifié » (code 2) vaut sRGB pour cette composante seulement.

- **Contrat `decoded-image` :** `ColorSignal` gagne deux variantes, `NamedSrgb` (chunk PNG `sRGB`, EXIF) et
  `Chromaticities` (`OpenEXR`). L'ajout est seulement additif.
- **Harnais :** la ligne `v2-color` convertit les échantillons pleine précision à partir des déclarations du
  fichier, sans ce que sait le générateur. Elle remplit le critère 3 sur les 8 fixtures :
  - ΔE2000 au plus 0,026, venant des colorants ICC en s15Fixed16 ;
  - erreur de luminance au plus 10⁻⁴ ;
  - tous les niveaux du dégradé conservés.

  Un test le garantit. Le spike de fidélité mesurait ΔE ≤ 0,69 après quantification ; ces conversions sont plus
  précises, et la quantification f16 arrive avec P2.2.

- **Limite connue :** `moxcms` 0.8.1 précalcule la chaîne `A2B` sur une grille de 33 points. Sur un profil à
  LUT, l'écart va jusqu'à ΔE2000 0,66 près du noir : c'est sous le critère, mais pas exact. Si le corpus réel
  montre des profils à LUT, un évaluateur `A2B` propre à `color-core` réglerait cela.

### P2.2 Étage de sortie f16 des codecs — 6 j

Pour chaque wrapper, une fonction `decode_working` renvoie une `DecodedImage`, à côté de la sortie 8 bits du V1.

| Famille                                                    | Travail                                                                                                                               |
| ---------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| Crate `image` (PNG, TIFF, EXR, HDR, JPEG, WebP, GIF, BMP…) | Lecture en 16 bits ou en flottant quand le format le permet, puis P2.1. `chromaticities` EXR lues                                     |
| AVIF                                                       | PQ, HLG, 10 et 12 bits, sous-échantillonnage 4:2:0. Décodeur : libdav1d avec le conteneur d'`avif-rust` 0.1.2, ImageIO en repli (D10) |
| JPEG XL                                                    | Sortie flottante de `jxl-oxide` 0.12.6 avec `rayon` (D11), PQ, HLG, `intensity_target`                                                |
| JPEG 2000                                                  | Chemin `components()` de hayro, 16 bits                                                                                               |
| HEIC, HEIF (macOS)                                         | ImageIO en flottant à plage étendue, profil conservé                                                                                  |
| PSD, aperçus RAW, SVG                                      | Sortie f16 depuis leur source (8 ou 16 bits), sans gain de précision inventé                                                          |

- Chaque wrapper gagne un test avec une fixture de plus de 8 bits (`AGENTS.md`), et un test de non-régression V1 :
  mêmes octets 8 bits qu'avant.
- Les correctifs de robustesse (fichiers valides refusés) sont des correctifs de crates, avec leur test de régression.

**Fin :** critère de sortie 1, et les mesures du harnais en hausse sur chaque format.

#### Fait le 28 octobre 2026, sans D10 ni D11

Un nouveau crate v2, `media-decode`, fournit `decode_working(octets)`, qui renvoie une `DecodedImage` f16. Les
échantillons gardent leur profondeur jusqu'à la conversion de `color-management`. Le media worker du V1 n'est
pas touché ; P2.4 le branchera sur ce crate.

| Famille                                  | Chemin                                                                                       |
| ---------------------------------------- | -------------------------------------------------------------------------------------------- |
| PNG                                      | Crate `png`, pour cICP, iCCP, sRGB, cLLI et eXIf ; 16 bits conservés                         |
| `OpenEXR`                                | Crate `exr`, pour `chromaticities` ; linéaire Rec.709 sinon                                  |
| TIFF, JPEG, WebP, GIF, BMP et les autres | Crate `image`, avec ICC et orientation ; un flottant sans profil est linéaire, pas sRGB      |
| JPEG 2000                                | `decode_jpeg2000_samples` : chaque composante à sa précision (jusqu'à 16 bits), boîte `colr` |
| PSD                                      | `decode_psd_samples` : composite en 16 bits, profil ICC de la ressource 1039                 |
| RAW                                      | Le plus grand JPEG embarqué, par le chemin JPEG (`largest_embedded_jpeg`)                    |
| SVG, SVGZ                                | Rendu à la taille intrinsèque, sRGB                                                          |

- **Codecs partagés avec le V1 :** chacun gagne une fonction à côté de ses entrées V1, qui ne changent pas.
  L'écrivain du composite PSD devient générique, et son instanciation `u8` reste le code du V1. Un test vérifie
  que l'aperçu V1 vaut l'arrondi de la sortie 16 bits.
- **Sources 8 bits par nature :** SVG (`resvg` rend en 8 bits) et l'aperçu RAW (un JPEG) n'ont pas de fixture
  plus profonde, contrairement à la règle d'`AGENTS.md`. Leur test vérifie qu'aucune précision n'est inventée : les
  mêmes valeurs que le V1, élargies.
- **Fixture JPEG 2000 16 bits :** générée localement avec OpenJPEG 2.5.4, depuis une rampe synthétique aux pas plus
  fins que 8 bits ; la provenance est dans `tests/fixtures/README.md`.
- **Arrondi f16 :** le f16 linéaire confond des niveaux voisins d'une source 16 bits (environ 0,05 % relatif). La
  vérification du dégradé compare donc avec ce que le f16 peut garder des valeurs attendues.
- **Harnais :** la ligne `v2-decode` remplit le critère 3 sur les 8 fixtures, avec un ΔE2000 d'au plus 0,045 et
  une erreur de luminance d'au plus 4·10⁻⁴. Sur le corpus, la v2 décode 37 images sur 68, contre 54 pour le V1.
  Elle refuse encore :
  - 10 AVIF, en attente du wrapper libdav1d (D10) ;
  - 6 JPEG XL, en attente du wrapper `jxl-oxide` (D11) ;
  - 6 références PFM et PGX ;
  - les TIFF en 10, 12, 14 et 24 bits ;
  - les EXR sous-échantillonnés et à canal unique ;
  - `p0_06.j2k`.

  Les TIFF, EXR et `p0_06.j2k` sont les mêmes refus que le V1, et appellent des correctifs de robustesse.

- **Comparaisons sur le corpus :**
  - les JP2 de R5 restent à moins de 0,26 ΔE moyen de leur référence, sauf `file5` (2,1). Ce fichier porte un profil
    ICC que la v2 applique, alors que la référence ISO contient les échantillons bruts ;
  - `XYZ.exr` ne s'écarte plus de `Rec709.exr` que de 0,019 ΔE en moyenne.

**Corrigé en passant, avec un test de régression chacun :**

- **Primaire à y = 0 :** une primaire peut avoir y = 0 ; le bleu des EXR encodés en XYZ est en (0, 0).
- **Colorimétrie OpenEXR :** les chromaticités `OpenEXR` sont absolues, sans adaptation chromatique. P2.1 adaptait
  le blanc, ce qui teintait `XYZ.exr`. Les profils ICC restent en colorimétrie relative, avec Bradford.
- **Date des profils ICC :** `moxcms` écrit l'heure courante dans l'en-tête ICC. Deux générations de fixtures à
  cheval sur une seconde différaient ; la date est désormais fixe (`GENERATOR_VERSION` 2).

**Constaté sur le V1, non modifié :** l'aperçu RAW agrandit un JPEG embarqué plus petit que l'arête demandée.

#### HEIC et HEIF par `ImageIO`, fait le 28 octobre 2026

- **Chemin :** `platform-image-codec` gagne `decode_apple_float` (macOS). `ImageIO` décode l'image principale, puis
  `ColorSync` la dessine dans un bitmap demi-flottant en `kCGColorSpaceExtendedLinearITUR_2020`. Le résultat arrive
  donc déjà dans l'espace de travail, sans écrêtage. La FFI CoreFoundation, `ImageIO` et CoreGraphics est écrite à
  la main dans ce seul module : le crate `imageio` ne fournit que du BGRA 8 bits, et ajouter `objc2-image-io`
  demandait un téléchargement. Le chemin V1 ne change pas.
- **Échelle HDR mesurée :** CoreGraphics place le blanc de référence à 1,0 pour le PQ comme pour le HLG, comme
  l'espace de travail. Sur la mire, 40 fois le blanc en PQ sort à 39,4, et 4,9 fois en HLG sort à 4,93. Aucune
  remise à l'échelle n'est donc nécessaire.
- **Fixtures :** trois HEIC 10 bits (sRGB, PQ, HLG), générées localement avec `sips` depuis les mires de P2.0.
  Leur provenance est dans `tests/fixtures/README.md`.
- **Corpus :** le HEIC à gain map de R2 se décode, et la v2 passe à 38 images sur 68. Hors macOS, HEIF répond
  `Deferred::Heif` jusqu'aux sessions Windows et Linux.
- **Écart connu :** ImageIO applique le gain HLG canal par canal au lieu de le calculer sur la luminance (BT.2100).
  Mesuré pendant D10 : les gris sont justes, mais les couleurs saturées vont jusqu'à ΔE 8. Pour corriger le HEIC
  HLG, il faudrait le dessiner dans son propre espace HLG, puis appliquer le gain BT.2100 par `color-management`.
- **Corrigé :** une photo SDR convertie par son profil ICC dépassait 1,0 d'un cheveu (1,0006) et passait pour du
  HDR. Un pic à moins d'un pas f16 du blanc reste SDR ; un test de régression couvre le cas.

#### Vitesse de conversion, faite le 28 octobre 2026

La conversion pixel par pixel en f64 coûtait environ une seconde par image de 24 MP. Les corrections :

- **`WorkingConversion::prepare` :** la conversion reçoit chaque rangée dans son type d'échantillon natif ;
- **sources entières :** une table par canal (256 ou 65 536 entrées, calculées avec la référence f64), puis la
  matrice en f32 ;
- **sources flottantes :** la courbe est évaluée par échantillon, et sautée quand elle est linéaire ;
- **HLG :** il garde la référence f64 par pixel, car son OOTF dépend de la luminance ;
- **profils à LUT :** un appel `moxcms` par rangée ;
- **parallélisme :** `media-decode` convertit des bandes de rangées en parallèle (`std::thread::scope`, jusqu'à 16
  fils, un seul sous 256 000 pixels).

Des tests maintiennent le chemin préparé à moins de 2·10⁻⁶ relatif de la référence. Ils couvrent chaque
conversion, chaque type d'échantillon et chaque disposition de canaux.

Mesure de bout en bout (`python3 scripts/v2-decode-conformance.py --bench`) : `decode_working`, 24 MP, 7
échantillons par cas, build release, Mac mini M4 à 10 cœurs. La machine était chargée par d'autres projets, avec une
moyenne de charge de 10,7 avant et de 29 après ; le gain est donc plutôt sous-estimé.

| Source 24 MP                | Avant (`c533fcc`), p50 / p95 / max | Après (`cdb0158`), p50 / p95 / max | Gain p50 |
| --------------------------- | ---------------------------------- | ---------------------------------- | -------- |
| PNG 8 bits, chunk sRGB      | 1081 / 1146 / 1163 ms              | 212 / 274 / 283 ms                 | × 5,1    |
| PNG 16 bits, ICC Display P3 | 937 / 971 / 977 ms                 | 130 / 156 / 159 ms                 | × 7,2    |
| PNG 16 bits, PQ par cICP    | 1821 / 2293 / 2365 ms              | 144 / 162 / 163 ms                 | × 12,7   |
| TIFF flottant, sans profil  | 419 / 447 / 451 ms                 | 74 / 115 / 117 ms                  | × 5,6    |
| JPEG 8 bits, sans profil    | 1045 / 1223 / 1227 ms              | 195 / 222 / 224 ms                 | × 5,3    |

Le reste du temps est surtout le décodage du conteneur (inflate PNG, JPEG). Les rapports bruts sont sous
`artifacts/v2/bench/` (`decode-before.json`, `decode-after.json`). P2.6 y ajoutera le 100 MP et la mémoire de pointe.

#### AVIF et JPEG XL, faits le 30 octobre 2026

- **AVIF (D10) :** `avif-rust` 0.1.2 lit le conteneur (`parse_rich_info` : grilles, boîtes `colr` nclx et ICC,
  alpha, `prem`, `clap`, `irot`, `imir`, `av1C`) ; libdav1d 1.5 décode l'AV1, lié par le crate
  `dav1d` 0.11.1. Une image seule utilise les fils de libdav1d ; les cellules d'une grille se décodent en
  parallèle. La conversion YUV → RGB 16 bits est la nôtre : chrominance bilinéaire à la position que déclare `av1C`
  (centrée si inconnue, comme libavif), matrice et plage du nclx avant celles du flux. L'ICC décrit la couleur quand
  il existe. `clli` donne le pic de contenu.
- **JPEG XL (D11) :** `jxl-oxide` 0.12.6 avec `rayon`, lu par `Render::stream`, qui applique l'orientation, ajoute
  l'alpha et compose les couleurs d'accompagnement. L'alpha associé est divisé.
- **Trois défauts de `jxl-oxide` contournés, chacun avec son test :**
  - **Gamut écrêté :** l'image XYB passe par du sRGB linéaire, écrêté à [0, 1] avant toute autre primaire. Le bleu
    Rec.2020 saturé sortait à 0,48 au lieu de 1,0 (libjxl : 1,000). Une image XYB est donc rendue en primaires sRGB,
    non écrêtée : linéaire en SDR, PQ signé en HDR, décodé par le wrapper.
  - **Sortie linéaire compressée :** quand `intensity_target` dépasse 255 cd/m², `jxl-oxide` ramène une sortie
    linéaire à 255 cd/m² ; libjxl garde 1,0 à `intensity_target`. Sur la mire XYB HLG, un gris sort à 0,721 au lieu
    de 0,203. Le chemin PQ l'évite.
  - **Correction du 31 octobre :** l'« OOTF inverse manquante en HLG » notée d'abord n'est pas confirmée. En sortie
    HLG comme en PQ, les gris de `jxl-oxide` égalent ceux de libjxl 0.12.0 ; seuls les primaires saturés
    diffèrent, à cause de l'écrêtage ci-dessus.
  - **Profil ICC :** `rendered_icc()` a de faux colorants ; le wrapper prend `original_icc()`.
- **Échantillons entiers hors plage :** le codage modulaire avec perte laisse des valeurs hors de [0, 1] (la moitié
  des pixels de `sunset_logo`, jusqu'à 1,41). Une image codée en entiers, hors XYB, est ramenée à sa plage
  nominale, comme le font la sortie entière de libjxl et ImageIO. C'était l'écart de 8,5 ΔE resté inexpliqué
  pendant D11.
- **Fixtures :** six mires AVIF et JPEG XL de plus de 8 bits (PQ 12 bits 4:4:4, HLG 10 bits 4:2:0 en plage
  limitée, ICC Display P3, JPEG XL sans perte, XYB HLG, modulaire avec perte), encodées localement avec `ffmpeg`,
  `sips` et `cjxl`. Leur provenance est dans `tests/fixtures/README.md`. La fixture libavif `alpha` + `irot`
  couvre l'alpha et la rotation.
- **Harnais :** la v2 décode 54 images du corpus sur 68, autant que le V1 (38 avant). Les 10 AVIF de R3 et les 6
  JPEG XL de R4 passent. Comparés à leur référence, R4 `spot` est à 0,001 ΔE moyen (34,4 avant) et `sunset_logo`
  à 0,13, au niveau d'ImageIO. Sur les mires, les JPEG XL sans perte remplissent le critère 3 (ΔE ≤ 0,04,
  luminance exacte). Les AVIF restent sous 1 ΔE, sauf la mire P3 de `ffmpeg`, dont l'encodeur étiquette mal les
  primaires ; leur erreur de luminance, de 1,5 à 3,7 %, dépasse le 1 % du critère, mais vient de l'encodage avec
  perte : tous les décodeurs de D10 ont la même.
- **Vitesse et mémoire, machine chargée (moyenne de charge 11 à 14) :** à 24 MP, 243 ms pour l'AVIF « caméra »,
  234 ms pour la grille de `sips`, environ 1,1 s pour le JPEG XL (contre 540, 780 et 2 500 ms pour les prototypes
  de D10 et D11). La mémoire de pointe monte à 678 Mio pour l'AVIF 24 MP, et 5,5 Gio pour le JPEG XL 100 MP. Le
  budget est pour P2.6.
- **Pas de téléchargement :** les crates venaient du cache de Cargo, résolus hors ligne. libdav1d était alors celui
  de Homebrew ; il est embarqué depuis le 31 octobre (ci-dessous).
- **Refus restant d'`avif-rust` :** l'AV1 en plusieurs tuiles des grands AVIF « caméra » n'a pas pu être reproduit
  sur une petite fixture ; le harnais de D10 le couvre avec les fichiers de 24 et 100 MP.

#### Correctifs de robustesse, faits le 30 octobre 2026

- **TIFF de 10, 12, 14, 24 et 32 bits :** le crate `image` refuse les quatre premières profondeurs. Il lit aussi
  les échantillons entiers de 32 bits comme des flottants non normalisés : la v2 saturait, à 65 504 du fichier
  16 bits au pire. Un lecteur `packed_tiff` les prend en charge : étiquettes par `tiff` 0.11.3, bandes ou tuiles
  décompressées (sans compression, PackBits, LZW, Deflate), échantillons lus comme libtiff les range (flux de bits
  poids fort d'abord, ou octets dans l'ordre du fichier pour 24 bits). Le prédicteur horizontal reste refusé à ces
  profondeurs, comme dans libtiff, et les entiers de 64 bits aussi. Le contrat de `decoded-image` accepte
  maintenant une source entière jusqu'à 32 bits (16 auparavant).
- **TIFF, vérification :** l'image de test de libtiff, du domaine public, à chaque profondeur, dont deux
  réécritures de `tiffcp` (petit-boutiste, en tuiles LZW et en PackBits). Chacune égale le fichier 16 bits à un
  code près de la précision de ses données.
- **`OpenEXR`, canaux choisis par leur nom :** un R, G ou B manquant vaut 0 ; un canal seul ou la luminance Y
  seule donnent du gris, comme dans `ImageIO` et `OpenImageIO`. `WideFloatRange` (un canal G seul) se décode
  donc.
- **Bug trouvé en passant :** la couleur `OpenEXR` est prémultipliée par l'alpha, et le lecteur ne la divisait
  pas. C'est corrigé, avec un test de régression.
- **`OpenEXR` en luminance et chrominance (Y, RY, BY) :** `exr` 1.74 refuse la chrominance sous-échantillonnée dès
  la validation de l'en-tête. Sur macOS, ces fichiers passent par `ImageIO`, qui les lit avec `OpenEXR`.
  - La nouvelle fonction `decode_apple_float_samples` de `platform-image-codec` rend ses échantillons flottants
    avant toute conversion de couleur. Les `chromaticities` sont lues dans l'en-tête par le lecteur.
  - Le chemin habituel, dessiné par `ColorSync`, s'écarte de 13,6 % sur `XYZ.exr` : `ImageIO` l'étiquette XYZ D50
    et adapte le blanc E. Le nouveau chemin évite cette adaptation.
  - **Vérification :** sur deux mires générées avec `OpenEXR` 3.5.2 (Rec.709, et XYZ blanc E avec alpha), le
    décodage égale celui de `RgbaInputFile`. Sur le corpus, `Rec709_YC` et `XYZ_YC` sont à 1,17 et 1,18 ΔE
    moyen de `Rec709.exr` à pleine résolution, et jusqu'à 62 sur les contours. Cet écart est la perte du
    sous-échantillonnage.
  - **Hors macOS,** ces fichiers restent refusés.
- **`p0_06.j2k` reste refusé :** il utilise une région d'intérêt (marqueur RGN, décalage de 11 dans l'en-tête
  principal et de 9 dans celui de la tuile, sur la composante 0). hayro 0.4.1 n'implémente pas les régions
  d'intérêt :
  - il refuse un RGN dans l'en-tête d'une tuile ;
  - il ignore un RGN dans l'en-tête principal, et décode alors faux sans erreur. Vérifié le 31 octobre en
    déplaçant le RGN de la tuile de `p0_06.j2k` dans l'en-tête principal, ce qui garde le sens du fichier
    (OpenJPEG le décode à l'identique) : la composante 0 de hayro s'écarte de la référence de 2 741 au plus, pour
    une tolérance de 635.

  Aucun autre fichier du corpus n'a de RGN. Le correctif est déjà fusionné en amont (PR n° 1399, et n° 1400 pour
  les composantes sous-échantillonnées, le 10 octobre), mais pas encore publié : la dernière version reste 0.4.1.

- **Harnais (`p2-2-robustness`, sur `87e2ee0`) :** la v2 décode 61 images du corpus sur 68 (54 avant), contre 54
  pour le V1. Restent `p0_06.j2k` et les six références PFM et PGX, qui ne sont pas des formats du produit.
- **Rapport de base régénéré :** le rapport local `baseline-v1-8bit.json` a été écrasé par erreur le 30 octobre,
  par une exécution sans le corpus. Il a été régénéré sur `87e2ee0`, avec le corpus. Ses chiffres V1 sont ceux du
  tableau ci-dessus, inchangés ; seule la provenance `7203cb0` est perdue.

#### libdav1d embarqué, fait le 31 octobre 2026

- **Pourquoi pas la dylib de Homebrew :** elle exige macOS 27.0, le système qui l'a compilée, alors que le minimum
  provisoire du produit est macOS 14. Un binaire précompilé par Homebrew n'a pas non plus de provenance
  reproductible.
- **Construction :** `sh scripts/build-libdav1d.sh` télécharge les sources de dav1d 1.5.4, la version mesurée pour
  D10, et de meson 1.12.1, avec l'accord de l'utilisateur. Il vérifie leurs SHA-256 (ceux des formules Homebrew)
  avant toute exécution.
  - meson tourne depuis son archive, sans installation.
  - La bibliothèque statique est compilée en release, assembleur NEON compris, pour macOS 11.0 : c'est la cible
    par défaut de rustc pour arm64, si bien que la bibliothèque ne relève le minimum d'aucun binaire. Elle
    s'installe dans `target/libdav1d/1.5.4/`, avec sa licence (BSD-2-Clause).
  - La construction prend environ 8 s. Une seconde exécution ne refait rien, et les archives vérifiées sont
    gardées pour ne pas les retélécharger.
- **Lien :** `.cargo/config.toml` donne à `system-deps` le chemin de la bibliothèque et un lien statique, sans
  pkg-config. Les autres crates `-sys` ne sont pas touchés, et une variable déjà définie dans l'environnement
  garde la main.
- **Vérification :**
  - le harnais de conformité et les tests de `media-decode` ne chargent plus aucune libdav1d dynamique, et
    restent à macOS 11.0 ;
  - le test `static_libdav1d` le vérifie avec `otool -L` à chaque exécution ;
  - aucun binaire du produit ne lie encore `media-decode` : l'app v2 le liera par son worker, en P2.4.
- **Limites :**
  - seul arm64 est construit ; un build Intel demanderait `nasm` ;
  - la notice BSD-2 de dav1d entre dans les notices de distribution v2, en phase 7.

**Reste pour P2.2 :**

- les signalements en amont, rédigés dans `docs/plans/2026-10-31-signalements-amont.md` et à envoyer avec accord :
  `jxl-oxide` et `avif-rust`. Celui de hayro est sans objet, puisque c'est déjà corrigé en amont ;
- la mesure du temps de décodage à 24 et 100 MP, en P2.6.

### P2.3 Gain maps — 3 j

1. **JPEG Ultra HDR :** image secondaire par MPF, métadonnées XMP `hdrgm` et ISO 21496-1, gain multicanal.
2. **AVIF :** boîte `tmap`.
3. **HEIC :** gain map Apple et ISO 21496-1, par ImageIO, comparée à ImageIO.
4. Chaque lecteur produit une `GainMap` et ses `GainMapMetadata`, appliquées par la référence CPU de `decoded-image`.
   Le moteur de rendu les appliquera dans la passe de sortie (phase 3).

**Fin :** critère de sortie 4 sur R1 et R2 du corpus.

#### Fait le 6 novembre 2026

- **Référence CPU (`decoded-image`) :** `DecodedImage::with_gain_map_applied(headroom)` applique la gain map à toute
  l'image. Elle rééchantillonne la carte en bilinéaire et applique le gain dans les primaires d'application, puis
  revient à l'espace de travail. `color-management` donne les primaires d'une source (`Resolved::primaries`).
- **JPEG :** l'index MPF localise l'image secondaire. Ses métadonnées viennent du segment ISO 21496-1, sinon du
  XMP `hdrgm`, sinon de celui d'Apple. La gain map suit l'orientation EXIF de l'image.
- **Apple :** le gain d'Apple, `1 + (H - 1) · EOTF(s)`, n'est pas une courbe ISO. Ses échantillons sont réencodés
  pour que la formule ISO donne ce gain à plein poids. `H` vient du XMP (`HDRGainMapHeadroom`), ou du MakerNote
  (tags 33 et 48) pour les fichiers anciens : la formule publiée donne 8, le headroom que rapporte ImageIO.
- **AVIF :** `avif-rust` lit les métadonnées `tmap` mais garde privées les données AV1 de la gain map. Un petit
  lecteur de boîtes (`iinf`, `iref`, `iloc`, `iprp`) les retrouve, et libdav1d les décode, conformément à D10.
- **HEIC (macOS) :** `apple_gain_map`, dans `platform-image-codec`, lit la donnée auxiliaire d'ImageIO, ISO d'abord,
  Apple ensuite, avec ses métadonnées en XMP.
- **Gain map illisible :** l'image garde sa base, sans erreur.
- **Deux bugs trouvés :**
  - **Signe du poids :** une base HDR prend ses gains avec un poids négatif, car les gains stockés vont toujours
    vers le plus grand headroom. La paire `seine` de libavif l'a montré : le pic sortait à 8,9 au lieu de 1,5.
    `GainMapMetadata::weight` rend maintenant une valeur signée.
  - **Plantage dans `platform-image-codec` :** `Owned::new` libérait le NULL qu'ImageIO renvoie pour un objet
    absent, ce qui arrête le processus. Le chemin HEIC de la v2 y était exposé. C'est corrigé, avec un test.

Écart à ImageIO (`decode_apple_float_hdr`), sur `p2-3-gain-maps` (`970d3f2`), à plein headroom :

| Fichier                     | Gain map             | Erreur relative moyenne | ΔE2000 moyen | Pic, nous / ImageIO |
| --------------------------- | -------------------- | ----------------------- | ------------ | ------------------- |
| R2 Pixel 01                 | `hdrgm`, 1 canal     | 0,47 %                  | 0,50         | 6,30 / 6,32         |
| R2 Pixel 03                 | `hdrgm`, 1 canal     | 0,73 %                  | 0,59         | 6,31 / 6,32         |
| R2 Pixel 05                 | `hdrgm`, 1 canal     | 0,48 %                  | 0,42         | 4,61 / 4,62         |
| R2 Apple récent             | Apple, XMP           | 0,72 %                  | 0,51         | 2,53 / 2,54         |
| R2 Apple ancien             | Apple, MakerNote     | 0,99 %                  | 0,55         | 4,04 / 4,09         |
| R3 `seine`, base SDR        | ISO `tmap`, 3 canaux | 0,89 %                  | 0,77         | 2,42 / 2,43         |
| R3 `seine`, base HDR (base) | ISO `tmap`, 3 canaux | 1,00 %                  | 0,95         | 3,70 / 3,90         |

- **Fixtures :** quatre images écrites par ImageIO (Apple en HEIC, ISO en HEIC, JPEG et AVIF), à moins de 2 %
  d'ImageIO. Leur test tourne à chaque exécution. Le test sans plateforme vérifie aussi les métadonnées JPEG et AVIF.
- **Paire `seine` :** ces deux fichiers portent les mêmes deux rendus, la base échangée. Chacun, poussé vers son
  alternative, s'écarte de la base de l'autre de 5 % (ΔE 2,3 à 2,4). La carte est compressée et plafonnée à 2^1,28
  par ses métadonnées, alors que la base HDR monte à 3,7 : l'écart ne se réduit pas à du bruit de décodage. C'est la
  seule vérification du sens HDR vers SDR, qu'ImageIO ne rend pas.

**Limites :**

- **Critère 4 encore ouvert :** R1, les HEIC de l'utilisateur, n'est pas disponible. La gain map Apple en HEIC n'est
  vérifiée que sur une fixture écrite par ImageIO, pas sur une photo d'iPhone.
- **R2 `gainmap_hevc_16x16.heic` :** ImageIO n'expose pas sa gain map, et nous n'avons pas de décodeur HEVC. Le
  fichier se lit sans gain map. Les HEIC ISO écrits par ImageIO, eux, se lisent.
- **HEIC hors macOS :** toujours différé, comme tout HEIF.
- **HEIC multicanal :** seul le format `L008` (gris 8 bits) d'ImageIO est lu. Une gain map HEIC en couleur garderait
  sa base.
- **`hdrgm` à base HDR :** laissée de côté, faute de fichier pour vérifier la convention d'Adobe, qui semble différer
  du poids signé d'ISO.
- **AVIF :** une gain map en grille, ou une image avec `clap`, garde sa base. Aucun fichier du corpus n'est concerné.
- **Rendu :** la référence CPU est un outil de mesure. L'application en temps réel appartient à la passe de sortie
  (phase 3).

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

#### Fait le 6 novembre 2026, transport

- **Écart au plan :** le code est dans deux nouveaux crates v2, pas dans `media-protocol` et `media-worker`. Ces deux
  crates sont dans le périmètre gelé du V1, et y ajouter `media-decode` y ferait entrer libdav1d. `decode-worker` est
  le process séparé. `media-transport` porte les régions, les baux et le client ; il ne lie aucun codec, donc l'app
  n'en chargera aucun.
- **D12 :** appliquée telle que proposée, à confirmer. La conception du lot L2 est reprise (baux, générations,
  responsabilité de chaque côté), sans aucun code de sa branche, qui reste parquée.
- **Baux :** l'hôte attribue un des 8 emplacements nommés, avec une génération qui ne se répète jamais dans une
  session. Ce nombre borné rend les noms connus, donc supprimables : POSIX ne sait pas les lister.
- **Région :** en-tête versionné (session, génération, tailles, CRC-32), description de l'image en JSON, pixels f16
  alignés sur une page, gain map. L'état « complet » s'écrit en dernier, avec un ordre mémoire `release`.
- **Lecture sans copie :** l'hôte mappe la région, retire son nom aussitôt, puis la vérifie contre son bail.
  `DecodedImage` et `GainMap` tiennent désormais un `SampleBuffer` (possédé, ou plage d'une mémoire partagée) et lisent
  la région sur place. Le worker copie une fois, de son `Vec` vers la région.
- **Nettoyage :** le nom ne vit qu'entre la création et le mappage. Si le worker meurt, l'hôte retire les noms de la
  session. Si l'hôte meurt, le worker les retire quand son stdin se ferme. Si les deux meurent, le démarrage suivant
  les retire grâce au fichier de session.
- **Mesure :** une région de 100 MP (800 Mo) se publie en 209 ms et s'ouvre, CRC compris, en 18 ms, en release.
  Le budget est pour P2.6.

| Critère 5, testé                                 | Résultat attendu et vérifié                                    |
| ------------------------------------------------ | -------------------------------------------------------------- |
| Worker tué après l'en-tête ou en pleine écriture | `WorkerExited`, aucun nom restant, un nouveau worker repart    |
| Worker tué avant son rapport, région complète    | `WorkerExited`, aucun nom restant                              |
| Troncature                                       | `Truncated`                                                    |
| Région inachevée, somme fausse, autre session    | `Incomplete`, `Corrupted`, `ForeignSession`                    |
| Génération recyclée                              | `StaleGeneration`                                              |
| Bail expiré, réponse tardive                     | `LeaseExpired`, réponse ignorée, aucun nom restant             |
| Emplacement réattribué pendant l'ancien travail  | Le nouveau bail réussit, l'image est exacte, aucun nom restant |
| Hôte disparu, ou les deux processus              | Le worker nettoie ; sinon le démarrage suivant nettoie         |
| Description qui viole le contrat                 | Refusée par les constructeurs de `decoded-image`               |

Les pannes sont injectées dans le vrai binaire du worker (fonction `fault-injection`, jamais dans un build produit).
Les 13 tests de bout en bout passent 10 fois sur 10 au repos, et 5 fois sur 5 avec tous les cœurs saturés.

**Limites :**

- **L'app ne lance pas encore le worker.** Rien dans la v2 n'affiche d'image avant la phase 3, et lancer un process
  inutile pèserait sur les budgets de démarrage. `DecodeClient` et `ClientOptions::beside_executable` sont prêts pour
  la phase 3. Ce point 4 du lot reste donc à brancher.
- **macOS et Linux seulement :** Windows répond `Unsupported`, en attendant sa session. Linux n'est vérifié que par
  le contrôle croisé, sans exécution.
- **Pas de relance automatique :** quand le worker meurt, `DecodeClient` l'annonce, et l'appelant en crée un nouveau.
  Le choix (combien de relances, quels fichiers en quarantaine) revient au consommateur.
- **Pas d'annulation :** un travail expiré continue dans le worker jusqu'au bout. S'il publie dans un emplacement déjà
  réattribué au moment où le nouveau bail publie, ce dernier échoue en `StaleGeneration` : une erreur, jamais une
  mauvaise image.
- **Worker compromis :** l'hôte vérifie tout ce qu'il reçoit, mais un worker compromis qui garde sa région ouverte
  pourrait la modifier après le contrôle, ou la raccourcir sous Linux, ce qui ferait planter l'hôte. macOS interdit de
  raccourcir ces régions.

### P2.5 Cache des aperçus décodés — 3 j

1. **Clé :** BLAKE3 du fichier, paramètres de décodage, version du pipeline couleur. Jamais l'écran : la gain map
   est stockée à part.
2. **Contenu :** aperçus f16 jusqu'à une arête à décider (D13), compressés sans perte, avec leur `SourceEncoding`
   et leur gain map. La pleine résolution n'est pas mise en cache sur disque. La compression GPU (BC6H) attend la
   phase 3.
3. **Budget disque et éviction**, en reprenant ce que `cache-store` fait déjà pour le V1, dans un espace séparé.

**Fin :** cache testé (corruption, version de pipeline changée, éviction), sans toucher au cache du V1.

#### Fait le 6 novembre 2026

- **Crate :** `preview-cache`, un crate v2 à la racine propre. Il réutilise le stockage de `cache-store` (écriture
  atomique, listage, suppression sûre), qui gagne une fonction `write_relative`, sans changer son comportement pour
  le V1.
- **Clé :** BLAKE3 du fichier, arête maximale, `PIPELINE_VERSION`. Rien sur l'écran.
- **Aperçu :** moyenne de surface en lumière linéaire, prémultipliée par l'alpha. La gain map reste à part, non
  appliquée, et ne dépasse pas la taille de l'aperçu. L'aperçu garde le headroom de l'image complète.
- **Compression sans perte :** chaque échantillon est prédit depuis son voisin de gauche, les octets hauts et bas sont
  séparés, puis Deflate compresse des bandes en parallèle (niveau 1). `flate2` était déjà dans le projet.
- **Entrée endommagée :** un BLAKE3 couvre toute l'entrée. Une entrée qui échoue est supprimée et compte comme un
  défaut de cache, jamais comme une erreur ni comme une image fausse.
- **Éviction :** les entrées les moins récemment utilisées partent d'abord, d'après la date du fichier, qu'une
  lecture rafraîchit. Le total est recompté depuis le disque.
- **Version de pipeline :** les entrées d'une autre version sont supprimées à l'ouverture. `AGENTS.md` impose de
  relever `PIPELINE_VERSION` à tout changement des échantillons.

Mesures de D13 (`cache-p2-5-d13`, `1784557`, 9 échantillons, machine chargée, moyenne de charge de 8 à 13) :

| Arête   | Taille d'aperçu 12 Mpx | Entrée, photos Pixel | Part du brut | Écriture p50 | Relecture p50 | Aperçus dans 2 Gio |
| ------- | ---------------------- | -------------------- | ------------ | ------------ | ------------- | ------------------ |
| 1024 px | 1024 × 771             | 3,6 à 4,7 Mo         | 57 à 75 %    | 33 à 38 ms   | 8 à 9 ms      | 450 à 590          |
| 2048 px | 2048 × 1542            | 12,8 à 17,0 Mo       | 51 à 67 %    | 66 à 78 ms   | 26 à 29 ms    | 125 à 165          |
| 3072 px | 3072 × 2313            | 27,5 à 36,9 Mo       | 48 à 65 %    | 113 à 137 ms | 46 à 54 ms    | 55 à 75            |

- **D13 :** 2048 px et 2 Gio sont appliqués par défaut, comme proposé. **Le volume est à arbitrer :** 2 Gio ne tiennent
  qu'environ 140 photos, parce que le bruit d'une photo se compresse mal sans perte. Deflate niveau 6 ne gagne que 10
  à 14 %, pour une écriture trois fois plus lente. Le budget est un paramètre de `PreviewCache::open`, sans
  conséquence sur le format. BC6H, en phase 3, changera ce calcul (8 bits par pixel, avec perte).
- **Ce que le cache rapporte :** une relecture à 2048 px prend moins de 30 ms, contre 240 ms pour décoder un AVIF de
  24 MP et 1,1 s pour un JPEG XL. Pour un JPEG de 12 MP, décodé en 60 ms, le gain est faible.
- **Pas encore branché :** ni le worker ni l'app n'utilisent le cache, faute de consommateur avant la phase 3. Le
  crate est testé seul, avec 15 tests, et le banc l'exerce sur de vraies photos.

### P2.6 Mesures et sortie — 2 j

1. **Harnais de P2.0** sur tout le corpus : critère de sortie 3.
2. **Benchmark de décodage** par format, sur 24 MP et 100 MP (critère de sortie 6). Les fixtures de grande taille
   sont générées, jamais des photos.
3. **Poids des codecs** dans le binaire `release-v2-thin`, comparé au budget de 25 Mo. Une révision du budget, si
   elle est nécessaire, demande les rapports bruts et ta décision.
4. **Mémoire de pointe du worker** sur une image de 100 MP.

**Fin :** critères de sortie 3, 6 et 7. Rapport publié sous `artifacts/v2/phase2-<date>/`.

#### Fait le 6 novembre 2026

Rapport sous `artifacts/v2/phase2-2026-11-06/` : `report.md`, `measures-p2-6.json` (`00a4239`, poids à `f41f723`) et
`p2-6-corpus.json` (`5e0047d`).

**Critère 3 sur le corpus.** Il manquait une référence aux fichiers PQ et HLG du corpus : seules les mires
synthétiques mesuraient le HDR. Le harnais compare maintenant chaque fichier décodé à ImageIO, lit les références
PFM et PGX des suites de conformance, et rend un verdict par image, avec la moyenne sur les pixels.

| Résultat                   | Images | Détail                                                                      |
| -------------------------- | ------ | --------------------------------------------------------------------------- |
| Passe                      | 46     | PQ et HLG : au plus 0,33 % d'erreur de luminance. SDR : ΔE2000 moyen sous 1 |
| Échoue                     | 0      |                                                                             |
| Mesuré en écart de samples | 3      | Voir ci-dessous                                                             |
| Non mesurable              | 1      | TIFF CMJN sans profil : toute conversion est une convention                 |
| Refusé par le décodeur     | 1      | `p0_06.j2k`, en attente d'une version de `hayro`                            |

Les trois images mesurées en écart de samples :

- `fox` 12 bits, contre `ffmpeg` : RMS de 0,11 %, pic de 0,4 %.
- `lossless_pfm`, contre sa référence : RMS de 0,00026 et pic de 0,0096, pour une tolérance de 0. Le f16 ne peut pas
  la tenir : ses samples vont de −2 à 2, et un canal proche de zéro côtoie probablement des canaux forts en Rec.2020.
- `p1_04`, contre sa référence ISO : MSE de 3 079 pour 3 080, mais pic de 626 pour 624. Ces 2 codes sur 4 095 ne sont
  pas expliqués.

ImageIO n'est pas une référence sûre partout. Le rapport nomme chaque remplacement et sa raison :

- il lit l'AV1 12 bits en noir et le TIFF RGB 10 bits comme du bruit ;
- il lit `pq_gradient` environ 50 fois trop sombre ; la v2 y égale `djxl` ;
- il applique le gain HLG par canal ; sur `hdr_hlg_test`, il s'écarte de 2,6 % quand la v2 égale `djxl` ;
- il adapte le blanc des EXR XYZ.

Le critère 3 reste à confirmer sur R1, comme le critère 4.

**Deux défauts trouvés et corrigés, avec un test chacun :**

- **JPEG 2000 :** l'oscillation des ondelettes avec perte dépassait la plage des samples et se lisait comme des hautes
  lumières HDR (2,09 sur un damier, 1,12 sur `p1_04`). Les samples sont maintenant bornés, comme le fait OpenJPEG.
- **Limite d'allocation d'`image` :** ses 512 Mio refusaient un TIFF flottant de 100 MP, loin sous nos 250 MP. La limite
  suit maintenant `Limits::max_pixels`.

**Benchmark.** `python3 scripts/v2-decode-measures.py` : `decode_working`, 7 échantillons par cas après un décodage
d'échauffement, build release, Mac mini M4 à 10 cœurs, moyenne de charge de 4 à 6. Le pic est l'empreinte physique du
vrai worker `release-v2-thin` pendant un décodage ; il compte la région partagée qu'il remplit (192 Mo à 24 MP, 800 Mo
à 100 MP).

| Source                      | 24 MP, p50 / p95 (ms) | 100 MP, p50 / p95 (ms) | Pic worker, 24 MP (Gio) | Pic worker, 100 MP (Gio) |
| --------------------------- | --------------------- | ---------------------- | ----------------------- | ------------------------ |
| PNG 8 bits, sRGB            | 201 / 214             | 813 / 847              | 0,49                    | 2,04                     |
| PNG 16 bits, ICC Display P3 | 109 / 118             | 473 / 557              | 0,76                    | 3,17                     |
| PNG 16 bits, PQ             | 110 / 115             | 412 / 453              | 0,76                    | 3,17                     |
| TIFF flottant 32 bits       | 71 / 77               | 302 / 486              | 0,99                    | 4,10                     |
| JPEG 8 bits                 | 168 / 176             | 644 / 671              | 0,45                    | 1,85                     |
| WebP sans perte             | 347 / 355             | 1 369 / 1 402          | 0,54                    | 2,26                     |
| OpenEXR demi-flottant, ZIP  | 131 / 138             | 469 / 526              | 0,84                    | 3,50                     |
| PSD 8 bits, brut            | 158 / 163             | refusé                 | 0,61                    | —                        |
| AVIF 10 bits, sRGB          | 195 / 226             | 599 / 690              | 0,58                    | 2,39                     |
| AVIF 10 bits, PQ            | 197 / 213             | 578 / 593              | 0,58                    | 2,39                     |
| AVIF, grille de `sips`      | 161 / 170             | 596 / 615              | 0,57                    | 2,30                     |
| JPEG XL, depuis 8 bits      | 386 / 419             | 1 462 / 1 485          | 1,19                    | 4,95                     |
| JPEG XL, depuis 16 bits PQ  | 682 / 746             | 2 769 / 2 828          | 1,22                    | 5,05                     |
| HEIC 8 bits                 | 207 / 212             | 984 / 1 123            | 0,55                    | 2,25                     |
| HEIC 10 bits, PQ            | 755 / 790             | 3 028 / 3 231          | 0,56                    | 2,29                     |
| JPEG 2000, 8 bits           | 1 075 / 1 087         | 4 412 / 4 458          | 1,11                    | 4,61                     |
| JPEG 2000, 16 bits          | 1 730 / 1 742         | 7 103 / 7 611          | 1,12                    | 4,65                     |

- **Limites des sources :** elles sont générées. Les AVIF de `ffmpeg` pèsent 1 Mo à 100 MP, ce qui ménage le décodeur ;
  la grille de `sips` en pèse 3,7. La gain map, le RAW et le SVG ne sont pas dans ce banc.
- **Le plus lent :** JPEG 2000, avec 7,1 s à 100 MP en 16 bits. `hayro` reste le choix fait, et ce format est rare.
- **PSD de 100 MP :** refusé par la limite de 256 Mio de `psd-codec`, partagée avec le V1. Elle reste en place à cause
  du gel.
- **Mémoire :** de 1,8 à 5,0 Gio à 100 MP pour une image de 0,8 Gio. Le fichier, les samples de la source et le f16
  coexistent. Le worker décode jusqu'à 2 images à la fois, soit environ 10 Gio dans le pire cas. Le décodage par bandes
  du registre des risques n'est pas fait. Aucun budget n'existe : il est à fixer en phase 3, avec la vraie navigation.

**Poids (D14).** Binaires strippés, `release-v2-thin` :

| Binaire           | Taille       | Budget (D14) | Marge  |
| ----------------- | ------------ | ------------ | ------ |
| App `viewer-gpui` | 21 538 072 o | 25 Mo        | 13,8 % |
| `decode-worker`   | 8 379 032 o  | 10 Mo        | 16,2 % |
| Les deux          | 29 917 104 o | Aucun        | —      |

Les codecs ne sont pas dans l'app : elle ne dépend pas de `media-decode`, et sa taille n'a pas bougé. Dans le worker,
avant strip, sur 8,3 Mo : SVG et texte 1,6 Mo, JPEG XL 1,15 Mo, AVIF 1,05 Mo (dont libdav1d 0,9 Mo), bibliothèque
standard 0,8 Mo, OpenEXR 0,4 Mo, JPEG 0,3 Mo. Le budget de 25 Mo date de la phase 1, avec un seul binaire. D14, décidée
le 7 novembre 2026, le garde pour l'app et donne 10 Mo au worker. Les deux pèsent 19,7 % de plus que les 25 Mo d'origine :
ce relevé brut est `artifacts/v2/phase2-2026-11-06/measures-p2-6.json`. `scripts/v2-gates.py measure` contrôle les deux
budgets sur macOS, et échoue si le worker n'a pas été pesé.

**Critère 2.** Aucun test n'en gardait la preuve, et la référence de P2.0 était perdue. `v1-preview-hashes` hache la
sortie de `decode_preview`, à 4096 et 512 px, sur 135 fichiers : les fixtures, les mires, les sources du banc et tout le
corpus. Compilé à `7203cb0` puis à la tête, il donne 270 lignes identiques, dont 218 hachages et 52 refus. Le V1 n'a pas
changé. La sortie de `decode_image_with_cancel` n'est pas couverte : ce chemin lit maintenant le JPEG 2000 qu'il
refusait.

**Critère 7, tenu le 7 novembre 2026 à `052374f`.** Sont passés : formatage, Clippy v2 et V1, 46 suites de tests v2, `cargo test` du
workspace hors app, licences, contrôles croisés Linux et Windows, et `npm run verify:local -- --profile fast`.

- **Suite `fast` :** elle passe depuis le 7 novembre 2026. Ses contrôles avaient vieilli : `rust-structure` lisait mal
  le littéral `'"'`, `sqlite` attendait la migration 26 alors que le dépôt en a 28 depuis le 17 octobre, et deux
  manifestes TOML n'étaient pas formatés. Elle demande Python 3.11 ou plus avec `requirements-dev.txt`, et les
  `node_modules` de chaque workspace. Depuis un worktree, le `.venv` et ces dossiers viennent du dépôt principal.
- **Profil vert :** `npm run quality:v2` passe 10 étapes sur 10, en une seule exécution, avec une charge de 4 à 6 sur
  10 cœurs. Premier rendu p50 163 ms et p95 221 ms, mémoire au repos 56,3 Mio, app 21 537 880 o, worker 8 379 288 o.
  Redimensionnement : 236 images sur 236 dans la transaction. Les relevés sont sous
  `artifacts/v2/phase2-2026-11-06/`.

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

| #   | Décision                                     | Bloque                                                                                                                                                                      | Proposition                                                                                                                                            |
| --- | -------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| D7  | Corpus de fichiers réels                     | **Décidée le 27 octobre 2026** : R1 = 2 ou 3 HEIC que tu copies dans un dossier dédié ; R2 à R6 = jeux de conformance publics, proposés un par un avant tout téléchargement | R1 : 2 ou 3 HEIC que tu copies dans un dossier dédié ; R2 à R6 : jeux de conformance publics, après ton accord, source par source                      |
| D10 | Décodeur AVIF                                | P2.2                                                                                                                                                                        | **Décidée le 30 octobre 2026** : libdav1d avec le conteneur d'`avif-rust` 0.1.2, ImageIO en repli sur macOS ([dossier](2026-10-28-d10-d11-mesures.md)) |
| D11 | Montée de `jxl-oxide`                        | P2.2                                                                                                                                                                        | **Décidée le 30 octobre 2026** : 0.12.6, la dernière publiée, avec `rayon` activé ([dossier](2026-10-28-d10-d11-mesures.md))                           |
| D12 | Reprise du lot L2                            | P2.4                                                                                                                                                                        | Reprendre la conception de la partie crate, sans fusionner la branche Codex ; la branche reste parquée (D3)                                            |
| D13 | Arête maximale et budget disque du cache f16 | P2.5                                                                                                                                                                        | 2048 px et 2 Gio par défaut, à mesurer sur le corpus                                                                                                   |
| D14 | Budget de taille du binaire avec les codecs  | P2.6 fait : app 21,5 Mo, worker 8,4 Mo, 29,9 Mo à eux deux                                                                                                                  | **Décidée le 7 novembre 2026 :** 25 Mo pour l'app, inchangés, et un budget séparé de 10 Mo pour le worker                                              |

## 7. Risques

| Risque                                                            | Parade                                                                                             |
| ----------------------------------------------------------------- | -------------------------------------------------------------------------------------------------- |
| Un changement de codec modifie la sortie du V1                    | Critère 2 : test d'octets identiques par fixture, dans la suite `fast` du V1                       |
| Les décodeurs Rust purs restent fragiles sur les gros AVIF et JXL | D10 et D11 mesurés avant tout câblage ; repli par ImageIO sur macOS pour les fichiers refusés      |
| Le f16 double la mémoire du worker                                | Mesuré en P2.6 : 5 Gio au pire par décodage à 100 MP. Bandes non faites, budget à fixer en phase 3 |
| Les références du corpus sont fausses                             | Deux sources indépendantes quand c'est possible (valeurs de génération et ImageIO)                 |
| Le corpus réel contient des données personnelles                  | Manifeste sans chemins ni pixels ; fichiers hors dépôt, dans un dossier que tu désignes            |

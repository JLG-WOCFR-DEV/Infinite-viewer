# Capture/HDR Foundation 0.1

Cette tranche initialise le projet frère de capture sans ralentir la roadmap Atlas.

## Ce qui existe

### `atlas-color-core`

- description explicite des primaires, de la fonction de transfert et de la plage dynamique ;
- formats `RGBA8 sRGB` et `RGBA16Float` ;
- validation du blanc de référence, de la luminance maximale et du headroom HDR ;
- tone mapping CPU de référence, destiné aux fixtures avant le shader wgpu ;
- conversion linéaire vers sRGB.

### `atlas-capture-core`

- descriptions d’écran, coordonnées de bureau et facteurs d’échelle ;
- cibles écran, fenêtre et région ;
- intentions SDR, HDR canonique et HDR local ;
- descripteurs de frame sans handle natif et lease de pixels interne non sérialisable ;
- coordonnées distinctes bureau physique / région locale écran et génération de source opaque ;
- limites explicites de dimensions, pixels, stride et mémoire ;
- validation du stride, de la taille du buffer et de l’interdiction d’un HDR en RGBA8.

### `atlas-delivery-core`

- artefacts SDR, master HDR et projet éditable ;
- capacités déclaratives des fournisseurs ;
- objets distants et liens de partage ;
- machine d’état persistable pour export, upload, création du lien, retry et annulation ;
- preset structurel « partager SDR + archiver HDR ».

### `atlas-hdr-lab`

Le laboratoire ne capture pas encore l’écran. Il produit un rapport JSON synthétique contenant :

- une frame 4K RGBA16F ;
- des valeurs linéaires au-dessus de `1.0` ;
- leur rendu SDR tone-mappé ;
- le coût mémoire estimé ;
- un ensemble de deux artefacts, preview SDR et master HDR.

Commandes prévues une fois Cargo disponible :

```bash
cargo run -p atlas-hdr-lab -- inspect-synthetic
cargo run -p atlas-hdr-lab -- tone-map-ramp
```

## Ce qui n’existe pas encore

- ScreenCaptureKit ;
- Windows Graphics Capture/D3D11 ;
- surface de présentation HDR wgpu ;
- import direct d’`IOSurface` ou de texture D3D11 ;
- format maître final ;
- providers pCloud, S3/R2 ou Filen ;
- application d’annotation.

## Portes de validation suivantes

1. Compiler et exécuter le laboratoire sur macOS et Windows.
2. Capturer une mire HDR native sans passage 8 bits.
3. Vérifier les valeurs au-dessus du blanc SDR et le déplacement entre écrans.
4. Comparer sortie HDR, tone mapping SDR et capture système.
5. Seulement ensuite, construire les overlays et les outils d’annotation.

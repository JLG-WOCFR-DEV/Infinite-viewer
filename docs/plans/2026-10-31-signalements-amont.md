# Signalements en amont (brouillons du 31 octobre 2026)

Trois signalements préparés pour les dépôts des crates tiers de P2.2. **Rien n'est envoyé :** publier un ticket se
fait au nom de l'utilisateur, après sa relecture. Les textes sont en anglais, la langue des trois dépôts.

| Crate            | Dépôt                                   | Version | Signalement                                                                 |
| ---------------- | --------------------------------------- | ------- | --------------------------------------------------------------------------- |
| `hayro-jpeg2000` | <https://github.com/LaurenzV/hayro>     | 0.4.1   | Régions d'intérêt (RGN) : refus dans la tuile, décodage faux dans l'en-tête |
| `jxl-oxide`      | <https://github.com/tirr-c/jxl-oxide>   | 0.12.6  | XYB écrêté au gamut sRGB, sortie linéaire compressée, `rendered_icc()` faux |
| `avif-rust`      | <https://github.com/mith-mmk/avif-rust> | 0.1.2   | AV1 en deux tuiles refusé au-delà de 17 rangées de superblocs ; lenteur     |

- Ce sont les dernières versions publiées dans l'index de crates.io actualisé le 29 octobre.
- **Doublons :** je n'ai pas consulté les tickets existants, faute d'accord pour lire ces sites. C'est à vérifier
  avant d'envoyer.
- **Pièces jointes possibles :** les deux mires JPEG XL de `tests/fixtures/` (décodées depuis le Base64). Ce sont des
  mires synthétiques générées ici, sans donnée personnelle. Pour hayro et `avif-rust`, les signalements donnent une
  recette au lieu d'un fichier : `p0_06.j2k` est un fichier de conformité public, et les AVIF se régénèrent en deux
  commandes.
- **Écartés après mesure :**
  - l'« OOTF inverse manquante » de `jxl-oxide` en HLG : en sortie HLG, ses gris égalent ceux de libjxl ;
  - les couleurs d'accompagnement : `image_all_channels` rend les canaux bruts, ce qui est sa fonction.
    `Render::stream` les compose correctement.
- Toutes les mesures ont été refaites le 31 octobre sur macOS 27.0.1 (arm64), avec OpenJPEG 2.5.4, libjxl 0.12.0,
  libaom par `ffmpeg` 9.0.2 et libdav1d 1.5.4.

---

## 1. hayro-jpeg2000 : region of interest (RGN) is not supported

**Title:** RGN marker: rejected in tile-part headers, silently ignored in the main header (wrong samples)

**Version:** `hayro-jpeg2000` 0.4.1, macOS arm64.

**Summary.** Region-of-interest decoding (ITU-T T.800 Annex H, Maxshift) is not implemented:

- an RGN marker segment in a **tile-part header** makes `Image::decode` fail with `Marker(Unsupported)`
  (`j2c/tile.rs`, catch-all arm of the tile-header marker loop);
- an RGN marker segment in the **main header** is parsed by `rgn_marker()`, which only skips it
  (`j2c/codestream.rs`). Its shift is never applied, so a partial region of interest decodes to wrong samples,
  without any error.

**Reproduction 1, tile-part RGN.** `p0_06.j2k` from the ISO/IEC 15444-4 conformance suite (as distributed in
uclouvain/openjpeg-data, `input/conformance/p0_06.j2k`, SHA-256
`8a98292f29c4f04ef57c9a2974a1c254cca8297ce270c8baeb911bfe975c013d`). It has RGN for component 0 in the main header
(Srgn 0, SPrgn 11) and again in the tile-part header (SPrgn 9).

```rust
let image = Image::new(&bytes, &DecodeSettings::default())?;
image.decode(&mut DecoderContext::default()) // Err(Marker(Unsupported))
```

**Reproduction 2, main-header RGN only.** The same file with the tile-part RGN moved into the main header: the main
RGN's shift becomes 9, and the tile-part RGN becomes a COM segment of the same length. The file keeps its meaning,
since the tile-part value overrode the main one for this single tile. OpenJPEG 2.5.4 decodes it to output identical
to the original file.

```python
d = bytearray(open("p0_06.j2k", "rb").read())
sot = d.find(b"\xff\x90")
main = d.find(b"\xff\x5e")          # ff5e 0005 00 00 0b
tile = d.find(b"\xff\x5e", sot)     # ff5e 0005 00 00 09
d[main + 6] = 9
d[tile:tile + 2] = b"\xff\x64"      # COM, Lcom 5
open("p0_06-main-rgn.j2k", "wb").write(d)
```

hayro now decodes it, but component 0 is wrong:

| Component 0 against `c1p0_06_0.pgx` (class 1 reference) | Peak error | MSE     |
| ------------------------------------------------------- | ---------- | ------- |
| Allowed by ISO/IEC 15444-4 class 1                      | 635        | 11 287  |
| OpenJPEG 2.5.4 (`opj_decompress`)                       | 367        | 2 645   |
| hayro-jpeg2000 0.4.1                                    | 2 741      | 225 265 |

hayro's samples also leave the 12-bit range: from −159.3 to 4 962.7.

**Note.** A region covering the whole component, which is what `opj_compress -ROI c=0,U=11` writes, decodes exactly
with hayro: there, skipping the shift happens to be harmless. Only a partial region shows the defect, which is why
`p0_06` is the test case.

**Expected.** Apply the Maxshift: at the decoder, a coefficient of magnitude ≥ 2^s belongs to the region and is
scaled down by s. The RGN of a tile-part header overrides the main header's for that tile.

---

## 2. jxl-oxide: colour conversion of XYB images

**Title:** XYB images: gamut clipped to sRGB before conversion to other primaries; linear output tone-mapped;
`rendered_icc()` does not describe the rendered samples

**Version:** `jxl-oxide` 0.12.6 (`rayon` feature), macOS arm64. Reference: libjxl 0.12.0 (`djxl`).

**Test file.** `cjxl-xyb-hlg-256x48.jxl`, a lossy XYB file (`cjxl -d 0.5`) of a synthetic 16-bit chart tagged
Rec.2100 HLG, with `intensity_target` 1000. It holds 16 × 16 patches; patch _i_ is centred at
`((i % 16) * 16 + 8, (i / 16) * 16 + 8)`. Patches 3, 7 and 15 are greys; 16, 17 and 18 are the Rec.2020 red, green
and blue primaries at 203 cd/m².

Each decoder was asked for the same colour encoding: jxl-oxide through
`request_color_encoding(EnumColourEncoding { colour_space: Rgb, white_point: D65, primaries: Bt2100, tf, rendering_intent: Relative })`
then `render_frame(0)`, `stream()` and `write_to_buffer::<f32>`; libjxl through
`djxl --color_space=RGB_D65_202_Rel_{PeQ,HLG,Lin} out.pfm`.

### 2.1 Saturated colours are clipped to the sRGB gamut

Rec.2100 PQ output (signal values):

| Patch      | djxl                     | jxl-oxide              |
| ---------- | ------------------------ | ---------------------- |
| 7 (grey)   | 0.5807, 0.5807, 0.5807   | 0.5807, 0.5807, 0.5807 |
| 16 (red)   | 0.5806, −0.0637, −0.0291 | 0.5524, 0.3437, 0.3440 |
| 17 (green) | −0.0668, 0.5806, 0.0598  | 0.4638, 0.5637, 0.4639 |
| 18 (blue)  | 0.0308, −0.0275, 0.5807  | 0.2684, 0.2682, 0.5059 |

Greys agree; the primaries are desaturated. HLG output shows the same pattern (blue: djxl 0.0114, −0.0102, 0.8406;
jxl-oxide 0.2040, 0.2037, 0.6983). The cause appears to be the `ColorTransformOp::Clip` applied to linear sRGB after
the XYB inverse transform, before the conversion to the requested primaries. Requesting sRGB primaries with a PQ
transfer keeps the colours unclipped (blue comes out as −0.3312, −0.1792, 0.5925); converted to Rec.2020, it agrees
with libjxl. That is our workaround.

**Expected:** no clipping before the conversion to wider primaries, as libjxl does.

### 2.2 Linear output is tone-mapped when `intensity_target` exceeds 255 cd/m²

Linear Rec.2020 output, same file:

| Patch     | djxl    | jxl-oxide |
| --------- | ------- | --------- |
| 3 (grey)  | 0.01016 | 0.03984   |
| 7 (grey)  | 0.2030  | 0.7211    |
| 15 (grey) | 0.9948  | 1.0000    |

libjxl keeps 1.0 at `intensity_target`, so a 203 cd/m² grey comes out as 0.203. jxl-oxide compresses the range
non-linearly: it seems to tone-map to 255 cd/m² whenever the target transfer is not PQ or HLG. If that is intended,
it would help to document it, or to offer a way to get scene-linear output without tone mapping.

### 2.3 `rendered_icc()` has the wrong colorants for an ICC-tagged image

File: `cjxl-lossless-display-p3-icc-16bit-256x48.jxl`, lossless, not XYB, with an embedded Display P3 profile. No
colour encoding is requested, so the samples are rendered in the original space.

| Tag    | `original_icc()`        | `rendered_icc()`       |
| ------ | ----------------------- | ---------------------- |
| `rXYZ` | 0.5150, 0.2411, −0.0011 | 0.4279, 0.3109, 0.0039 |
| `gXYZ` | 0.2921, 0.6923, 0.0419  | 0.2067, 0.5082, 0.0571 |
| `bXYZ` | 0.1571, 0.0666, 0.7843  | 0.3296, 0.1808, 0.7643 |

`rendered_cicp()` is `None`. The rendered profile's primaries are neither Display P3 nor the original's, so colour
managing the samples with `rendered_icc()` gives wrong colours. We use `original_icc()` for non-XYB images instead.

**Expected:** when the samples are in the original colour space, `rendered_icc()` describes that space (or returns
the original profile).

---

## 3. avif-rust: two-tile AV1 frames taller than 17 superblock rows are rejected

**Title:** `bitstream error: AV1 tile 0 entropy validation failed … too many padding bits` on two-tile frames from
libaom

**Version:** `avif-rust` 0.1.2, its own AV1 decoder, macOS arm64. Reference: libdav1d 1.5.4, which decodes every file
below.

**Reproduction.** A synthetic RGB PNG, encoded like a camera AVIF with `ffmpeg` 9.0.2 and libaom:

```python
# make.py WIDTH HEIGHT OUT.png: a sine/ramp pattern, 8-bit RGB
import sys, zlib, struct, math
w, h, path = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
row = bytes(v for x in range(w) for v in (int(127 + 100 * math.sin(x / 37.0)), (x * 7) % 256, (x * 13) % 256))
rows = [b"\0" + row[(y * 5) % w * 3:] + row[:(y * 5) % w * 3] for y in range(h)]
def chunk(t, b): return struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b) & 0xFFFFFFFF)
open(path, "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
                       + chunk(b"IDAT", zlib.compress(b"".join(rows), 1)) + chunk(b"IEND", b""))
```

```sh
python3 make.py 4160 2240 in.png
ffmpeg -i in.png -c:v libaom-av1 -crf 50 -cpu-used 8 -still-picture 1 -pix_fmt yuv420p10le out.avif
```

| Size        | crf | File          | avif-rust 0.1.2                                                                                                   |
| ----------- | --- | ------------- | ----------------------------------------------------------------------------------------------------------------- |
| 4160 × 2112 | 50  | 446 676 bytes | decoded                                                                                                           |
| 4160 × 2240 | 50  | 473 354 bytes | `AV1 tile 0 entropy validation failed: … too many padding bits`                                                   |
| 4160 × 2240 | 28  | 2.2 MB        | same error                                                                                                        |
| 4160 × 2400 | 28  | —             | same error                                                                                                        |
| 6000 × 4000 | 28  | —             | same error (also seen: `AV1 tile payload extends beyond tile group`, `tile_group byte alignment bit is not zero`) |
| 2048 × 2400 | 28  | 1.17 MB       | decoded (single tile)                                                                                             |
| 4160 × 1200 | 8   | 2.9 MB        | decoded                                                                                                           |

`ffmpeg -bsf:v trace_headers` shows the same tile syntax in the passing 2112-row file and the failing 2240-row file:
`use_128x128_superblock` 1, `uniform_tile_spacing_flag` 1, `tile_cols_log2` 1, `tile_rows_log2` 0,
`context_update_tile_id` 0, `tile_size_bytes_minus_1` 2. In these tests the failure follows the height (17
superblock rows pass, 18 fail; heights between 2112 and 2240 were not tried), not the payload size: 473 KB fails and 2.9 MB passes. Every AV1 frame wider than 4096 pixels needs at least two
tile columns, so this rejects most large single-image AVIFs.

**Also observed, possibly separate: decode time.** On the same machine, under other load, avif-rust's decode time
grew much faster than the pixel count. libdav1d took 0.37 to 0.75 s on the 4160 × 2400, 3000 × 4000 and
6000 × 4000 files.

| Size, crf 28 | avif-rust 0.1.2 |
| ------------ | --------------- |
| 4160 × 256   | 0.46 s          |
| 4160 × 640   | 3.4 s           |
| 4160 × 1200  | 31.7 s          |
| 3000 × 4000  | 286 s           |

At crf 50, 4160 × 2112 took 1.0 s, so the time seems to depend on the bitrate as much as on the size.

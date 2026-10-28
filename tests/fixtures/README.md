# Media fixture provenance

## `libavif-alpha-irot.avif.b64`

- Source file: `tests/data/abc_color_irot_alpha_irot.avif` in AOMediaCodec/libavif.
- Source commit: `eb673097950e0b0ec77f696958091ef0244a45a9`.
- Source SHA-256: `b371cc88244a873131e4d10ff9363d71ce4f41cf333bd4a491b38d970d9abd3b`.
- License: same as libavif, as declared by the upstream test-data README (BSD 2-Clause).
- Purpose: regression coverage for AVIF alpha composition and `irot` display dimensions.

The repository stores the fixture as Base64 so it remains inspectable by the text-artifact safety gate. Tests decode it
only into temporary directories and never publish source bytes under `artifacts/`.

## `macos-imageio-tiny.heic.b64`

- Generated locally for the native ImageIO/WIC codec boundary.
- Purpose: deterministic HEIC metadata and preview regression coverage.
- Contains no personal metadata or source path.

## 10-bit HEIC charts (`macos-imageio-*-10bit-256x48.heic.b64`)

- Generated locally with macOS `sips -s format heic` (macOS 27.0.1) from the P2.0 synthetic charts that
  `v2-decode-conformance fixtures` writes: `png16-srgb`, `png16-rec2020-pq-cicp` and `png16-rec2020-hlg-cicp`.
  `sips` writes 10-bit HEVC with an sRGB, BT.2100 PQ or BT.2100 HLG profile; re-encoding gives identical bytes.
- SHA-256: sRGB `9463e41875f4053ce95784a2e8443d1e5dedb1f0812122ec3f19a0208118e228`, PQ
  `ad02ae6d8518417134e5db1e8cba794ab90a1e9e202665f80c7b92cbbc4cc617`, HLG
  `9093332252754373711c54638c32e69e922804e6cf55c5be12de11b4e331bc06`.
- Purpose: the v2 `ImageIO` half-float path, deeper than 8 bits, with HDR highlights up to 40× reference white.
  The patch values are those of the P2.0 chart; HEVC is lossy, so tests allow a few percent.
- Contain no personal metadata or source path.

## `dds-dxt1-red-4x4.dds.b64`

- Generated locally from the public DDS header layout documented by Microsoft.
- Purpose: deterministic 4 × 4 DXT1/BC1 metadata and red-preview regression coverage.
- Contains a single texture block, no metadata and no source path.

## `dng-embedded-preview-32x32.dng.b64`

- Generated locally as a minimal TIFF/DNG container around a JPEG made from the app's own 32 × 32 icon.
- Purpose: deterministic RAW embedded-preview coverage without redistributing a camera file or claiming sensor development.
- Contains no personal metadata or source path.

## JPEG 2000 fixtures

- `openjpeg-lossless-rgba-32x32.jp2.b64` was generated from the app's own 32 × 32 RGBA icon with OpenJPEG 2.5.4 using
  lossless 5/3 compression and four resolution levels. SHA-256:
  `3327fd6aea4e2e2f43b3c14928e567ab868371e30abfdb16471f754040a0c19c`.
- `openjpeg-lossy-rgb-512x384.j2k.b64` was generated from the app's own 512 × 384 Horizon sample with OpenJPEG 2.5.4
  using a raw J2K codestream, six resolution levels and a 12:1 target ratio. SHA-256:
  `8817c71c49d763cae25cef7bf5ae5d4bbc6eaabad2e1a3a33222785305d46fc8`.

- `openjpeg-lossless-rgb16-64x4.jp2.b64` was generated locally with OpenJPEG 2.5.4 (`opj_compress -n 3`, lossless
  5/3) from a synthetic 64 × 4 16-bit RGB ramp: red `20000 + 5x + 1000y`, green `40000 − 3x`, blue `1000y + x`.
  Re-encoding gives identical bytes. SHA-256: `59b1ab34ad0259b15cd4033181205a09672247b91eecabdf985825cca3440f80`.
  Purpose: the v2 full-precision path, whose steps are finer than 8 bits can hold.

They prove both the JP2 container and raw codestream paths, lossless alpha preservation, lossy RGB decoding and
reduced-resolution preview generation. Neither fixture contains a native source path or personal metadata.

## `svgz-red-40x20.svgz.b64`

- Generated locally by gzip-compressing a 40 × 20 SVG rectangle.
- Purpose: deterministic SVGZ inspection, alpha and bounded-raster regression coverage.
- Contains no external resource reference, metadata or source path.

## `photoshop-rle-32x32.psd.b64`

- Generated locally from Adobe's documented PSD header, section and PackBits composite layout.
- Purpose: deterministic flattened Photoshop RGB/RLE metadata and preview regression coverage.
- Contains a single 32 × 32 flat colour composite, no layers, metadata or source path.

## External PSD compatibility corpus

The following fixtures come from `psd` 0.3.5's public test corpus at
<https://github.com/chinedufn/psd/tree/v0.3.5/tests/fixtures>. The upstream crate and corpus are distributed under
MIT or Apache-2.0. They are stored as Base64 here so the text-artifact safety gate can inspect the repository while
tests still exercise byte-exact third-party documents.

- `upstream-psd-0.3.5-layered-rgb.psd.b64`: layered RGB compatibility composite; source
  `two-layers-red-green-1x1.psd`; SHA-256 `edbe36aea30bb834cae31464644cfa6028160a4353ce8509dd3d847a70fffd84`.
- `upstream-psd-0.3.5-rle-alpha.psd.b64`: 16 × 16 RLE composite with a partially transparent red block; source
  `16x16-rle-partially-opaque.psd`; SHA-256 `89f70fe49212dddc6303b75aa992a64938981f59345738f4b6f0f535c4ee01b3`.
- `upstream-psd-0.3.5-grayscale-16.psd.b64`: Photoshop-checked 16-bit grayscale composite; source
  `one-channel-1x1.psd`; SHA-256 `09f1d4b2da7ba643bb8f44703140c142886e7a9c6d81595d640b360032d7b400`.
- `upstream-psd-0.3.5-gimp-empty-channel.psd.b64`: GIMP group edge case containing an RLE-compressed empty channel;
  source `groups/rle-compressed-empty-channel.psd`; SHA-256
  `7c07c1d4628fbdfdb3faab015f9c19c3b163a768460a399938a47fd2363e6ea7`.

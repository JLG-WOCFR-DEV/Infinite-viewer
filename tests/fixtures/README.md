# Media fixture provenance

## `libavif-alpha-irot.avif.b64`

- Source file: `tests/data/abc_color_irot_alpha_irot.avif` in AOMediaCodec/libavif.
- Source commit: `eb673097950e0b0ec77f696958091ef0244a45a9`.
- Source SHA-256: `b371cc88244a873131e4d10ff9363d71ce4f41cf333bd4a491b38d970d9abd3b`.
- License: same as libavif, as declared by the upstream test-data README (BSD 2-Clause).
- Purpose: regression coverage for AVIF alpha composition and `irot` display dimensions.

The repository stores the fixture as Base64 so it remains inspectable by the text-artifact safety gate. Tests decode it
only into temporary directories and never publish source bytes under `artifacts/`.

## `openjpeg-overshoot-grey-64x64.j2k.b64`

- Generated locally: a 64 × 64 8-bit greyscale checkerboard of 6-pixel black and white squares, written as PGM, then
  `opj_compress -i edges.pgm -o edges.j2k -r 30` (OpenJPEG). SHA-256:
  `18b34389cab52c4537629385ab499d3832a4406cc3c6dcfff3336942b86c6047`.
- Purpose: lossy ringing past the nominal range at hard edges, which the v2 JPEG 2000 reader must not keep as HDR.
- Contains no personal metadata or source path.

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

## AVIF charts (`ffmpeg-av1-*-256x48.avif.b64`, `sips-av1-display-p3-icc-256x48.avif.b64`)

- Generated locally from the P2.0 synthetic charts that `v2-decode-conformance fixtures` writes:
  - `ffmpeg-av1-pq-12bit-444`: `png16-rec2020-pq-cicp` through `ffmpeg` 9.0.2 and libaom, `-crf 0 -still-picture 1
-pix_fmt yuv444p12le`, BT.2020 primaries and matrix, PQ, full range;
  - `ffmpeg-av1-hlg-10bit-420`: `png16-rec2020-hlg-cicp`, `-crf 8 -pix_fmt yuv420p10le`, BT.2020, HLG, limited
    range;
  - `sips-av1-display-p3-icc`: `png16-display-p3-icc` through macOS 27.0.1 `sips -s format avif`, 10 bits with
    a Display P3 profile in the container.
- SHA-256: PQ `188efa06b076aa1e5e37f60a949f7e15ecdf3a225aa95c7c9934b62bbaced58b`, HLG
  `39ede4e0862649de28ccd6a0f9366bdad3ecae6a61de09419f68465d3e40549c`, Display P3
  `c2631a631429d66ba285036d55f5104126e198cd7591f40232ab257824005046`.
- Purpose: the v2 AVIF path (libdav1d, decision D10), deeper than 8 bits, with 4:4:4 and 4:2:0, full and limited
  range, PQ, HLG and an ICC profile. The patch values are those of the P2.0 chart; the codings are lossy or go
  through ffmpeg's RGB to YCbCr conversion, so tests allow a few percent.
- Contain no personal metadata or source path.

## JPEG XL charts (`cjxl-*-256x48.jxl.b64`)

- Generated locally with `cjxl` 0.12.0 (libjxl) from the P2.0 synthetic charts:
  - `cjxl-lossless-pq-16bit`: `png16-rec2020-pq-cicp`, `-d 0`;
  - `cjxl-lossless-display-p3-icc-16bit`: `png16-display-p3-icc`, `-d 0`, which keeps the ICC profile;
  - `cjxl-xyb-hlg`: `png16-rec2020-hlg-cicp`, `-d 0.5` (lossy, XYB);
  - `cjxl-lossy-modular-16bit`: `png16-srgb`, `-m 1 -d 2` (lossy modular, samples beyond the nominal range).
- SHA-256: lossless PQ `341c8b91e2c9a6b34cf1fa4a1cbbfdc5c070d0bba4f6bc2cd2926d7a80d5e05c`, lossless Display P3
  `5d1ab7846ab409cb4d9bb970fb109e89ec829b1f1d3072c1a56f3cfd33c52f0e`, XYB HLG
  `3c5b13c79c39c7636d414a0081b8155a662bcd6eac8c8cc50a4009638a9ff519`, lossy modular
  `3d244188427e8e4cbf8977546b5ede77a380a24d5b6c2a33ff7ae4433cc67761`.
- Purpose: the v2 JPEG XL path (`jxl-oxide` 0.12.6, decision D11), deeper than 8 bits, and regressions for the
  original ICC profile, saturated Rec.2020 colours in XYB (libjxl's `djxl` gives 1.000 for the HLG blue patch)
  and the clamp of integer samples.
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

## Gain map images (`imageio-*-gainmap-192x256.*.b64`)

- Generated locally on macOS 27.0.1 with `ImageIO`, from corpus file R2 `apple_gainmap_new.jpg` (libultrahdr,
  CC BY 4.0), reduced to 192 × 256 by CoreGraphics:
  - `imageio-apple-gainmap-192x256.heic`: the SDR base, with the file's Apple gain map copied through
    `CGImageDestinationAddAuxiliaryDataInfo` (`kCGImageAuxiliaryDataTypeHDRGainMap`); SHA-256
    `0893903b28461333163806cef224956c84db85cda14f6f7ac9a20283aa618716`;
  - `imageio-iso-gainmap-192x256.heic`, `.jpg` and `.avif`: the file's HDR decode, written with
    `kCGImageDestinationEncodeToISOGainmap`; SHA-256 `da745dc4c8e8462cb9d703efda55bc0d0da6b5b5e1554b8d7a1aadae88e71c51`,
    `73b564fca98efd3e6ead929d8329e0d51241890346bfe4dee306ec3a077c475e` and
    `1037124e8c0d8040b4d6fecc79f67b0080575594da6d3b2fa6ba229e90c76b0e`.
- Purpose: reading each kind of gain map, and comparing its CPU application with `ImageIO`'s HDR decode.
- They hold image data only: no Exif, no maker note, no source path.

## TIFF at 10, 12, 14, 24 and 32 bits (`libtiff-flower-rgb-*`, `tiffcp-flower-rgb-*`)

- Source: `libtiffpic/depth/flower-rgb-contig-{10,16,24,32}.tif` from AcademySoftwareFoundation/OpenImageIO-images,
  commit `d13e98f92b4e75ae7cd949cc5aa1df219560fb93` (corpus entries `R6-tiff-rgb-contig-*`). Written by Bob
  Friesenhahn with GraphicsMagick 1.2; `libtiffpic/depth/README.txt` places them in the public domain.
- Stored unchanged: `libtiff-flower-rgb-10-73x43.tif` (big-endian, uncompressed, strips), SHA-256
  `68168ea1c2e50e674a7c5c41e5b055c881adf8cb940d0fd033a927a7ebdd7b6f`; `libtiff-flower-rgb-16-73x43.tif`, the
  reference, SHA-256 `ab3d6b619a198ff2e5fdd8f9752bf43c5b03a782625b1f0e3f2cfe0f20c4b24a`;
  `libtiff-flower-rgb-24-73x43.tif` (little-endian, written by an 8-bit build, so it holds 8-bit data), SHA-256
  `bbb2b4ca6d7eeee4737c6963c99ef68fb6971cf6ccee463427a8246574bc6440`; `libtiff-flower-rgb-32-73x43.tif`
  (big-endian, 32-bit unsigned), SHA-256 `d7b9da8ec44da84fc89aed1ad221a5eb130a1f233a1ff8a4a15b41898a0e364f`.
- Rewritten locally with libtiff 4.7.2's `tiffcp`, which copies the packed samples unchanged and writes
  little-endian: `tiffcp-flower-rgb-12-lzw-tiled-73x43.tif` (`-L -c lzw -t -w 16 -l 16` from the 12-bit file),
  SHA-256 `dca8b1d295b39fe69b03c822ae4fc991fdeb908b2609d8ca2da5663046edadc2`;
  `tiffcp-flower-rgb-14-packbits-73x43.tif` (`-c packbits` from the 14-bit file), SHA-256
  `fed2dbf2ab122fd3eeda3feb9afbd01da15fead0be5719a5d0416b3f7cb9d265`.
- Purpose: the v2 reader for TIFF depths the `image` crate refuses or misreads, in both byte orders, strips and tiles,
  uncompressed, LZW and PackBits.
- Contain no personal metadata or source path.

## OpenEXR luminance and chroma charts (`openexr-yc-rec709-64x32.exr.b64`, `openexr-yca-xyz-64x32.exr.b64`)

- Generated locally with OpenEXR 3.5.2's `RgbaOutputFile` (`WRITE_YC`, then `WRITE_YCA`), ZIP compression: eight
  flat 16 × 16 patches, Y at full resolution, RY and BY at half resolution in both directions. The first has no
  chromaticities (Rec.709); the second has XYZ primaries with white E, and a half-transparent patch.
- SHA-256: Rec.709 `5a22551301422aa118789c2ae5deaf2e89ea3a79e69f7caec65dc5d6031010bc`, XYZ
  `eb16e07e7fb08f4ce551f1fa37f431f0a8b1204530e3dbee8c8e61beb14074b4`. The generator below writes identical bytes
  on each run, and prints the values `OpenEXR` reads back at each patch centre, which the tests use as reference.
- Purpose: luminance and chroma through `ImageIO` (macOS), checked against `OpenEXR`'s own decode and the file's
  chromaticities.
- Contain no metadata beyond the chromaticities, and no source path.

Build with `clang++ -std=c++17 -I/opt/homebrew/include/OpenEXR -I/opt/homebrew/include yc.cpp -L/opt/homebrew/lib
-lOpenEXR -lImath -lIex -o yc`, then run `./yc openexr-yc-rec709-64x32.exr openexr-yca-xyz-64x32.exr`:

```cpp
// Writes 64x32 luminance/chroma OpenEXR charts: eight flat 16x16 patches, chroma subsampled 2x2 by RgbaOutputFile.
#include <ImfRgbaFile.h>
#include <ImfChromaticitiesAttribute.h>
#include <ImfStandardAttributes.h>
#include <ImfHeader.h>
#include <vector>
#include <cstring>
#include <cstdio>
using namespace Imf;
static const float patches[8][4] = {
  {1.0f, 1.0f, 1.0f, 1.0f}, {0.18f, 0.18f, 0.18f, 1.0f}, {0.8f, 0.2f, 0.1f, 1.0f}, {0.1f, 0.6f, 0.2f, 1.0f},
  {0.05f, 0.1f, 0.7f, 1.0f}, {4.0f, 3.5f, 3.0f, 1.0f}, {0.6f, 0.5f, 0.05f, 1.0f}, {0.3f, 0.4f, 0.5f, 0.5f},
};
static void write(const char *path, bool xyz, RgbaChannels channels) {
  const int w = 64, h = 32;
  Header header(w, h);
  header.compression() = ZIP_COMPRESSION;
  if (xyz) {
    Chromaticities c(Imath::V2f(1, 0), Imath::V2f(0, 1), Imath::V2f(0, 0), Imath::V2f(1.0f / 3, 1.0f / 3));
    addChromaticities(header, c);
  }
  std::vector<Rgba> px(w * h);
  for (int y = 0; y < h; ++y)
    for (int x = 0; x < w; ++x) {
      const float *p = patches[(y / 16) * 4 + x / 16];
      // OpenEXR colour is premultiplied by alpha.
      px[y * w + x] = Rgba(p[0] * p[3], p[1] * p[3], p[2] * p[3], p[3]);
    }
  RgbaOutputFile file(path, header, channels);
  file.setFrameBuffer(px.data(), 1, w);
  file.writePixels(h);
}
// Prints what OpenEXR itself reads back at each patch centre: RGBA in the file's primaries, premultiplied.
static void dump(const char *path) {
  RgbaInputFile file(path);
  const int w = 64, h = 32;
  std::vector<Rgba> px(w * h);
  file.setFrameBuffer(px.data(), 1, w);
  file.readPixels(0, h - 1);
  for (int i = 0; i < 8; ++i) {
    const Rgba &p = px[(8 + 16 * (i / 4)) * w + 8 + 16 * (i % 4)];
    printf("[%.9g, %.9g, %.9g, %.9g],\n", float(p.r), float(p.g), float(p.b), float(p.a));
  }
}
int main(int argc, char **argv) {
  write(argv[1], false, WRITE_YC);
  write(argv[2], true, WRITE_YCA);
  dump(argv[1]);
  dump(argv[2]);
  return 0;
}
```

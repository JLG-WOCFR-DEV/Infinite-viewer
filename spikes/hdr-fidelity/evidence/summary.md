## Accuracy cases (in-gamut patches)
| file | output | target | in-gamut | max ΔE00 | mean ΔE00 | decode ΔE00 |
|---|---|---|---|---|---|---|
| colorchecker.png (16-bit + cICP 1/13) | sdr-srgb | Rgba8Unorm | 32/32 | 0.191 | 0.021 | 0.0308 |
| colorchecker.png (16-bit + cICP 1/13) | sdr-srgb | Rgb10a2Unorm | 32/32 | 0.087 | 0.028 | 0.0308 |
| colorchecker.png (16-bit + cICP 1/13) | sdr-display-p3 | Rgba8Unorm | 32/32 | 0.288 | 0.098 | 0.0308 |
| colorchecker.png (16-bit + cICP 1/13) | sdr-display-p3 | Rgb10a2Unorm | 32/32 | 0.115 | 0.038 | 0.0308 |
| colorchecker.png (16-bit + cICP 1/13) | scRGB | Rgba16Float | 32/32 | 0.033 | 0.010 | 0.0308 |
| colorchecker.png (16-bit + cICP 1/13) | extended-linear-display-p3 | Rgba16Float | 32/32 | 0.055 | 0.017 | 0.0308 |
| colorchecker.png (16-bit + cICP 1/13) | pq-rec2020 | Rgb10a2Unorm | 32/32 | 0.306 | 0.091 | 0.0308 |
| colorchecker.png (16-bit + cICP 1/13) | pq-rec2020 | Rgba16Float | 32/32 | 0.252 | 0.049 | 0.0308 |
| colorchecker.png (16-bit + cICP 1/13) | hlg-rec2020 | Rgb10a2Unorm | 32/32 | 0.114 | 0.043 | 0.0308 |
| colorchecker.jxl (16-bit lossless) | sdr-srgb | Rgba8Unorm | 32/32 | 0.191 | 0.021 | 0.0308 |
| colorchecker.jxl (16-bit lossless) | sdr-srgb | Rgb10a2Unorm | 32/32 | 0.087 | 0.028 | 0.0308 |
| colorchecker.jxl (16-bit lossless) | sdr-display-p3 | Rgba8Unorm | 32/32 | 0.288 | 0.098 | 0.0308 |
| colorchecker.jxl (16-bit lossless) | sdr-display-p3 | Rgb10a2Unorm | 32/32 | 0.115 | 0.038 | 0.0308 |
| colorchecker.jxl (16-bit lossless) | scRGB | Rgba16Float | 32/32 | 0.033 | 0.010 | 0.0308 |
| colorchecker.jxl (16-bit lossless) | extended-linear-display-p3 | Rgba16Float | 32/32 | 0.055 | 0.017 | 0.0308 |
| colorchecker.jxl (16-bit lossless) | pq-rec2020 | Rgb10a2Unorm | 32/32 | 0.306 | 0.091 | 0.0308 |
| colorchecker.jxl (16-bit lossless) | pq-rec2020 | Rgba16Float | 32/32 | 0.252 | 0.048 | 0.0308 |
| colorchecker.jxl (16-bit lossless) | hlg-rec2020 | Rgb10a2Unorm | 32/32 | 0.114 | 0.043 | 0.0308 |
| display-p3.tif (16-bit + P3 ICC, moxcms TRC + matrix) | sdr-srgb | Rgba8Unorm | 4/16 | 0.630 | 0.274 | 0.0240 |
| display-p3.tif (16-bit + P3 ICC, moxcms TRC + matrix) | sdr-srgb | Rgb10a2Unorm | 4/16 | 0.159 | 0.047 | 0.0240 |
| display-p3.tif (16-bit + P3 ICC, moxcms TRC + matrix) | sdr-display-p3 | Rgba8Unorm | 16/16 | 0.687 | 0.112 | 0.0240 |
| display-p3.tif (16-bit + P3 ICC, moxcms TRC + matrix) | sdr-display-p3 | Rgb10a2Unorm | 16/16 | 0.173 | 0.024 | 0.0240 |
| display-p3.tif (16-bit + P3 ICC, moxcms TRC + matrix) | scRGB | Rgba16Float | 16/16 | 0.034 | 0.012 | 0.0240 |
| display-p3.tif (16-bit + P3 ICC, moxcms TRC + matrix) | extended-linear-display-p3 | Rgba16Float | 16/16 | 0.046 | 0.012 | 0.0240 |
| display-p3.tif (16-bit + P3 ICC, moxcms TRC + matrix) | pq-rec2020 | Rgb10a2Unorm | 15/16 | 0.144 | 0.065 | 0.0240 |
| display-p3.tif (16-bit + P3 ICC, moxcms TRC + matrix) | pq-rec2020 | Rgba16Float | 15/16 | 0.105 | 0.044 | 0.0240 |
| display-p3.tif (16-bit + P3 ICC, moxcms TRC + matrix) | hlg-rec2020 | Rgb10a2Unorm | 15/16 | 0.086 | 0.036 | 0.0240 |
| display-p3.tif (16-bit + P3 ICC, plain moxcms) | sdr-srgb | Rgba8Unorm | 4/16 | 0.350 | 0.165 | 0.5878 |
| display-p3.tif (16-bit + P3 ICC, plain moxcms) | sdr-srgb | Rgb10a2Unorm | 4/16 | 0.047 | 0.019 | 0.5878 |
| display-p3.tif (16-bit + P3 ICC, plain moxcms) | sdr-display-p3 | Rgba8Unorm | 16/16 | 0.576 | 0.116 | 0.5878 |
| display-p3.tif (16-bit + P3 ICC, plain moxcms) | sdr-display-p3 | Rgb10a2Unorm | 16/16 | 0.610 | 0.059 | 0.5878 |
| display-p3.tif (16-bit + P3 ICC, plain moxcms) | scRGB | Rgba16Float | 16/16 | 0.587 | 0.049 | 0.5878 |
| display-p3.tif (16-bit + P3 ICC, plain moxcms) | extended-linear-display-p3 | Rgba16Float | 16/16 | 0.588 | 0.049 | 0.5878 |
| display-p3.tif (16-bit + P3 ICC, plain moxcms) | pq-rec2020 | Rgb10a2Unorm | 15/16 | 0.144 | 0.065 | 0.5878 |
| display-p3.tif (16-bit + P3 ICC, plain moxcms) | pq-rec2020 | Rgba16Float | 15/16 | 0.081 | 0.043 | 0.5878 |
| display-p3.tif (16-bit + P3 ICC, plain moxcms) | hlg-rec2020 | Rgb10a2Unorm | 15/16 | 0.086 | 0.036 | 0.5878 |
| display-p3.png (16-bit + cICP 12/13) | sdr-srgb | Rgba8Unorm | 4/16 | 0.350 | 0.164 | 0.0151 |
| display-p3.png (16-bit + cICP 12/13) | sdr-srgb | Rgb10a2Unorm | 4/16 | 0.047 | 0.019 | 0.0151 |
| display-p3.png (16-bit + cICP 12/13) | sdr-display-p3 | Rgba8Unorm | 16/16 | 0.191 | 0.082 | 0.0151 |
| display-p3.png (16-bit + cICP 12/13) | sdr-display-p3 | Rgb10a2Unorm | 16/16 | 0.047 | 0.016 | 0.0151 |
| display-p3.png (16-bit + cICP 12/13) | scRGB | Rgba16Float | 16/16 | 0.024 | 0.009 | 0.0151 |
| display-p3.png (16-bit + cICP 12/13) | extended-linear-display-p3 | Rgba16Float | 16/16 | 0.034 | 0.009 | 0.0151 |
| display-p3.png (16-bit + cICP 12/13) | pq-rec2020 | Rgb10a2Unorm | 15/16 | 0.144 | 0.065 | 0.0151 |
| display-p3.png (16-bit + cICP 12/13) | pq-rec2020 | Rgba16Float | 15/16 | 0.081 | 0.040 | 0.0151 |
| display-p3.png (16-bit + cICP 12/13) | hlg-rec2020 | Rgb10a2Unorm | 15/16 | 0.086 | 0.036 | 0.0151 |
| rec2020.png (16-bit + cICP 9/13) | sdr-srgb | Rgba8Unorm | 3/12 | 0.222 | 0.137 | 0.0109 |
| rec2020.png (16-bit + cICP 9/13) | sdr-srgb | Rgb10a2Unorm | 3/12 | 0.047 | 0.026 | 0.0109 |
| rec2020.png (16-bit + cICP 9/13) | sdr-display-p3 | Rgba8Unorm | 3/12 | 0.191 | 0.083 | 0.0109 |
| rec2020.png (16-bit + cICP 9/13) | sdr-display-p3 | Rgb10a2Unorm | 3/12 | 0.047 | 0.029 | 0.0109 |
| rec2020.png (16-bit + cICP 9/13) | scRGB | Rgba16Float | 12/12 | 0.016 | 0.010 | 0.0109 |
| rec2020.png (16-bit + cICP 9/13) | extended-linear-display-p3 | Rgba16Float | 12/12 | 0.034 | 0.013 | 0.0109 |
| rec2020.png (16-bit + cICP 9/13) | pq-rec2020 | Rgb10a2Unorm | 12/12 | 0.074 | 0.025 | 0.0109 |
| rec2020.png (16-bit + cICP 9/13) | pq-rec2020 | Rgba16Float | 12/12 | 0.079 | 0.040 | 0.0109 |
| rec2020.png (16-bit + cICP 9/13) | hlg-rec2020 | Rgb10a2Unorm | 12/12 | 0.114 | 0.038 | 0.0109 |
| pq-ramp.png (16-bit + cICP 9/16) | pq-rec2020 | Rgb10a2Unorm | 20/20 | 0.170 | 0.053 | 0.0375 |
| pq-ramp.png (16-bit + cICP 9/16) | pq-rec2020 | Rgba16Float | 20/20 | 0.303 | 0.059 | 0.0375 |
| pq-ramp.png (16-bit + cICP 9/16) | scRGB | Rgba16Float | 20/20 | 0.034 | 0.008 | 0.0375 |
| pq-ramp.png (16-bit + cICP 9/16) | extended-linear-display-p3 | Rgba16Float | 20/20 | 0.098 | 0.024 | 0.0375 |
| pq-ramp.png (16-bit + cICP 9/16) | hlg-rec2020 | Rgb10a2Unorm | 20/20 | 0.098 | 0.032 | 0.0375 |
| pq-ramp.png (16-bit + cICP 9/16) | extended-linear-display-p3-tonemapped | Rgba16Float | 20/20 | 0.019 | 0.008 | 0.0375 |
| pq-ramp.png (16-bit + cICP 9/16) | sdr-srgb-bt2390 | Rgba8Unorm | 20/20 | 0.147 | 0.058 | 0.0375 |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | pq-rec2020 | Rgb10a2Unorm | 20/20 | 1.040 | 0.102 | 1.0089 |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | pq-rec2020 | Rgba16Float | 20/20 | 0.533 | 0.092 | 1.0089 |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | scRGB | Rgba16Float | 20/20 | 1.020 | 0.102 | 1.0089 |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | extended-linear-display-p3 | Rgba16Float | 20/20 | 1.017 | 0.117 | 1.0089 |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | hlg-rec2020 | Rgb10a2Unorm | 20/20 | 0.981 | 0.099 | 1.0089 |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | extended-linear-display-p3-tonemapped | Rgba16Float | 20/20 | 1.017 | 0.088 | 1.0089 |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | sdr-srgb-bt2390 | Rgba8Unorm | 20/20 | 0.871 | 0.099 | 1.0089 |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | pq-rec2020 | Rgb10a2Unorm | 20/20 | 0.743 | 0.220 | 0.7150 |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | pq-rec2020 | Rgba16Float | 20/20 | 0.736 | 0.187 | 0.7150 |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | scRGB | Rgba16Float | 20/20 | 0.720 | 0.194 | 0.7150 |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | extended-linear-display-p3 | Rgba16Float | 20/20 | 0.717 | 0.199 | 0.7150 |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | hlg-rec2020 | Rgb10a2Unorm | 20/20 | 0.749 | 0.175 | 0.7150 |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | extended-linear-display-p3-tonemapped | Rgba16Float | 20/20 | 0.725 | 0.127 | 0.7150 |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | sdr-srgb-bt2390 | Rgba8Unorm | 20/20 | 0.853 | 0.116 | 0.7150 |
| hlg-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | pq-rec2020 | Rgb10a2Unorm | 13/13 | 0.390 | 0.137 | 0.3721 |
| hlg-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | pq-rec2020 | Rgba16Float | 13/13 | 0.356 | 0.135 | 0.3721 |
| hlg-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | scRGB | Rgba16Float | 13/13 | 0.367 | 0.135 | 0.3721 |
| hlg-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | extended-linear-display-p3 | Rgba16Float | 13/13 | 0.371 | 0.145 | 0.3721 |
| hlg-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | hlg-rec2020 | Rgb10a2Unorm | 13/13 | 0.373 | 0.136 | 0.3721 |
| hlg-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | extended-linear-display-p3-tonemapped | Rgba16Float | 13/13 | 0.370 | 0.110 | 0.3721 |
| hlg-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | sdr-srgb-bt2390 | Rgba8Unorm | 13/13 | 0.391 | 0.111 | 0.3721 |
| hlg-ramp.png (16-bit + cICP 9/18) | pq-rec2020 | Rgb10a2Unorm | 13/13 | 0.081 | 0.035 | 0.0073 |
| hlg-ramp.png (16-bit + cICP 9/18) | pq-rec2020 | Rgba16Float | 13/13 | 0.076 | 0.030 | 0.0073 |
| hlg-ramp.png (16-bit + cICP 9/18) | scRGB | Rgba16Float | 13/13 | 0.015 | 0.006 | 0.0073 |
| hlg-ramp.png (16-bit + cICP 9/18) | extended-linear-display-p3 | Rgba16Float | 13/13 | 0.098 | 0.023 | 0.0073 |
| hlg-ramp.png (16-bit + cICP 9/18) | hlg-rec2020 | Rgb10a2Unorm | 13/13 | 0.062 | 0.030 | 0.0073 |
| hlg-ramp.png (16-bit + cICP 9/18) | extended-linear-display-p3-tonemapped | Rgba16Float | 13/13 | 0.019 | 0.007 | 0.0073 |
| hlg-ramp.png (16-bit + cICP 9/18) | sdr-srgb-bt2390 | Rgba8Unorm | 13/13 | 0.162 | 0.050 | 0.0073 |
| scene.exr (f32 linear Rec.709) | pq-rec2020 | Rgb10a2Unorm | 11/11 | 0.200 | 0.054 | 0.0069 |
| scene.exr (f32 linear Rec.709) | pq-rec2020 | Rgba16Float | 11/11 | 0.078 | 0.037 | 0.0069 |
| scene.exr (f32 linear Rec.709) | scRGB | Rgba16Float | 11/11 | 0.021 | 0.006 | 0.0069 |
| scene.exr (f32 linear Rec.709) | extended-linear-display-p3 | Rgba16Float | 11/11 | 0.083 | 0.035 | 0.0069 |
| scene.exr (f32 linear Rec.709) | hlg-rec2020 | Rgb10a2Unorm | 11/11 | 0.072 | 0.031 | 0.0069 |
| scene.exr (f32 linear Rec.709) | extended-linear-display-p3-tonemapped | Rgba16Float | 11/11 | 0.021 | 0.008 | 0.0069 |
| scene.exr (f32 linear Rec.709) | sdr-srgb-bt2390 | Rgba8Unorm | 11/11 | 0.141 | 0.040 | 0.0069 |

## PQ / HLG achromatic ramp, 1-1000 cd/m², max relative luminance error
| file | output | target | max error | worst patch |
|---|---|---|---|---|
| pq-ramp.png (16-bit + cICP 9/16) | pq-rec2020 | Rgb10a2Unorm | 0.766 % | 2 nits |
| pq-ramp.png (16-bit + cICP 9/16) | pq-rec2020 | Rgba16Float | 0.460 % | 150 nits |
| pq-ramp.png (16-bit + cICP 9/16) | scRGB | Rgba16Float | 0.085 % | 1 nits |
| pq-ramp.png (16-bit + cICP 9/16) | extended-linear-display-p3 | Rgba16Float | 0.045 % | 203 nits |
| pq-ramp.png (16-bit + cICP 9/16) | hlg-rec2020 | Rgb10a2Unorm | 0.868 % | 1 nits |
| pq-ramp.png (16-bit + cICP 9/16) | extended-linear-display-p3-tonemapped | Rgba16Float | 0.105 % | 1 nits |
| pq-ramp.png (16-bit + cICP 9/16) | sdr-srgb-bt2390 | Rgba8Unorm | 3.028 % | 1 nits |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | pq-rec2020 | Rgb10a2Unorm | 0.766 % | 2 nits |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | pq-rec2020 | Rgba16Float | 0.801 % | 1 nits |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | scRGB | Rgba16Float | 0.757 % | 1 nits |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | extended-linear-display-p3 | Rgba16Float | 0.747 % | 2 nits |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | hlg-rec2020 | Rgb10a2Unorm | 1.536 % | 1 nits |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | extended-linear-display-p3-tonemapped | Rgba16Float | 0.747 % | 2 nits |
| pq-ramp.avif (10-bit 4:4:4 GBR, rav1e q0) | sdr-srgb-bt2390 | Rgba8Unorm | 3.028 % | 1 nits |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | pq-rec2020 | Rgb10a2Unorm | 4.679 % | 20 nits |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | pq-rec2020 | Rgba16Float | 4.791 % | 20 nits |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | scRGB | Rgba16Float | 4.687 % | 20 nits |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | extended-linear-display-p3 | Rgba16Float | 4.672 % | 20 nits |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | hlg-rec2020 | Rgb10a2Unorm | 4.880 % | 20 nits |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | extended-linear-display-p3-tonemapped | Rgba16Float | 4.720 % | 20 nits |
| pq-ramp.avif (10-bit 4:4:4 BT.2020 YUV, rav1e q40) | sdr-srgb-bt2390 | Rgba8Unorm | 5.545 % | 20 nits |
| pq-ramp.heic (ImageIO 10-bit HEVC, ImageIO decode-to-HDR) | pq-rec2020 | Rgba16Float | 0.801 % | 1 nits |
| pq-ramp.heic (ImageIO 10-bit HEVC, ImageIO decode-to-HDR) | pq-rec2020 | Rgb10a2Unorm | 0.766 % | 2 nits |
| pq-ramp.heic (ImageIO 10-bit HEVC, ImageIO decode-to-HDR) | scRGB | Rgba16Float | 0.818 % | 1 nits |
| pq-ramp.avif (rav1e YUV q40, ImageIO decode-to-HDR) | pq-rec2020 | Rgba16Float | 4.791 % | 20 nits |

## Banding
| ramp | storage | output | levels | max band step / 12-bit-PQ JND | max step ΔE00 | max error ΔE00 |
|---|---|---|---|---|---|---|
| sdr shadows 0-20 nits | rgba8-srgb | sdr 8-bit | 90 | 57.66 | 0.356 | 0.178 |
| sdr shadows 0-20 nits | rgba8-srgb | sdr 10-bit | 90 | 57.61 | 0.396 | 0.198 |
| sdr shadows 0-20 nits | rgba8-srgb | extended linear f16 | 90 | 57.71 | 0.368 | 0.188 |
| sdr shadows 0-20 nits | rgba16f-linear | sdr 8-bit | 90 | 57.66 | 0.356 | 0.181 |
| sdr shadows 0-20 nits | rgba16f-linear | sdr 10-bit | 358 | 15.74 | 0.089 | 0.049 |
| sdr shadows 0-20 nits | rgba16f-linear | extended linear f16 | 4967 | 0.59 | 0.022 | 0.016 |
| hdr pq 1-1000 nits | today: rgba8-srgb (clipped) | pq 10-bit | 241 | 16.46 | 0.527 | 34.509 |
| hdr pq 1-1000 nits | today: rgba8-srgb (clipped) | pq f16 | 241 | 17.50 | 0.430 | 34.525 |
| hdr pq 1-1000 nits | 8-bit PQ | pq 10-bit | 155 | 20.69 | 1.092 | 0.549 |
| hdr pq 1-1000 nits | 8-bit PQ | pq f16 | 155 | 18.35 | 0.975 | 0.544 |
| hdr pq 1-1000 nits | rgba16f-linear | pq 10-bit | 617 | 4.03 | 0.235 | 0.122 |
| hdr pq 1-1000 nits | rgba16f-linear | pq f16 | 2360 | 2.00 | 0.108 | 0.115 |

## Gain maps
| file | writer → reader | display headroom (log2) | weight | max ΔE00 | max lum. error |
|---|---|---|---|---|---|
| ultra-hdr q90.jpg (1809 bytes) | spike (ISO 21496-1 APP2 + hdrgm XMP) | 0.0 | 0.00 | 0.750 | 2.06 % |
| ultra-hdr q90.jpg (1809 bytes) | spike (ISO 21496-1 APP2 + hdrgm XMP) | 1.0 | 0.50 | 0.750 | 2.06 % |
| ultra-hdr q90.jpg (1809 bytes) | spike (ISO 21496-1 APP2 + hdrgm XMP) | 2.0 | 1.00 | 0.750 | 2.06 % |
| ultra-hdr q90.jpg (1809 bytes) | spike (ISO 21496-1 APP2 + hdrgm XMP) | 3.0 | 1.00 | 0.750 | 2.06 % |
| ultra-hdr q100.jpg (1846 bytes) | spike (ISO 21496-1 APP2 + hdrgm XMP) | 0.0 | 0.00 | 0.750 | 2.06 % |
| ultra-hdr q100.jpg (1846 bytes) | spike (ISO 21496-1 APP2 + hdrgm XMP) | 1.0 | 0.50 | 0.750 | 2.06 % |
| ultra-hdr q100.jpg (1846 bytes) | spike (ISO 21496-1 APP2 + hdrgm XMP) | 2.0 | 1.00 | 0.750 | 2.06 % |
| ultra-hdr q100.jpg (1846 bytes) | spike (ISO 21496-1 APP2 + hdrgm XMP) | 3.0 | 1.00 | 0.750 | 2.06 % |
| gainmap.heic (1458 bytes) | CoreImage (macOS) → ImageIO kCGImageSourceDecodeToHDR | n/a | 1.00 | 6.399 | 24.85 % |
| gainmap.jpg (14913 bytes) | CoreImage (macOS) → ImageIO kCGImageSourceDecodeToHDR | n/a | 1.00 | 6.557 | 24.97 % |
| gainmap.jpg (14913 bytes) | CoreImage (macOS) → spike ISO 21496-1 reader | 0.0 | 0.00 | 0.320 | 1.44 % |
| gainmap.jpg (14913 bytes) | CoreImage (macOS) → spike ISO 21496-1 reader | 16.0 | 1.00 | 6.437 | 24.40 % |
| gainmap.jpg (14913 bytes) | spike reader vs ImageIO reader (same CoreImage file) | 16.0 | 1.00 | 0.496 | 1.11 % |

## Costs (macos-27.0.1-arm64-apple-m4-24gb, 808fa3584c, contended=True, load { 56.78 51.33 67.15 } → { 25.48 41.31 61.38 })
| scenario | n | p50 ms | p95 ms | p99 ms | max ms | peak heap MiB | details |
|---|---|---|---|---|---|---|---|
| decode-to-f16/2mp/jxl16-lossless | 7 | 127.9 | 143.2 | 143.2 | 143.2 | 87.6 | fileBytes=3819222, outputBytes=16003680 |
| decode-to-f16/2mp/avif10-pq-yuv444-q40 | 7 | 161.7 | 181.8 | 181.8 | 181.8 | 57.2 | fileBytes=17620, outputBytes=16003680 |
| decode-to-f16/24mp/png16-cicp-pq | 7 | 304.1 | 328.3 | 328.3 | 328.3 | 366.5 | fileBytes=112632083, outputBytes=192000000 |
| decode-to-f16/24mp/tiff16-p3-icc | 7 | 57.0 | 66.7 | 66.7 | 66.7 | 367.0 | fileBytes=192002352, outputBytes=192000000 |
| decode-to-f16/24mp/jpeg8-q90 | 7 | 48.0 | 48.9 | 48.9 | 48.9 | 251.8 | fileBytes=954122, outputBytes=192000000 |
| decode-today-rgba8/24mp/jpeg8-q90 | 7 | 38.8 | 40.9 | 40.9 | 40.9 | 160.2 | fileBytes=954122, outputBytes=96000000 |
| decode-to-f16/24mp/exr-f32 | 7 | 327.8 | 356.5 | 356.5 | 356.5 | 732.8 | fileBytes=340289972, outputBytes=192000000 |
| decode-to-f16/24mp/jxl16-lossless | 7 | 543.1 | 608.1 | 608.1 | 608.1 | 591.3 | error=frame error: modular stream error: entropy decoder error: error from bitstream: I/O error: unexpected end of file, fileBytes=43427349, outputBytes=0 |
| decode-to-f16/24mp/avif10-pq-yuv444-q40 | 7 | 0.0 | 0.0 | 0.0 | 0.0 | 0.1 | error=not enough data: AV1 entropy tile payload is too short, fileBytes=54048, outputBytes=0 |
| tiles-512-f16-pyramid/24mp | 7 | 25.1 | 40.6 | 40.6 | 40.6 | 297.2 | bytes=270532608, tiles=129 |
| zstd-l1/24mp/full-f16 | 2 | 326.8 | 329.9 | 329.9 | 329.9 | 183.8 | compressedBytes=110281590, inputBytes=192000000, ratio=1.74 |
| zstd-l3/24mp/full-f16 | 2 | 722.8 | 728.2 | 728.2 | 728.2 | 183.8 | compressedBytes=79776149, inputBytes=192000000, ratio=2.41 |
| zstd-decompress-l3/24mp/full-f16 | 2 | 185.3 | 194.5 | 194.5 | 194.5 | 183.1 | compressedBytes=79776149 |
| zstd-l9/24mp/full-f16 | 2 | 2333.1 | 2418.5 | 2418.5 | 2418.5 | 183.8 | compressedBytes=70746222, inputBytes=192000000, ratio=2.71 |
| zstd-l3-byteshuffle/24mp/full-f16 | 2 | 380.2 | 382.6 | 382.6 | 382.6 | 183.8 | compressedBytes=72158679, inputBytes=192000000, ratio=2.66 |
| bc6h-very_fast/24mp/thumb-256 | 10 | 0.3 | 0.3 | 0.3 | 0.3 | 0.0 | bc6hBytes=24064, f16Bytes=192512, height=128, width=188, ΔE00 p50/p95/p99 0.18/1.05/2.14 |
| bc6h-basic/24mp/thumb-256 | 10 | 7.3 | 7.6 | 7.6 | 7.6 | 0.0 | bc6hBytes=24064, f16Bytes=192512, height=128, width=188, ΔE00 p50/p95/p99 0.18/1.03/2.10 |
| bc6h-slow/24mp/thumb-256 | 10 | 31.0 | 31.2 | 31.2 | 31.2 | 0.0 | bc6hBytes=24064, f16Bytes=192512, height=128, width=188, ΔE00 p50/p95/p99 0.17/1.04/2.12 |
| bc7-opaque_fast/24mp/thumb-256 | 10 | 9.0 | 9.1 | 9.1 | 9.1 | 0.0 | bc7Bytes=24064, height=128, rgba8Bytes=96256, width=188 |
| bc7-opaque_basic/24mp/thumb-256 | 10 | 21.4 | 21.7 | 21.7 | 21.7 | 0.0 | bc7Bytes=24064, height=128, rgba8Bytes=96256, width=188 |
| bc6h-very_fast/24mp/thumb-512 | 10 | 1.1 | 1.2 | 1.2 | 1.2 | 0.1 | bc6hBytes=94752, f16Bytes=758016, height=252, width=376, ΔE00 p50/p95/p99 0.14/0.77/1.77 |
| bc6h-basic/24mp/thumb-512 | 10 | 28.3 | 28.6 | 28.6 | 28.6 | 0.1 | bc6hBytes=94752, f16Bytes=758016, height=252, width=376, ΔE00 p50/p95/p99 0.13/0.71/1.65 |
| bc6h-slow/24mp/thumb-512 | 10 | 123.7 | 126.5 | 126.5 | 126.5 | 0.1 | bc6hBytes=94752, f16Bytes=758016, height=252, width=376, ΔE00 p50/p95/p99 0.12/0.72/1.68 |
| bc7-opaque_fast/24mp/thumb-512 | 10 | 35.5 | 35.7 | 35.7 | 35.7 | 0.1 | bc7Bytes=94752, height=252, rgba8Bytes=379008, width=376 |
| bc7-opaque_basic/24mp/thumb-512 | 10 | 87.2 | 89.3 | 89.3 | 89.3 | 0.1 | bc7Bytes=94752, height=252, rgba8Bytes=379008, width=376 |
| decode-to-f16/100mp/png16-cicp-pq | 3 | 1214.1 | 1227.8 | 1227.8 | 1227.8 | 1524.3 | fileBytes=465465267, outputBytes=799027200 |
| decode-to-f16/100mp/tiff16-p3-icc | 3 | 237.0 | 259.2 | 259.2 | 259.2 | 1524.8 | fileBytes=799033960, outputBytes=799027200 |
| decode-to-f16/100mp/jpeg8-q90 | 3 | 181.2 | 190.3 | 190.3 | 190.3 | 1047.8 | fileBytes=3422807, outputBytes=799027200 |
| decode-today-rgba8/100mp/jpeg8-q90 | 3 | 134.1 | 134.8 | 134.8 | 134.8 | 666.8 | fileBytes=3422807, outputBytes=399513600 |
| tiles-512-f16-pyramid/100mp | 3 | 129.0 | 205.0 | 205.0 | 205.0 | 1198.1 | bytes=1075838976, tiles=513 |
| zstd-l1/100mp/full-f16 | 1 | 1473.4 | 1473.4 | 1473.4 | 1473.4 | 765.0 | compressedBytes=423220087, inputBytes=799027200, ratio=1.89 |
| zstd-l3/100mp/full-f16 | 1 | 3153.2 | 3153.2 | 3153.2 | 3153.2 | 765.0 | compressedBytes=292925397, inputBytes=799027200, ratio=2.73 |
| zstd-decompress-l3/100mp/full-f16 | 2 | 880.1 | 1800.2 | 1800.2 | 1800.2 | 762.0 | compressedBytes=292925397 |
| zstd-l9/100mp/full-f16 | 1 | 10458.3 | 10458.3 | 10458.3 | 10458.3 | 765.0 | compressedBytes=256552691, inputBytes=799027200, ratio=3.11 |
| zstd-l3-byteshuffle/100mp/full-f16 | 2 | 3441.3 | 4812.2 | 4812.2 | 4812.2 | 765.0 | compressedBytes=286485728, inputBytes=799027200, ratio=2.79 |
| bc6h-very_fast/100mp/thumb-256 | 10 | 0.7 | 0.7 | 0.7 | 0.7 | 0.0 | bc6hBytes=24576, f16Bytes=196608, height=128, width=192, ΔE00 p50/p95/p99 0.18/0.99/2.10 |
| bc6h-basic/100mp/thumb-256 | 10 | 20.8 | 44.7 | 44.7 | 44.7 | 0.0 | bc6hBytes=24576, f16Bytes=196608, height=128, width=192, ΔE00 p50/p95/p99 0.17/0.99/2.04 |
| bc6h-slow/100mp/thumb-256 | 10 | 105.0 | 188.4 | 188.4 | 188.4 | 0.0 | bc6hBytes=24576, f16Bytes=196608, height=128, width=192, ΔE00 p50/p95/p99 0.17/1.00/2.06 |
| bc7-opaque_fast/100mp/thumb-256 | 10 | 29.7 | 64.3 | 64.3 | 64.3 | 0.0 | bc7Bytes=24576, height=128, rgba8Bytes=98304, width=192 |
| bc7-opaque_basic/100mp/thumb-256 | 10 | 70.5 | 172.2 | 172.2 | 172.2 | 0.0 | bc7Bytes=24576, height=128, rgba8Bytes=98304, width=192 |
| bc6h-very_fast/100mp/thumb-512 | 10 | 2.8 | 15.3 | 15.3 | 15.3 | 0.1 | bc6hBytes=98304, f16Bytes=786432, height=256, width=384, ΔE00 p50/p95/p99 0.14/0.78/1.78 |
| bc6h-basic/100mp/thumb-512 | 10 | 98.1 | 115.8 | 115.8 | 115.8 | 0.1 | bc6hBytes=98304, f16Bytes=786432, height=256, width=384, ΔE00 p50/p95/p99 0.13/0.70/1.72 |
| bc6h-slow/100mp/thumb-512 | 10 | 497.0 | 653.5 | 653.5 | 653.5 | 0.1 | bc6hBytes=98304, f16Bytes=786432, height=256, width=384, ΔE00 p50/p95/p99 0.13/0.71/1.74 |
| bc7-opaque_fast/100mp/thumb-512 | 10 | 118.5 | 182.1 | 182.1 | 182.1 | 0.1 | bc7Bytes=98304, height=256, rgba8Bytes=393216, width=384 |
| bc7-opaque_basic/100mp/thumb-512 | 10 | 112.0 | 145.6 | 145.6 | 145.6 | 0.1 | bc7Bytes=98304, height=256, rgba8Bytes=393216, width=384 |
- 24mp: 512 px f16 pyramid = 129 tiles, 270532608 raw bytes, 92618380 bytes after per-tile zstd-3
- 24mp: thumbnail 188x128 f16 192512 B, f16+zstd-3 125662 B
- 24mp: thumbnail 376x252 f16 758016 B, f16+zstd-3 470697 B
- 100mp: 512 px f16 pyramid = 513 tiles, 1075838976 raw bytes, 313806711 bytes after per-tile zstd-3
- 100mp: thumbnail 192x128 f16 196608 B, f16+zstd-3 131152 B
- 100mp: thumbnail 384x256 f16 786432 B, f16+zstd-3 489785 B

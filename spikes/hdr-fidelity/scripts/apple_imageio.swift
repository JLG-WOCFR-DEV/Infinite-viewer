// macOS helper for the HDR fidelity spike. Synthetic inputs only.
//
//   swift apple_imageio.swift encode-pq <in.u16> <w> <h> <out.avif|out.heic>
//       16-bit PQ Rec.2020 RGB samples → ImageIO AVIF/HEIC (quality 1.0).
//   swift apple_imageio.swift encode-gainmap <sdr.f32> <hdr.f32> <w> <h> <out.heic|out.jpg>
//       linear sRGB float RGBA SDR base + HDR alternate → CoreImage gain-map HEIC/JPEG.
//   swift apple_imageio.swift decode-hdr <in> <out.f32>
//       ImageIO decode with kCGImageSourceDecodeToHDR into extended linear Rec.2020 float RGBA.
//       Prints "width height properties-json" on stdout.

import CoreImage
import Foundation
import ImageIO
import UniformTypeIdentifiers

func fail(_ message: String) -> Never {
    FileHandle.standardError.write((message + "\n").data(using: .utf8)!)
    exit(1)
}

func readFile(_ path: String) -> Data {
    guard let data = FileManager.default.contents(atPath: path) else { fail("cannot read \(path)") }
    return data
}

func utType(for path: String) -> CFString {
    switch (path as NSString).pathExtension.lowercased() {
    case "avif": return "public.avif" as CFString
    case "heic": return UTType.heic.identifier as CFString
    case "jpg", "jpeg": return UTType.jpeg.identifier as CFString
    default: fail("unknown extension \(path)")
    }
}

func encodePQ(_ input: String, _ w: Int, _ h: Int, _ output: String) {
    let data = readFile(input)
    guard let provider = CGDataProvider(data: data as CFData),
          let space = CGColorSpace(name: CGColorSpace.itur_2100_PQ) else { fail("provider") }
    let info = CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue | CGBitmapInfo.byteOrder16Little.rawValue)
    guard let image = CGImage(width: w, height: h, bitsPerComponent: 16, bitsPerPixel: 64, bytesPerRow: w * 8,
                              space: space, bitmapInfo: info, provider: provider, decode: nil,
                              shouldInterpolate: false, intent: .defaultIntent) else { fail("cgimage") }
    let out = NSMutableData()
    guard let dest = CGImageDestinationCreateWithData(out, utType(for: output), 1, nil) else { fail("destination") }
    CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: 1.0] as CFDictionary)
    guard CGImageDestinationFinalize(dest) else { fail("finalize") }
    out.write(toFile: output, atomically: true)
}

func floatImage(_ path: String, _ w: Int, _ h: Int) -> CIImage {
    let data = readFile(path)
    guard let space = CGColorSpace(name: CGColorSpace.extendedLinearSRGB) else { fail("space") }
    return CIImage(bitmapData: data, bytesPerRow: w * 16, size: CGSize(width: w, height: h), format: .RGBAf, colorSpace: space)
}

func encodeGainMap(_ sdrPath: String, _ hdrPath: String, _ w: Int, _ h: Int, _ output: String) {
    let sdr = floatImage(sdrPath, w, h)
    let hdr = floatImage(hdrPath, w, h)
    let context = CIContext()
    guard let srgb = CGColorSpace(name: CGColorSpace.sRGB) else { fail("srgb") }
    let options: [CIImageRepresentationOption: Any] = [.hdrImage: hdr]
    let data: Data?
    if output.hasSuffix(".heic") {
        data = context.heifRepresentation(of: sdr, format: .RGBA8, colorSpace: srgb, options: options)
    } else {
        data = context.jpegRepresentation(of: sdr, colorSpace: srgb, options: options)
    }
    guard let data else { fail("CoreImage gain-map encode failed") }
    try? data.write(to: URL(fileURLWithPath: output))
}

func decodeHDR(_ input: String, _ output: String) {
    let data = readFile(input)
    guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { fail("source") }
    let options = [kCGImageSourceDecodeRequest: kCGImageSourceDecodeToHDR] as CFDictionary
    guard let image = CGImageSourceCreateImageAtIndex(source, 0, options) else { fail("decode") }
    let (w, h) = (image.width, image.height)
    guard let space = CGColorSpace(name: CGColorSpace.extendedLinearITUR_2020) else { fail("space") }
    let info = CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.floatComponents.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
    guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 32, bytesPerRow: w * 16, space: space, bitmapInfo: info.rawValue) else { fail("context") }
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    guard let pixels = ctx.data else { fail("pixels") }
    let bytes = Data(bytes: pixels, count: w * h * 16)
    try? bytes.write(to: URL(fileURLWithPath: output))
    let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [String: Any] ?? [:]
    let depth = props[kCGImagePropertyDepth as String] as? Int ?? 0
    let profile = props[kCGImagePropertyProfileName as String] as? String ?? ""
    let auxISO = CGImageSourceCopyAuxiliaryDataInfoAtIndex(source, 0, kCGImageAuxiliaryDataTypeISOGainMap) != nil
    let auxApple = CGImageSourceCopyAuxiliaryDataInfoAtIndex(source, 0, kCGImageAuxiliaryDataTypeHDRGainMap) != nil
    let summary: [String: Any] = [
        "width": w, "height": h, "depth": depth, "profile": profile,
        "isoGainMap": auxISO, "appleGainMap": auxApple,
        "decodedBitsPerComponent": image.bitsPerComponent,
        "decodedColorSpace": (image.colorSpace?.name as String?) ?? "",
    ]
    let json = try? JSONSerialization.data(withJSONObject: summary, options: [.sortedKeys])
    print(String(data: json ?? Data(), encoding: .utf8) ?? "{}")
}

let args = CommandLine.arguments
guard args.count >= 2 else { fail("usage: see header") }
switch args[1] {
case "encode-pq": encodePQ(args[2], Int(args[3])!, Int(args[4])!, args[5])
case "encode-gainmap": encodeGainMap(args[2], args[3], Int(args[4])!, Int(args[5])!, args[6])
case "decode-hdr": decodeHDR(args[2], args[3])
default: fail("unknown command \(args[1])")
}

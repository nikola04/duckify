// Render packaging/macos/dmg/background.svg to the 1x + 2x TIFF that Finder shows.
// Run from the repo root after changing the SVG: swift scripts/render-dmg-background.swift
import AppKit

let folder = "packaging/macos/dmg/"
let size = NSSize(width: 660, height: 420)
let svg = NSImage(contentsOfFile: folder + "background.svg")!

let images = [1, 2].map { scale -> NSBitmapImageRep in
    let image = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(size.width) * scale,
        pixelsHigh: Int(size.height) * scale, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)!.retagging(with: .sRGB)!
    // Size in points: this is what marks the second image as 2x.
    image.size = size
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
    svg.draw(in: NSRect(origin: .zero, size: size))
    return image
}
try! NSBitmapImageRep.tiffRepresentationOfImageReps(in: images, using: .lzw, factor: 0)!
    .write(to: URL(fileURLWithPath: folder + "background.tiff"))

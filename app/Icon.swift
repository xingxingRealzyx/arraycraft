import AppKit

// Draw the six-capsule mark from the FigCraft title bar at each native icon size.
func render(_ size: Int) -> Data {
    let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
    )!
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)!
    let ctx = NSGraphicsContext.current!.cgContext
    ctx.scaleBy(x: CGFloat(size) / 1024, y: CGFloat(size) / 1024)
    let tile = NSBezierPath(roundedRect: NSRect(x: 101, y: 101, width: 822, height: 822),
                            xRadius: 201, yRadius: 201)
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -12), blur: 22,
                  color: NSColor.black.withAlphaComponent(0.30).cgColor)
    NSColor.black.setFill()
    tile.fill()
    ctx.restoreGState()
    let teal = NSColor(srgbRed: 0, green: 0.48, blue: 0.455, alpha: 1)
    let mint = NSColor(srgbRed: 0.63, green: 0.976, blue: 0.902, alpha: 1)
    teal.setFill()
    tile.fill()
    func disc(_ x: CGFloat, _ y: CGFloat, _ radius: CGFloat) -> NSBezierPath {
        NSBezierPath(ovalIn: NSRect(x: x-radius, y: y-radius, width: radius*2, height: radius*2))
    }
    let orbit = disc(512, 512, 243)
    mint.setStroke()
    orbit.lineWidth = size < 64 ? 36 : 24
    orbit.stroke()
    NSColor.white.setFill()
    for i in 0..<6 {
        let angle = CGFloat(i) * .pi / 3
        disc(512 + 243 * cos(angle), 512 + 243 * sin(angle), size < 64 ? 74 : 62).fill()
    }
    mint.setFill()
    disc(512, 512, 75).fill()
    return bitmap.representation(using: .png, properties: [:])!
}

let folder = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
for points in [16, 32, 128, 256, 512] {
    for factor in [1, 2] {
        let suffix = factor == 2 ? "@2x" : ""
        try render(points * factor)
            .write(to: folder.appendingPathComponent("icon_\(points)x\(points)\(suffix).png"))
    }
}

// Native clipboard/Accessibility acceptance for a disposable GitHub-hosted macOS desktop.
// Never grant Accessibility permissions or inspect the prior clipboard.
import AppKit
import ApplicationServices
import CryptoKit
import Foundation
import Darwin

struct TrialFailure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}
func require(_ satisfied: @autoclosure () -> Bool, _ message: String) throws {
    if !satisfied() { throw TrialFailure(message) }
}
func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
    var result: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, name as CFString, &result) == .success ? result : nil
}
func exactButtons(_ root: AXUIElement, _ label: String) throws -> [AXUIElement] {
    // Only descend from the specified app, never the system-wide Accessibility tree.
    var queue = [root]
    var visited = [AXUIElement]()
    var matches = [AXUIElement]()
    var index = 0
    let deadline = Date().addingTimeInterval(8)
    while index < queue.count {
        try require(index < 2000 && Date() < deadline, "Bounded Accessibility scan exceeded")
        let element = queue[index]
        index += 1
        if visited.contains(where: { CFEqual($0, element) }) { continue }
        visited.append(element)
        if attribute(element, "AXRole") as? String == "AXButton" {
            let labels = ["AXTitle", "AXDescription", "AXHelp"].compactMap { attribute(element, $0) as? String }
            if labels.contains(where: { $0.caseInsensitiveCompare(label) == .orderedSame }) { matches.append(element) }
        }
        if let children = attribute(element, "AXChildren") as? [AXUIElement] {
            try require(queue.count + children.count <= 2000, "Accessibility tree exceeded node bound")
            queue.append(contentsOf: children)
        }
    }
    try require(matches.count <= 1, "Ambiguous exact Accessibility button")
    return matches
}
func waitButton(_ root: AXUIElement, _ label: String, timeout: Double) throws -> AXUIElement {
    let deadline = Date().addingTimeInterval(timeout)
    repeat {
        if let button = try exactButtons(root, label).first {
            if (attribute(button, "AXEnabled") as? Bool) == true { return button }
        }
        RunLoop.current.run(until: Date().addingTimeInterval(0.5))
    } while Date() < deadline
    throw TrialFailure("Exact enabled Accessibility button did not appear: " + label)
}

let width = 41
let height = 31
func expectedPixel(_ x: Int, _ y: Int) -> [Int] {
    x < 11 && y < 7 ? [255, 0, 0, 255] : [0, 0, 255, 255]
}
func syntheticBitmap() throws -> NSBitmapImageRep {
    guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0) else { throw TrialFailure("Could not create synthetic bitmap") }
    for y in 0..<height {
        for x in 0..<width {
            var pixel = expectedPixel(x, y)
            pixel.withUnsafeMutableBufferPointer { bitmap.setPixel($0.baseAddress!, atX: x, y: y) }
        }
    }
    return bitmap
}
func digest(_ bytes: Data) -> String {
    SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
}
func verifyAttachment(_ profile: URL, _ id: String) throws -> [String: Any] {
    let fm = FileManager.default
    let chats = profile.appendingPathComponent("conversations", isDirectory: true)
    let files = chats.appendingPathComponent(id + ".files", isDirectory: true)
    let names = try fm.contentsOfDirectory(atPath: files.path)
    try require(names.count == 1, "Expected exactly one clipboard attachment")
    let name = names[0]
    try require(name.range(of: "^[a-f0-9]{8}-clipboard-1\\.png$", options: .regularExpression) != nil,
        "Unexpected attachment name")
    let file = files.appendingPathComponent(name)
    let values = try file.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey])
    try require(values.isRegularFile == true && values.isSymbolicLink == false && (values.fileSize ?? 0) <= 32768,
        "Attachment must be one small regular synthetic PNG")
    let data = try Data(contentsOf: file)
    try require(data.prefix(8) == Data([137,80,78,71,13,10,26,10]), "Expected PNG signature")
    guard let image = NSBitmapImageRep(data: data) else { throw TrialFailure("Unable to decode saved PNG") }
    try require(image.pixelsWide == width && image.pixelsHigh == height && image.bitsPerSample == 8 &&
        !image.isPlanar && (image.samplesPerPixel == 3 || image.samplesPerPixel == 4) &&
        !image.bitmapFormat.contains(.alphaFirst), "Unexpected saved PNG layout")
    var pixel = [Int](repeating: 0, count: image.samplesPerPixel)
    for y in 0..<height {
        for x in 0..<width {
            pixel.withUnsafeMutableBufferPointer { image.getPixel($0.baseAddress!, atX: x, y: y) }
            let rgba = pixel.count == 3 ? pixel + [255] : pixel
            try require(rgba == expectedPixel(x, y), "Synthetic PNG RGBA comparison failed")
        }
    }
    return ["draft_shown": true, "png_sha256": digest(data), "png_bytes": data.count,
        "width": width, "height": height, "pixels_checked": width * height]
}
// The process can exist for several seconds before Launch Services knows about it.
// Wait for the exact staged executable and for AppKit initialization to finish.
func waitForDesktop(_ pid: pid_t, profile: URL) throws -> NSRunningApplication {
    let scratch = profile.deletingLastPathComponent()
    guard let runner = ProcessInfo.processInfo.environment["RUNNER_TEMP"],
          scratch.lastPathComponent.hasPrefix("consilium-mac-clipboard."),
          scratch.deletingLastPathComponent().resolvingSymlinksInPath().path ==
              URL(fileURLWithPath: runner).resolvingSymlinksInPath().path,
          profile.lastPathComponent == "profile",
          let executable = Bundle(url: scratch.appendingPathComponent("Consilium.app"))?.executableURL else {
        throw TrialFailure("Missing staged Consilium bundle or disposable profile")
    }
    let deadline = Date().addingTimeInterval(60)
    repeat {
        try require(kill(pid, 0) == 0, "Fixture process exited during registration")
        if let app = NSRunningApplication(processIdentifier: pid), app.isFinishedLaunching,
           let actual = app.executableURL {
            try require(actual.resolvingSymlinksInPath().path == executable.resolvingSymlinksInPath().path,
                "Registered executable does not match the staged bundle")
            print("Verified the launched Consilium process and staged executable")
            return app
        }
        RunLoop.current.run(until: Date().addingTimeInterval(0.25))
    } while Date() < deadline
    throw TrialFailure("Timed out waiting for desktop registration")
}

func run() throws {
    let env = ProcessInfo.processInfo.environment
    try require(env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted" &&
        env["RUNNER_OS"] == "macOS", "Disposable hosted macOS runner required")
    try require(AXIsProcessTrusted(), "Accessibility permission unavailable; no permission was changed")
    let args = CommandLine.arguments
    #if DELAYED_CLIPBOARD
    if args.count == 2 && args[1] == "--delayed-owner" {
        try runDelayedOwner()
        return
    }
    #endif
    if args.count == 2 && args[1] == "--preflight" {
        print("Hosted Accessibility preflight passed")
        return
    }
    guard args.count == 5, let pid = Int32(args[1]), pid > 1,
        UUID(uuidString: args[3]) != nil, env["CONSILIUM_DATA"] == args[2] else {
        throw TrialFailure("Invalid fixture arguments")
    }
    let profile = URL(fileURLWithPath: args[2], isDirectory: true)
    let app = try waitForDesktop(pid, profile: profile)
    let id = args[3]
    let receipt = URL(fileURLWithPath: args[4])
    let root = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(root, 0.5)
    try require(app.isActive || app.activate(options: []), "Could not activate fixture app")
    #if DELAYED_CLIPBOARD
    try cancelDelayedImage(root, pid: pid, profile: profile)
    #endif
    let button = try waitButton(root, "Attach clipboard image", timeout: 90)
    print("Found the native clipboard image control")
    let priorDraft = try exactButtons(root, "Remove clipboard-1.png")
    try require(priorDraft.isEmpty, "Unexpected draft attachment before trial")
    let chats = profile.appendingPathComponent("conversations", isDirectory: true)
    let before = try FileManager.default.contentsOfDirectory(atPath: chats.path)
    try require(!before.contains(where: { $0.hasSuffix(".files") }), "Unexpected attachment folder")
    let pasteboard = NSPasteboard.general
    try require((pasteboard.pasteboardItems ?? []).isEmpty, "Refusing to replace a nonempty clipboard")
    let bitmap = try syntheticBitmap()
    guard let png = bitmap.representation(using: .png, properties: [:]),
        let tiff = bitmap.representation(using: .tiff, properties: [:]) else {
        throw TrialFailure("Could not encode synthetic clipboard image")
    }
    pasteboard.clearContents()
    let item = NSPasteboardItem()
    try require(item.setData(png, forType: .png) && item.setData(tiff, forType: .tiff) &&
        pasteboard.writeObjects([item]), "Could not set synthetic clipboard image")
    let ownChange = pasteboard.changeCount
    defer { if pasteboard.changeCount == ownChange { pasteboard.clearContents() } }
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == pid,
        "Fixture was no longer the foreground app")
    try require(AXUIElementPerformAction(button, kAXPressAction as CFString) == .success,
        "Native clipboard button refused AXPress")
    _ = try waitButton(root, "Remove clipboard-1.png", timeout: 40)
    print("Verified the attachment in the draft")
    let evidence = try verifyAttachment(profile, id)
    let bytes = try JSONSerialization.data(withJSONObject: evidence, options: [.sortedKeys])
    try bytes.write(to: receipt, options: .withoutOverwriting)
    try require(app.terminate(), "Fixture app refused a normal quit")
}
do {
    try run()
} catch {
    fputs("macOS clipboard trial: \(error)\n", stderr)
    exit(1)
}

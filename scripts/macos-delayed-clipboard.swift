// Additional precondition for the normal installed Mac clipboard acceptance test.
// An independent process owns a lazy pasteboard item so the AX driver can press
// Cancel while the application is blocked waiting for the image.
import AppKit
import ApplicationServices
import Darwin
import Foundation

private struct Exchange {
    let folder: URL
    func has(_ name: String) -> Bool {
        FileManager.default.fileExists(atPath: folder.appendingPathComponent(name).path)
    }
    func mark(_ name: String) throws {
        try Data([1]).write(to: folder.appendingPathComponent(name), options: .withoutOverwriting)
    }
}

private final class DelayedOwner: NSObject, NSPasteboardItemDataProvider {
    let exchange: Exchange
    let images: [NSPasteboard.PasteboardType: Data]
    let lock = NSLock()
    init(_ exchange: Exchange, png: Data, tiff: Data) {
        self.exchange = exchange
        images = [.png: png, .tiff: tiff]
        super.init()
    }
    func pasteboard(_ pasteboard: NSPasteboard?, item: NSPasteboardItem,
                    provideDataForType type: NSPasteboard.PasteboardType) {
        lock.lock()
        defer { lock.unlock() }
        do {
            guard let image = images[type] else { throw TrialFailure("Unexpected promised image format") }
            let first = !exchange.has("requested")
            if first {
                let start = ProcessInfo.processInfo.systemUptime
                try exchange.mark("requested")
                while !exchange.has("cancelled") {
                    try require(ProcessInfo.processInfo.systemUptime - start < 18,
                        "No confirmed cancellation before the pasteboard deadline")
                    Thread.sleep(forTimeInterval: 0.02)
                }
                while ProcessInfo.processInfo.systemUptime - start < 2 {
                    Thread.sleep(forTimeInterval: 0.02)
                }
                print("Native pasteboard reply held for", ProcessInfo.processInfo.systemUptime - start,
                      "seconds, including cancellation")
            }
            try require(item.setData(image, forType: type), "Pasteboard rejected the delayed payload")
            if first { try exchange.mark("replied") }
        } catch {
            fputs("Delayed pasteboard provider: \(error)\n", stderr)
            exit(2)
        }
    }
}

func runDelayedOwner() throws {
    let env = ProcessInfo.processInfo.environment
    guard let temp = env["RUNNER_TEMP"], let profile = env["CONSILIUM_DATA"] else {
        throw TrialFailure("Missing disposable profile")
    }
    let scratch = URL(fileURLWithPath: profile).deletingLastPathComponent()
    try require(scratch.lastPathComponent.hasPrefix("consilium-mac-clipboard.") &&
        scratch.deletingLastPathComponent().resolvingSymlinksInPath().path ==
            URL(fileURLWithPath: temp).resolvingSymlinksInPath().path &&
        (CommandLine.arguments[0] as NSString).deletingLastPathComponent == scratch.path,
        "Promised image provider requires the same staged workflow")
    let exchange = Exchange(folder: scratch.appendingPathComponent("exchange"))
    let bitmap = try syntheticBitmap()
    // Keep a distinguishing pixel so a delayed result cannot pass as the fresh retry.
    var green = [0, 255, 0, 255]
    green.withUnsafeMutableBufferPointer { bitmap.setPixel($0.baseAddress!, atX: 0, y: 0) }
    guard let png = bitmap.representation(using: .png, properties: [:]),
          let tiff = bitmap.representation(using: .tiff, properties: [:]) else {
        throw TrialFailure("Could not encode delayed image")
    }
    let board = NSPasteboard.general
    try require((board.pasteboardItems ?? []).isEmpty, "Refusing to replace a nonempty pasteboard")
    let provider = DelayedOwner(exchange, png: png, tiff: tiff)
    let item = NSPasteboardItem()
    try require(item.setDataProvider(provider, forTypes: [.png, .tiff]), "Could not promise image data")
    board.clearContents()
    try require(board.writeObjects([item]), "Could not register the delayed image")
    let ownChange = board.changeCount
    defer { if board.changeCount == ownChange { board.clearContents() } }
    try exchange.mark("ready")
    try withExtendedLifetime((provider, item)) {
        let deadline = Date().addingTimeInterval(55)
        while !exchange.has("stop") {
            try require(Date() < deadline, "Timed out as the delayed pasteboard owner")
            RunLoop.current.run(until: Date().addingTimeInterval(0.02))
        }
        try require(exchange.has("replied") && board.changeCount == ownChange, "Delayed image ownership changed")
    }
}

func cancelDelayedImage(_ root: AXUIElement, pid: pid_t, profile: URL) throws {
    let initial = try waitButton(root, "Attach clipboard image", timeout: 90)
    let scratch = profile.deletingLastPathComponent()
    let exchange = Exchange(folder: scratch.appendingPathComponent("exchange"))
    try FileManager.default.createDirectory(at: exchange.folder, withIntermediateDirectories: false)
    let child = Process()
    child.executableURL = scratch.appendingPathComponent("clipboard-driver")
    child.arguments = ["--delayed-owner"]
    try child.run()
    defer { if child.isRunning { child.terminate() } }
    func awaitSignal(_ name: String) throws {
        let deadline = Date().addingTimeInterval(15)
        while !exchange.has(name) {
            try require(child.isRunning && Date() < deadline, "Missing delayed pasteboard stage: " + name)
            RunLoop.current.run(until: Date().addingTimeInterval(0.02))
        }
    }
    func press(_ button: AXUIElement) throws {
        try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == pid, "Lost the test window")
        try require(AXUIElementPerformAction(button, kAXPressAction as CFString) == .success,
            "Native fixture button refused AXPress")
    }
    try awaitSignal("ready")
    try require(!exchange.has("requested"), "Another client requested the fixture before the app")
    try press(initial)
    try awaitSignal("requested")
    let cancel = try waitButton(root, "Cancel clipboard attachment", timeout: 8)
    try press(cancel)
    _ = try waitButton(root, "Attach clipboard image", timeout: 6)
    let pending = try exactButtons(root, "Cancel clipboard attachment")
    try require(pending.isEmpty && !exchange.has("replied"), "Pending read did not cancel before reply")
    try exchange.mark("cancelled")
    try awaitSignal("replied")
    RunLoop.current.run(until: Date().addingTimeInterval(3))
    let stale = try exactButtons(root, "Remove clipboard-1.png")
    try require(stale.isEmpty, "Cancelled image appeared in the draft")
    let entries = try FileManager.default.contentsOfDirectory(atPath: profile.appendingPathComponent("conversations").path)
    try require(!entries.contains { $0.hasSuffix(".files") }, "Cancelled image left a saved file")
    try exchange.mark("stop")
    let deadline = Date().addingTimeInterval(5)
    while child.isRunning && Date() < deadline {
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
    }
    try require(!child.isRunning && child.terminationStatus == 0, "Delayed image provider did not exit cleanly")
    print("Verified native Cancel before reply, no pending attachment and no saved file. Testing a fresh read.")
}

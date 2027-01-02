// Disposable macOS desktop only. Launch and inspect just this synthetic app.
// Do not grant permissions or change system shortcuts.
@preconcurrency import AppKit
import ApplicationServices
import CoreGraphics
import CryptoKit
import Darwin
import Foundation

struct Failure: Error, CustomStringConvertible {
    let description: String
    init(_ reason: String) { description = reason }
}
func require(_ test: @autoclosure () -> Bool, _ reason: String) throws {
    if !test() { throw Failure(reason) }
}
func pauseFor(_ delay: TimeInterval) {
    RunLoop.current.run(until: Date().addingTimeInterval(delay))
}
typealias Control = AXUIElement
func read(_ element: Control, _ name: String) -> CFTypeRef? {
    var result: CFTypeRef?
    let status = AXUIElementCopyAttributeValue(element, name as CFString, &result)
    return status == .success ? result : nil
}
func text(_ element: Control, _ name: String) -> String {
    read(element, name) as? String ?? ""
}
func children(_ element: Control) -> [Control] {
    read(element, "AXChildren") as? [Control] ?? []
}
func find(_ window: Control, role: String, label: String) throws -> Control? {
    var stack = [window], matches = [Control]()
    var seen = 0
    let deadline = Date().addingTimeInterval(12)
    while let node = stack.popLast() {
        let nested = children(node)
        seen += 1
        try require(seen + stack.count + nested.count <= 2500 && Date() < deadline, "Bounded AX scan exceeded")
        stack.append(contentsOf: nested)
        guard text(node, "AXRole") == role, (read(node, "AXEnabled") as? Bool) != false else { continue }
        if role == "AXTextArea" || role == "AXStaticText" {
            if text(node, "AXValue") == label { matches.append(node) }
        } else {
            let names = ["AXTitle", "AXDescription", "AXHelp"].map { text(node, $0) }
            let leaf = nested.filter { text($0, "AXRole") == "AXStaticText" }.map { text($0, "AXValue") }.joined(separator: " ")
            if (names + [leaf]).contains(where: { $0.caseInsensitiveCompare(label) == .orderedSame }) {
                matches.append(node)
            }
        }
    }
    try require(matches.count <= 1, "Ambiguous control in the fixture window")
    return matches.first
}
func press(_ button: Control) throws {
    try require(AXUIElementPerformAction(button, kAXPressAction as CFString) == .success, "AXPress refused")
}

func keyboard(_ key: CGKeyCode, down: Bool, flags: CGEventFlags = []) throws -> CGEvent {
    guard let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: down) else {
        throw Failure("Unable to prepare keyboard event")
    }
    event.flags = flags
    return event
}
func foreground(_ pid: pid_t) -> String {
    guard let front = NSWorkspace.shared.frontmostApplication else { return "none" }
    if front.processIdentifier == pid { return "fixture app" }
    if front.processIdentifier == getpid() { return "blank helper" }
    if front.bundleIdentifier == "com.apple.finder" { return "Finder" }
    return "another app"
}

func key(_ pid: pid_t, _ code: CGKeyCode, flags: CGEventFlags = []) throws {
    let down = try keyboard(code, down: true, flags: flags)
    let up = try keyboard(code, down: false, flags: flags)
    try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == pid, "App lost foreground focus to " + foreground(pid))
    down.postToPid(pid)
    up.postToPid(pid)
    pauseFor(0.08)
}

// All text is fixed, lowercase US keyboard input. Verify each line in the real editor.
func writeNote(_ pid: pid_t) throws {
    for code in [CGKeyCode(8), 14, 2, 0, 15] { try key(pid, code) } // cedar
    try key(pid, 36, flags: .maskShift)
    for code in [CGKeyCode(11), 34, 15, 8, 4] { try key(pid, code) } // birch
}

// This deliberately repeats Enter. Never post a repeated keydown after the prompt loses focus.
func holdReturn(_ pid: pid_t, field: Control) throws {
    let down = try keyboard(36, down: true)
    let repeated = try keyboard(36, down: true)
    repeated.setIntegerValueField(.keyboardEventAutorepeat, value: 1)
    let up = try keyboard(36, down: false)
    func check() throws {
        try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == pid &&
            (read(field, "AXFocused") as? Bool) == true, "Prompt lost focus before Enter release")
    }
    try check()
    let start = ProcessInfo.processInfo.systemUptime
    down.postToPid(pid)
    defer { up.postToPid(pid) }
    pauseFor(0.45)
    var count = 0
    repeat {
        try check()
        repeated.postToPid(pid)
        count += 1
        pauseFor(0.1)
    } while ProcessInfo.processInfo.systemUptime - start < 2.4
    try check()
    try require(count >= 2, "Missing repeated Enter events")
    print("Held Enter for at least 2.4 seconds with \(count) repeats")
}

func setSyntheticImage() throws -> Int {
    guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 38, pixelsHigh: 25,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { throw Failure("Missing test image") }
    var pixel = [34, 153, 85, 255]
    for y in 0..<25 {
        for x in 0..<38 {
            pixel.withUnsafeMutableBufferPointer { bitmap.setPixel($0.baseAddress!, atX: x, y: y) }
        }
    }
    guard let png = bitmap.representation(using: .png, properties: [:]),
          let tiff = bitmap.representation(using: .tiff, properties: [:]) else { throw Failure("Image encoding failed") }
    let board = NSPasteboard.general
    let item = NSPasteboardItem()
    try require(item.setData(png, forType: .png) && item.setData(tiff, forType: .tiff), "Missing clipboard formats")
    try require((board.pasteboardItems ?? []).isEmpty, "Refusing to replace a nonempty clipboard")
    board.clearContents()
    try require(board.writeObjects([item]), "Could not set synthetic image")
    return board.changeCount
}

func attachment(_ chat: URL, id: String) throws -> (String, Data) {
    let fm = FileManager.default
    let entries = try fm.contentsOfDirectory(atPath: chat.path)
    try require(entries.filter { $0.hasSuffix(".files") } == [id + ".files"], "Expected the original attachment folder")
    let dir = chat.appendingPathComponent(id + ".files", isDirectory: true)
    let names = try fm.contentsOfDirectory(atPath: dir.path)
    try require(names.count == 1 && names[0].range(of: "^[0-9a-f]{8}-clipboard-1\\.png$", options: .regularExpression) != nil,
        "Expected one clipboard PNG")
    let file = dir.appendingPathComponent(names[0])
    let info = try file.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey])
    try require(info.isRegularFile == true && info.isSymbolicLink == false && (info.fileSize ?? 0) <= 32768,
        "Expected a bounded regular file")
    let data = try Data(contentsOf: file)
    guard data.prefix(8) == Data([137,80,78,71,13,10,26,10]), let decoded = NSBitmapImageRep(data: data),
          decoded.pixelsWide == 38, decoded.pixelsHigh == 25 else { throw Failure("Wrong PNG dimensions") }
    return (names[0], data)
}

@MainActor
func run() throws {
    let env = ProcessInfo.processInfo.environment
    try require(env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted" &&
        env["GITHUB_REPOSITORY"] == "Ag3nt47/consilium-ai" && env["RUNNER_OS"] == "macOS",
        "Disposable hosted Mac required")
    try require(AXIsProcessTrusted() && CGPreflightPostEventAccess(), "Ordinary AX or keyboard access unavailable")
    let args = CommandLine.arguments
    if args.count == 2 && args[1] == "--preflight" {
        print("Verified existing Accessibility and keyboard permissions")
        return
    }
    guard args.count == 4, let temp = env["RUNNER_TEMP"], let id = UUID(uuidString: args[3]) else {
        throw Failure("Missing fixture arguments")
    }
    let scratch = URL(fileURLWithPath: args[1], isDirectory: true).resolvingSymlinksInPath()
    let exe = URL(fileURLWithPath: args[2]).resolvingSymlinksInPath()
    let bundle = scratch.appendingPathComponent("Consilium.app")
    try require(scratch.lastPathComponent.hasPrefix("consilium-mac-summon.") &&
        scratch.deletingLastPathComponent().path == URL(fileURLWithPath: temp).resolvingSymlinksInPath().path &&
        Bundle(url: bundle)?.executableURL?.resolvingSymlinksInPath().path == exe.path, "Unexpected installed bundle")
    let profile = scratch.appendingPathComponent("profile", isDirectory: true)
    let chat = profile.appendingPathComponent("conversations", isDirectory: true)
    let chatID = id.uuidString.lowercased()
    let helper = NSApplication.shared
    try require(helper.setActivationPolicy(.regular), "Cannot register focus fixture")
    helper.finishLaunching()
    let focus = NSWindow(contentRect: NSRect(x: 20, y: 20, width: 220, height: 90),
                         styleMask: [.titled], backing: .buffered, defer: false)
    focus.title = "Shortcut focus fixture"
    // Wait to order the fixture window until Consilium is minimized.

    // A plain RunLoop wait does not dispatch AppKit activation and key-window
    // events for this standalone helper. Keep its event queue moving.
    func dispatchEvents(_ seconds: TimeInterval) {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end, let event = helper.nextEvent(matching: .any, until: end,
                                                         inMode: .default, dequeue: true) {
            helper.sendEvent(event)
        }
        helper.updateWindows()
    }
    dispatchEvents(0.25)
    let process = Process()
    process.executableURL = exe
    process.currentDirectoryURL = scratch
    var config = env.filter { ["HOME", "USER", "PATH", "SHELL", "LOGNAME", "TMPDIR", "LANG"].contains($0.key) }
    config["CONSILIUM_DATA"] = profile.path
    config["http_proxy"] = "http://127.0.0.1:1"
    config["https_proxy"] = "http://127.0.0.1:1"
    process.environment = config
    process.standardInput = FileHandle.nullDevice
    process.standardOutput = FileHandle.nullDevice
    process.standardError = FileHandle.nullDevice
    try process.run()
    defer { if process.isRunning { process.terminate() } }
    let pid = process.processIdentifier
    let root = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(root, 0.5)
    func waitFor<T>(_ label: String, _ seconds: Double = 30, _ check: () throws -> T?) throws -> T {
        let deadline = Date().addingTimeInterval(seconds)
        repeat {
            try require(process.isRunning, "Desktop exited during " + label)
            if let result = try check() { return result }
            dispatchEvents(0.25)
        } while Date() < deadline
        let front = NSWorkspace.shared.frontmostApplication?.processIdentifier
        let windows = read(root, "AXWindows") as? [Control] ?? []
        let minimized = windows.contains { (read($0, "AXMinimized") as? Bool) == true }
        print("Fixture active=\(helper.isActive) key=\(focus.isKeyWindow) front=\(front == getpid())")
        print("Consilium front=\(front == pid) windows=\(windows.count) minimized=\(minimized)")
        print("Foreground owner: " + foreground(pid))
        throw Failure("Timed out waiting for " + label)
    }
    let app: NSRunningApplication = try waitFor("registered Consilium app", 60) {
        guard let found = NSRunningApplication(processIdentifier: pid),
              found.executableURL?.resolvingSymlinksInPath().path == exe.path,
              found.isFinishedLaunching else { return nil }
        return found
    }
    func window(_ title: String) -> Control? {
        let windows = read(root, "AXWindows") as? [Control] ?? []
        return windows.first { text($0, "AXTitle") == title }
    }
    let main: Control = try waitFor("main window") { window("Consilium") }
    // Launch Services can still be switching windows when isFinishedLaunching
    // becomes true. Use the exact app as target and verify observed focus.
    func activateInstalledApp() throws {
        if !app.isActive {
            if #available(macOS 14.0, *) { helper.yieldActivation(to: app) }
            _ = app.activate(options: [])
            _ = AXUIElementSetAttributeValue(root, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
            _ = AXUIElementPerformAction(main, kAXRaiseAction as CFString)
        }
        let _: Bool = try waitFor("installed app foreground") {
            app.isActive && NSWorkspace.shared.frontmostApplication?.processIdentifier == pid ? true : nil
        }
    }
    try activateInstalledApp()
    func button(_ label: String) throws -> Control {
        try waitFor(label) { try find(main, role: "AXButton", label: label) }
    }
    func editor(_ parent: Control, value: String, focused: Bool) throws -> Control {
        try waitFor("exact draft text and focus") {
            guard let field = try find(parent, role: "AXTextArea", label: value),
                  !focused || (read(field, "AXFocused") as? Bool) == true else { return nil }
            return field
        }
    }
    // WebKit can report AXFocused before Launch Services finishes changing
    // the front app. Require stable focus without reactivating either app.
    func verifyInputFocus(_ field: Control, _ stage: String) throws {
        var since: TimeInterval?
        let _: Bool = try waitFor("stable foreground and focused editor " + stage, 12) {
            guard app.isActive && NSWorkspace.shared.frontmostApplication?.processIdentifier == pid &&
                (read(field, "AXFocused") as? Bool) == true else {
                since = nil
                return nil
            }
            let now = ProcessInfo.processInfo.systemUptime
            guard let start = since else {
                since = now
                return nil
            }
            return now - start >= 1.0 ? true : nil
        }
        print("Verified stable editor focus " + stage)
    }
    #if RELEASE_0626
    let shortcutFlags: CGEventFlags = [.maskCommand, .maskAlternate]
    let shortcutName = "Command+Option+Space"
    #else
    let shortcutFlags: CGEventFlags = [.maskCommand, .maskAlternate, .maskShift]
    let shortcutName = "Command+Option+Shift+Space"
    #endif
    func settings(_ enable: Bool) throws {
        try press(button("Settings"))
        try press(button("App and updates"))
        let label = "Use a floating prompt for quick summon"
        let toggle: Control = try waitFor("registered macOS shortcut checkbox") {
            if let control = try find(main, role: "AXCheckBox", label: label) { return control }
            if try find(main, role: "AXStaticText", label: "The global quick-summon shortcut is unavailable on this computer.") != nil {
                throw Failure("Consilium reports an unavailable global shortcut. No system shortcut was changed.")
            }
            return nil
        }
        try require((read(toggle, "AXValue") as? NSNumber)?.intValue == 0, "Expected the default shortcut")
        let hint = "Press \(shortcutName) to bring Consilium forward and focus the current draft."
        let _: Control = try waitFor("matching shortcut in Settings") {
            try find(main, role: "AXStaticText", label: hint)
        }
        if enable {
            try press(toggle)
            let _: Bool = try waitFor("enabled floating preference") {
                (read(toggle, "AXValue") as? NSNumber)?.intValue == 1 ? true : nil
            }
        }
        try press(button("Done"))
        _ = try button("Attach clipboard image")
    }
    // Confirm registration before any global input. Do not alter a conflicting OS shortcut.
    try settings(false)
    print("Settings confirms " + shortcutName)
    let promptTitle = "Consilium · Quick prompt"
    func summon(minimize: Bool = true) throws {
        if minimize {
            try require(AXUIElementSetAttributeValue(main, "AXMinimized" as CFString, kCFBooleanTrue) == .success,
                        "Cannot minimize the fixture app")
        }
        let _: Bool = try waitFor("main to minimize before shortcut") {
            (read(main, "AXMinimized") as? Bool) == true ? true : nil
        }
        focus.makeKeyAndOrderFront(nil)
        helper.activate(ignoringOtherApps: true)
        let _: Bool = try waitFor("isolated helper focus and minimized app") {
            focus.isKeyWindow && helper.isActive &&
                NSWorkspace.shared.frontmostApplication?.processIdentifier == getpid() &&
                (read(main, "AXMinimized") as? Bool) == true ? true : nil
        }
        print("Verified isolated foreground and minimized main")
        let down = try keyboard(49, down: true, flags: shortcutFlags)
        let up = try keyboard(49, down: false, flags: shortcutFlags)
        try require(NSWorkspace.shared.frontmostApplication?.processIdentifier == getpid() && focus.isKeyWindow,
                    "Refusing shortcut outside the fixture")
        down.post(tap: .cghidEventTap)
        up.post(tap: .cghidEventTap)
    }
    func prompt(_ expected: String = "", minimize: Bool = true) throws -> (Control, Control) {
        try summon(minimize: minimize)
        let visible: Control = try waitFor("visible floating editor") {
            app.isActive ? window(promptTitle) : nil
        }
        let field = try editor(visible, value: expected, focused: true)
        try verifyInputFocus(field, "after floating shortcut")
        return (visible, field)
    }
    func confirmMain(_ expected: String, stage: String) throws {
        let _: Bool = try waitFor("closed prompt and restored main " + stage) {
            app.isActive && window(promptTitle) == nil && (read(main, "AXMinimized") as? Bool) == false ? true : nil
        }
        _ = try editor(main, value: expected, focused: false)
        _ = try button("Remove clipboard-1.png")
    }
    func restoreDraft(_ expected: String) throws {
        try summon()
        let _: Bool = try waitFor("default shortcut to restore main") {
            app.isActive && window(promptTitle) == nil && (read(main, "AXMinimized") as? Bool) == false ? true : nil
        }
        let mainField = try editor(main, value: expected, focused: true)
        try verifyInputFocus(mainField, "after default shortcut")
    }
    try restoreDraft("")
    for code in [CGKeyCode(0), 37, 2, 14, 15] { try key(pid, code) } // alder
    var draft = "alder"
    _ = try editor(main, value: draft, focused: true)
    print(shortcutName + " restored the minimized window and focused the composer")
    let attach = try button("Attach clipboard image")
    let change = try setSyntheticImage()
    defer { if NSPasteboard.general.changeCount == change { NSPasteboard.general.clearContents() } }
    try press(attach)
    _ = try button("Remove clipboard-1.png")
    let original = try attachment(chat, id: chatID)
    try restoreDraft(draft)
    _ = try button("Remove clipboard-1.png")
    let restored = try attachment(chat, id: chatID)
    try require(original.0 == restored.0 && original.1 == restored.1, "Original attachment changed on default summon")
    print("Default shortcut preserved the existing draft and original PNG")
    try settings(true)
    // Dismissing Settings is setup for the floating tests. Restore the exact
    // fixture after that dialog, never after a summon or an accepted note.
    try activateInstalledApp()
    try confirmMain(draft, stage: "after Settings")
    print("Enabled the floating prompt with original draft and synthetic PNG intact")

    let note = "cedar\nbirch"
    let (first, _) = try prompt()
    try writeNote(pid)
    _ = try editor(first, value: note, focused: true)
    let (again, _) = try prompt(note, minimize: false)
    try require(CFEqual(first, again), "Window changed on re-summon")
    try key(pid, 53)
    let _: Bool = try waitFor("Escape to close the prompt") { window(promptTitle) == nil ? true : nil }
    if (read(main, "AXMinimized") as? Bool) == true {
        try require(AXUIElementSetAttributeValue(main, "AXMinimized" as CFString, kCFBooleanFalse) == .success,
                    "Cannot restore after Escape")
    }
    try activateInstalledApp()
    try confirmMain(draft, stage: "after Escape")
    print("Re-summon kept the same note. Escape preserved the main draft")

    for hold in [true, false] {
        let (next, _) = try prompt()
        try writeNote(pid)
        let field = try editor(next, value: note, focused: true)
        if hold { try holdReturn(pid, field: field) } else { try key(pid, 36) }
        draft += "\n\n" + note
        try confirmMain(draft, stage: hold ? "after held Enter" : "after separate Enter")
        print(hold ? "Enter added one note on release" : "An independent identical note added a second copy")
    }
    _ = try prompt()
    try require(app.terminate(), "Desktop refused normal exit")
    let deadline = Date().addingTimeInterval(25)
    while process.isRunning && Date() < deadline { pauseFor(0.25) }
    try require(!process.isRunning && process.terminationReason == .exit && process.terminationStatus == 0,
                "Desktop did not exit cleanly with an open prompt")
    let final = try attachment(chat, id: chatID)
    try require(original.0 == final.0 && original.1 == final.1, "Original attachment changed after quit")
    let digest = SHA256.hash(data: final.1).map { String(format: "%02x", $0) }.joined()
    print("Normal exit with open prompt. Original 38 x 25 PNG SHA256 " + digest)
}
@main
struct Trial {
    @MainActor static func main() {
        do {
            try run()
        } catch {
            fputs("Mac quick summon: \(error)\n", stderr)
            exit(1)
        }
    }
}

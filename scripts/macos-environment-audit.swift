// Run only against the app we launch in our hosted, synthetic audit fixture.
// No system-wide AX tree, permission request, mouse, keyboard, clipboard or screen recording.
import AppKit
import ApplicationServices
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
func string(_ element: AXUIElement, _ name: String) -> String {
    (attribute(element, name) as? String ?? "").split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
}
func children(_ element: AXUIElement) -> [AXUIElement] {
    attribute(element, "AXChildren") as? [AXUIElement] ?? []
}

// Walk in display order, keeping ancestors to delimit the report without reading other settings.
func walk(_ root: AXUIElement, limit: Int,
          visit: (AXUIElement, String, [AXUIElement], Bool) throws -> Void) throws {
    var stack: [(AXUIElement, [AXUIElement])] = [(root, [])]
    var count = 0
    let deadline = Date().addingTimeInterval(12)
    while let (part, parents) = stack.popLast() {
        count += 1
        let nested = children(part)
        try require(count + stack.count + nested.count <= limit && parents.count < 100 && Date() < deadline,
                    "Bounded AX scan exceeded")
        try visit(part, string(part, "AXRole"), parents, nested.isEmpty)
        for child in nested.reversed() { stack.append((child, parents + [part])) }
    }
}
struct Control {
    let button: AXUIElement
    let label: String
    let path: [AXUIElement]
}

func controls(_ window: AXUIElement) throws -> [Control] {
    var results: [Control] = []
    try walk(window, limit: 2500) { element, role, parents, _ in
        guard ["AXButton", "AXDisclosureTriangle", "AXSummary"].contains(role) else { return }
        let names = ["AXTitle", "AXDescription", "AXHelp"].map { string(element, $0) }
        let leaf = children(element).filter { string($0, "AXRole") == "AXStaticText" }
            .map { string($0, "AXValue") }.joined(separator: " ")
        for name in Set((names + [leaf]).map { $0.lowercased() }) where !name.isEmpty {
            results.append(Control(button: element, label: name, path: parents))
        }
    }
    return results
}

func exact(_ choices: [Control], _ wanted: String) throws -> Control? {
    let matches = choices.filter { item in
        if wanted == "Tools count" {
            return item.label.range(of: #"^tools \([1-9][0-9]? found\)$"#, options: .regularExpression) != nil
        }
        return item.label == wanted.lowercased()
    }
    try require(matches.count <= 1, "Ambiguous audit control " + wanted)
    return matches.first
}

func readReport(_ choices: [Control]) throws -> [String: Any]? {
    guard let tools = try exact(choices, "Tools count"),
          let deps = try exact(choices, "Project dependencies (2)"),
          let models = try exact(choices, "Ollama manifests (1)"),
          let run = try exact(choices, "Run local audit") else { return nil }
    // The closest shared parent of the three summaries must exclude the Run button.
    guard let report = deps.path.reversed().first(where: { candidate in
        tools.path.contains(where: { CFEqual($0, candidate) }) &&
        models.path.contains(where: { CFEqual($0, candidate) })
    }) else { return nil }
    try require(!run.path.contains(where: { CFEqual($0, report) }), "Report has no distinct AX scope")
    var text: [String] = [], leaves: [String] = []
    try walk(report, limit: 512) { part, role, _, leaf in
        guard role == "AXStaticText" || leaf else { return }
        let fields = ["AXValue", "AXTitle", "AXDescription"]
        guard let value = fields.lazy.map({ string(part, $0) }).first(where: { !$0.isEmpty }) else { return }
        if role == "AXStaticText" { text.append(value) }
        if leaf { leaves.append(value) }
    }
    let views = [text, leaves].map { $0.joined(separator: " ") }
    try require(views.allSatisfy { $0.utf8.count <= 16384 }, "Oversized audit report")
    guard views.contains(where: { $0.contains("registry.local/library/test-ai:trial") }) else { return nil }
    return ["tools": tools.label, "text": text, "leaves": leaves]
}

func run() throws {
    let env = ProcessInfo.processInfo.environment
    try require(env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted" &&
        env["RUNNER_OS"] == "macOS", "Disposable hosted macOS runner required")
    try require(AXIsProcessTrusted(), "Accessibility permission unavailable. No permission was changed.")
    let args = CommandLine.arguments
    if args.count == 2 && args[1] == "--preflight" {
        print("Hosted Accessibility preflight passed")
        return
    }
    let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)
    try require(args.count == 2 && root.lastPathComponent.hasPrefix("consilium-audit-") &&
        root.deletingLastPathComponent().path == env["RUNNER_TEMP"] &&
        root.appendingPathComponent("profile").path == env["CONSILIUM_DATA"] &&
        root.appendingPathComponent("models").path == env["OLLAMA_MODELS"], "Missing audit fixture")
    let exe = URL(fileURLWithPath: args[1]).resolvingSymlinksInPath()
    try require(exe.deletingLastPathComponent().path.hasSuffix("/Consilium.app/Contents/MacOS"),
        "Missing installed Consilium executable")
    let process = Process()
    process.executableURL = exe
    process.standardOutput = FileHandle.nullDevice
    process.standardError = FileHandle.nullDevice
    try process.run()
    defer { if process.isRunning { process.terminate() } }
    let pid = process.processIdentifier
    let target = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(target, 0.5)
    func waitFor<T>(_ description: String, _ seconds: Double = 30, _ check: () throws -> T?) throws -> T {
        let until = Date().addingTimeInterval(seconds)
        repeat {
            try require(process.isRunning, "Desktop exited during " + description)
            if let result = try check() { return result }
            RunLoop.current.run(until: Date().addingTimeInterval(0.3))
        } while Date() < until
        throw TrialFailure("Timed out waiting for " + description)
    }
    let app: NSRunningApplication = try waitFor("installed desktop", 60) {
        guard let found = NSRunningApplication(processIdentifier: pid),
              found.executableURL?.resolvingSymlinksInPath().path == exe.path,
              found.isFinishedLaunching else { return nil }
        return found
    }
    try require(app.activate(options: []), "Could not activate the fixture desktop")
    let window: AXUIElement = try waitFor("Consilium window") {
        let windows = attribute(target, "AXWindows") as? [AXUIElement] ?? []
        return windows.first(where: { string($0, "AXTitle") == "Consilium" })
    }
    for name in ["Settings", "Tools and terminal", "Local environment audit", "Run local audit",
                 "Tools count", "Project dependencies (2)", "Ollama manifests (1)"] {
        let item: Control = try waitFor(name) {
            guard let candidate = try exact(controls(window), name),
                  (attribute(candidate.button, "AXEnabled") as? Bool) != false else { return nil }
            return candidate
        }
        if (attribute(item.button, "AXExpanded") as? Bool) != true {
            try require(AXUIElementPerformAction(item.button, kAXPressAction as CFString) == .success,
                        "AXPress failed for " + name)
        }
        print("Opened " + name)
    }
    let report: [String: Any] = try waitFor("all audit sections") { try readReport(controls(window)) }
    let bytes = try JSONSerialization.data(withJSONObject: report)
    try bytes.write(to: root.appendingPathComponent("report.json"), options: .withoutOverwriting)
    try require(app.terminate(), "Desktop refused normal exit")
    let deadline = Date().addingTimeInterval(20)
    while process.isRunning && Date() < deadline { RunLoop.current.run(until: Date().addingTimeInterval(0.25)) }
    try require(!process.isRunning && process.terminationReason == .exit && process.terminationStatus == 0,
                "Desktop did not exit cleanly")
}
do {
    try run()
} catch {
    fputs("macOS audit trial: \(error)\n", stderr)
    exit(1)
}

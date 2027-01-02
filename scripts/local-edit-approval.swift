import AppKit
import ApplicationServices
import Foundation
import Darwin

struct TrialFailure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}
func require(_ test: @autoclosure () -> Bool, _ message: String) throws {
    if !test() { throw TrialFailure(message) }
}
typealias Element = AXUIElement
func read(_ node: Element, _ name: String) -> CFTypeRef? {
    var result: CFTypeRef?
    return AXUIElementCopyAttributeValue(node, name as CFString, &result) == .success ? result : nil
}
func text(_ node: Element, _ name: String) -> String {
    read(node, name) as? String ?? ""
}
func compact(_ value: String) -> String {
    value.filter { !$0.isWhitespace }.lowercased()
}
struct Item {
    let node: Element
    let parents: [Element]
    let role: String
    let names: [String]
    let value: String
    var enabled: Bool { (read(node, "AXEnabled") as? Bool) != false }
    func inside(_ parent: Element) -> Bool { parents.contains { CFEqual(parent, $0) } }
    func named(_ label: String) -> Bool { names.contains { compact($0) == compact(label) } }
}

func scan(_ root: Element) throws -> [Item] {
    var stack: [(Element, [Element])] = [(root, [])]
    var result = [Item]()
    let deadline = Date().addingTimeInterval(14)
    while let (node, path) = stack.popLast() {
        let children = read(node, "AXChildren") as? [Element] ?? []
        try require(result.count + stack.count + children.count < 4000 && path.count < 100 && Date() < deadline,
                    "Bounded Accessibility scan exceeded")
        let role = text(node, "AXRole")
        let value = role == "AXStaticText" ? text(node, "AXValue") : ""
        var names = [String]()
        if role == "AXButton" || ["AXCheckBox", "AXGroup", "AXList", "AXListItem", "AXDialog"].contains(role) {
            names = ["AXTitle", "AXDescription", "AXHelp"].map { text(node, $0) }.filter { !$0.isEmpty }
            if role == "AXButton" {
                let leaf = children.filter { text($0, "AXRole") == "AXStaticText" }.map { text($0, "AXValue") }
                if !leaf.isEmpty { names.append(leaf.joined(separator: " ")) }
            }
        }
        result.append(Item(node: node, parents: path, role: role, names: names, value: value))
        for child in children.reversed() { stack.append((child, path + [node])) }
    }
    return result
}
func unique(_ matches: [Item]) throws -> Item? {
    try require(matches.count <= 1, "Ambiguous AX control")
    return matches.first
}
func run() throws {
    let env = ProcessInfo.processInfo.environment
    try require(env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted" &&
                env["RUNNER_OS"] == "macOS" && env["GITHUB_REPOSITORY"] == "Ag3nt47/consilium-ai",
                "Disposable GitHub-hosted Mac required")
    try require(AXIsProcessTrusted(), "Accessibility unavailable. No permissions changed.")
    let args = CommandLine.arguments
    guard args.count == 4, let pid = Int32(args[1]), pid > 1, let temp = env["RUNNER_TEMP"] else {
        throw TrialFailure("Invalid trial arguments")
    }
    let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath).resolvingSymlinksInPath()
    let exe = URL(fileURLWithPath: args[2]).resolvingSymlinksInPath()
    let bundle = exe.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    try require(root.lastPathComponent.hasPrefix("edit-proof-") && root.deletingLastPathComponent().path == temp &&
        root.appendingPathComponent("profile").path == env["CONSILIUM_DATA"] &&
        bundle.lastPathComponent == "Consilium.app" && Bundle(url: bundle)?.executableURL?.resolvingSymlinksInPath().path == exe.path,
        "Invalid temporary profile or installed executable")
    guard let event = env["REVIEW_EVENT"], let digest = env["REVIEW_DIGEST"], let change = env["REVIEW_CHANGE"] else {
        throw TrialFailure("Incomplete review identity")
    }
    let stage = args[3]
    func waitFor<T>(_ label: String, _ check: () throws -> T?) throws -> T {
        let deadline = Date().addingTimeInterval(60)
        repeat {
            try require(kill(pid, 0) == 0, "Desktop exited before " + label)
            if let result = try check() { return result }
            RunLoop.current.run(until: Date().addingTimeInterval(0.25))
        } while Date() < deadline
        throw TrialFailure("Timed out waiting for " + label)
    }
    let app: NSRunningApplication = try waitFor("the installed app") {
        guard let found = NSRunningApplication(processIdentifier: pid), found.isFinishedLaunching,
              found.executableURL?.resolvingSymlinksInPath().path == exe.path else { return nil }
        return found
    }
    let target = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(target, 0.5)
    let main: Element = try waitFor("Consilium window") {
        let windows = read(target, "AXWindows") as? [Element] ?? []
        return windows.first { text($0, "AXTitle") == "Consilium" }
    }
    // Activation requests are asynchronous. AX actions stay scoped to the verified window.
    if !app.isActive { _ = app.activate(options: []) }
    func button(_ all: [Item], _ label: String) throws -> Item? {
        try unique(all.filter { $0.role == "AXButton" && $0.enabled && $0.named(label) })
    }
    func press(_ item: Item) throws {
        try require(!app.isTerminated && app.executableURL?.resolvingSymlinksInPath().path == exe.path &&
                    item.enabled && AXUIElementPerformAction(item.node, kAXPressAction as CFString) == .success,
                    "AXPress rejected in " + stage)
    }
    func contents(_ items: [Item]) -> String {
        compact(items.map { $0.value }.joined())
    }
    func reviewed() throws -> Item? {
        let all = try scan(main)
        guard let once = try button(all, "Run once") else { return nil }
        let owners = all.filter { item in
            once.inside(item.node) && (item.named("Review command") ||
                text(item.node, "AXSubrole") == "AXApplicationDialog" || item.role == "AXDialog")
        }
        guard let dialog = owners.last else { return nil }
        let shown = contents(all.filter { $0.inside(dialog.node) })
        let expected = ["Review command", "Message " + event, "Command 1", "edit-file.sh", "widget.ts",
                        digest, "export const shade = \"jade\";", "---- replace with ----", change]
        return expected.allSatisfy { shown.contains(compact($0)) } ? once : nil
    }
    switch stage {
    case "review":
        // The desktop needs its own active model after the CLI standby exits.
        let power: Item = try waitFor("Turn On Qwen") { try button(scan(main), "Turn On Qwen") }
        try press(power)
        let _: Item = try waitFor("powered Qwen") { try button(scan(main), "Turn Off Qwen") }
        let inbox: Item = try waitFor("one waiting item") { try button(scan(main), "Waiting for you 1") }
        try press(inbox)
        let open: Item = try waitFor("single command") {
            let all = try scan(main)
            guard contents(all).contains("1waitingin1conversation") else { return nil }
            return try button(all, "Review command")
        }
        try press(open)
        let _: Item = try waitFor("bound command", reviewed)
    case "run":
        let once: Item = try waitFor("Run once", reviewed)
        try press(once)
    case "close":
        let _: Bool = try waitFor("empty approval inbox") {
            let all = try scan(main)
            guard contents(all).contains("nothingiswaitingforyou."), try button(all, "Review command") == nil,
                  try button(all, "Run once") == nil else { return nil }
            return true
        }
        try require(app.terminate(), "Application refused normal quit")
    default:
        throw TrialFailure("Unexpected stage")
    }
    print("Verified installed AX stage " + stage)
}

do { try run() } catch {
    print("Desktop trial failed: \(error)")
    exit(1)
}

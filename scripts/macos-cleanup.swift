// Scoped AX actions on the synthetic Git fixture. No system-wide events or permission changes.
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
    var checked: Int? { (read(node, "AXValue") as? NSNumber)?.intValue }
    func inside(_ parent: Element) -> Bool { parents.contains { CFEqual(parent, $0) } }
    func named(_ label: String) -> Bool { names.contains { compact($0) == compact(label) } }
}

// RoomButton is the only dialog opener this driver uses. A WebKit control with
// aria-haspopup can have a pop-up role. Never use that role for an approval.
let openerRoles = ["AXButton", "AXPopUpButton", "AXMenuButton"]
let roomHelp = "Every capability in one place: what is on, what is working and what needs you"
func isRoomOpener(_ role: String, _ names: [String]) -> Bool {
    guard openerRoles.contains(role) else { return false }
    return names.contains { label in
        compact(label) == compact(roomHelp) ||
        compact(label).range(of: "^controlroom([0-9]+needyou)?([0-9]+working)?$", options: .regularExpression) != nil
    }
}

// Retain the AX ancestry for the exact request and its own Approve button.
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
        if openerRoles.contains(role) || ["AXCheckBox", "AXGroup", "AXList", "AXListItem", "AXDialog"].contains(role) {
            names = ["AXTitle", "AXDescription", "AXHelp"].map { text(node, $0) }.filter { !$0.isEmpty }
            if openerRoles.contains(role) || role == "AXCheckBox" {
                if role == "AXPopUpButton" || role == "AXMenuButton" { names.append(text(node, "AXValue")) }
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
func button(_ all: [Item], _ name: String) throws -> Item? {
    try unique(all.filter { item in
        if name == "Control Room" { return isRoomOpener(item.role, item.names) && item.enabled }
        return item.role == "AXButton" && item.named(name) && item.enabled
    })
}
func requestButton(_ all: [Item], request: String) throws -> Item? {
    // A visible request body in the underlying chat cannot authorize the inbox.
    let rows = all.filter { item in
        item.names.contains { $0.range(of: "^Request from .+ in Cleanup trial$", options: [.regularExpression, .caseInsensitive]) != nil }
    }
    guard let row = try unique(rows) else { return nil }
    let content = all.filter { $0.inside(row.node) }
    guard content.filter({ $0.role == "AXStaticText" && $0.value == request }).count == 1,
          try button(content, "Deny") != nil,
          try button(content, "Show in chat") != nil else { return nil }
    return try button(content, "Approve")
}

func run() throws {
    let env = ProcessInfo.processInfo.environment
    try require(env["GITHUB_ACTIONS"] == "true" && env["RUNNER_ENVIRONMENT"] == "github-hosted" &&
                env["RUNNER_OS"] == "macOS" && env["GITHUB_REPOSITORY"] == "Ag3nt47/consilium-ai",
                "Disposable GitHub-hosted Mac required")
    try require(AXIsProcessTrusted(), "Accessibility unavailable. No permissions changed.")
    let args = CommandLine.arguments
    if args.count == 2 && args[1] == "--preflight" {
        try require(isRoomOpener("AXButton", ["Control Room 2 need you 1 working"]) &&
            isRoomOpener("AXPopUpButton", ["Control Room"]) &&
            isRoomOpener("AXMenuButton", [roomHelp]) &&
            !isRoomOpener("AXGroup", ["Control Room"]) &&
            !isRoomOpener("AXButton", ["Close the Control Room"]) &&
            !isRoomOpener("AXPopUpButton", ["Approve"]), "Control Room selector regression")
        print("Verified ordinary Accessibility permission and six opener controls")
        return
    }
    guard args.count == 4, let pid = Int32(args[1]), pid > 1, let temp = env["RUNNER_TEMP"] else {
        throw TrialFailure("Invalid trial arguments")
    }
    let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath).resolvingSymlinksInPath()
    let exe = URL(fileURLWithPath: args[2]).resolvingSymlinksInPath()
    let bundle = exe.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    let scratch = bundle.deletingLastPathComponent()
    try require(root.lastPathComponent.hasPrefix("consilium-cleanup-") && root.deletingLastPathComponent().path == temp &&
        root.appendingPathComponent("profile").path == env["CONSILIUM_DATA"] &&
        scratch.deletingLastPathComponent().path == temp && scratch.lastPathComponent.hasPrefix("consilium-mac-cleanup.") &&
        bundle.lastPathComponent == "Consilium.app" && Bundle(url: bundle)?.executableURL?.resolvingSymlinksInPath().path == exe.path,
        "Invalid disposable profile or staged bundle")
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
    if stage == "close" {
        try require(app.terminate(), "Application refused a normal quit")
        return
    }
    let target = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(target, 0.5)
    let main: Element = try waitFor("Consilium window") {
        let windows = read(target, "AXWindows") as? [Element] ?? []
        return windows.first { text($0, "AXTitle") == "Consilium" }
    }
    // Activation requests are asynchronous. AX actions stay scoped to the verified window.
    if !app.isActive { _ = app.activate(options: []) }
    // Expose only control counts on failure. Keep all labels, request bodies
    // and paths out of the Accessibility diagnostics.
    var completed = false
    defer {
        if !completed, !app.isTerminated, let all = try? scan(main) {
            let roles = ["AXWebArea", "AXButton", "AXPopUpButton", "AXMenuButton", "AXCheckBox", "AXStaticText"]
            for role in roles { print(role, all.filter { $0.role == role }.count) }
            print("Control Room openers", all.filter { isRoomOpener($0.role, $0.names) }.count)
            print("Matching request rows", all.filter { item in
                item.names.contains { compact($0).hasPrefix("requestfrom") && compact($0).hasSuffix("incleanuptrial") }
            }.count)
        }
    }
    func press(_ item: Item) throws {
        try require(!app.isTerminated && app.executableURL?.resolvingSymlinksInPath().path == exe.path &&
                    item.enabled && AXUIElementPerformAction(item.node, kAXPressAction as CFString) == .success,
                    "AXPress rejected in " + stage)
    }
    func open(_ name: String) throws {
        let found: Item = try waitFor(name) { try button(scan(main), name) }
        try press(found)
        print("Opened " + name + " using " + found.role)
    }
    func notice(_ message: String, present: Bool = true) throws {
        let _: Bool = try waitFor("expected status in " + stage) {
            let items = try scan(main)
            return items.contains { $0.value == message } == present ? true : nil
        }
    }
    func choose() throws {
        let picks = ["clean", "late", "consilium/night-merged", "consilium/night-moved"]
        let project = root.appendingPathComponent("project").path
        func choice(_ name: String, checked: Bool) throws -> Item {
            let detail = name.contains("/") ? "A branch in " + project : "A copy of a project"
            return try waitFor("the expected selection of " + name) {
                let all = try scan(main)
                // WebKit tables can expose one cell through both the row and
                // column. Only collapse aliases when AX confirms identity.
                let matches = all.filter { $0.role == "AXCheckBox" && $0.named(name + detail) }
                guard let first = matches.first else { return nil }
                try require(matches.dropFirst().allSatisfy { CFEqual(first.node, $0.node) },
                            "Multiple distinct checkboxes for " + name)
                guard matches.allSatisfy({ $0.enabled && $0.checked == (checked ? 1 : 0) }) else { return nil }
                if matches.count > 1 { print("Verified identical AX references for " + name, matches.count) }
                return first
            }
        }
        for name in picks + ["spare"] { _ = try choice(name, checked: false) }
        print("Verified five unchecked choices")
        for name in picks {
            try press(choice(name, checked: false))
            _ = try choice(name, checked: true)
        }
        _ = try choice("spare", checked: false)
    }
    let stale = "The selection changed. Look again and choose the current items."
    switch stage {
    case "select":
        try open("Control Room")
        try open("Clear up after finished work On")
        let _: Bool = try waitFor("both reasons for keeping work") {
            let all = try scan(main)
            let labels = compact(all.map { $0.value }.joined())
            return labels.contains(compact("dirty It holds changes that were never committed.")) &&
                labels.contains(compact("private A generated folder contains possible private data or repository history. Review it before clearing this copy.")) ? true : nil
        }
        try choose()
    case "reject":
        try open("Delete the chosen…")
        try notice(stale)
    case "request":
        try open("Look again")
        try notice(stale, present: false)
        try choose()
        try open("Delete the chosen…")
        try notice("The card is in the chat. Nothing is deleted before you approve it.")
        try open("Done")
        try open("Close the Control Room")
    case "approve":
        // The shared Node driver checked the project, exact four revisions, conversation and journal.
        guard let request = env["CLEANUP_REQUEST"], request.range(
            of: #"^\[HUMAN_ONLY\] Clear up after finished work: .+ \(once, ask [0-9a-f]{12}\)$"#,
            options: .regularExpression) != nil else { throw TrialFailure("Missing verified fixture request") }
        try open("Waiting for you 1")
        let selected: Item = try waitFor("exact cleanup question and scoped action") {
            try requestButton(scan(main), request: request)
        }
        try press(selected)
    default: throw TrialFailure("Unknown trial stage")
    }
    completed = true
    print("Verified cleanup stage " + stage)
}
do {
    try run()
} catch {
    fputs("Mac cleanup trial: \(error)\n", stderr)
    exit(1)
}

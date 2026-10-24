// Dumps the macOS accessibility tree of a running process: the same NSAccessibility surface
// VoiceOver reads. Usage: swift tools/ax-dump.swift <pid> [maxDepth]
import ApplicationServices
import Foundation

let args = CommandLine.arguments
guard args.count >= 2, let pid = pid_t(args[1]) else { print("usage: ax-dump <pid> [depth]"); exit(2) }
let maxDepth = args.count > 2 ? Int(args[2]) ?? 30 : 30
print("{\"trusted\": \(AXIsProcessTrusted())}")
let app = AXUIElementCreateApplication(pid)
AXUIElementSetAttributeValue(app, "AXManualAccessibility" as CFString, kCFBooleanTrue)
AXUIElementSetAttributeValue(app, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)
Thread.sleep(forTimeInterval: 1.0)

func attr(_ e: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    return AXUIElementCopyAttributeValue(e, name as CFString, &value) == .success ? value : nil
}
func str(_ v: AnyObject?) -> String? {
    guard let v else { return nil }
    if let s = v as? String { return s.isEmpty ? nil : s }
    if let n = v as? NSNumber { return n.stringValue }
    return nil
}
var count = 0
func walk(_ e: AXUIElement, _ depth: Int) {
    count += 1
    let role = str(attr(e, kAXRoleAttribute)) ?? "?"
    let sub = str(attr(e, kAXSubroleAttribute)).map { "/\($0)" } ?? ""
    var parts = ["\(role)\(sub)"]
    for (k, label) in [(kAXTitleAttribute, "title"), (kAXDescriptionAttribute, "desc"), (kAXValueAttribute, "value"), (kAXIdentifierAttribute, "id"), (kAXRoleDescriptionAttribute, "roledesc")] {
        if let s = str(attr(e, k)) { parts.append("\(label)=\(s.prefix(60).debugDescription)") }
    }
    if let f = attr(e, kAXFocusedAttribute) as? Bool, f { parts.append("FOCUSED") }
    if let s = attr(e, kAXSelectedAttribute) as? Bool, s { parts.append("selected") }
    var actions: CFArray?
    if AXUIElementCopyActionNames(e, &actions) == .success, let a = actions as? [String], !a.isEmpty {
        parts.append("actions=\(a.map { $0.replacingOccurrences(of: "AX", with: "") }.joined(separator: ","))")
    }
    print(String(repeating: "  ", count: depth) + parts.joined(separator: " "))
    guard depth < maxDepth, let children = attr(e, kAXChildrenAttribute) as? [AXUIElement] else { return }
    for c in children.prefix(60) { walk(c, depth + 1) }
    if children.count > 60 { print(String(repeating: "  ", count: depth + 1) + "… \(children.count - 60) more") }
}
walk(app, 0)
print("nodes=\(count)")

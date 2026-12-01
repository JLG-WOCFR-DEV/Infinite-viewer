import AppKit

@MainActor
final class ProbeWindow: NSObject, NSWindowDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 800, height: 500),
                          styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
    let host = NSView()
    var surface: OpaquePointer?

    func prepare() -> Bool {
        guard let content = window.contentView else { return false }
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.title = "Infinite Viewer — Mire HDR AppKit"
        host.frame = content.bounds
        host.autoresizingMask = [.width, .height]
        content.addSubview(host)
        surface = iv_probe_create(Unmanaged.passUnretained(host).toOpaque())
        return surface != nil
    }

    @discardableResult func present() -> Bool {
        guard let surface else { return false }
        return iv_probe_present(surface, Float(host.bounds.width), Float(host.bounds.height),
                                Float(window.backingScaleFactor))
    }

    func windowDidResize(_ notification: Notification) { present() }
    func windowDidChangeScreen(_ notification: Notification) { present() }
    func windowDidChangeBackingProperties(_ notification: Notification) { present() }
    func windowWillClose(_ notification: Notification) { NSApp.stop(nil) }
    func finish() { iv_probe_drop(surface); surface = nil }
}

let check = CommandLine.arguments.contains("--check")
let app = NSApplication.shared
app.setActivationPolicy(check ? .prohibited : .regular)
app.finishLaunching()
let probe = ProbeWindow()
guard probe.prepare() else { fatalError("Création de la surface Metal impossible") }
if check {
    let first = probe.present()
    probe.window.setContentSize(NSSize(width: 720, height: 480))
    let presented = first && probe.present() && iv_probe_verify(probe.surface)
    probe.finish()
    exit(presented ? 0 : 1)
}
probe.window.center()
probe.window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
probe.present()
app.run()
probe.finish()

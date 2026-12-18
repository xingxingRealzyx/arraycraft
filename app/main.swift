import AppKit
import UniformTypeIdentifiers
import WebKit

@MainActor
final class Desktop: NSObject, NSApplicationDelegate, NSWindowDelegate, WKScriptMessageHandler, WKNavigationDelegate {
    private var window: NSWindow!
    private var web: WKWebView!
    private var ready = false
    private var pending: URL?
    private var panelActive = false
    private var recording: (id: Int, url: URL, stamp: RecordingStamp)?
    private var audioRequest: Int?
    private var generation = 0
    private var quitting = false
    private let work = DispatchQueue(label: "com.xingxingrealzyx.arraycraft.solver", qos: .userInitiated)
    private var jobs: [UUID: DispatchSemaphore] = [:]
    private let index = Bundle.main.resourceURL!.appendingPathComponent("ui/index.html")
    private let cli = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/arraycraft")
    private let project = UTType(exportedAs: "com.xingxingrealzyx.arraycraft.project", conformingTo: .json)

    func applicationDidFinishLaunching(_ notification: Notification) {
        makeMenu()
        let screen = NSScreen.main?.visibleFrame.size ?? NSSize(width: 1440, height: 900)
        let w = max(1, screen.width - 16), h = max(1, screen.height - 52)
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: min(1440, w), height: min(900, h)),
            styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.delegate = self
        window.isReleasedWhenClosed = false
        window.title = "ArrayCraft"
        window.contentMinSize = NSSize(width: min(1024, w), height: min(680, h))
        window.center()
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        config.userContentController.add(self, name: "arraycraft")
        web = WKWebView(frame: .zero, configuration: config)
        web.navigationDelegate = self
        window.contentView = web
        #if WORKBENCH_TEST
        window.setContentSize(NSSize(width: 1440, height: 900))
        window.alphaValue = 0
        window.orderBack(nil)
        DispatchQueue.main.asyncAfter(deadline: .now()+55) {
            fputs("ArrayCraft desktop test timed out\n", stderr)
            exit(1)
        }
        #else
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        #endif
        load()
    }

    private func load() {
        web.loadFileURL(index, allowingReadAccessTo: index.deletingLastPathComponent())
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
    func windowShouldClose(_ sender: NSWindow) -> Bool { canDiscard() }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard canDiscard() else { return .terminateCancel }
        if jobs.isEmpty { return .terminateNow }
        quitting = true
        for stop in jobs.values { stop.signal() }
        return .terminateLater
    }

    private func canDiscard() -> Bool {
        guard !panelActive else { return false }
        guard window?.isDocumentEdited == true else { return true }
        let alert = NSAlert()
        alert.messageText = "放弃未保存的更改？"
        alert.informativeText = "关闭后当前工程的更改会丢失。"
        alert.addButton(withTitle: "取消")
        alert.addButton(withTitle: "放弃更改").hasDestructiveAction = true
        guard alert.runModal() == .alertSecondButtonReturn else { return false }
        window.isDocumentEdited = false
        return true
    }

    func application(_ sender: NSApplication, openFiles filenames: [String]) {
        guard filenames.count == 1, let name = filenames.first, !panelActive, !quitting,
              URL(fileURLWithPath: name).pathExtension.lowercased() == "arraycraft" else {
            sender.reply(toOpenOrPrint: .failure)
            return
        }
        pending = URL(fileURLWithPath: name)
        openPending()
        sender.reply(toOpenOrPrint: .success)
    }

    private func openPending() {
        guard ready, let file = pending else { return }
        pending = nil
        window.makeKeyAndOrderFront(nil)
        do {
            send("window.arraycraftOpen(text, name)", ["text": try readText(file), "name": file.lastPathComponent])
        } catch { showError(error.localizedDescription) }
    }

    private func showError(_ text: String) {
        #if WORKBENCH_TEST
        fputs("Desktop: \(text)\n", stderr)
        exit(1)
        #else
        let alert = NSAlert()
        alert.messageText = "ArrayCraft"
        alert.informativeText = text
        alert.runModal()
        #endif
    }

    private func isLocal(_ url: URL?) -> Bool {
        guard let url, url.isFileURL else { return false }
        return url.standardizedFileURL.path == index.standardizedFileURL.path
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        decisionHandler(!ready && action.targetFrame?.isMainFrame == true
                        && isLocal(action.request.url) ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!,
                 withError error: Error) {
        if !ready { showError(error.localizedDescription) }
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        generation += 1
        ready = false
        recording = nil
        audioRequest = nil
        for stop in jobs.values { stop.signal() }
        guard !quitting else { return }
        showError("工作台意外退出，未保存的修改可能丢失。请重新打开工程。")
        window.isDocumentEdited = false
        load()
    }

    // File contents and diagnostics are passed as data, never interpolated into script.
    private func send(_ code: String, _ arguments: [String: Any]) {
        let current = generation
        web.callAsyncJavaScript(code, arguments: arguments, in: nil, in: .page) { result in
            guard current == self.generation, !self.quitting else { return }
            if case .failure(let error) = result { self.showError(error.localizedDescription) }
        }
    }

    private func reply(_ id: Int, _ text: String, ok: Bool = true, canceled: Bool = false, name: String = "") {
        let response: [String: Any] = ["id": id, "ok": ok, "text": text, "canceled": canceled, "name": name]
        send("window.arraycraftReceive(response)", ["response": response])
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard !quitting, message.frameInfo.isMainFrame, isLocal(message.frameInfo.request.url),
              let data = message.body as? [String: Any], let action = data["action"] as? String else { return }
        let text = data["text"] as? String ?? ""
        if action == "dirty" {
            window.isDocumentEdited = text == "1"
            return
        }
        if action == "ready" {
            guard !ready else { return }
            ready = true
            openPending()
            #if WORKBENCH_TEST
            verifyWorkbench(web)
            #endif
            return
        }
        guard let id = data["id"] as? Int else { return }
        switch action {
        case "example", "analyze", "header", "geometry", "profile", "pcb":
            solve(id, action, text)
        case "calibrate", "check-recording":
            guard let recording, let kind = data["kind"] as? String,
                  let request = try? JSONDecoder().decode(CalibrationRequest.self, from: Data(kind.utf8)),
                  request.id == recording.id else {
                return reply(id, "请重新选择并检查 WAV 录音。", ok: false)
            }
            solve(id, action, text, audio: recording.url, calibration: request)
        case "spectrum", "mvdr-beam":
            guard let recording, let kind = data["kind"] as? String,
                  let request = try? JSONDecoder().decode(SpatialRequest.self, from: Data(kind.utf8)),
                  request.id == recording.id else {
                return reply(id, "请重新选择并检查 WAV 录音。", ok: false)
            }
            if action == "spectrum" {
                solve(id, action, text, audio: recording.url, spatial: request)
            } else {
                choose(id, action, String(recording.id), text, spatial: request)
            }
        case "open", "model", "pcb-file", "save", "inspect-audio", "beamform":
            choose(id, action, data["kind"] as? String ?? "", text)
        default:
            reply(id, "不支持的操作。", ok: false)
        }
    }

    private func solve(_ id: Int, _ action: String, _ text: String, audio: URL? = nil, output: URL? = nil,
                       calibration: CalibrationRequest? = nil, spatial: SpatialRequest? = nil) {
        let expected = action == "inspect-audio" ? nil : recording?.stamp
        let solver = Solver(executable: cli, action: action, text: text, audio: audio, output: output,
                            calibration: calibration, spatial: spatial, recordingStamp: expected)
        let key = UUID()
        let current = generation
        let stop = DispatchSemaphore(value: 0)
        jobs[key] = stop
        work.async {
            let result = Result { () -> (String, RecordingStamp?) in
                let stamp = try audio.map { url -> RecordingStamp in
                    if let expected {
                        try expected.verify(url)
                        return expected
                    }
                    return try RecordingStamp(url)
                }
                let result = action == "check-recording" ? "" : try solver.run(stop: stop)
                if let audio, action == "inspect-audio" {
                    try stamp?.verify(audio)
                }
                return (result, stamp)
            }
            DispatchQueue.main.async {
                self.jobs.removeValue(forKey: key)
                if self.quitting {
                    if self.jobs.isEmpty { NSApp.reply(toApplicationShouldTerminate: true) }
                    return
                }
                guard current == self.generation else { return }
                switch result {
                case .success(let (outputText, stamp)):
                    if action == "inspect-audio", self.audioRequest == id, let audio, let stamp {
                        self.recording = (id, audio, stamp)
                    }
                    self.reply(id, outputText, name: (output ?? audio)?.lastPathComponent ?? "")
                case .failure(let error):
                    self.reply(id, error.localizedDescription, ok: false)
                }
            }
        }
    }

    private func choose(_ id: Int, _ action: String, _ kind: String, _ text: String, spatial: SpatialRequest? = nil) {
        guard !panelActive else { return reply(id, "请先关闭文件对话框。", ok: false) }
        let panel: NSSavePanel
        let input = recording?.url
        switch action {
        case "open", "model", "pcb-file", "inspect-audio":
            if action == "inspect-audio" {
                // A failed or canceled replacement must never reuse an earlier WAV.
                recording = nil
                audioRequest = id
                #if WORKBENCH_TEST
                if let file = workbenchRecording {
                    return solve(id, action, text, audio: file)
                }
                #endif
            }
            let picker = NSOpenPanel()
            picker.canChooseFiles = true
            picker.canChooseDirectories = false
            picker.allowsMultipleSelection = false
            picker.allowedContentTypes = [action == "open" ? project : action == "inspect-audio" ? .wav : .json]
            if action == "pcb-file" { picker.message = "选择 PCBCraft 导出的声孔 JSON 文件" }
            panel = picker
        case "beamform", "mvdr-beam":
            guard let recording, kind == String(recording.id) else {
                return reply(id, "请重新选择并检查 WAV 录音。", ok: false)
            }
            #if WORKBENCH_TEST
            if action == "mvdr-beam", let file = workbenchBeam {
                return solve(id, action, text, audio: input, output: file, spatial: spatial)
            }
            #endif
            panel = NSSavePanel()
            panel.allowedContentTypes = [.wav]
            panel.nameFieldStringValue = action == "mvdr-beam" ? "ArrayCraft-MVDR.wav" : "ArrayCraft-beam.wav"
        default:
            let types = ["project": "arraycraft", "report": "json", "positions": "csv",
                         "pattern": "csv", "header": "h"]
            guard let ext = types[kind] else { return reply(id, "导出类型无效。", ok: false) }
            panel = NSSavePanel()
            panel.allowedContentTypes = [kind == "project" ? project : UTType(filenameExtension: ext) ?? .plainText]
            panel.nameFieldStringValue = "ArrayCraft-\(kind).\(ext)"
        }
        panelActive = true
        let current = generation
        panel.beginSheetModal(for: window) { response in
            self.panelActive = false
            guard current == self.generation, !self.quitting else { return }
            guard response == .OK, let url = panel.url else {
                return self.reply(id, "", ok: false, canceled: true)
            }
            do {
                switch action {
                case "inspect-audio":
                    self.solve(id, action, text, audio: url)
                case "beamform", "mvdr-beam":
                    guard let current = self.recording, kind == String(current.id) else {
                        return self.reply(id, "请重新选择并检查 WAV 录音。", ok: false)
                    }
                    self.solve(id, action, text, audio: input, output: url, spatial: spatial)
                case "save":
                    try text.write(to: url, atomically: true, encoding: .utf8)
                    self.reply(id, "", name: url.lastPathComponent)
                default:
                    self.reply(id, try readText(url), name: url.lastPathComponent)
                }
            } catch { self.reply(id, error.localizedDescription, ok: false) }
        }
    }

    private func makeMenu() {
        let bar = NSMenu()
        func submenu(_ title: String) -> NSMenu {
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            bar.addItem(item)
            let menu = NSMenu(title: title)
            item.submenu = menu
            return menu
        }
        let app = submenu("ArrayCraft")
        app.addItem(withTitle: "关于 ArrayCraft", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        app.addItem(withTitle: "检查更新…", action: #selector(checkUpdates), keyEquivalent: "").target = self
        app.addItem(.separator())
        app.addItem(withTitle: "隐藏 ArrayCraft", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        app.addItem(withTitle: "退出 ArrayCraft", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let file = submenu("文件")
        let edit = submenu("编辑")
        for (action, title, key) in [("new", "新建", "n"), ("open", "打开…", "o"),
                                     ("save", "保存…", "s"), ("undo", "撤销", "z")] {
            let item = (action == "undo" ? edit : file).addItem(withTitle: title, action: #selector(command(_:)), keyEquivalent: key)
            item.representedObject = action
            item.target = self
        }
        file.addItem(.separator())
        file.addItem(withTitle: "关闭窗口", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        for (title, key, selector) in [("剪切", "x", "cut:"), ("复制", "c", "copy:"),
                                        ("粘贴", "v", "paste:"), ("全选", "a", "selectAll:")] {
            edit.addItem(withTitle: title, action: NSSelectorFromString(selector), keyEquivalent: key)
        }
        let windows = submenu("窗口")
        windows.addItem(withTitle: "最小化", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windows.addItem(withTitle: "缩放", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        NSApp.windowsMenu = windows
        NSApp.mainMenu = bar
    }

    private var updater: Process?

    @objc private func checkUpdates() {
        if let running = updater, running.isRunning {
            NSRunningApplication(processIdentifier: running.processIdentifier)?.activate(options: [])
            return
        }
        // Never launch a command from PATH, the workspace or a linked file.
        let helper = Bundle.main.bundleURL.resolvingSymlinksInPath()
            .appendingPathComponent("Contents/MacOS/craft-updater-gui")
        let process = Process()
        process.executableURL = helper
        process.arguments = ["--product", "arraycraft"]
        do {
            guard helper.resolvingSymlinksInPath() == helper else { throw CocoaError(.fileReadInvalidFileName) }
            try process.run()
            updater = process
        } catch {
            let alert = NSAlert()
            alert.messageText = "缺少更新工具"
            alert.informativeText = "此版本未包含可用的更新工具，请使用完整的套件预览包。"
            alert.addButton(withTitle: "确定")
            alert.beginSheetModal(for: window)
        }
    }

    @objc private func command(_ item: NSMenuItem) {
        guard ready, !panelActive, let action = item.representedObject as? String else { return }
        send("window.arraycraftCommand(action)", ["action": action])
    }
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    let delegate = Desktop()
    app.delegate = delegate
    #if WORKBENCH_TEST
    app.setActivationPolicy(.accessory)
    #else
    app.setActivationPolicy(.regular)
    #endif
    withExtendedLifetime(delegate) { app.run() }
}

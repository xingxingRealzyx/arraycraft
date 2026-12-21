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
    private var verificationBatch: VerificationBatch?
    private var verificationInputs: [PCBInput: VerificationFile] = [:]
    private var verificationReport: (id: Int, text: String, checks: [VerificationFile]?)?
    private var antennaInput: (id: Int, url: URL, stamp: RecordingStamp)?
    private var antennaReport: (id: Int, text: String)?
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
        WorkbenchAppearance.current.apply(to: config.userContentController)
        web = WKWebView(frame: .zero, configuration: config)
        web.navigationDelegate = self
        web.underPageBackgroundColor = .windowBackgroundColor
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
        alert.messageText = tr("放弃未保存的更改？", "Discard unsaved changes?")
        alert.informativeText = tr("关闭后当前工程的更改会丢失。", "Changes to this project will be lost.")
        alert.addButton(withTitle: tr("取消", "Cancel"))
        alert.addButton(withTitle: tr("放弃更改", "Discard Changes")).hasDestructiveAction = true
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
        alert.addButton(withTitle: tr("确定", "OK"))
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
        antennaInput = nil
        antennaReport = nil
        recording = nil
        verificationInputs.removeAll()
        verificationBatch = nil
        verificationReport = nil
        audioRequest = nil
        for stop in jobs.values { stop.signal() }
        guard !quitting else { return }
        showError(tr("工作台意外退出，未保存的修改可能丢失。请重新打开工程。", "The workbench closed unexpectedly. Unsaved changes may be lost. Please reopen your project."))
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
        if action == "appearance" {
            let previous = WorkbenchAppearance.current
            guard let json = data["text"] as? String,
                  let value = WorkbenchAppearance.save(json) else { return }
            if value.language != previous.language { makeMenu() }
            value.apply(to: controller)
            return
        }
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
        case "antenna":
            guard let input = antennaInput, data["kind"] as? String == String(input.id) else {
                return reply(id, tr("请重新导入天线文件。", "Import the antenna file again."), ok: false)
            }
            antennaReport = nil
            solve(id, action, text)
        case "antenna-file", "antenna-save":
            choose(id, action, data["kind"] as? String ?? "", "")
        case "calibrate", "check-recording":
            guard let recording, let kind = data["kind"] as? String,
                  let request = try? JSONDecoder().decode(CalibrationRequest.self, from: Data(kind.utf8)),
                  request.id == recording.id else {
                return reply(id, tr("请重新选择并检查 WAV 录音。", "Select and check the WAV recording again."), ok: false)
            }
            solve(id, action, text, audio: recording.url, calibration: request)
        case "verification-files", "verification-json", "verify", "verification-save":
            guard let recording, let kind = data["kind"] as? String,
                  let request = try? JSONDecoder().decode(VerificationRequest.self, from: Data(kind.utf8)),
                  request.id == recording.id else {
                return reply(id, tr("校准录音已失效，请重选 WAV。", "The calibration recording has expired. Select the WAV file again."), ok: false)
            }
            if action == "verification-json" {
                guard let role = request.role else {
                    return reply(id, tr("核对文件类型无效。", "Invalid PCB file type."), ok: false)
                }
                verificationInputs[role] = nil
                verificationReport = nil
                return choose(id, action, kind, "", role: role)
            }
            if action == "verification-files" {
                return choose(id, action, kind, "")
            }
            guard let batch = verificationBatch, request.batch == batch.id else {
                return reply(id, tr("复验录音已失效，请重选 WAV。", "The verification recordings have expired. Select the WAV files again."), ok: false)
            }
            if action == "verify" {
                verificationReport = nil
                var checks: [VerificationFile]?
                if let ids = request.checks {
                    let inputs = PCBInput.allCases.compactMap { verificationInputs[$0] }
                    guard inputs.count == PCBInput.allCases.count, ids == inputs.map(\.id) else {
                        return reply(id, tr("请重新选择三份 PCB 核对文件。", "Select all three PCB check files again."), ok: false)
                    }
                    checks = inputs
                }
                solve(id, action, text, audio: recording.url, verification: batch, checks: checks)
            } else {
                choose(id, action, kind, "")
            }
        case "spectrum", "mvdr-beam":
            guard let recording, let kind = data["kind"] as? String,
                  let request = try? JSONDecoder().decode(SpatialRequest.self, from: Data(kind.utf8)),
                  request.id == recording.id else {
                return reply(id, tr("请重新选择并检查 WAV 录音。", "Select and check the WAV recording again."), ok: false)
            }
            if action == "spectrum" {
                solve(id, action, text, audio: recording.url, spatial: request)
            } else {
                choose(id, action, String(recording.id), text, spatial: request)
            }
        case "open", "model", "pcb-file", "save", "inspect-audio", "beamform":
            choose(id, action, data["kind"] as? String ?? "", text)
        default:
            reply(id, tr("不支持的操作。", "Unsupported action."), ok: false)
        }
    }

    private func solve(_ id: Int, _ action: String, _ text: String, audio: URL? = nil, output: URL? = nil,
                       calibration: CalibrationRequest? = nil, spatial: SpatialRequest? = nil,
                       verification: VerificationBatch? = nil, checks: [VerificationFile]? = nil) {
        let expected = action == "inspect-audio" ? nil : recording?.stamp
        let antenna = action == "antenna" ? antennaInput : nil
        let solver = Solver(executable: cli, action: action, text: text, audio: audio, output: output,
                            calibration: calibration, spatial: spatial, recordingStamp: expected,
                            verification: verification, checks: checks)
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
                if let antenna { try antenna.stamp.verifyAntenna(antenna.url) }
                let result = action == "check-recording" ? "" : try solver.run(stop: stop)
                if let antenna { try antenna.stamp.verifyAntenna(antenna.url) }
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
                    if action == "verify", let verification, self.verificationBatch?.id == verification.id {
                        self.verificationReport = (id, outputText, checks)
                    }
                    if let antenna, self.antennaInput?.id == antenna.id {
                        self.antennaReport = (id, outputText)
                    }
                    self.reply(id, outputText, name: (output ?? audio)?.lastPathComponent ?? "")
                case .failure(let error):
                    self.reply(id, error.localizedDescription, ok: false)
                }
            }
        }
    }

    private func selectInput(_ id: Int, role: PCBInput, url: URL, recordingID: Int?) {
        do {
            guard let recording, recording.id == recordingID else {
                throw HostError(tr("校准录音已失效，请重选 WAV。", "The calibration recording has expired. Select the WAV file again."))
            }
            try recording.stamp.verify(recording.url)
            verificationInputs[role] = try VerificationFile(id: id, role: role, url: url)
            reply(id, "", name: url.lastPathComponent)
        } catch {
            reply(id, error.localizedDescription, ok: false)
        }
    }

    private func finishVerification(_ id: Int, _ kind: String, urls: [URL], export: URL? = nil) {
        do {
            let request = try JSONDecoder().decode(VerificationRequest.self, from: Data(kind.utf8))
            guard let recording, request.id == recording.id else {
                throw HostError(tr("校准录音已失效，请重选 WAV。", "The calibration recording has expired. Select the WAV file again."))
            }
            try recording.stamp.verify(recording.url)
            if let export {
                guard let batch = verificationBatch, request.batch == batch.id,
                      let report = verificationReport, request.report == report.id,
                      request.checks == report.checks?.map(\.id) else {
                    throw HostError(tr("复验结果已失效，请重新复验。", "The results have expired. Run verification again."))
                }
                try batch.verify()
                try report.checks?.forEach { try $0.verify() }
                guard !FileManager.default.fileExists(atPath: export.path) else {
                    throw HostError(tr("请为复验报告选择新的文件名。", "Choose a new filename for the verification report."))
                }
                try Data(report.text.utf8).write(to: export, options: .withoutOverwriting)
                reply(id, "", name: export.lastPathComponent)
            } else {
                let batch = try VerificationBatch(id: id, urls: urls, calibration: recording.stamp)
                let names = try JSONEncoder().encode(batch.urls.map(\.lastPathComponent))
                verificationBatch = batch
                verificationReport = nil
                reply(id, String(decoding: names, as: UTF8.self))
            }
        } catch {
            reply(id, error.localizedDescription, ok: false)
        }
    }

    private func antennaFile(_ id: Int, _ url: URL, report: String? = nil) {
        do {
            if let report {
                guard let input = antennaInput, let result = antennaReport, report == String(result.id) else {
                    throw HostError(tr("结果已失效，请重新导入天线文件。", "The results have expired. Import the antenna file again."))
                }
                try input.stamp.verifyAntenna(input.url)
                guard !FileManager.default.fileExists(atPath: url.path) else {
                    throw HostError(tr("请为天线报告选择新的文件名。", "Choose a new filename for the antenna report."))
                }
                try Data(result.text.utf8).write(to: url, options: .withoutOverwriting)
                reply(id, "", name: url.lastPathComponent)
            } else {
                let stamp = try RecordingStamp(url)
                let request = try readText(url)
                try stamp.verifyAntenna(url)
                antennaInput = (id, url, stamp)
                reply(id, request, name: url.lastPathComponent)
            }
        } catch { reply(id, error.localizedDescription, ok: false) }
    }

    private func choose(_ id: Int, _ action: String, _ kind: String, _ text: String,
                        spatial: SpatialRequest? = nil, role: PCBInput? = nil) {
        guard !panelActive else { return reply(id, tr("请先关闭文件对话框。", "Close the file dialog first."), ok: false) }
        let panel: NSSavePanel
        let input = recording?.url
        let recordingID = recording?.id
        switch action {
        case "antenna-file":
            antennaInput = nil
            antennaReport = nil
            #if WORKBENCH_TEST
            if let url = workbenchAntenna { return antennaFile(id, url) }
            #endif
            let picker = NSOpenPanel()
            picker.allowedContentTypes = [.json]
            picker.message = tr("导入天线阵列请求或 EMCraft 单频辐射数据", "Import an antenna array request or single-frequency radiation data from EMCraft")
            panel = picker
        case "antenna-save":
            #if WORKBENCH_TEST
            if let url = workbenchAntennaOutput { return antennaFile(id, url, report: kind) }
            #endif
            panel = NSSavePanel()
            panel.allowedContentTypes = [.json]
            panel.nameFieldStringValue = "ArrayCraft-antenna.json"
        case "verification-json":
            guard let role else { return }
            #if WORKBENCH_TEST
            if let url = workbenchInputs[role] {
                return selectInput(id, role: role, url: url, recordingID: recordingID)
            }
            #endif
            let picker = NSOpenPanel()
            picker.allowedContentTypes = [.json]
            picker.message = role.label + " · " + role.format
            panel = picker
        case "verification-files":
            verificationBatch = nil
            verificationReport = nil
            #if WORKBENCH_TEST
            if let files = workbenchVerification {
                return finishVerification(id, kind, urls: files)
            }
            #endif
            let picker = NSOpenPanel()
            picker.canChooseDirectories = false
            picker.allowsMultipleSelection = true
            picker.allowedContentTypes = [.wav]
            picker.message = tr("选择 1 至 32 个未参与校准的水平远场 WAV 文件", "Select 1–32 independent horizontal far-field WAV recordings")
            panel = picker
        case "verification-save":
            #if WORKBENCH_TEST
            if let output = workbenchVerificationOutput {
                return finishVerification(id, kind, urls: [], export: output)
            }
            #endif
            panel = NSSavePanel()
            panel.allowedContentTypes = [.json]
            panel.nameFieldStringValue = "ArrayCraft-verification.json"
        case "open", "model", "pcb-file", "inspect-audio":
            if action == "inspect-audio" {
                // A failed or canceled replacement must never reuse an earlier WAV.
                recording = nil
                verificationInputs.removeAll()
                verificationBatch = nil
                verificationReport = nil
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
            if action == "pcb-file" { picker.message = tr("选择 PCBCraft 导出的声孔 JSON 文件", "Choose the acoustic port JSON file exported by PCBCraft") }
            panel = picker
        case "beamform", "mvdr-beam":
            guard let recording, kind == String(recording.id) else {
                return reply(id, tr("请重新选择并检查 WAV 录音。", "Select and check the WAV recording again."), ok: false)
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
            guard let ext = types[kind] else { return reply(id, tr("导出类型无效。", "Invalid export format."), ok: false) }
            panel = NSSavePanel()
            panel.allowedContentTypes = [kind == "project" ? project : UTType(filenameExtension: ext) ?? .plainText]
            panel.nameFieldStringValue = "ArrayCraft-\(kind).\(ext)"
        }
        switch action {
        case "open": panel.title = tr("打开工程", "Open Project")
        case "model": panel.title = tr("导入麦克风模型", "Import Microphone Model")
        case "pcb-file": panel.title = tr("导入声孔", "Import Acoustic Ports")
        case "inspect-audio": panel.title = tr("选择多声道录音", "Choose Multichannel Recording")
        case "antenna-file": panel.title = tr("导入天线阵列", "Import Antenna Array")
        case "verification-files": panel.title = tr("选择复验录音", "Choose Verification Recordings")
        case "verification-json": panel.title = tr("核对当前 PCB", "Check current PCB")
        case "beamform", "mvdr-beam": panel.title = tr("导出波束音频", "Export Beamformed Audio")
        case "save" where kind == "project": panel.title = tr("保存工程", "Save Project")
        default: panel.title = tr("导出", "Export")
        }
        panelActive = true
        let current = generation
        localizePanel(panel)
        panel.beginSheetModal(for: window) { response in
            self.panelActive = false
            guard current == self.generation, !self.quitting else { return }
            guard response == .OK else {
                return self.reply(id, "", ok: false, canceled: true)
            }
            if action == "verification-files", let picker = panel as? NSOpenPanel {
                return self.finishVerification(id, kind, urls: picker.urls)
            }
            guard let url = panel.url else { return self.reply(id, "", ok: false, canceled: true) }
            do {
                switch action {
                case "antenna-file":
                    self.antennaFile(id, url)
                case "antenna-save":
                    self.antennaFile(id, url, report: kind)
                case "verification-save":
                    self.finishVerification(id, kind, urls: [], export: url)
                case "verification-json":
                    guard let role else { return }
                    self.selectInput(id, role: role, url: url, recordingID: recordingID)
                case "inspect-audio":
                    self.solve(id, action, text, audio: url)
                case "beamform", "mvdr-beam":
                    guard let current = self.recording, kind == String(current.id) else {
                        return self.reply(id, tr("请重新选择并检查 WAV 录音。", "Select and check the WAV recording again."), ok: false)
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
        let tr = WorkbenchAppearance.current.label
        let bar = NSMenu()
        func submenu(_ title: String) -> NSMenu {
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            bar.addItem(item)
            let menu = NSMenu(title: title)
            item.submenu = menu
            return menu
        }
        let app = submenu("ArrayCraft")
        app.addItem(withTitle: tr("关于 ArrayCraft", "About ArrayCraft"), action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        app.addItem(withTitle: tr("检查更新…", "Check for Updates…"), action: #selector(checkUpdates), keyEquivalent: "").target = self
        app.addItem(.separator())
        app.addItem(withTitle: tr("外观与语言…", "Appearance & Language…"),
                    action: #selector(openAppearance), keyEquivalent: ",").target = self
        app.addItem(.separator())
        app.addItem(withTitle: tr("隐藏 ArrayCraft", "Hide ArrayCraft"), action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        app.addItem(withTitle: tr("退出 ArrayCraft", "Quit ArrayCraft"), action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let file = submenu(tr("文件", "File"))
        let edit = submenu(tr("编辑", "Edit"))
        for (action, title, key) in [("new", tr("新建", "New"), "n"), ("open", tr("打开…", "Open…"), "o"),
                                     ("save", tr("保存…", "Save…"), "s"), ("undo", tr("撤销", "Undo"), "z")] {
            let item = (action == "undo" ? edit : file).addItem(withTitle: title, action: #selector(command(_:)), keyEquivalent: key)
            item.representedObject = action
            item.target = self
        }
        file.addItem(.separator())
        file.addItem(withTitle: tr("关闭窗口", "Close Window"), action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        for (title, key, selector) in [(tr("剪切", "Cut"), "x", "cut:"), (tr("复制", "Copy"), "c", "copy:"),
                                        (tr("粘贴", "Paste"), "v", "paste:"), (tr("全选", "Select All"), "a", "selectAll:")] {
            edit.addItem(withTitle: title, action: NSSelectorFromString(selector), keyEquivalent: key)
        }
        let windows = submenu(tr("窗口", "Window"))
        windows.addItem(withTitle: tr("最小化", "Minimize"), action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windows.addItem(withTitle: tr("缩放", "Zoom"), action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        NSApp.windowsMenu = windows
        NSApp.mainMenu = bar
    }

    @objc private func openAppearance() {
        guard ready, !panelActive, window.attachedSheet == nil else { return }
        send("window.openCraftAppearance()", [:])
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
        let appearance = WorkbenchAppearance.current
        var environment = ProcessInfo.processInfo.environment
        environment["CRAFT_UI_THEME"] = appearance.theme.rawValue
        environment["CRAFT_UI_LANGUAGE"] = appearance.language.rawValue
        process.environment = environment
        do {
            guard helper.resolvingSymlinksInPath() == helper else { throw CocoaError(.fileReadInvalidFileName) }
            try process.run()
            updater = process
        } catch {
            let alert = NSAlert()
            alert.messageText = tr("缺少更新工具", "Updater Unavailable")
            alert.informativeText = tr("此版本未包含可用的更新工具，请使用完整的套件预览包。", "This build does not include a working updater. Use the full suite preview package.")
            alert.addButton(withTitle: tr("确定", "OK"))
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

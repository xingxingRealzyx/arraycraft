// Compiled into a temporary app by tests/macos.sh.
import AppKit
import WebKit

@MainActor var workbenchRecording: URL?
@MainActor var workbenchBeam: URL?
@MainActor var workbenchVerification: [URL]?
@MainActor var workbenchVerificationOutput: URL?
@MainActor var workbenchInputs: [PCBInput: URL] = [:]
@MainActor var workbenchAntenna: URL?
@MainActor var workbenchAntennaOutput: URL?

// Six synchronous microphones. Calibrate with a source overhead and a quieter
// second channel. For horizontal localization use a plane wave from 37 degrees.
private func recordingWAV(horizontal: Bool = false, order: [Int]? = nil) -> Data {
    let count = 8192
    let size = UInt32(count * 6 * 2)
    var wav = Data("RIFF".utf8)
    func append<T: FixedWidthInteger>(_ value: T) {
        withUnsafeBytes(of: value.littleEndian) { wav.append(contentsOf: $0) }
    }
    append(UInt32(36) + size)
    wav.append(Data("WAVEfmt ".utf8))
    append(UInt32(16)); append(UInt16(1)); append(UInt16(6))
    append(UInt32(48000)); append(UInt32(576000)); append(UInt16(12)); append(UInt16(16))
    wav.append(Data("data".utf8))
    append(size)
    for frame in 0..<count {
        for i in 0..<6 {
            let n = order?[i] ?? (i + 1)
            let angle = Double((n - 1) * 60 - 37) * Double.pi / 180
            let height = order == nil ? 0.0 : (n > 4 ? -0.0021 : 0.0005)
            let t = Double(frame) / 48000 + (horizontal ? 0.025 * cos(angle) : height) / 343
            let sample = sin(2 * Double.pi * t * (500 + 3250 * 48000 * t / Double(count)))
            append(Int16(sample * (!horizontal && i == 1 ? 9000 : 12000)))
        }
    }
    return wav
}

// Run in two fresh app processes. Only the isolated defaults suite is shared.
@MainActor
private func verifyAppearance(_ web: WKWebView) async throws {
    let seed = ProcessInfo.processInfo.environment["CRAFT_APPEARANCE_SEED"] == "1"
    let dark = WorkbenchAppearance(theme: .dark, language: .en)
    let expected = seed ? WorkbenchAppearance() : dark
    let helper = """
        const get = id => document.getElementById(id);
        const choice = (key, value) => document.querySelector('[data-appearance-'+key+'="'+value+'"]');
        const check = (theme, lang) => {
            const root = document.documentElement;
            const resolved = theme === 'system' ? (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light') : theme;
            if (root.dataset.theme !== resolved || root.lang !== (lang === 'en' ? 'en' : 'zh-CN') ||
                window.craftPreferences.theme !== theme || window.craftPreferences.language !== lang ||
                choice('language', lang).getAttribute('aria-pressed') !== 'true' ||
                choice('theme', theme).getAttribute('aria-pressed') !== 'true') {
                throw Error('Expected '+theme+'/'+lang+', got '+JSON.stringify(window.craftPreferences)+' '+root.dataset.theme+' '+root.lang);
            }
        };
        const wait = async test => {
            for (let i=0; i<600; ++i) {
                if (test()) return;
                await new Promise(ok => setTimeout(ok, 25));
            }
            throw Error('Appearance setup timed out');
        };
    """
    func run(_ code: String) async throws {
        _ = try await web.callAsyncJavaScript(helper + code, arguments: [:], in: nil, contentWorld: .page)
    }
    func menu() -> NSMenuItem? {
        NSApp.mainMenu?.items.first?.submenu?.items.first { $0.keyEquivalent == "," }
    }
    try await run("""
        await wait(() => !!window.openCraftAppearance && document.body.dataset.state === 'ready');
        check('\(expected.theme.rawValue)', '\(expected.language.rawValue)');
    """)
    guard WorkbenchAppearance.current == expected,
          NSApp.appearance?.name == (seed ? nil : .darkAqua),
          let item = menu(), item.title == expected.label("外观与语言…", "Appearance & Language…"),
          item.keyEquivalentModifierMask == .command, let action = item.action,
          NSApp.sendAction(action, to: item.target, from: item) else { throw HostError("Startup or Cmd+, failed") }
    try await run("""
        await wait(() => get('appearanceDialog').open);
        if (window.craftPreferences.theme === 'system') {
            choice('theme', 'dark').click();
            choice('language', 'en').click();
        }
        check('dark', 'en');
        if (get('appearanceTitle').textContent !== 'Appearance & Language') throw Error('English dialog');
        const fresh = document.querySelector('[data-command="new"]');
        if (!fresh.textContent.includes('New')) throw Error('English command');
        window.webkit.messageHandlers.arraycraft.postMessage({action: 'appearance', text: '{"theme":"invalid","language":"zh"}'});
    """)
    guard WorkbenchAppearance.current == dark, NSApp.appearance?.name == .darkAqua,
          menu()?.title == "Appearance & Language…",
          NSApp.mainMenu?.item(withTitle: "File") != nil, web.window?.isDocumentEdited == false else {
        throw HostError("Dark appearance or English menu failed")
    }
    do {
        _ = try readText(Bundle.main.bundleURL)
        throw HostError("Accepted a directory as a project")
    } catch let error as HostError where error.errorDescription == "Open a regular file." {}
    // The temporary app includes a recording stub, never the release updater.
    if let marker = ProcessInfo.processInfo.environment["CRAFT_TEST_UPDATER"] {
        guard let update = NSApp.mainMenu?.items.first?.submenu?.item(at: 1),
              update.title == "Check for Updates…", let action = update.action,
              NSApp.sendAction(action, to: update.target, from: update) else {
            throw HostError("Missing updater menu action")
        }
        let request = "--product arraycraft dark en\n"
        for _ in 0..<100 {
            if (try? String(contentsOfFile: marker, encoding: .utf8)) == request { break }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        guard try String(contentsOfFile: marker, encoding: .utf8) == request else {
            throw HostError("Updater did not inherit workbench preferences")
        }
        try FileManager.default.removeItem(atPath: marker)
    }
    if seed {
        if ProcessInfo.processInfo.environment["ARRAYCRAFT_APPEARANCE_SCREENSHOT"] != nil {
            // Let scheduled canvas repaints reach the capture surface.
            try await Task.sleep(nanoseconds: 500_000_000)
            try await snapshot(web, "ARRAYCRAFT_APPEARANCE_SCREENSHOT")
        }
        exit(WorkbenchAppearance.defaults.synchronize() ? 0 : 1)
    }
    try await run("""
        get('appearanceClose').click();
        get('appearanceOpen').click();
        if (!get('appearanceDialog').open) throw Error('Toolbar');
        choice('theme', 'light').click();
        choice('language', 'zh').click();
        check('light', 'zh');
        if (!document.querySelector('[data-command="new"]').textContent.includes('新建')) throw Error('Chinese command');
    """)
    guard NSApp.appearance?.name == .aqua, menu()?.title == "外观与语言…" else {
        throw HostError("Light appearance or Chinese menu failed")
    }
    try await run("""
        choice('theme', 'system').click();
        await wait(() => document.documentElement.dataset.theme === (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'));
        check('system', 'zh');
        get('appearanceClose').click();
    """)
    guard WorkbenchAppearance.current == WorkbenchAppearance(), NSApp.appearance == nil,
          NSApp.mainMenu?.item(withTitle: "文件") != nil, web.window?.isDocumentEdited == false else {
        throw HostError("System appearance failed")
    }
    print("Desktop · native menu, themes, languages and relaunch passed")
}

@MainActor
func verifyWorkbench(_ web: WKWebView) {
    let update = NSApp.mainMenu?.items.first?.submenu?.item(at: 1)
    precondition(update?.title == tr("检查更新…", "Check for Updates…") && update?.target is Desktop)
    precondition(update?.action == NSSelectorFromString("checkUpdates"))
    Task { @MainActor in
        do {
            try await verifyAppearance(web)
            try await Task.detached { try verifySolver() }.value
            let helper = """
                const get = id => document.getElementById(id);
                const pause = ms => new Promise(ok => setTimeout(ok, ms));
                const until = async (test, name) => {
                    for (let i=0; i<250; ++i) {
                        if (test()) return;
                        await pause(30);
                    }
                    throw Error(name + ': ' + get('status').textContent + ' / ' + document.body.dataset.state);
                };
                const drawn = id => {
                    const c = get(id);
                    if (c.hidden || c.width < 50 || c.height < 50) return false;
                    const context = c.getContext('2d');
                    if (!context) return c.toDataURL().length > 5000;
                    const data = context.getImageData(0,0,c.width,c.height).data;
                    const colors = new Set();
                    for (let i = 0; i < data.length; i+=48) {
                        if (data[i+3] > 0) colors.add((data[i]<<16)|(data[i+1]<<8)|data[i+2]);
                        if (colors.size>12) return true;
                    }
                    return false;
                };
                const ready = () => document.body.dataset.state==='ready';
            """
            let initial = helper + """
                await until(() => ready() && get("channels").rows.length === 6, "startup");
                if (!get('width').textContent.includes('71.6') || parseFloat(get('peak').textContent)!==0)
                    throw Error('unexpected default beam');
                await until(() => drawn('plan') && drawn('polar'), "plane and polar plots");
                await pause(120);
                return get('width').textContent;
            """
            let reading = try await web.callAsyncJavaScript(initial, arguments: [:], in: nil, contentWorld: .page)
            print("Desktop · six microphones · width", reading ?? "-")
            try await snapshot(web, "ARRAYCRAFT_SCREENSHOT")
            let wav = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
            try recordingWAV().write(to: wav)
            workbenchRecording = wav
            let calibrate = helper + """
                get('record').click();
                get('choose').click();
                await until(() => !get('calibrate').disabled, 'select calibration recording');
                get('calibrate').click();
                if (!get('calPreview').disabled) throw Error('requires measured direction');
                get('calAz').value='0';
                get('calEl').value='90';
                get('calEl').dispatchEvent(new Event('input', {bubbles:true}));
                get('calPreview').click();
                await until(() => !get('calReview').hidden || !get('calError').hidden, 'calibration preview');
                if (!get('calError').hidden) throw Error(get('calReason').textContent);
                if (get('calRows').rows.length!==6 || !get('calApply').disabled)
                    throw Error('invalid calibration review');
                if (!get('calRows').rows[0].textContent.includes('参考'))
                    throw Error('wrong reference');
                get('calConfirmed').click();
                await pause(120);
            """
            _ = try await web.callAsyncJavaScript(calibrate, arguments: [:], in: nil, contentWorld: .page)
            try await snapshot(web, "ARRAYCRAFT_CALIBRATION_SCREENSHOT")
            let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
            let trial = root.appendingPathComponent("Verify-37.wav")
            let verification = root.appendingPathComponent("Verification.json")
            try recordingWAV(horizontal: true).write(to: trial)
            workbenchVerification = [wav]
            let duplicate = helper + """
                get('calVerify').click();
                get('verifyChoose').click();
                await until(() => !get('verifyError').hidden, 'reject reused calibration');
                if (!get('verifyError').textContent.includes('重复')) throw Error('wrong rejection');
            """
            _ = try await web.callAsyncJavaScript(duplicate, arguments: [:], in: nil, contentWorld: .page)
            workbenchVerification = [trial]
            workbenchVerificationOutput = verification
            let check = helper + """
                get('verifyChoose').click();
                await until(() => get('verifyRows').rows.length===1, 'select independent WAV');
                const angle = get('verifyRows').querySelector('input');
                angle.value='37';
                angle.dispatchEvent(new Event('input'));
                get('verifyLimit').value='5';
                get('verifySource').value='synthetic';
                if (!get('verifyRun').disabled) throw Error('unchecked channels');
                get('verifyConfirmed').click();
                get('verifyRun').click();
                await until(() => !get('verifySummary').hidden || !get('verifyError').hidden, 'verify');
                if (!get('verifyError').hidden) throw Error(get('verifyError').textContent);
                if (!get('verifyRows').textContent.includes('37°')) throw Error('unexpected bearing');
                get('verifySave').click();
                await until(() => get('verifyStatus').textContent.includes('已导出'), 'export verification');
                await pause(120);
            """
            _ = try await web.callAsyncJavaScript(check, arguments: [:], in: nil, contentWorld: .page)
            try await snapshot(web, "ARRAYCRAFT_VERIFICATION_SCREENSHOT")
            let report = try JSONSerialization.jsonObject(with: Data(contentsOf: verification)) as? [String: Any]
            guard report?["format"] as? String == "arraycraft.verification/1",
                  report?["source"] as? String == "synthetic",
                  (report?["pcb_check"] as? [String:Any])?["status"] as? String == "unmapped",
                  report?["status"] as? String == "pass" else { throw HostError("复验导出内容不符") }
            try Data("altered".utf8).write(to: trial)
            workbenchVerificationOutput = root.appendingPathComponent("Stale.json")
            let modified = helper + """
                get('verifySave').click();
                await until(() => !get('verifyError').hidden, 'reject stale WAV');
                if (!get('verifyError').textContent.includes('已更改') || !get('verifySummary').hidden)
                    throw Error('stale verification');
                get('verifyDialog').querySelector('.close').click();
                if (!get('calConfirmed').checked || get('calApply').disabled) throw Error('lost preview');
                return 'Desktop · calibration verification, report and recording identity passed';
            """
            print(try await web.callAsyncJavaScript(modified, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            try FileManager.default.removeItem(at: root)
            workbenchVerification = nil
            workbenchVerificationOutput = nil
            let calibrated = helper + """
                get('calApply').click();
                await until(() => ready() && !get('audioDialog').open, 'apply calibration');
                if (get('elevation_deg').value!=='0' || get('changed').hidden)
                    throw Error('calibration changed steering or failed to mark project dirty');
                window.arraycraftCommand('undo');
                await until(() => ready() && get('changed').hidden, 'undo calibration');
                return 'Desktop · calibration preview, confirmation and undo passed';
            """
            print(try await web.callAsyncJavaScript(calibrated, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            let antennaRoot = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try FileManager.default.createDirectory(at: antennaRoot, withIntermediateDirectories: false)
            let port = antennaRoot.appendingPathComponent("Patch.json")
            let destination = antennaRoot.appendingPathComponent("Antenna.json")
            let field = """
                  {"kind":"radiation","phase_center_mm":[0,0,0],"fields":[
                   {"hz":8000000000,"azimuth_deg":225,"elevation_deg":90,"e_theta_v_m":[1,0],"e_phi_v_m":[0,0.5]},
                   {"hz":8000000000,"azimuth_deg":0,"elevation_deg":0,"e_theta_v_m":[0,0],"e_phi_v_m":[0,0.1]}]}
                """
            try Data(field.utf8).write(to: port)
            workbenchAntenna = port
            workbenchAntennaOutput = destination
            let antenna = helper + """
                get('antenna').click();
                get('antennaChoose').click();
                await until(() => !get('antennaReview').hidden || !get('antennaError').hidden, 'antenna');
                if (!get('antennaError').hidden) throw Error(get('antennaError').textContent);
                if (get('antennaDirection').textContent.includes('225°') ||
                    !get('antennaDirection').textContent.includes('极点无方位'))
                    throw Error('misleading polar azimuth');
                const initial = get('antennaCo').textContent;
                get('antennaPol').value='phi';
                get('antennaPol').dispatchEvent(new Event('change'));
                if (!get('antennaSave').disabled) throw Error('stale polarization');
                await until(() => !get('antennaReview').hidden, 'polarization');
                if (get('antennaCross').textContent!==initial) throw Error('polarization mismatch');
                await until(() => drawn('antennaPlot'), 'antenna samples');
                get('antennaSave').click();
                await until(() => get('antennaStatus').textContent.includes('已导出'), 'antenna export');
                await pause(120);
            """
            _ = try await web.callAsyncJavaScript(antenna, arguments: [:], in: nil, contentWorld: .page)
            try await snapshot(web, "ARRAYCRAFT_ANTENNA_SCREENSHOT")
            let rf = try JSONSerialization.jsonObject(with: Data(contentsOf: destination)) as? [String: Any]
            guard rf?["co_polarization"] as? String == "phi" else { throw HostError("天线报告极化不符") }
            try Data("changed".utf8).write(to: port)
            let changed = helper + """
                get('antennaSave').click();
                await until(() => !get('antennaError').hidden, 'stale antenna');
                if (!get('antennaError').textContent.includes('已更改')) throw Error('accepted altered file');
                get('antennaDialog').querySelector('.close').click();
                if (!get('changed').hidden) throw Error('antenna changed audio project');
                return 'Desktop · antenna import, polarization, report and file identity passed';
            """
            print(try await web.callAsyncJavaScript(changed, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            workbenchAntenna = nil
            workbenchAntennaOutput = nil
            try FileManager.default.removeItem(at: antennaRoot)
            let stamp = try RecordingStamp(wav)
            try Data("altered".utf8).write(to: wav)
            do {
                try stamp.verify(wav)
                throw HostError("未拒绝被替换的校准录音")
            } catch let error as HostError where error.localizedDescription.contains("录音已更改") {}
            try recordingWAV(horizontal: true).write(to: wav)
            let adaptive = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".wav")
            workbenchBeam = adaptive
            let spatial = helper + """
                get('record').click();
                get('choose').click();
                await until(() => !get('spatial').disabled, 'select spatial recording');
                get('spatial').click();
                get('sourceCount').value = '1';
                get('sourceCount').dispatchEvent(new Event('input'));
                for (const method of ['spatialMvdr', 'spatialMusic']) {
                    get(method).click();
                    if (!get('spatialReview').hidden) throw Error('stale spectrum');
                    get('spatialRun').click();
                    await until(() => !get('spatialReview').hidden || !get('spatialError').hidden, method);
                    if (!get('spatialError').hidden) throw Error(get('spatialError').textContent);
                    await until(() => drawn('spatialPlot'), 'spectrum plot');
                    get('spatialTargets').querySelectorAll('input')[1].click();
                    if (get('spatialApply').disabled) throw Error('peak selection failed');
                }
                await pause(120);
            """
            _ = try await web.callAsyncJavaScript(spatial, arguments: [:], in: nil, contentWorld: .page)
            try await snapshot(web, "ARRAYCRAFT_SPATIAL_SCREENSHOT")
            let export = helper + """
                get('spatialBeam').click();
                await until(() => get('spatialStatus').textContent.includes('已导出')
                    || !get('spatialError').hidden, 'MVDR beam export');
                if (!get('spatialError').hidden) throw Error(get('spatialError').textContent);
                if (!get('changed').hidden) throw Error('beam export changed steering');
                get('spatialApply').click();
                await until(() => ready() && !get('audioDialog').open, 'apply peak');
                if (Math.abs(Number(get('azimuth_deg').value) - 37) > 2) throw Error('wrong direction');
                window.arraycraftCommand('undo');
                await until(() => ready() && get('changed').hidden, 'undo peak');
                return 'Desktop · MVDR, MUSIC, adaptive WAV export and undo passed';
            """
            print(try await web.callAsyncJavaScript(export, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            let audio = try Data(contentsOf: adaptive)
            guard audio.count == 44 + 8192 * 2, audio[22] == 1, audio[34] == 16 else {
                throw HostError("MVDR 输出格式错误")
            }
            try FileManager.default.removeItem(at: adaptive)
            workbenchBeam = nil
            workbenchRecording = nil
            try FileManager.default.removeItem(at: wav)
            let plots = helper + """
                get('sphereTab').click();
                get('sweepTab').click();
                await until(() => drawn('surface') && drawn('sweep'), "sphere and sweep plots");
                await pause(120);
            """
            _ = try await web.callAsyncJavaScript(plots, arguments: [:], in: nil, contentWorld: .page)
            try await snapshot(web, "ARRAYCRAFT_SPHERE_SCREENSHOT")
            let steering = helper + """
                get('planTab').click();
                get('channelTab').click();
                const az = get('azimuth_deg');
                az.value = '45';
                az.dispatchEvent(new Event('input', {bubbles:true}));
                az.dispatchEvent(new Event('change', {bubbles:true}));
                await until(() => ready() && parseFloat(get('peak').textContent)===45, "steering");
                window.arraycraftCommand('undo');
                await until(() => ready() && parseFloat(get('peak').textContent)===0, "undo");
                document.querySelector('#geometry [data-shape="line"]').click();
                await until(() => ready() && !get('spacing').hidden, "geometry");
                return 'Desktop · geometry, steering, undo and four plots passed';
            """
            print(try await web.callAsyncJavaScript(steering, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            let pcb = helper + """
                // Stub just the two interactive file pickers. Both solves run in the signed helper.
                const send = window.call;
                const profile = {
                    format:'craft.microphone/1', part_id:'TEST', mpn:'UI-TEST', source:'synthetic fixture',
                    basis:'estimated', library_revision:1, library_sha256:'1'.repeat(64),
                    model_sha256:'2'.repeat(64), port_mm:[0,0,0.5], axis:[0,0,1], pattern:'omni', response:[]
                };
                const board = {
                    format:'pcbcraft.array-placements/1', board_sha256:'3'.repeat(64), revision:8,
                    thickness_nm:1600000, library_sha256:profile.library_sha256, library_revision:1,
                    part_id:profile.part_id, mpn:profile.mpn, dnp:[],
                    placements: [4,2,6,3,1,5].map(n => ({
                        reference:'MIC'+n, model_key:'4'.repeat(64), side:n>4?'bottom':'top', rotation_deg:0,
                        origin_nm:[Math.round(25e6*Math.cos((n-1)*Math.PI/3)),Math.round(25e6*Math.sin((n-1)*Math.PI/3))]
                    }))
                };
                window.call = (action,...rest) => {
                    if (action==='model') return {text:JSON.stringify(profile),name:'mic.json'};
                    if (action==='pcb-file') return {text:JSON.stringify(board),name:'ring-06.json'};
                    return send(action,...rest);
                };
                if (!get('pcbImport').disabled) throw Error('missing model allowed');
                get('model').click();
                get('import').click();
                await until(() => ready() && !get('pcbImport').disabled, 'model');
                get('pcbImport').click();
                get('pcbChoose').click();
                await until(() => get('pcbRows').rows.length===6,'PCB review');
                if (!get('pcbApply').disabled) throw Error('implicit WAV order');
                get('pcbConfirmed').click();
                get('pcbRows').rows[0].querySelectorAll('button')[1].click();
                if (!get('pcbApply').disabled || get('pcbConfirmed').checked) throw Error('confirmation not reset');
                get('pcbConfirmed').click();
                await pause(100);
            """
            _ = try await web.callAsyncJavaScript(pcb, arguments: [:], in: nil, contentWorld: .page)
            try await snapshot(web, "ARRAYCRAFT_PCB_SCREENSHOT")
            let apply = helper + """
                get('pcbApply').click();
                await until(() => ready() && !get('pcbDialog').open, 'PCB import');
                if (!get('channels').rows[0].textContent.includes('MIC2') ||
                    !get('pcbSource').textContent.includes('PCB #8')) throw Error('unexpected PCB order');
                return JSON.stringify([project.pcb.board,project.microphone]);
            """
            let records = try await web.callAsyncJavaScript(apply, arguments: [:], in: nil, contentWorld: .page) as! String
            try await verifyPCBFiles(web, helper, calibrate, records)
            let undo = helper + """
                window.arraycraftCommand('undo');
                await until(() => ready() && get('pcbSource').hidden, 'PCB undo');
                return 'Desktop · PCB preview, WAV mapping, apply and undo passed';
            """
            print(try await web.callAsyncJavaScript(undo, arguments: [:], in: nil, contentWorld: .page) ?? "-")
            exit(0)
        } catch {
            fputs("ArrayCraft smoke test: \(error)\n", stderr)
            exit(1)
        }
    }
}

@MainActor
private func verifyPCBFiles(_ web: WKWebView, _ helper: String, _ calibrate: String, _ records: String) async throws {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
    defer {
        workbenchInputs.removeAll()
        workbenchVerification = nil
        workbenchVerificationOutput = nil
        workbenchRecording = nil
        try? FileManager.default.removeItem(at: root)
    }
    let order = [2, 4, 6, 3, 1, 5]
    let inputs = try JSONSerialization.jsonObject(with: Data(records.utf8)) as! [[String:Any]]
    let placement = root.appendingPathComponent("Board.json")
    let model = root.appendingPathComponent("Profile.json")
    let capture = root.appendingPathComponent("Capture.json")
    try JSONSerialization.data(withJSONObject: inputs[0]).write(to: placement)
    try JSONSerialization.data(withJSONObject: inputs[1]).write(to: model)
    func wiring(_ ids: [Int]) throws {
        let data: [String:Any] = ["format":"arraycraft.capture/1","sample_rate_hz":48000,
                                  "board_sha256":String(repeating: "3", count:64),
                                  "channels":ids.map { "MIC\($0)" }]
        try JSONSerialization.data(withJSONObject: data).write(to: capture)
    }
    try wiring([1,2,3,4,5,6])
    workbenchInputs = [.placement:placement, .microphone:model, .capture:capture]
    let cal = root.appendingPathComponent("Calibration.wav")
    let trial = root.appendingPathComponent("Holdout.wav")
    try recordingWAV(order:order).write(to: cal)
    try recordingWAV(horizontal:true, order:order).write(to: trial)
    workbenchRecording = cal
    workbenchVerification = [trial]
    let output = root.appendingPathComponent("Verified.json")
    workbenchVerificationOutput = output
    _ = try await web.callAsyncJavaScript(calibrate, arguments: [:], in: nil, contentWorld: .page)
    let tools = helper + """
        const pick = async role => {
            const el = get('verifyInputs').querySelector('[data-role="'+role+'"]');
            el.click();
            await until(()=>!el.disabled && !!el.title,'select '+role);
            if (get('verifyConfirmed').checked || !get('verifySave').disabled) throw Error('old evidence');
        };
        const run = async () => {
            get('verifyConfirmed').click();
            get('verifyRun').click();
            await until(()=>!get('verifySummary').hidden || !get('verifyError').hidden,'verify inputs');
        };
    """
    let swapped = tools + """
        get('calVerify').click();
        if (!get('verifyCheck').checked) throw Error('PCB check not enabled');
        get('verifyChoose').click();
        await until(()=>get('verifyRows').rows.length===1,'load trial');
        const bearing = get('verifyRows').querySelector('input');
        bearing.value='37'; bearing.dispatchEvent(new Event('input'));
        get('verifySource').value='synthetic';
        get('verifyLimit').value='5';
        await pick('placement'); await pick('microphone');
        get('verifyConfirmed').click();
        if (!get('verifyRun').disabled) throw Error('partial evidence accepted');
        await pick('capture'); await run();
        if (!get('verifyError').textContent.includes('第 1 声道') || !get('verifySave').disabled)
            throw Error('expected channel conflict, got '+get('verifyError').textContent);
    """
    _ = try await web.callAsyncJavaScript(swapped, arguments: [:], in: nil, contentWorld: .page)
    try wiring(order)
    let match = tools + """
        await pick('capture'); await run();
        if (!get('verifyEvidence').textContent.includes('r8') || get('verifyScope').hidden)
            throw Error('missing evidence '+get('verifyError').textContent);
        get('verifySave').click();
        await until(()=>get('verifyStatus').textContent.includes('已导出'),'save checked report');
    """
    _ = try await web.callAsyncJavaScript(match, arguments: [:], in: nil, contentWorld: .page)
    try await snapshot(web, "ARRAYCRAFT_PCB_VERIFICATION_SCREENSHOT")
    let report = try JSONSerialization.jsonObject(with: Data(contentsOf: output)) as! [String:Any]
    guard (report["pcb_check"] as? [String:Any])?["status"] as? String == "matched",
          report["hardware_validation"] as? String == "unverified",
          report["status"] as? String == "pass" else { throw HostError("PCB check report mismatch") }
    let stale = root.appendingPathComponent("Stale.json")
    workbenchVerificationOutput = stale
    try wiring([1,2,3,4,5,6])
    let expired = tools + """
        get('verifySave').click();
        await until(()=>!get('verifyError').hidden, 'reject changed capture');
        if (!get('verifyError').textContent.includes('采集配置已更改') || !get('verifySummary').hidden ||
            !get('verifySave').disabled) throw Error('stale evidence');
        get('verifyCheck').click();
        if (!get('verifyInputs').hidden || get('verifyConfirmed').checked) throw Error('unchecked state');
        await run();
        if (!get('verifyEvidence').textContent.includes('未核对') || get('verifySummary').hidden)
            throw Error('unchecked comparison failed');
        for(const id of ['verifyDialog','calDialog','audioDialog']) get(id).querySelector('.close').click();
        return 'Desktop · PCB file selection, conflict, export, expiry and unchecked comparison passed';
    """
    print(try await web.callAsyncJavaScript(expired, arguments: [:], in: nil, contentWorld: .page) ?? "-")
    guard !FileManager.default.fileExists(atPath: stale.path) else { throw HostError("Stale report exported") }
}

@MainActor
private func snapshot(_ web: WKWebView, _ variable: String) async throws {
    guard let path = ProcessInfo.processInfo.environment[variable] else { return }
    let config = WKSnapshotConfiguration()
    config.snapshotWidth = 1440
    let shot = try await web.takeSnapshot(configuration: config)
    guard let tiff = shot.tiffRepresentation,
          let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) else { exit(2) }
    try png.write(to: URL(fileURLWithPath: path))
}

private func verifySolver() throws {
    let cli = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/arraycraft")
    func run(_ action: String, _ text: String) throws -> String {
        try Solver(executable: cli, action: action, text: text, audio: nil, output: nil)
            .run(stop: DispatchSemaphore(value: 0))
    }
    let input = try run("example", "")
    let json = try run("analyze", input)
    let header = try run("header", input)
    guard let report = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any],
          let delays = report["delays_us"] as? [Double], delays.count == 6,
          abs(delays[0] - 145.7725947521866) < 1e-6, delays[3] == 0,
          header.contains("#define ARRAYCRAFT_CHANNELS 6") else {
        throw HostError("宿主收到了错误的分析结果。")
    }
    do {
        _ = try run("analyze", "{}")
        throw HostError("未拒绝无效工程。")
    } catch let error as HostError where error.localizedDescription.contains("JSON") {}
    // Neither the original recording nor a previous export may be truncated.
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: dir) }
    let audio = dir.appendingPathComponent("test.wav")
    let export = dir.appendingPathComponent("existing.wav")
    let marker = Data("recording".utf8)
    try marker.write(to: audio)
    try marker.write(to: export)
    let calibrationStamp = try RecordingStamp(audio)
    // A file with a different role must fail before running the solver. An
    // in-place edit cannot pass just by restoring its size and timestamp.
    let captureFile = dir.appendingPathComponent("capture.json")
    let timestamp = Date(timeIntervalSince1970: 1_700_000_001)
    func writeCapture(_ rate: Int) throws {
        let text = #"{"format":"arraycraft.capture/1","sample_rate_hz":\#(rate)}"#
        try Data(text.utf8).write(to: captureFile)
        try FileManager.default.setAttributes([.modificationDate: timestamp], ofItemAtPath: captureFile.path)
    }
    try writeCapture(48000)
    do {
        _ = try VerificationFile(id: 1, role: .microphone, url: captureFile)
        throw HostError("Wrong PCB input type accepted")
    } catch let error as HostError where error.localizedDescription.contains("craft.microphone/1") {}
    let selected = try VerificationFile(id: 2, role: .capture, url: captureFile)
    let before = try RecordingStamp(captureFile)
    try writeCapture(44100)
    guard try RecordingStamp(captureFile) == before else { throw HostError("Unexpected fixture stamp") }
    do {
        _ = try selected.stage(in: dir)
        throw HostError("Changed input with preserved timestamp accepted")
    } catch let error as HostError where error.localizedDescription.contains("采集配置已更改") {}
    for files in [[], Array(repeating: export, count: 33)] {
        do {
            _ = try VerificationBatch(id: 1, urls: files, calibration: calibrationStamp)
            throw HostError("未拒绝无效复验录音数量。")
        } catch let error as HostError where error.localizedDescription.contains("1 至 32") {}
    }
    for action in ["beamform", "mvdr-beam"] {
        for output in [audio, export] {
            do {
                let request = SpatialRequest(id: 1, loading: 0.01, method: nil, sources: nil)
                let solver = Solver(executable: cli, action: action, text: input, audio: audio,
                                    output: output, spatial: request)
                _ = try solver.run(stop: DispatchSemaphore(value: 0))
                throw HostError("未保护原有文件。")
            } catch let error as HostError where error.localizedDescription.contains("新的文件名") {}
            guard try Data(contentsOf: output) == marker else { throw HostError("原有文件被更改。") }
        }
    }
    // Check the native bridge with a vertical pair and no horizontal baseline.
    let vertical = """
    {"format":"arraycraft/1","name":"vertical","speed_m_s":343,"frequency_hz":4000,
     "sample_rate_hz":48000,"azimuth_deg":0,"elevation_deg":90,
     "elements":[{"id":"M1","position_mm":[0,0,0]},{"id":"M2","position_mm":[0,0,10]}]}
    """
    func inspect(_ action: String, _ output: URL? = nil) throws -> [String: Any] {
        let solver = Solver(executable: cli, action: action, text: vertical, audio: audio, output: output)
        let text = try solver.run(stop: DispatchSemaphore(value: 0))
        return try JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any] ?? [:]
    }
    do {
        _ = try inspect("inspect-audio")
        throw HostError("未拒绝损坏的录音。")
    } catch let error as HostError where error.localizedDescription.contains("WAV") {}
    var wav = Data("RIFF".utf8)
    func append<T: FixedWidthInteger>(_ value: T) {
        withUnsafeBytes(of: value.littleEndian) { wav.append(contentsOf: $0) }
    }
    append(UInt32(36 + 4096))
    wav.append(Data("WAVEfmt ".utf8))
    append(UInt32(16)); append(UInt16(1)); append(UInt16(2))
    append(UInt32(48000)); append(UInt32(192000)); append(UInt16(4)); append(UInt16(16))
    wav.append(Data("data".utf8))
    append(UInt32(4096))
    for i in 0..<1024 {
        for shift in [0.0, 0.010 / 343.0] {
            append(Int16(sin(2 * Double.pi * 1000 * (Double(i) / 48000 + shift)) * 12000))
        }
    }
    try wav.write(to: audio)
    let preview = try inspect("inspect-audio")
    let mono = dir.appendingPathComponent("mono.wav")
    let result = try inspect("beamform", mono)
    guard preview["location_error"] is String, preview["azimuth_deg"] == nil,
          let beam = result["beam"] as? [String: Any], beam["elevation_deg"] as? Double == 90,
          try Data(contentsOf: mono).count == 44 + 2048 else {
        throw HostError("竖直阵列的录音验证或指定目标波束导出失败。")
    }
    let stop = DispatchSemaphore(value: 0)
    stop.signal()
    do {
        _ = try Solver(executable: cli, action: "analyze", text: input, audio: nil, output: nil).run(stop: stop)
        throw HostError("未取消计算。")
    } catch is CancellationError {}
    print("Host · example, analysis, header, validation, cancellation and audio protection passed")
}

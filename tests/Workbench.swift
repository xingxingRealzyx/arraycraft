// Compiled into a temporary app by tests/macos.sh.
import AppKit
import WebKit

@MainActor
func verifyWorkbench(_ web: WKWebView) {
    Task { @MainActor in
        do {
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
            exit(0)
        } catch {
            fputs("ArrayCraft smoke test: \(error)\n", stderr)
            exit(1)
        }
    }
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
    for output in [audio, export] {
        do {
            let solver = Solver(executable: cli, action: "beamform", text: input, audio: audio, output: output)
            _ = try solver.run(stop: DispatchSemaphore(value: 0))
            throw HostError("未保护原有文件。")
        } catch let error as HostError where error.localizedDescription.contains("新的文件名") {}
        guard try Data(contentsOf: output) == marker else { throw HostError("原有文件被更改。") }
    }
    let stop = DispatchSemaphore(value: 0)
    stop.signal()
    do {
        _ = try Solver(executable: cli, action: "analyze", text: input, audio: nil, output: nil).run(stop: stop)
        throw HostError("未取消计算。")
    } catch is CancellationError {}
    print("Host · example, analysis, header, validation, cancellation and audio protection passed")
}

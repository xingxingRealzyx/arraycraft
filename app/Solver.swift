import Foundation

// The renderer holds an opaque request ID. The host owns the URL and refuses
// to reuse it if the inspected WAV was edited or replaced in the meantime.
struct RecordingStamp: Equatable {
    let file, device, size: UInt64
    let modified: Date

    init(_ url: URL) throws {
        let info = try FileManager.default.attributesOfItem(atPath: url.resolvingSymlinksInPath().path)
        guard let file = info[.systemFileNumber] as? NSNumber, let device = info[.systemNumber] as? NSNumber,
              let size = info[.size] as? NSNumber, let date = info[.modificationDate] as? Date else {
            throw HostError("无法确认 WAV 文件身份，请重新选择录音。")
        }
        self.file = file.uint64Value
        self.device = device.uint64Value
        self.size = size.uint64Value
        modified = date
    }

    func verify(_ url: URL) throws {
        guard (try? RecordingStamp(url)) == self else {
            throw HostError("录音已更改或无法读取，请重新选择 WAV。")
        }
    }
}

struct CalibrationRequest: Decodable {
    let id: Int
    let azimuth_deg, elevation_deg: Double
}

struct SpatialRequest: Decodable {
    let id: Int
    let loading: Double
    let method: String?
    let sources: Int?
}

struct HostError: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

func readText(_ url: URL, limit: Int = 4 << 20) throws -> String {
    guard (try url.resourceValues(forKeys: [.isRegularFileKey])).isRegularFile == true else {
        throw HostError("请打开普通文件。")
    }
    let file = try FileHandle(forReadingFrom: url)
    defer { try? file.close() }
    let data = try file.read(upToCount: limit + 1) ?? Data()
    guard data.count <= limit else { throw HostError("文件超出大小限制。") }
    guard let s = String(data: data, encoding: .utf8) else { throw HostError("需要 UTF-8 文件。") }
    return s
}

struct Solver {
    let executable: URL
    let action: String
    let text: String
    let audio: URL?
    let output: URL?
    var calibration: CalibrationRequest? = nil
    var spatial: SpatialRequest? = nil
    var recordingStamp: RecordingStamp? = nil

    func run(stop: DispatchSemaphore) throws -> String {
        guard text.utf8.count <= 4 << 20 else { throw HostError("输入超出 4 MiB。") }
        let files = FileManager.default
        let temp = files.temporaryDirectory.appendingPathComponent("arraycraft-\(UUID())")
        try files.createDirectory(at: temp, withIntermediateDirectories: false,
                                  attributes: [.posixPermissions: 0o700])
        defer { try? files.removeItem(at: temp) }

        let process = Process()
        process.executableURL = executable
        process.currentDirectoryURL = temp
        let wave = temp.appendingPathComponent("beam.wav")
        switch action {
        case "example":
            process.arguments = [action]
        case "analyze", "header", "geometry", "profile", "pcb":
            process.arguments = [action, "-"]
        case "locate", "inspect-audio", "beamform", "calibrate", "spectrum", "mvdr-beam":
            guard let audio, try audio.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true
                else { throw HostError("请重新选择 WAV 录音。") }
            if action == "spectrum" || action == "mvdr-beam" {
                guard let request = spatial, (0.0001...1).contains(request.loading) else {
                    throw HostError("对角加载须为 0.01% 至 100%。")
                }
                if action == "spectrum" {
                    guard let method = request.method, ["music", "mvdr"].contains(method),
                          let sources = request.sources, (1...8).contains(sources) else {
                        throw HostError("请检查算法和声源数。")
                    }
                    process.arguments = [action, "-", audio.path, method, String(sources),
                                         String(method == "music" ? 0.01 : request.loading)]
                } else {
                    guard let output, !files.fileExists(atPath: output.path) else {
                        throw HostError("请为合成音频选择新的文件名。")
                    }
                    process.arguments = [action, "-", audio.path, wave.path, String(request.loading)]
                }
            } else if action == "calibrate" {
                guard let c = calibration, (-360...360).contains(c.azimuth_deg),
                      (-90...90).contains(c.elevation_deg) else {
                    throw HostError("请填写有效的已知声源方位角和俯仰角。")
                }
                process.arguments = [action, "-", audio.path, String(c.azimuth_deg), String(c.elevation_deg)]
            } else if action == "beamform" {
                guard let output, !files.fileExists(atPath: output.path) else {
                    throw HostError("请为合成音频选择新的文件名。")
                }
                process.arguments = [action, "-", audio.path, wave.path]
            } else {
                process.arguments = [action, "-", audio.path]
            }
        default:
            throw HostError("未知计算操作。")
        }

        // Separate file descriptors prevent pipe-capacity deadlocks on large reports.
        let input = temp.appendingPathComponent("stdin")
        let out = temp.appendingPathComponent("stdout")
        let err = temp.appendingPathComponent("stderr")
        try Data(text.utf8).write(to: input)
        try Data().write(to: out)
        try Data().write(to: err)
        process.standardInput = try FileHandle(forReadingFrom: input)
        process.standardOutput = try FileHandle(forWritingTo: out)
        process.standardError = try FileHandle(forWritingTo: err)
        let finished = DispatchSemaphore(value: 0)
        process.terminationHandler = { _ in finished.signal() }
        if stop.wait(timeout: .now()) == .success { throw CancellationError() }
        try process.run()
        let deadline = DispatchTime.now() + .seconds(audio == nil ? 30 : 300)
        while finished.wait(timeout: .now() + .milliseconds(50)) == .timedOut {
            let cancel = stop.wait(timeout: .now()) == .success
            if cancel || DispatchTime.now() >= deadline {
                if process.isRunning { process.terminate() }
                if finished.wait(timeout: .now() + 1) == .timedOut {
                    if process.isRunning && process.processIdentifier > 0 {
                        kill(process.processIdentifier, SIGKILL)
                    }
                    finished.wait()
                }
                if cancel { throw CancellationError() }
                throw HostError("计算超时，请减小阵列规模或使用较短的录音。")
            }
        }
        guard process.terminationStatus == 0 else {
            struct Failure: Decodable { let error: String }
            let log = try readText(err, limit: 512 << 10)
            var reason = (try? JSONDecoder().decode(Failure.self, from: Data(log.utf8)))?.error
                ?? "求解器异常退出，请检查输入。"
            for url in [audio, output, wave].compactMap({ $0 }) {
                reason = reason.replacingOccurrences(of: url.path, with: url.lastPathComponent)
            }
            throw HostError(reason)
        }
        let report = try readText(out, limit: 8 << 20)
        guard !report.isEmpty else { throw HostError("求解器未返回结果。") }
        if let recordingStamp, let audio { try recordingStamp.verify(audio) }
        if (action == "beamform" || action == "mvdr-beam"), let output {
            // The CLI writes only to a private directory. Never replace an existing WAV.
            try files.copyItem(at: wave, to: output)
        }
        return report
    }
}

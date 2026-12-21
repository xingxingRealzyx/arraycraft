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
            throw HostError(tr("无法确认文件身份，请重新选择文件。", "Could not verify the file identity. Select the file again."))
        }
        self.file = file.uint64Value
        self.device = device.uint64Value
        self.size = size.uint64Value
        modified = date
    }

    func verify(_ url: URL) throws {
        guard (try? RecordingStamp(url)) == self else {
            throw HostError(tr("录音已更改或无法读取，请重新选择 WAV。", "The recording has changed or cannot be read. Select the WAV file again."))
        }
    }

    func verifyAntenna(_ url: URL) throws {
        guard (try? RecordingStamp(url)) == self else {
            throw HostError(tr("天线文件已更改或无法读取，请重新导入。", "The antenna file has changed or cannot be read. Import it again."))
        }
    }
}

struct CalibrationRequest: Decodable {
    let id: Int
    let azimuth_deg, elevation_deg: Double
}

struct VerificationRequest: Decodable {
    let id: Int
    let batch, report: Int?
    let role: PCBInput?
    let checks: [Int]?
}

enum PCBInput: String, CaseIterable, Decodable {
    case placement, microphone, capture

    var label: String {
        switch self {
        case .placement: return tr("阵列贴装", "PCB placements")
        case .microphone: return tr("麦克风模型", "Microphone model")
        case .capture: return tr("采集配置", "Capture settings")
        }
    }

    var format: String {
        switch self {
        case .placement: return "pcbcraft.array-placements/1"
        case .microphone: return "craft.microphone/1"
        case .capture: return "arraycraft.capture/1"
        }
    }
}

// Picker-owned, bounded snapshots. The renderer only gets a name and a token.
// The solver sees the exact selected bytes, even if a path is replaced mid-run.
struct VerificationFile {
    let id: Int
    let role: PCBInput
    private let url: URL
    private let stamp: RecordingStamp
    private let bytes: Data

    init(id: Int, role: PCBInput, url: URL) throws {
        struct Header: Decodable { let format: String }
        self.id = id
        self.role = role
        self.url = url
        stamp = try RecordingStamp(url)
        bytes = try readData(url, limit: 4 << 20)
        guard (try? JSONDecoder().decode(Header.self, from: bytes))?.format == role.format else {
            throw HostError(tr("请为\(role.label)选择 \(role.format) 格式的 JSON。",
                               "Choose a \(role.format) JSON file for \(role.label)."))
        }
        try verify()
    }

    func verify() throws {
        guard (try? RecordingStamp(url)) == stamp, (try? readData(url, limit: 4 << 20)) == bytes else {
            throw HostError(tr("\(role.label)已更改或无法读取，请重新选择文件。",
                               "\(role.label) changed or could not be read. Select the file again."))
        }
    }

    func stage(in dir: URL) throws -> String {
        try verify()
        let file = dir.appendingPathComponent(role.rawValue + ".json")
        try bytes.write(to: file, options: .withoutOverwriting)
        return file.path
    }
}

// Only the native picker can supply paths. The solver additionally rejects
// duplicate decoded PCM, including a copied or re-encoded calibration WAV.
struct VerificationBatch {
    let id: Int
    let urls: [URL]
    private let stamps: [RecordingStamp]

    init(id: Int, urls: [URL], calibration: RecordingStamp) throws {
        guard (1...32).contains(urls.count) else {
            throw HostError(tr("请选择 1 至 32 个复验 WAV 文件。", "Select 1–32 WAV files for verification."))
        }
        var seen = [calibration]
        for url in urls {
            guard try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true else {
                throw HostError(tr("请选择普通 WAV 文件。", "Select a regular WAV file."))
            }
            let stamp = try RecordingStamp(url)
            guard !seen.contains(where: { $0.device == stamp.device && $0.file == stamp.file }) else {
                throw HostError(tr("\(url.lastPathComponent) 与校准或其他复验录音重复，请另选文件。", "\(url.lastPathComponent) duplicates a calibration or verification recording. Select another file."))
            }
            seen.append(stamp)
        }
        self.id = id
        self.urls = urls
        stamps = Array(seen.dropFirst())
    }

    func verify() throws {
        for (url, stamp) in zip(urls, stamps) {
            do { try stamp.verify(url) }
            catch { throw HostError(tr("\(url.lastPathComponent) 已更改或无法读取，请重选复验 WAV。", "\(url.lastPathComponent) has changed or cannot be read. Select the verification WAV files again.")) }
        }
    }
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

private func readData(_ url: URL, limit: Int) throws -> Data {
    guard (try url.resourceValues(forKeys: [.isRegularFileKey])).isRegularFile == true else {
        throw HostError(tr("请打开普通文件。", "Open a regular file."))
    }
    let file = try FileHandle(forReadingFrom: url)
    defer { try? file.close() }
    let data = try file.read(upToCount: limit + 1) ?? Data()
    guard data.count <= limit else { throw HostError(tr("文件超出大小限制。", "The file exceeds the size limit.")) }
    return data
}

func readText(_ url: URL, limit: Int = 4 << 20) throws -> String {
    let data = try readData(url, limit: limit)
    guard let s = String(data: data, encoding: .utf8) else { throw HostError(tr("需要 UTF-8 文件。", "A UTF-8 file is required.")) }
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
    var verification: VerificationBatch? = nil
    var checks: [VerificationFile]? = nil

    func run(stop: DispatchSemaphore) throws -> String {
        guard text.utf8.count <= 4 << 20 else { throw HostError(tr("输入超出 4 MiB。", "The input exceeds 4 MiB.")) }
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
        case "analyze", "header", "geometry", "profile", "pcb", "antenna":
            process.arguments = [action, "-"]
        case "verify":
            guard let audio, let verification else { throw HostError(tr("请重选校准和复验 WAV。", "Select the calibration and verification WAV files again.")) }
            try verification.verify()
            var args = [action, "-", audio.path] + verification.urls.map(\.path)
            if let checks {
                guard checks.map(\.role) == PCBInput.allCases else {
                    throw HostError(tr("请重新选择三份 PCB 核对文件。", "Select all three PCB check files again."))
                }
                args.append("--check-pcb")
                args += try checks.map { try $0.stage(in: temp) }
            }
            process.arguments = args
        case "locate", "inspect-audio", "beamform", "calibrate", "spectrum", "mvdr-beam":
            guard let audio, try audio.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true
                else { throw HostError(tr("请重新选择 WAV 录音。", "Select the WAV recording again.")) }
            if action == "spectrum" || action == "mvdr-beam" {
                guard let request = spatial, (0.0001...1).contains(request.loading) else {
                    throw HostError(tr("对角加载须为 0.01% 至 100%。", "Diagonal loading must be between 0.01% and 100%."))
                }
                if action == "spectrum" {
                    guard let method = request.method, ["music", "mvdr"].contains(method),
                          let sources = request.sources, (1...8).contains(sources) else {
                        throw HostError(tr("请检查算法和声源数。", "Check the algorithm and number of sources."))
                    }
                    process.arguments = [action, "-", audio.path, method, String(sources),
                                         String(method == "music" ? 0.01 : request.loading)]
                } else {
                    guard let output, !files.fileExists(atPath: output.path) else {
                        throw HostError(tr("请为合成音频选择新的文件名。", "Choose a new filename for the beamformed audio."))
                    }
                    process.arguments = [action, "-", audio.path, wave.path, String(request.loading)]
                }
            } else if action == "calibrate" {
                guard let c = calibration, (-360...360).contains(c.azimuth_deg),
                      (-90...90).contains(c.elevation_deg) else {
                    throw HostError(tr("请填写有效的已知声源方位角和俯仰角。", "Enter a valid source azimuth and elevation."))
                }
                process.arguments = [action, "-", audio.path, String(c.azimuth_deg), String(c.elevation_deg)]
            } else if action == "beamform" {
                guard let output, !files.fileExists(atPath: output.path) else {
                    throw HostError(tr("请为合成音频选择新的文件名。", "Choose a new filename for the beamformed audio."))
                }
                process.arguments = [action, "-", audio.path, wave.path]
            } else {
                process.arguments = [action, "-", audio.path]
            }
        default:
            throw HostError(tr("未知计算操作。", "Unknown solver action."))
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
                throw HostError(tr("计算超时，请减小阵列规模或使用较短的录音。", "The calculation timed out. Try fewer elements or a shorter recording."))
            }
        }
        guard process.terminationStatus == 0 else {
            struct Failure: Decodable { let error: String }
            let log = try readText(err, limit: 512 << 10)
            var reason = (try? JSONDecoder().decode(Failure.self, from: Data(log.utf8)))?.error
                ?? tr("求解器异常退出，请检查输入。", "The solver stopped unexpectedly. Check your input.")
            for url in [audio, output, wave].compactMap({ $0 }) + (verification?.urls ?? []) {
                reason = reason.replacingOccurrences(of: url.path, with: url.lastPathComponent)
            }
            throw HostError(reason)
        }
        // Each of up to 32,768 vector samples has several derived complex fields.
        let report = try readText(out, limit: (action == "antenna" ? 32 : 8) << 20)
        guard !report.isEmpty else { throw HostError(tr("求解器未返回结果。", "The solver returned no results.")) }
        if let recordingStamp, let audio { try recordingStamp.verify(audio) }
        try verification?.verify()
        try checks?.forEach { try $0.verify() }
        if (action == "beamform" || action == "mvdr-beam"), let output {
            // The CLI writes only to a private directory. Never replace an existing WAV.
            try files.copyItem(at: wave, to: output)
        }
        return report
    }
}

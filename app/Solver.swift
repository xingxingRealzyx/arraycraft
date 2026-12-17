import Foundation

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
        case "analyze", "header", "geometry", "profile":
            process.arguments = [action, "-"]
        case "locate", "beamform":
            guard let audio, try audio.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true
                else { throw HostError("请重新选择 WAV 录音。") }
            if action == "beamform" {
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
        if action == "beamform", let output {
            // The CLI writes only to a private directory. Never replace an existing WAV.
            try files.copyItem(at: wave, to: output)
        }
        return report
    }
}

import Foundation
import NaturalLanguage
import Translation

private enum LocalError: Int32, Error {
    case unavailable = 1, language, pack, failed
}

@available(macOS 26, *)
private func translate(_ rows: [String], _ target: String) async throws -> [String] {
    guard let lang = NLLanguageRecognizer.dominantLanguage(for: rows.joined(separator: "\n"))
        else { throw LocalError.language }
    let source = Locale.Language(identifier: lang.rawValue)
    let destination = Locale.Language(identifier: target)
    if source == destination { return rows }
    let status = await LanguageAvailability().status(from: source, to: destination)
    guard status == .installed else { throw status == .supported ? LocalError.pack : LocalError.language }
    try Task.checkCancellation()
    let session = TranslationSession(installedSource: source, target: destination)
    return try await withTaskCancellationHandler {
        let responses = try await session.translations(from: rows.map { TranslationSession.Request(sourceText: $0) })
        return responses.map { $0.targetText }
    } onCancel: { session.cancel() }
}

private final class Handle {
    let task: Task<Void, Never>
    init(_ task: Task<Void, Never>) { self.task = task }
}

@_cdecl("schim_translate")
public func start(_ input: UnsafePointer<CChar>, _ target: UnsafePointer<CChar>,
                  _ token: UInt, _ callback: @escaping @convention(c) (UInt, Int32, UnsafePointer<CChar>?) -> Void) -> UnsafeMutableRawPointer? {
    guard #available(macOS 26, *),
          let rows = try? JSONDecoder().decode([String].self, from: Data(String(cString: input).utf8))
    else { callback(token, LocalError.unavailable.rawValue, nil); return nil }
    let language = String(cString: target)
    let task = Task.detached {
        do {
            let result = try await translate(rows, language)
            let data = try JSONEncoder().encode(result)
            String(decoding: data, as: UTF8.self).withCString { callback(token, 0, $0) }
        } catch {
            callback(token, ((error as? LocalError) ?? .failed).rawValue, nil)
        }
    }
    return Unmanaged.passRetained(Handle(task)).toOpaque()
}

@_cdecl("schim_translation_finish")
public func finish(_ pointer: UnsafeMutableRawPointer, _ cancel: Bool) {
    let handle = Unmanaged<Handle>.fromOpaque(pointer).takeRetainedValue()
    if cancel { handle.task.cancel() }
}

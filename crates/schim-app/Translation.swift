import Foundation
import NaturalLanguage
import Translation

@available(macOS 26, *)
private func translate(_ rows: [String], _ target: String) async throws -> [String]? {
    guard let lang = NLLanguageRecognizer.dominantLanguage(for: rows.joined(separator: "\n")) else { return nil }
    let source = Locale.Language(identifier: lang.rawValue)
    let destination = Locale.Language(identifier: target)
    if source == destination { return rows }
    guard await LanguageAvailability().status(from: source, to: destination) == .installed else { return nil }
    let session = TranslationSession(installedSource: source, target: destination)
    let responses = try await session.translations(from: rows.map { TranslationSession.Request(sourceText: $0) })
    return responses.map { $0.targetText }
}

@_cdecl("schim_translate")
public func start(_ input: UnsafePointer<CChar>, _ target: UnsafePointer<CChar>,
                  _ token: UInt, _ callback: @escaping @convention(c) (UInt, UnsafePointer<CChar>?) -> Void) {
    guard #available(macOS 26, *),
          let rows = try? JSONDecoder().decode([String].self, from: Data(String(cString: input).utf8))
    else { callback(token, nil); return }
    let language = String(cString: target)
    Task.detached {
        guard let result = try? await translate(rows, language),
              let data = try? JSONEncoder().encode(result)
        else { callback(token, nil); return }
        String(decoding: data, as: UTF8.self).withCString { callback(token, $0) }
    }
}

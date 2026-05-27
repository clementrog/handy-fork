import AVFoundation
import Foundation
import Speech

// Live draft-subtitle transcriber built on the macOS 26 SpeechAnalyzer /
// SpeechTranscriber on-device API.
//
// This is intentionally best-effort: anything that fails (unsupported OS,
// missing locale assets, denied permission, conversion errors) results in the
// session producing no subtitles rather than crashing. The Rust side treats a
// silent session as "feature unavailable" and normal dictation is unaffected.

private typealias SubtitleCallback = @convention(c) (UnsafePointer<CChar>?, Bool) -> Void

private let sessionLock = NSLock()
// Held as AnyObject so the global itself does not need an @available annotation.
private var activeSession: AnyObject?

private func logLive(_ message: String) {
    FileHandle.standardError.write("[live-stt] \(message)\n".data(using: .utf8)!)
}

@available(macOS 26.0, *)
private final class LiveSTTSession {
    private let callback: SubtitleCallback
    private let requestedLocale: Locale
    private let inputFormat: AVAudioFormat
    private var transcriber: SpeechTranscriber?
    private var analyzer: SpeechAnalyzer?
    private var analyzerFormat: AVAudioFormat?
    private var converter: AVAudioConverter?
    private var continuation: AsyncStream<AnalyzerInput>.Continuation?
    private var resultsTask: Task<Void, Never>?
    private var setupTask: Task<Void, Never>?
    private var finished = false
    // One-shot diagnostics so the log shows where the feed path stalls.
    private var loggedFirstFeed = false
    private var loggedDropBeforeReady = false

    init?(locale: Locale, callback: @escaping SubtitleCallback) {
        guard
            let inputFormat = AVAudioFormat(
                commonFormat: .pcmFormatFloat32,
                sampleRate: 16_000,
                channels: 1,
                interleaved: false
            )
        else {
            return nil
        }
        self.callback = callback
        self.requestedLocale = locale
        self.inputFormat = inputFormat
    }

    /// SpeechTranscriber rejects bare language codes (e.g. "en") with an
    /// "unsupported locale" error — it only accepts region-qualified locales it
    /// actually supports. Resolve the requested language to a supported locale:
    /// prefer an exact BCP-47 match, then any supported locale sharing the same
    /// language code (so "en" → "en-US", "fr" → "fr-FR").
    private static func matchedLocale(for requested: Locale, in supported: [Locale]) -> Locale? {
        func find(_ identifier: String) -> Locale? {
            supported.first {
                $0.identifier(.bcp47).caseInsensitiveCompare(identifier) == .orderedSame
            }
        }
        // 1. Exact match on the requested locale (e.g. user picked "en-GB").
        if let exact = find(requested.identifier(.bcp47)) {
            return exact
        }
        guard let language = requested.language.languageCode?.identifier else {
            return nil
        }
        // 2. Bare language code ("en"): prefer the system region so we land on
        //    the user's expected variant (e.g. "en" + US system → "en-US")
        //    instead of an arbitrary first match like "en-ZA".
        if let region = Locale.current.region?.identifier,
            let regional = find("\(language)-\(region)")
        {
            return regional
        }
        // 3. Any supported locale sharing the language code.
        return supported.first { $0.language.languageCode?.identifier == language }
    }

    func start() {
        setupTask = Task { [weak self] in
            guard let self else { return }
            do {
                let supported = await SpeechTranscriber.supportedLocales
                guard
                    let locale = LiveSTTSession.matchedLocale(for: self.requestedLocale, in: supported)
                else {
                    logLive(
                        "no supported locale for \(self.requestedLocale.identifier); "
                            + "supported: \(supported.map { $0.identifier(.bcp47) })")
                    return
                }

                let transcriber = SpeechTranscriber(
                    locale: locale,
                    transcriptionOptions: [],
                    reportingOptions: [.volatileResults],
                    attributeOptions: []
                )
                let analyzer = SpeechAnalyzer(modules: [transcriber])
                self.transcriber = transcriber
                self.analyzer = analyzer

                // Ensure on-device assets for the resolved locale are present.
                if let request = try await AssetInventory.assetInstallationRequest(
                    supporting: [transcriber]
                ) {
                    try await request.downloadAndInstall()
                }

                let format = await SpeechAnalyzer.bestAvailableAudioFormat(
                    compatibleWith: [transcriber]
                )
                self.analyzerFormat = format
                if let format {
                    self.converter = AVAudioConverter(from: self.inputFormat, to: format)
                }

                let (stream, continuation) = AsyncStream<AnalyzerInput>.makeStream()
                self.continuation = continuation

                // Consume results and forward them to the C callback.
                self.resultsTask = Task { [weak self] in
                    guard let self else { return }
                    do {
                        for try await result in transcriber.results {
                            let text = String(result.text.characters)
                            logLive("result(final=\(result.isFinal)): \"\(text)\"")
                            if text.isEmpty { continue }
                            text.withCString { self.callback($0, result.isFinal) }
                        }
                        logLive("results stream finished normally")
                    } catch {
                        logLive("results stream ended: \(error)")
                    }
                }

                try await analyzer.start(inputSequence: stream)
                logLive("session running for locale \(locale.identifier(.bcp47))")
            } catch {
                logLive("setup failed: \(error)")
                self.continuation?.finish()
            }
        }
    }

    func feed(_ samples: UnsafePointer<Float>, _ len: Int) {
        guard len > 0 else { return }
        guard let continuation else {
            if !loggedDropBeforeReady {
                loggedDropBeforeReady = true
                logLive("feed: dropping audio (analyzer not ready yet)")
            }
            return
        }
        if !loggedFirstFeed {
            loggedFirstFeed = true
            logLive("feed: first audio chunk received (\(len) samples)")
        }

        let frames = AVAudioFrameCount(len)
        guard let inBuf = AVAudioPCMBuffer(pcmFormat: inputFormat, frameCapacity: frames),
            let channel = inBuf.floatChannelData
        else { return }
        inBuf.frameLength = frames
        memcpy(channel[0], samples, len * MemoryLayout<Float>.size)

        let buffer: AVAudioPCMBuffer
        if let converter, let analyzerFormat {
            let ratio = analyzerFormat.sampleRate / inputFormat.sampleRate
            let capacity = AVAudioFrameCount(Double(len) * ratio) + 1_024
            guard let outBuf = AVAudioPCMBuffer(pcmFormat: analyzerFormat, frameCapacity: capacity)
            else { return }
            var error: NSError?
            var provided = false
            converter.convert(to: outBuf, error: &error) { _, status in
                if provided {
                    status.pointee = .noDataNow
                    return nil
                }
                provided = true
                status.pointee = .haveData
                return inBuf
            }
            if let error {
                logLive("feed: conversion error: \(error)")
                return
            }
            buffer = outBuf
        } else {
            buffer = inBuf
        }

        continuation.yield(AnalyzerInput(buffer: buffer))
    }

    func stop() {
        if finished { return }
        finished = true
        continuation?.finish()
        continuation = nil
        let analyzer = self.analyzer
        let resultsTask = self.resultsTask
        Task {
            try? await analyzer?.finalizeAndFinishThroughEndOfInput()
            resultsTask?.cancel()
        }
        setupTask?.cancel()
    }
}

private func resolveLocale(_ locale: UnsafePointer<CChar>?) -> Locale {
    guard let locale else { return Locale.current }
    let identifier = String(cString: locale)
    if identifier.isEmpty || identifier == "auto" {
        return Locale.current
    }
    return Locale(identifier: identifier)
}

@_cdecl("handy_live_stt_available")
public func handy_live_stt_available(_ locale: UnsafePointer<CChar>?) -> Bool {
    if #available(macOS 26.0, *) {
        return true
    }
    return false
}

@_cdecl("handy_live_stt_start")
public func handy_live_stt_start(
    _ locale: UnsafePointer<CChar>?,
    _ callback: (@convention(c) (UnsafePointer<CChar>?, Bool) -> Void)?
) -> Bool {
    guard let callback else { return false }
    if #available(macOS 26.0, *) {
        let resolved = resolveLocale(locale)
        guard let session = LiveSTTSession(locale: resolved, callback: callback) else {
            return false
        }
        sessionLock.lock()
        (activeSession as? LiveSTTSession)?.stop()
        activeSession = session
        sessionLock.unlock()
        session.start()
        return true
    }
    return false
}

@_cdecl("handy_live_stt_feed")
public func handy_live_stt_feed(_ samples: UnsafePointer<Float>?, _ len: Int) {
    guard let samples else { return }
    if #available(macOS 26.0, *) {
        sessionLock.lock()
        let session = activeSession as? LiveSTTSession
        sessionLock.unlock()
        session?.feed(samples, len)
    }
}

@_cdecl("handy_live_stt_stop")
public func handy_live_stt_stop() {
    if #available(macOS 26.0, *) {
        sessionLock.lock()
        let session = activeSession as? LiveSTTSession
        activeSession = nil
        sessionLock.unlock()
        session?.stop()
    }
}

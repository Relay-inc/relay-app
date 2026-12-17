// Voice in the phone's composer (mobile/src-tauri/src/speech.rs) on iOS: Apple's Speech framework on the microphone,
// on the device when the phone has the model, in the phone's first language. The same commands as SpeechPlugin.kt:
// start, stop (keeps what was heard, the last words arrive a moment later), cancel, and `state`, which the composer
// polls. Voice mode (beta) also reads answers out loud: `speak`, `hush`, and `speaking` in `state` (AVSpeechSynthesizer,
// in the phone's first language), and while it runs `buttons` takes the earbuds' and the car's play, next and previous
// (`presses` in `state`). All state lives on the main queue: the commands hop there, and the recognizer calls back there.
import AVFoundation
import MediaPlayer
import Speech
import Tauri

struct SpeakArgs: Decodable { let text: String }
struct ButtonsArgs: Decodable { let on: Bool }

class SpeechPlugin: Plugin, AVSpeechSynthesizerDelegate {
  private let voice = AVSpeechSynthesizer()
  private var speaking = false
  private let engine = AVAudioEngine()
  private var recognizer: SFSpeechRecognizer?
  private var request: SFSpeechAudioBufferRecognitionRequest?
  private var task: SFSpeechRecognitionTask?
  private var run = 0          // the recognition the callbacks belong to: a cancelled one still calls back
  private var heard = ""       // the finished phrases
  private var partial = ""     // the phrase being said
  private var ended = ""       // the phrase iOS just marked finished (see `take(_:)`)
  private var error = ""
  private var listening = false
  private var wanted = false   // the user has not stopped
  private var presses: [String] = []  // earbud and remote buttons since the last `state`
  private var targets: [(MPRemoteCommand, Any)] = []

  /// Start listening; rejects "permission" (after asking for speech recognition and the microphone) or "unavailable".
  @objc public func start(_ invoke: Invoke) {
    DispatchQueue.main.async { [self] in
      // the user's own language, not Locale.current: that one falls back to English in an app without a Dutch UI
      let language = Locale.preferredLanguages.first.map { Locale(identifier: $0) } ?? .current
      guard let recognizer = SFSpeechRecognizer(locale: language) ?? SFSpeechRecognizer() else {
        return invoke.reject("unavailable")
      }
      let audio = AVAudioSession.sharedInstance()
      if SFSpeechRecognizer.authorizationStatus() != .authorized || audio.recordPermission != .granted {
        // iOS asks only once; after a no, only Settings can change it. The next tap starts, as on Android.
        SFSpeechRecognizer.requestAuthorization { _ in audio.requestRecordPermission { _ in } }
        return invoke.reject("permission")
      }
      if !recognizer.isAvailable { return invoke.reject("unavailable") }
      task?.cancel()
      run += 1
      self.recognizer = recognizer
      heard = ""; partial = ""; ended = ""; error = ""; wanted = true
      do {
        try listen()
      } catch {
        wanted = false
        stopAudio()
        return invoke.reject(error.localizedDescription)
      }
      invoke.resolve()
    }
  }

  /// Stop and keep what was heard: the last phrase arrives a moment later, `state` says when (listening false).
  @objc public func stop(_ invoke: Invoke) {
    DispatchQueue.main.async { [self] in
      wanted = false
      stopAudio()
      invoke.resolve()
    }
  }

  /// Stop and drop what was heard.
  @objc public func cancel(_ invoke: Invoke) {
    DispatchQueue.main.async { [self] in
      run += 1
      wanted = false
      task?.cancel()
      task = nil
      stopAudio()
      heard = ""; partial = ""; ended = ""; listening = false
      invoke.resolve()
    }
  }

  /// What was heard so far, whether it still listens, and the error that ended it ("" when none).
  @objc public func state(_ invoke: Invoke) {
    DispatchQueue.main.async { [self] in
      invoke.resolve(["text": join(heard, partial), "listening": listening, "error": error, "speaking": speaking, "presses": presses])
      presses = []
    }
  }

  /// Read the text out loud in the phone's first language, through the earbuds or the car when connected.
  @objc public func speak(_ invoke: Invoke) {
    guard let args = try? invoke.parseArgs(SpeakArgs.self) else { return invoke.reject("no text") }
    DispatchQueue.main.async { [self] in
      voice.delegate = self
      voice.stopSpeaking(at: .immediate)
      let audio = AVAudioSession.sharedInstance()
      try? audio.setCategory(.playback, mode: .spokenAudio, options: .duckOthers)
      try? audio.setActive(true)
      let utterance = AVSpeechUtterance(string: args.text)
      utterance.voice = AVSpeechSynthesisVoice(language: Locale.preferredLanguages.first)
      speaking = true
      voice.speak(utterance)
      invoke.resolve()
    }
  }

  /// Stop reading out loud.
  @objc public func hush(_ invoke: Invoke) {
    DispatchQueue.main.async { [self] in
      voice.stopSpeaking(at: .immediate)
      speaking = false
      invoke.resolve()
    }
  }

  /// Take (on) or let go of the remote commands, so an earbud tap, the car's buttons or a Bluetooth remote reach voice
  /// mode: play and pause are "play", next track "next", previous track "previous", as on Android.
  // shortcut: iOS sends these to the app that last played audio, so a tap may still reach the music app until Relay has
  // read something out; claiming them while listening needs an audio session that plays, if testing shows it matters.
  @objc public func buttons(_ invoke: Invoke) {
    guard let args = try? invoke.parseArgs(ButtonsArgs.self) else { return invoke.reject("no on") }
    DispatchQueue.main.async { [self] in
      for (command, target) in targets { command.removeTarget(target) }
      targets = []
      presses = []
      let center = MPRemoteCommandCenter.shared()
      if args.on {
        let pressed: [(MPRemoteCommand, String)] = [
          (center.togglePlayPauseCommand, "play"), (center.playCommand, "play"), (center.pauseCommand, "play"),
          (center.nextTrackCommand, "next"), (center.previousTrackCommand, "previous"),
        ]
        for (command, name) in pressed {
          command.isEnabled = true
          let target = command.addTarget { [weak self] _ in
            DispatchQueue.main.async { self?.presses.append(name) }
            return .success
          }
          targets.append((command, target))
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = [MPMediaItemPropertyTitle: "Relay voice"]
      } else {
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
      }
      invoke.resolve()
    }
  }

  func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) { speaking = false }
  func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didCancel utterance: AVSpeechUtterance) { speaking = false }

  private func listen() throws {
    guard let recognizer else { return }
    let audio = AVAudioSession.sharedInstance()
    // the earbuds' or the car's microphone when one is connected, not the phone's in a pocket
    try audio.setCategory(.record, mode: .measurement, options: [.duckOthers, .allowBluetooth])
    try audio.setActive(true, options: .notifyOthersOnDeactivation)
    let request = SFSpeechAudioBufferRecognitionRequest()
    request.shouldReportPartialResults = true
    if recognizer.supportsOnDeviceRecognition { request.requiresOnDeviceRecognition = true }
    let input = engine.inputNode
    let format = input.outputFormat(forBus: 0)
    // a format without a rate (no microphone input) would crash installTap
    if format.sampleRate == 0 { throw NSError(domain: "speech", code: 0, userInfo: [NSLocalizedDescriptionKey: "no microphone"]) }
    input.removeTap(onBus: 0)
    input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in request.append(buffer) }
    engine.prepare()
    try engine.start()
    self.request = request
    listening = true
    let mine = run
    task = recognizer.recognitionTask(with: request) { [weak self] result, error in
      guard let self, mine == self.run else { return }
      if let result { self.take(result) }
      guard result?.isFinal == true || error != nil else { return }
      self.heard = self.join(self.heard, self.partial)
      self.partial = ""
      self.ended = ""
      self.stopAudio()
      // a recognition that ended by itself (a time limit) while the user still talks starts again, as on Android
      if self.wanted && error == nil, (try? self.listen()) != nil { return }
      // after stop, iOS may still report "no speech": not one the user should see
      if self.wanted, let error { self.error = error.localizedDescription }
      self.wanted = false
      self.listening = false
    }
  }

  private func take(_ result: SFSpeechRecognitionResult) {
    let text = result.bestTranscription.formattedString
    // shortcut: after a pause newer iOS versions start the next phrase over in the same recognition, older ones keep
    // adding to it. A phrase iOS marked finished that the next result no longer starts with is kept apart. A new
    // phrase that starts with exactly the old one's words would drop the old one.
    if !ended.isEmpty && !text.hasPrefix(ended) { heard = join(heard, ended) }
    ended = result.speechRecognitionMetadata != nil ? text : ""
    partial = text
  }

  private func stopAudio() {
    if engine.isRunning { engine.stop() }
    engine.inputNode.removeTap(onBus: 0)
    request?.endAudio()
    request = nil
    try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
  }

  private func join(_ a: String, _ b: String) -> String { [a, b].filter { !$0.isEmpty }.joined(separator: " ") }
}

@_cdecl("init_plugin_speech")
public func initSpeechPlugin() -> Plugin { SpeechPlugin() }

// "Hey Siri, talk to Relay": an App Shortcut that opens Relay in voice mode (beta), through the same relay://voice link
// as the Android Quick Settings tile. It is also in the Shortcuts app, so it can go on the Action button or a CarPlay
// or Focus automation. With voice mode off in Labs, the link only opens Relay.
import AppIntents
import UIKit

@available(iOS 16.0, *)
struct StartVoiceIntent: AppIntent {
  static var title: LocalizedStringResource = "Start voice mode"
  static var description = IntentDescription("Opens Relay in the conversation you last talked to, listening.")
  static var openAppWhenRun = true

  @MainActor
  func perform() async throws -> some IntentResult {
    // shortcut: the app opens its own link (the deep-link plugin takes it from there); OpenURLIntent does this without
    // the round trip once the app needs iOS 18
    if let url = URL(string: "relay://voice") { _ = await UIApplication.shared.open(url) }
    return .result()
  }
}

// iOS 17 and up: the Siri phrases and the tile in Shortcuts; on iOS 16 the intent is still there for a shortcut of one's own
@available(iOS 17.0, *)
struct RelayShortcuts: AppShortcutsProvider {
  static var appShortcuts: [AppShortcut] {
    AppShortcut(
      intent: StartVoiceIntent(),
      phrases: ["Talk to \(.applicationName)", "Start voice in \(.applicationName)"],
      shortTitle: "Voice mode",
      systemImageName: "headphones"
    )
  }
}

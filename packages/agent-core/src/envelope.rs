//! What Relay itself adds to a conversation, the same for every provider: the system prompt hint on its actions,
//! and the project line in front of a message (the first one, and again after a move). A provider passes [`HINT`]
//! the way its CLI takes a system prompt, and runs every user text of its history through [`strip`], before its own
//! filtering of what its CLI put in the user's turn.

/// The `relay` command (src-tauri/src/actions.rs) on the agent's PATH, whatever provider runs it.
pub const HINT: &str = crate::prompt::text(include_str!("../../../prompts/conversation/relay-actions-hint.md"));
const PROJECT_LINE: &str = include_str!("../../../prompts/conversation/project-line.md");

const OPEN: &str = "<relay-project>";
const CLOSE: &str = "</relay-project>";
const NOTE_OPEN: &str = "<relay-note>";
const NOTE_CLOSE: &str = "</relay-note>";

/// `text` with the project line in front: the agent only hears the project through the message.
pub fn wrap(project: &str, context: &str, text: &str) -> String {
    let context = if context.is_empty() { String::new() } else { format!(" (context {context})") };
    format!("{OPEN}{}{CLOSE}\n\n{text}", crate::prompt::fill(crate::prompt::text(PROJECT_LINE), &[("project", project), ("context", &context)]))
}

/// `text` with a note of Relay's in front, for the agent only (what happened to the conversation outside it, such as
/// a move that stopped its background tasks). [`wrap`] goes around it, the project line stays first.
pub fn note(note: &str, text: &str) -> String { format!("{NOTE_OPEN}{note}{NOTE_CLOSE}\n\n{text}") }

/// A user text from a transcript without the project line [`wrap`] and the [`note`] put in front of it: what the user typed.
pub fn strip(text: &str) -> &str {
    fn past<'a>(t: &'a str, open: &str, close: &str) -> &'a str {
        t.strip_prefix(open).and_then(|rest| rest.split_once(close)).map_or(t, |(_, typed)| typed.trim_start())
    }
    past(past(text, OPEN, CLOSE), NOTE_OPEN, NOTE_CLOSE)
}

/// The project name `wrap` put in a user text's first line, if it starts with one.
pub fn project(text: &str) -> Option<&str> {
    let line = text.strip_prefix(OPEN)?.split_once(CLOSE)?.0;
    let rest = line.split_once("project \"")?.1;
    // the name may hold a quote itself: it ends at the quote before the context or the sentence's end
    Some(&rest[..rest.find("\" (context ").or_else(|| rest.find("\"."))?])
}

/// The project a transcript's first message names. `said` gives a line's user text as it was sent, None for any other line.
pub fn project_of(transcript: &std::path::Path, said: impl Fn(&serde_json::Value) -> Option<String>) -> Option<String> {
    use std::io::BufRead;
    let file = std::fs::File::open(transcript).ok()?;
    // shortcut: only the first 200 lines are looked at, the project line is in the first user message; upgrade if one moves later
    let first = std::io::BufReader::new(file).lines().take(200).map_while(Result::ok)
        .find_map(|l| said(&serde_json::from_str(&l).ok()?))?;
    project(&first).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrap_and_strip() {
        let sent = wrap("Relay", "Personal", "waarom?");
        assert!(sent.starts_with("<relay-project>This conversation is about the vault project \"Relay\" (context Personal)."));
        assert_eq!(strip(&sent), "waarom?");
        assert!(!wrap("Relay", "", "x").contains("(context"));
        assert_eq!(strip("<command-name>/clear</command-name>"), "<command-name>/clear</command-name>"); // not ours: the provider decides
        assert_eq!(strip("<relay-project>no end"), "<relay-project>no end");
        assert_eq!(strip("gewoon"), "gewoon");
    }
    #[test]
    fn a_note_goes_to_the_agent_not_into_what_the_user_typed() {
        let sent = wrap("Relay", "", &note("Two tasks were stopped.", "verder"));
        assert!(sent.starts_with("<relay-project>"), "the project line stays first");
        assert!(sent.contains("<relay-note>Two tasks were stopped.</relay-note>"));
        assert_eq!(strip(&sent), "verder");
        assert_eq!(strip(&note("n", "zonder project")), "zonder project");
        assert_eq!(strip("<relay-note>no end"), "<relay-note>no end");
    }
    #[test]
    fn project_of_a_wrapped_text() {
        assert_eq!(project(&wrap("Aernoudt (Shopware + MPlus-kassa)", "Antenna", "hoi")), Some("Aernoudt (Shopware + MPlus-kassa)"));
        assert_eq!(project(&wrap("Relay", "", "hoi")), Some("Relay"));
        assert_eq!(project("hoi"), None);
        assert_eq!(project("<relay-project>no end"), None);
    }
}

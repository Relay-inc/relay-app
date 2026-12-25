import { Markdown } from "./Markdown";

/** What an agent asks, on its card: a short question in bold; one with steps, commands or several paragraphs reads as
 *  markdown, with its last line (what it asks) in bold. Its line breaks stay: agents put a command on a line of its own. */
export function QuestionText({ text, className = "" }: { text: string; className?: string }) {
  const long = text.trim().includes("\n");
  return (
    <Markdown
      className={`md-chat select-text [&_p]:whitespace-pre-line ${long ? "[&>p:last-child]:font-semibold" : "leading-snug! font-semibold"} ${className}`}
      text={text}
    />
  );
}

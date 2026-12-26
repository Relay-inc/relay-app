// The `## …` sections of a meeting note. A section runs to the next `# ` or `## ` line; one inside a code fence is text.

/** An opening code fence, also behind a list dash and a notes line's time and marker. */
const OPEN = /^\s*(?:[-*+] (?:\[\d\d:\d\d\] )?(?:[!=?] )?)?(`{3,}(?=[^`]*$)|~{3,})/;
const closes = (line: string, fence: string) => {
  const text = line.trim();
  return text.length >= fence.length && text === fence[0].repeat(text.length);
};
/** Per line whether it is in a code fence (its fence lines too), and the fence left open at the end. A fence that is
 *  never closed holds nothing: it would swallow the sections after it. */
function fenced(lines: string[]) {
  const inside = lines.map(() => false);
  let open = "";
  for (let i = 0; i < lines.length; i++) {
    const fence = OPEN.exec(lines[i])?.[1];
    if (!fence) continue;
    const end = lines.findIndex((line, j) => j > i && closes(line, fence));
    if (end < 0) {
      open ||= fence;
      continue;
    }
    inside.fill(true, i, end + 1);
    i = end;
  }
  return { inside, open };
}

/** Where the section `## name` is: its heading (`from`), its body (`start`) and its end; null without one. */
export function sectionSpan(text: string, name: string) {
  const lines = text.split("\n");
  const { inside } = fenced(lines);
  let at = 0;
  let found: { from: number; start: number } | null = null;
  for (const [i, line] of lines.entries()) {
    if (!inside[i]) {
      if (found && /^#{1,2} /.test(line)) return { ...found, end: at };
      if (!found && line.startsWith(`## ${name}`) && !line.slice(name.length + 3).trim())
        found = { from: at, start: at + line.length };
    }
    at += line.length + 1;
  }
  return found && { ...found, end: text.length };
}

/** A text as the body of a section: its own `# ` and `## ` lines become `### `, which do not end the section, and a
 *  code fence left open is closed. What is inside a fence stays as it is. */
export function sectionBody(body: string) {
  const text = body.trim();
  const { open } = fenced(text.split("\n"));
  const lines = (open ? `${text}\n${open}` : text).split("\n");
  const { inside } = fenced(lines);
  return lines.map((line, i) => (inside[i] ? line : line.replace(/^#{1,2} /, "### "))).join("\n");
}

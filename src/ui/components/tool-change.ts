import type { Pending, ToolInput } from "../../domain/conversations/types";
import type { Hunk } from "../../domain/agents/types";

/** What an edit removed and added, as lines, when the call carries the old and new text (Edit, MultiEdit) or the
 *  content (Write). */
export function changeOf(name: string, input: ToolInput | undefined) {
  const args = input || {};
  const split = (text: unknown) => (typeof text === "string" && text ? text.split("\n") : []);
  if (name === "Write") return args.content === undefined ? null : { del: [], add: split(args.content) };
  if (name !== "Edit" && name !== "MultiEdit") return null;
  const edits: ToolInput[] = name === "MultiEdit" && Array.isArray(args.edits) ? args.edits : [args];
  const pairs = edits.filter(edit => typeof edit?.old_string === "string" && typeof edit?.new_string === "string");
  if (!pairs.length) return null;
  return { del: pairs.flatMap(edit => split(edit.old_string)), add: pairs.flatMap(edit => split(edit.new_string)) };
}

/** A row of the diff block: a line with its number (the old file's for a removed line, the new file's otherwise), or
 *  `gap` between two hunks. */
export type DiffRow = { sign: " " | "-" | "+"; n: number; text: string } | { gap: true };

/** Hunks as rows, with one unchanged line of context before and after each change. */
export function hunkRows(hunks: Hunk[]): DiffRow[] {
  const rows: DiffRow[] = [];
  for (const hunk of hunks) {
    const lines = hunk.lines.filter(line => !line.startsWith("\\")); // "\ No newline at end of file"
    let oldN = hunk.oldStart;
    let newN = hunk.newStart;
    const all = lines.map(line => {
      const sign = line[0] === "-" || line[0] === "+" ? line[0] : " ";
      const row = { sign, n: sign === "-" ? oldN : newN, text: line.slice(1) } as const;
      if (sign !== "+") oldN++;
      if (sign !== "-") newN++;
      return row;
    });
    const first = all.findIndex(row => row.sign !== " ");
    if (first < 0) continue;
    let last = all.length - 1;
    while (all[last].sign === " ") last--;
    if (rows.length) rows.push({ gap: true });
    rows.push(...all.slice(Math.max(0, first - 1), last + 2));
  }
  return rows;
}

/** What the agent says a command is for, shown next to the command itself; "" when it says nothing. */
export const purposeOf = ({ tool_name, input }: Pick<Pending, "tool_name" | "input">) =>
  tool_name === "Bash" && typeof input?.description === "string" ? input.description.trim() : "";
/** What a permission card shows, whole, since the user answers for all of it: the command with what else it asks for,
 *  the file with what goes out and in, or the input as it is. */
export function describe(request: Pending): string {
  const input = request.input || {};
  if (request.tool_name === "Bash") {
    // its description is the agent's own word for the command, not part of what runs: purposeOf
    const { command, description: _, ...rest } = input as Record<string, unknown>;
    const asks = Object.entries(rest).map(([name, value]) => `# ${name}: ${JSON.stringify(value)}`);
    return [String(command ?? ""), ...asks].join("\n");
  }
  if (typeof input.plan === "string") return input.plan;
  const change = changeOf(request.tool_name, input);
  if (input.file_path && change) {
    const lines = [...change.del.map(line => `- ${line}`), ...change.add.map(line => `+ ${line}`)];
    return [input.file_path, "", ...(change.del.length ? lines : change.add)].join("\n");
  }
  return Object.keys(input).join() === "file_path" ? String(input.file_path) : JSON.stringify(input, null, 2);
}

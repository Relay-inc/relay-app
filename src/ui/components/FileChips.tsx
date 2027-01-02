import { fileName } from "../../domain/conversations/files";
import { noteLabel } from "../../domain/conversations/mention";
import { attachedNote, openPageIn } from "../../application/navigation/pages";
import { fileId, machineOf, openAttached, useFileStates } from "../../application/conversations/attachments";
import { useDerived } from "../hooks/useDerived";
import { useT } from "../hooks/useT";
import { Icon } from "./Icon";

/** How fetching a conversation's file stands (none for a file of this device, `chat` empty), and the line that says
 *  why it is not there. */
export function useFileState(chat: string | undefined, path: string) {
  const { t } = useT();
  const state = useFileStates(s => (chat ? s.state[fileId(chat, path)] : undefined));
  const machine = useDerived(() => (chat ? machineOf(chat) : ""));
  const problem =
    state === "offline"
      ? machine
        ? t("file.offline", { machine })
        : t("file.macOffline")
      : state === "too big"
        ? t("file.tooBig")
        : state === "not found"
          ? t("file.gone")
          : state === "failed"
            ? t("file.failed")
            : "";
  return { state, problem };
}

/** Files attached by their path (a note too: by its absolute path), in the composer, the Cmd-K field and the user's messages. A click opens the file
 *  where it is, Option-click shows it in Finder. `chat`: the conversation the files belong to, which fetches them
 *  from the agent's machine first and shows why one is not there. `onRemove` adds the × button (the index). */
export function FileChips({
  paths,
  chat,
  className = "",
  end = false,
  onRemove,
}: {
  paths: string[];
  chat?: string;
  className?: string;
  end?: boolean;
  onRemove?: (index: number) => void;
}) {
  const { t } = useT();
  return (
    <div className={`flex flex-wrap gap-1.5 ${end ? "justify-end" : ""} ${className}`}>
      {paths.map((path, i) => (
        <span key={path} className="group relative flex-none">
          <FileChip path={path} chat={chat} />
          {onRemove ? (
            <button
              className="absolute -top-1.5 -right-1.5 hidden group-hover:grid focus-visible:grid pointer-coarse:grid size-4 pointer-coarse:size-6 pointer-coarse:-top-3 pointer-coarse:-right-3 rounded-full p-0 bg-label text-bg text-sm leading-none place-items-center cursor-default"
              title={t("file.remove")}
              aria-label={t("file.remove")}
              onClick={() => onRemove(i)}
            >
              ×
            </button>
          ) : null}
        </span>
      ))}
    </div>
  );
}

// one chip: a spinner while the file is fetched, why it is not there after its name
function FileChip({ path, chat }: { path: string; chat?: string }) {
  const { t } = useT();
  const { state, problem } = useFileState(chat, path);
  const note = attachedNote(path);
  return (
    <button
      className="inline-flex items-center gap-1.5 max-w-80 h-7 pl-2 pr-2.5 rounded-lg border-0 ring-1 ring-separator bg-fill text-[13px] text-label hover:bg-fill-2 cursor-default"
      title={note ? note.path : [path, problem, t("file.openHint")].filter(Boolean).join("\n")}
      aria-busy={state === "fetching"}
      onClick={e => (note ? openPageIn(note.folder, note.path) : openAttached(path, e.altKey, chat))}
    >
      {state === "fetching" ? (
        <span className="spinner" />
      ) : (
        <Icon name="file" className="glyph size-3.5 flex-none text-secondary" />
      )}
      <span className={`truncate ${state === "not found" ? "line-through text-tertiary" : ""}`}>
        {note ? noteLabel(note.path) : fileName(path)}
      </span>
      {problem ? <span className="flex-none text-xs text-secondary">{problem}</span> : null}
    </button>
  );
}

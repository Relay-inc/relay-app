import { useState } from "react";
import { type ConversationFile, fileName, filesOf } from "../../../domain/conversations/files";
import { artifactName, glyphOf } from "../../../domain/artifacts/rules";
import { sentAt } from "../../../shared/format";
import { machineOf, openAttached } from "../../../application/conversations/attachments";
import { openArtifact } from "../../../application/artifacts/artifacts";
import { useConversationsStore } from "../../../application/conversations/store";
import { useNavigationStore } from "../../../application/navigation/store";
import { toggleDrawer } from "../../../application/navigation/navigation";
import { useFileState } from "../../components/FileChips";
import { Icon } from "../../components/Icon";
import { useDerived } from "../../hooks/useDerived";
import { useT } from "../../hooks/useT";
import { PICTURE, usePicture } from "./SentFiles";

type Filter = "all" | "claude" | "you";

/** The open conversation's files (filesOf): its key with them. */
export function useConversationFiles() {
  const chat = useNavigationStore(s => s.selected);
  const items = useConversationsStore(s => s.messages[chat]);
  return { chat, files: filesOf(items) };
}

/** The conversation's title bar button once it has files: their drawer, with how many, lit while it shows. */
export function FilesToggle() {
  const { t } = useT();
  const on = useNavigationStore(s => s.drawer === "chatFiles");
  const { count } = useConversationFiles().files;
  if (!count) return null;
  return (
    <button
      className={`btn-icon inline-flex! w-auto! gap-1 px-1.5 ${on ? "bg-accent-soft text-accent-text!" : ""}`}
      title={t("files.title")}
      aria-label={`${t("files.title")} ${count}`}
      aria-pressed={on}
      onClick={() => toggleDrawer("chatFiles")}
    >
      <Icon name="folder" className="glyph size-4" />
      <span className="text-xs tabular-nums">{count}</span>
    </button>
  );
}

/** How many files the open conversation has, after the drawer's or the sheet's title. */
export function FilesCount() {
  return <span className="ml-1.5 font-normal text-secondary tabular-nums">{useConversationFiles().files.count}</span>;
}

/** The conversation's files in the drawer: the list, and where they are served from. */
export function FilesPanel() {
  const { t } = useT();
  const chat = useNavigationStore(s => s.selected);
  const machine = useDerived(() => machineOf(chat));
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <FilesList />
      <p className="flex-none border-t border-separator pt-2.5 text-xs text-tertiary">
        {machine ? t("files.fromMachine", { machine }) : t("files.fromHere")}
      </p>
    </div>
  );
}

/** The open conversation's files in three sections (its Artifacts, from Claude, attached by you), newest first, under
 *  filter chips. A click opens a file (fetched from the agent's machine first), an Artifact in its drawer, Option-click
 *  shows the file in Finder. `phone`: 44px chips and 60px rows, an Artifact opens as its file. */
export function FilesList({ phone = false }: { phone?: boolean }) {
  const { t } = useT();
  const { chat, files } = useConversationFiles();
  const [filter, setFilter] = useState<Filter>("all");
  const chip = (id: Filter, label: string) => (
    <button
      key={id}
      className={`rounded-full px-3 ${phone ? "h-11 text-sm" : "h-6.5 text-xs"} ${filter === id ? "bg-fill-2 text-label" : "border border-separator-strong text-secondary hover:bg-fill"}`}
      aria-pressed={filter === id}
      onClick={() => setFilter(id)}
    >
      {label}
    </button>
  );
  const sections = [
    ["files.artifacts", filter === "you" ? [] : files.artifacts],
    ["files.fromClaude", filter === "you" ? [] : files.claude],
    ["files.attached", filter === "claude" ? [] : files.you],
  ] as const;
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <div className="flex flex-none flex-wrap gap-1.5">
        {chip("all", t("files.all"))}
        {chip("claude", t("files.fromClaude"))}
        {chip("you", t("files.attached"))}
      </div>
      <div className="-mx-1.5 flex min-h-0 flex-1 flex-col overflow-y-auto">
        {sections.map(([title, list]) =>
          list.length ? (
            <section key={title} className="flex flex-col pb-3">
              <h3 className="px-2.5 pb-1 text-[11px] font-semibold tracking-[0.06em] text-tertiary uppercase">
                {t(title)}
              </h3>
              {list.map(file => (
                <FileRow key={file.path} file={file} chat={chat} phone={phone} />
              ))}
            </section>
          ) : null,
        )}
      </div>
    </div>
  );
}

// a file: its tile, its name (struck through once it moved), why it is not there or its caption and time
function FileRow({ file, chat, phone }: { file: ConversationFile; chat: string; phone: boolean }) {
  const { t, locale } = useT();
  const { state, problem } = useFileState(chat, file.path);
  const name = (file.artifact && artifactName(file.artifact)) || fileName(file.path);
  const line = problem || [file.caption, file.at ? sentAt(file.at, locale) : ""].filter(Boolean).join(" · ");
  return (
    <button
      className={`flex w-full items-center gap-3 rounded-lg border-0 bg-transparent px-2.5 text-left hover:bg-fill cursor-default ${phone ? "min-h-15" : "min-h-11 py-1"}`}
      title={[file.path, t("file.openHint")].join("\n")}
      aria-busy={state === "fetching"}
      onClick={e =>
        file.artifact && !phone && !e.altKey ? openArtifact(file.artifact) : openAttached(file.path, e.altKey, chat)
      }
    >
      <Tile file={file} chat={chat} fetching={state === "fetching"} phone={phone} />
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span
          className={`truncate ${phone ? "text-base" : "text-[13px]"} ${state === "not found" ? "text-tertiary line-through" : "text-label"}`}
        >
          {name}
        </span>
        {line ? <span className={`truncate text-secondary ${phone ? "text-sm" : "text-xs"}`}>{line}</span> : null}
      </span>
    </button>
  );
}

// an Artifact's glyph, a picture's thumbnail, else the file's type as a badge; a spinner while it is fetched
function Tile({
  file,
  chat,
  fetching,
  phone,
}: {
  file: ConversationFile;
  chat: string;
  fetching: boolean;
  phone: boolean;
}) {
  const size = `flex-none grid place-items-center overflow-hidden rounded-lg ${phone ? "size-11" : "size-9"}`;
  if (file.artifact)
    return (
      <span className={`${size} bg-accent-soft text-accent-text`}>
        <Icon name={glyphOf(file.artifact)} className="glyph size-4.5" />
      </span>
    );
  if (PICTURE.test(file.path)) return <PictureTile path={file.path} chat={chat} size={size} fetching={fetching} />;
  return <Badge path={file.path} size={size} fetching={fetching} />;
}

function PictureTile({ path, chat, size, fetching }: { path: string; chat: string; size: string; fetching: boolean }) {
  const url = usePicture(path, chat);
  if (!url) return <Badge path={path} size={size} fetching={fetching} />;
  return <img className={`${size} object-cover ring-1 ring-separator`} src={url} alt="" />;
}

function Badge({ path, size, fetching }: { path: string; size: string; fetching: boolean }) {
  const type = /\.([a-z0-9]{1,4})$/i.exec(path)?.[1] ?? "";
  return (
    <span className={`${size} bg-fill-2 text-[10px] font-semibold text-secondary uppercase`}>
      {fetching ? <span className="spinner" /> : type || <Icon name="file" className="glyph size-4" />}
    </span>
  );
}
